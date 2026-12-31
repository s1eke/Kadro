//! A film in a wrapping the system's player does not get along with, or with sounds it
//! has no decoder for, as one it plays.
//!
//! To get to a moment of a transport stream, Android's player reads everything
//! up to there: over the network that never ends. It gives H.265 in one up, and
//! on Android 11 a large one brings down the service all players share. What it
//! does well is Matroska with an index. So that is what it gets: a [`Reader`]
//! gives the bytes of a file that does not exist, and makes them when they are
//! read.
//!
//! Such a file has to say in its first bytes where each moment is, long before
//! anybody knows how much there is in between. But nobody said that a file has
//! to be small. Each moment of the index leads to a way of its own through the
//! film, from the keyframe there to the end, and each cluster on it has more
//! room than it could need. What is left over is to be passed over. The whole
//! would take up hundreds of terabytes, of which a player reads what it plays.
//!
//! No system's player lets another decoder in, and Android's knows neither AC-3 nor DTS
//! in Matroska, in no version. That is what most films have. But it plays samples there:
//! so the sounds are decoded on their way into the file ([`sounds`]).

pub mod front;
pub(crate) mod matroska;
mod mkv;
mod moments;
mod mp4;
pub mod packets;
mod sounds;
#[cfg(test)]
mod tests;
mod ts;

use std::{fs::File, ops::Range, sync::Arc};

use self::{
    matroska::{Entry, KEY, LEAST},
    sounds::{Decoding, Line, Plan, Trial, Voice, Way as Along},
};
use crate::{
    Descriptor, Error, Index, Result, Role, Session,
    index::{Container, Source},
};

/// The room of a cluster, and what is in one at the most: another begins then.
const ROOM: u64 = 64 * 1024 * 1024;
const FULL: usize = 8 * 1024 * 1024;
/// How long one lasts, in milliseconds.
const LASTS: i64 = 4000;
/// The same of the only one on the way from the beginning, where somebody looks
/// for pictures.
const GLIMPSE: i64 = 1000;
/// Moments in the index, at the most, and how far they are apart at the least,
/// in milliseconds.
const ENTRIES: u64 = 7200;
const APART: u64 = 250;
/// How much of what was made is kept: picture and sound are not read at the same
/// pace.
const KEPT: usize = 16 * 1024 * 1024;
/// Read at once.
const PIECE: u64 = 32 * 1024;
/// How far to go into a film, in bytes and in milliseconds, to hear what its sounds are.
const TRIED: u64 = 4 * 1024 * 1024;
const TRIED_FOR: i64 = 10_000;
/// Parts of a second in which sounds have their times, in a millisecond.
const MS: i64 = kadro_sound::SECOND / 1000;

/// Where a film is.
#[derive(Clone)]
pub enum Place {
    Stream(Session),
    /// On this device.
    File(Arc<File>),
}

impl Place {
    fn size(&self) -> u64 {
        match self {
            Place::Stream(session) => session.size(),
            Place::File(file) => file.metadata().map_or(0, |about| about.len()),
        }
    }

    /// The part of who looks around in it for a player.
    fn guide(&self) -> Role {
        match self {
            Place::Stream(session) => session.guide(),
            Place::File(_) => Role::Index,
        }
    }

    /// For looking around in it.
    pub(crate) fn source(&self, role: Role) -> Result<Source> {
        match self {
            Place::Stream(session) => Ok(Source::Stream(session.clone(), role)),
            Place::File(file) => {
                Source::open(file.clone()).map_err(|error| Error::Protocol(error.to_string()))
            }
        }
    }
}

/// What the player gets along with.
#[derive(Clone, Copy, Debug)]
pub struct Can {
    /// It plays samples of 16 bits out of Matroska.
    pub samples: bool,
    /// It has a decoder for sounds of this format, by the name people have for it.
    pub decodes: fn(&str) -> bool,
    /// It finds VP9 in an MP4.
    pub vp9_in_mp4: bool,
    /// It plays a film as it is, if only it has an index. What is shown before the moment it
    /// is sent to, it passes over.
    pub as_it_is: bool,
    /// It takes the [packets](packets::Packets) of one, and needs no index. Its sounds are
    /// decoded by who gave them.
    pub packets: bool,
}

impl Can {
    /// For who takes pictures, and does not listen.
    pub const SEE: Can =
        Can { samples: false, decodes: |_| false, vp9_in_mp4: true, as_it_is: false, packets: false };
    /// For who gets it with an index in [front](front::Front), if it has none.
    pub const PLAY: Can = Can { as_it_is: true, ..Can::SEE };
    /// For who takes its [packets](packets::Packets).
    pub const PACKETS: Can = Can { packets: true, ..Can::PLAY };

    /// Whether it plays MP2 out of a Matroska. Whoever takes samples out of one knows it there,
    /// but few devices have a decoder for it.
    fn plays_mp2(self) -> bool {
        self.samples && (self.decodes)("MP2")
    }
}

/// A film that is given another wrapping.
pub struct Remux {
    place: Place,
    film: Film,
    /// Those whose packets its player takes, if it takes them and no file.
    tracks: Vec<packets::Track>,
    /// All its sounds, and how each comes along.
    voices: Vec<Voice>,
    /// Those that do: decoded, or as they are.
    lines: Vec<Option<Arc<Plan>>>,
    /// The beginning of the file it seems to be.
    header: Vec<u8>,
    /// How many moments there are in the index, and the clusters there is room for on the
    /// way from each.
    ways: u64,
    clusters: u64,
}

/// A film as it is.
enum Film {
    Ts(Box<ts::Film>),
    Mkv(Box<mkv::Film>),
    Mp4(Box<mp4::Film>),
}

/// The picture a way through the film begins with, a keyframe as a rule: when it is
/// shown, in milliseconds, and where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Start {
    time: i64,
    pos: u64,
}

impl Start {
    /// The number of the last one of `all` that is shown at `time` or before that.
    fn before(all: &[Self], time: i64) -> u64 {
        all.partition_point(|start| start.time <= time).max(1) as u64 - 1
    }
}

/// Where a cluster begins in the film. In the middle of one of a Matroska the time that
/// others there count from has to be known, too. In an MP4 it is the number of a picture, and
/// the time from which on the sounds are in it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark {
    pos: u64,
    base: i64,
}

impl Mark {
    fn at(pos: u64) -> Self {
        Mark { pos, base: 0 }
    }
}

impl Film {
    async fn open(source: &Source, can: Can) -> Result<Option<(Self, Vec<Voice>)>> {
        Ok(match Container::of(source).await? {
            Some(Container::Ts) => {
                ts::Film::open(source, can).await?.map(|(film, voices)| (Film::Ts(Box::new(film)), voices))
            }
            Some(Container::Mkv) => {
                mkv::Film::open(source, can).await?.map(|(film, voices)| (Film::Mkv(Box::new(film)), voices))
            }
            Some(Container::Mp4) => {
                mp4::Film::open(source, can).await?.map(|(film, voices)| (Film::Mp4(Box::new(film)), voices))
            }
            _ => None,
        })
    }

    /// Whether the player gets along with the wrapping it has.
    fn plays(&self) -> bool {
        match self {
            Film::Ts(_) => false,
            Film::Mkv(film) => !film.is_sought(),
            Film::Mp4(film) => film.shows,
        }
    }

    /// Leaves out the sounds that do not come along.
    fn keep(&mut self, comes: impl FnMut(usize) -> bool) {
        match self {
            Film::Ts(film) => film.keep(comes),
            Film::Mkv(film) => film.keep(comes),
            Film::Mp4(film) => film.keep(comes),
        }
    }

    /// In seconds.
    fn duration(&self) -> f64 {
        match self {
            Film::Ts(film) => film.stream.duration,
            Film::Mkv(film) => film.duration,
            Film::Mp4(film) => film.duration,
        }
    }

    /// The moments of the index, in milliseconds.
    fn moments(&self) -> Vec<u64> {
        match self {
            Film::Ts(film) => film.moments.all(),
            Film::Mkv(film) => film.moments(),
            Film::Mp4(film) => film.moments(),
        }
    }

    /// The entries of its picture and of a sound that comes along as it is, in the list of
    /// tracks.
    fn picture(&self) -> Vec<u8> {
        match self {
            Film::Ts(film) => film.picture(),
            Film::Mkv(film) => film.picture(),
            Film::Mp4(film) => film.picture(),
        }
    }

    fn sound(&self, number: usize, id: u8) -> Vec<u8> {
        match self {
            Film::Ts(film) => film.sound(number, id),
            Film::Mkv(film) => film.sound(number, id),
            Film::Mp4(film) => film.sound(number, id),
        }
    }

    /// For who takes its packets: a film that says the same of itself and of its tracks and has
    /// nothing else in it, and those tracks. A track that has no packet at its beginning is
    /// taken for one that nobody wants to see or hear: so there is an empty one of each.
    async fn told(&mut self, source: &Source, voices: &[Voice]) -> Result<(Vec<u8>, Vec<packets::Track>)> {
        let (mut about, tracks) = match self {
            Film::Mkv(film) => (film.about(source).await?, std::mem::take(&mut film.tracks)),
            _ => {
                self.keep(|at| voices[at].way == Along::Plain);
                let sounds = voices.iter().filter(|voice| voice.way == Along::Plain).count();
                let mut entries = vec![self.picture()];
                entries.extend((0..sounds).map(|number| self.sound(number, number as u8 + 2)));
                let tracks = entries.iter().map(|entry| packets::Track::told(entry)).collect();
                (matroska::about(self.duration(), &entries), tracks)
            }
        };
        about.extend(matroska::nothing(tracks.iter().map(|track| track.number)));
        Ok((about, tracks))
    }

    /// The last keyframe before `time`, in seconds, for who takes the packets from there on.
    async fn begins(&self, source: &Source, time: f64, role: Role) -> Result<Start> {
        let time = (time * 1000.0) as i64;
        let way = match self {
            Film::Ts(film) => film.moments.way_at(time),
            Film::Mkv(film) => film.way_at(time),
            Film::Mp4(film) => film.way_at(time),
        };
        self.start(source, way, role).await
    }

    /// Where a way begins.
    async fn start(&self, source: &Source, way: u64, role: Role) -> Result<Start> {
        match self {
            Film::Ts(film) if role == Role::Glimpse => film.glimpse(source, way).await,
            Film::Ts(film) => film.start(source, way).await,
            Film::Mkv(film) => film.start(source, way).await,
            Film::Mp4(film) => Ok(film.start(way)),
        }
    }

    /// The way through it that a `cluster` takes. It is the first one if it is told `from`
    /// when it goes.
    fn walk(&self, mark: Mark, from: Option<i64>, cluster: &mut Cluster) -> Walk {
        match self {
            Film::Ts(film) => Walk::Ts(Box::new(ts::Walk::new(film, mark))),
            Film::Mkv(_) => Walk::Mkv(mkv::Walk::new(mark, from.is_some())),
            Film::Mp4(film) => Walk::Mp4(mp4::Walk::new(film, mark, from, cluster)),
        }
    }
}

impl Remux {
    /// Finds out whether the film at `place` is one that needs another wrapping for a
    /// player that `can` do so much, and gets one. `None` if not, or if less would be heard
    /// of it then.
    pub async fn open(place: Place, can: Can) -> Result<Option<Self>> {
        let source = place.source(place.guide())?;
        let Some((mut film, voices)) = Film::open(&source, can).await? else {
            return Ok(None);
        };
        if can.packets {
            // What it says of itself is all that anybody wants besides.
            let (header, tracks) = film.told(&source, &voices).await?;
            let nothing =
                Remux { lines: Vec::new(), ways: 0, clusters: 0, place, film, tracks, voices, header };
            return Ok(Some(nothing));
        }
        let mut plans = tried(&film, &voices, &source).await?;
        let comes = |at: usize| voices[at].way == Along::Plain || plans[at].is_some();
        let heard = |along: bool| {
            (0..voices.len()).any(|at| comes(at) == along && (along || (can.decodes)(&voices[at].format)))
        };
        let worth = match &film {
            // It is for something that is not heard otherwise.
            film if film.plays() => (0..voices.len()).any(|at| voices[at].lost && comes(at)),
            // What does not come along is not heard out of a Matroska in any case.
            Film::Mkv(_) => true,
            _ => heard(true) || !heard(false),
        };
        if !worth {
            return Ok(None);
        }
        film.keep(comes);
        let along: Vec<_> = (0..voices.len()).filter(|at| comes(*at)).collect();
        let lines: Vec<_> = along.iter().map(|at| plans[*at].take().map(Arc::new)).collect();

        let duration = film.duration();
        let moments = film.moments();
        let ways = moments.len() as u64;
        // One ends when it is full, or lasted long enough.
        let decoded: u64 = lines.iter().flatten().map(|plan| plan.bitrate()).sum();
        let most = source.size() + (duration * decoded as f64) as u64;
        let clusters = (duration * 1000.0) as u64 / LASTS as u64 + most / FULL as u64 + 16;
        let entries: Vec<_> = moments
            .iter()
            .zip(0..)
            .map(|(time, way)| Entry { time: *time, pos: way * clusters * ROOM })
            .collect();
        let mut tracks = vec![film.picture()];
        for (number, (line, at)) in lines.iter().zip(&along).enumerate() {
            let id = number as u8 + 2;
            tracks.push(match line {
                Some(plan) => plan.entry(id, voices[*at].language.as_deref()),
                None => film.sound(number, id),
            });
        }
        let header = matroska::header(duration, &tracks, &entries, ways * clusters * ROOM);
        let voices = voices.into_iter().enumerate();
        let voices = voices.map(|(at, voice)| match along.contains(&at) {
            true => voice,
            false => Voice { way: Along::Not, ..voice },
        });
        let voices = voices.collect();
        Ok(Some(Remux { place, film, tracks: Vec::new(), voices, lines, header, ways, clusters }))
    }

    /// The formats of its sounds, and whether each of them comes along.
    pub fn sounds(&self) -> impl Iterator<Item = (&str, bool)> {
        self.voices.iter().map(|voice| (&voice.format[..], voice.way != Along::Not))
    }

    /// Whether the sound with this number is decoded on its way.
    pub fn decodes(&self, sound: usize) -> bool {
        self.voices.get(sound).is_some_and(|voice| matches!(voice.way, Along::Decoded(_)))
    }

    /// Whether pictures are better taken out of this than out of the film as it is. Of an MP4
    /// whoever does that reads no more than is needed.
    pub fn is_for_looks(&self) -> bool {
        !matches!(&self.film, Film::Mp4(film) if film.shows)
    }

    /// The size of the file it seems to be.
    pub fn size(&self) -> u64 {
        self.header.len() as u64 + self.ways * self.clusters * ROOM
    }

    /// Whether it is a Matroska whose index is not there, or not yet. Where its moments are
    /// is looked for then.
    pub(crate) fn is_sought(&self) -> bool {
        matches!(&self.film, Film::Mkv(film) if film.is_sought())
    }

    /// Whether it is a Matroska that has an index.
    pub(crate) fn is_listed(&self) -> bool {
        matches!(&self.film, Film::Mkv(film) if !film.is_sought())
    }

    /// A film that says the same of itself and of its tracks, and has nothing else in it. Only
    /// there if its player takes the packets of this one.
    pub(crate) fn about(&self) -> Option<&[u8]> {
        (!self.tracks.is_empty()).then_some(&self.header)
    }

    /// Opens that file.
    pub fn read(self: &Arc<Self>, role: Role) -> Result<Reader> {
        Ok(Reader { film: self.clone(), input: self.input(role)?, role, ways: Vec::new() })
    }

    /// The film as it is, for who reads in such a role.
    fn input(&self, role: Role) -> Result<Input> {
        // A player that is sent somewhere waits for the place to be found.
        let looks = if role == Role::Player { self.place.guide() } else { role };
        let file = match &self.place {
            Place::Stream(session) => Some(Descriptor::new(session.clone(), role)),
            Place::File(_) => None,
        };
        Ok(Input { source: self.place.source(looks)?, file })
    }

    /// Finds the place a player begins at to show `time`, in seconds.
    pub async fn find(&self, time: f64, role: Role) -> Result<()> {
        match &self.film {
            Film::Ts(film) => film.find(&self.place.source(role)?, time).await,
            Film::Mkv(film) => film.find(&self.place.source(role)?, time).await,
            Film::Mp4(_) => Ok(()),
        }
    }

    /// Finds out about where that is, which takes less. It is what
    /// [`find`](Self::find) begins with.
    pub async fn approach(&self, time: f64, role: Role) -> Result<()> {
        match &self.film {
            Film::Ts(film) => film.approach(&self.place.source(role)?, time).await,
            Film::Mkv(film) => film.approach(&self.place.source(role)?, time).await,
            Film::Mp4(_) => Ok(()),
        }
    }

    /// Where the moments of the film are, as far as that is known by now.
    pub fn index(&self) -> Arc<Index> {
        match &self.film {
            Film::Ts(film) => film.moments.index(),
            Film::Mkv(film) => film.index(),
            Film::Mp4(film) => film.index.clone(),
        }
    }

    /// Where a byte of the file it seems to be belongs.
    fn part(&self, pos: u64) -> Part {
        let Some(behind) = pos.checked_sub(self.header.len() as u64) else {
            return Part::Header(pos as usize);
        };
        let (cluster, offset) = (behind / ROOM, behind % ROOM);
        match cluster / self.clusters {
            way if way < self.ways => {
                Part::Cluster { way, number: (cluster % self.clusters) as usize, offset: offset as usize }
            }
            _ => Part::End,
        }
    }

    /// The sounds on their way into a cluster, for one that is read by `role`.
    fn lines(&self, role: Role) -> Vec<Line> {
        let line = |plan: &Option<Arc<Plan>>| match plan {
            None => Line::Plain,
            Some(plan) if role == Role::Player => Line::Decoded(plan.clone(), Decoding::default()),
            // Who takes pictures does not listen.
            Some(_) => Line::Left,
        };
        self.lines.iter().map(line).collect()
    }
}

/// Hears what the sounds are that are to be decoded, and how each will be. There is
/// nothing for the others, and for those nothing can be made of.
async fn tried(film: &Film, voices: &[Voice], source: &Source) -> Result<Vec<Option<Plan>>> {
    let trial = |voice: &Voice| match &voice.way {
        Along::Decoded(format) => Line::Tried(Trial::new(format)),
        _ => Line::Left,
    };
    let lines: Vec<_> = voices.iter().map(trial).collect();
    let start = film.start(source, 0, Role::Player).await?;
    let mut maker = Maker::new(film, Mark::at(start.pos), Some(start.time), TRIED_FOR, lines);
    let over = |cluster: &Cluster| {
        cluster.lines.iter().all(|line| !matches!(line, Line::Tried(trial) if !trial.is_over()))
    };
    let begins = maker.walk.wants().start;
    let _ahead = (!over(&maker.cluster)).then(|| source.ahead(begins..begins + TRIED / 4));
    let mut read = 0;
    while !maker.cluster.whole && !over(&maker.cluster) && read < TRIED {
        let wanted = maker.walk.wants();
        let data = source.bytes(wanted.start, wanted.end - wanted.start).await?;
        read += wanted.end - wanted.start;
        maker.walk.feed(film, &data, &mut maker.cluster);
    }
    let plan = |(line, voice): (Line, &Voice)| match line {
        Line::Tried(trial) => trial.plan(voice.rate, voice.channels),
        _ => None,
    };
    Ok(maker.cluster.lines.into_iter().zip(voices).map(plan).collect())
}

enum Part {
    Header(usize),
    Cluster { way: u64, number: usize, offset: usize },
    End,
}

/// Reads the file a film seems to be.
pub struct Reader {
    film: Arc<Remux>,
    input: Input,
    /// Before it takes pictures out of a film, Android goes through twenty
    /// keyframes from the beginning on, to see which is the fullest: on the
    /// network that would take longer than all that follows. So the way from the
    /// beginning is a short one for those who look.
    role: Role,
    /// Those it is on, the one read last at the end: a player takes picture and
    /// sound from places a little apart.
    ways: Vec<Way>,
}

/// So many ways are kept in mind.
const WAYS: usize = 2;
/// The second field of a picture is shown so shortly after the first, in
/// milliseconds.
const FIELD: i64 = 30;

impl Reader {
    pub fn size(&self) -> u64 {
        self.film.size()
    }

    /// Fills `into` with the bytes from `pos` on, as soon as they are here.
    /// Tells how many: fewer only at the end of the file.
    pub async fn read(&mut self, pos: u64, into: &mut [u8]) -> Result<usize> {
        let mut filled = 0;
        while filled < into.len() {
            let rest = &mut into[filled..];
            let taken = match self.film.part(pos + filled as u64) {
                Part::Header(at) => {
                    let data = &self.film.header[at..];
                    let len = data.len().min(rest.len());
                    rest[..len].copy_from_slice(&data[..len]);
                    len
                }
                Part::Cluster { way, number, offset } => {
                    let len = rest.len().min(ROOM as usize - offset);
                    self.cluster(way, number, offset, &mut rest[..len]).await?;
                    len
                }
                Part::End => break,
            };
            filled += taken;
        }
        Ok(filled)
    }

    /// Fills `into` with what is in a cluster from `offset` on.
    async fn cluster(&mut self, way: u64, number: usize, offset: usize, into: &mut [u8]) -> Result<()> {
        // On its own: what is borrowed for a `match` stays so, while the reader goes from one
        // thread to another.
        let known = self.ways.iter().position(|one| one.number == way);
        match known {
            Some(at) => {
                let way = self.ways.remove(at);
                self.ways.push(way);
            }
            None => {
                let start = self.film.film.start(&self.input.source, way, self.role).await?;
                if self.ways.len() == WAYS {
                    self.ways.remove(0);
                }
                let (clusters, lasts) = match self.role {
                    Role::Glimpse => (2, 0),
                    Role::Lookup if way == 0 => (2, GLIMPSE),
                    _ => (self.film.clusters, LASTS),
                };
                self.ways.push(Way {
                    number: way,
                    role: self.role,
                    start,
                    clusters,
                    lasts,
                    begins: vec![Mark::at(start.pos)],
                    len: None,
                    made: Vec::new(),
                });
            }
        }
        let way = self.ways.last_mut().expect("the one it is on");
        let made = way.made(&self.film, &mut self.input, number, offset + into.len()).await?;
        let data = made.get(offset..).unwrap_or_default();
        let len = data.len().min(into.len());
        into[..len].copy_from_slice(&data[..len]);
        // What is left over of its room.
        into[len..].fill(0);
        Ok(())
    }
}

/// Where the film is read.
struct Input {
    /// For looking around in it.
    source: Source,
    /// For the player, who reads on where it is: when it comes from the network.
    file: Option<Descriptor>,
}

impl Input {
    /// Reads a stretch. Gives less only at the end.
    async fn read(&mut self, stretch: Range<u64>) -> Result<Vec<u8>> {
        let len = stretch.end - stretch.start;
        let Some(file) = &mut self.file else {
            return self.source.bytes(stretch.start, len).await;
        };
        let mut data = vec![0; len as usize];
        let read = file.read(stretch.start, &mut data).await?;
        data.truncate(read);
        Ok(data)
    }
}

/// The way from one keyframe to the end of the film.
struct Way {
    number: u64,
    role: Role,
    start: Start,
    /// The clusters there is room for, and how long each lasts, in milliseconds. One
    /// that does not last has the picture it begins with, and nothing else.
    clusters: u64,
    lasts: i64,
    /// Where in the film each of its clusters begins, as far as they were made.
    begins: Vec<Mark>,
    /// How many there are, once the end was reached.
    len: Option<usize>,
    /// Those kept, by their number. The one read last is at the end.
    made: Vec<(usize, Maker)>,
}

impl Way {
    /// What is in the cluster `number`, at least up to `until` if there is so
    /// much.
    async fn made(&mut self, film: &Remux, input: &mut Input, number: usize, until: usize) -> Result<&[u8]> {
        // There is no room for more.
        let last = number as u64 + 1 >= self.clusters;
        // Where it begins shows when the one before is complete.
        while !last && self.begins.len() <= number && self.len.is_none() {
            self.make(film, input, self.begins.len() - 1, usize::MAX).await?;
        }
        if last || self.begins.len() <= number {
            // Behind the last one there is nothing up to the end of the file.
            let left = (film.ways - self.number) * film.clusters - number as u64;
            self.made.retain(|(made, _)| *made != number);
            self.made.push((number, Maker::nothing(film, left * ROOM)));
        } else {
            self.make(film, input, number, until).await?;
        }
        Ok(&self.made.last().expect("the one just made").1.cluster.data)
    }

    /// Makes the cluster `number`, at least up to `until`. It is the last of
    /// those kept then.
    async fn make(&mut self, film: &Remux, input: &mut Input, number: usize, until: usize) -> Result<()> {
        let one = match self.made.iter().position(|(made, _)| *made == number) {
            Some(at) => self.made.remove(at),
            None => {
                let mut before = self.made.iter_mut().filter(|(made, _)| *made + 1 == number);
                let lines = match before.next() {
                    Some((_, before)) => before.cluster.go_on(),
                    None => film.lines(self.role),
                };
                let from = (number == 0).then_some(self.start.time);
                (number, Maker::new(&film.film, self.begins[number], from, self.lasts, lines))
            }
        };
        self.made.push(one);
        let size =
            |made: &[(usize, Maker)]| made.iter().map(|(_, maker)| maker.cluster.data.len()).sum::<usize>();
        while self.made.len() > 2 && size(&self.made) > KEPT {
            self.made.remove(0);
        }
        let (_, maker) = self.made.last_mut().expect("the one just added");
        while !maker.cluster.whole && maker.cluster.data.len() < until {
            let data = input.read(maker.walk.wants()).await?;
            maker.walk.feed(&film.film, &data, &mut maker.cluster);
        }
        if maker.cluster.whole && self.begins.len() == number + 1 && self.len.is_none() {
            match maker.cluster.end {
                Some(end) => self.begins.push(end),
                None => self.len = Some(number + 1),
            }
        }
        Ok(())
    }
}

/// Makes a cluster out of a stretch of the film.
struct Maker {
    walk: Walk,
    cluster: Cluster,
}

/// The way through that stretch.
enum Walk {
    Ts(Box<ts::Walk>),
    Mkv(mkv::Walk),
    Mp4(mp4::Walk),
}

impl Walk {
    /// The bytes it needs next.
    fn wants(&self) -> Range<u64> {
        match self {
            Walk::Ts(walk) => walk.wants(),
            Walk::Mkv(walk) => walk.wants(),
            Walk::Mp4(walk) => walk.wants(),
        }
    }

    /// Takes them in, as many as there are. There are none at the end of the film.
    fn feed(&mut self, film: &Film, bytes: &[u8], cluster: &mut Cluster) {
        match (self, film) {
            (Walk::Ts(walk), Film::Ts(film)) => walk.feed(film, bytes, cluster),
            (Walk::Mkv(walk), Film::Mkv(film)) => walk.feed(film, bytes, cluster),
            (Walk::Mp4(walk), Film::Mp4(film)) => walk.feed(film, bytes, cluster),
            _ => cluster.close(),
        }
    }
}

impl Maker {
    /// From `mark` on. The first one of a way leaves out what is shown before `from`.
    fn new(film: &Film, mark: Mark, from: Option<i64>, lasts: i64, lines: Vec<Line>) -> Self {
        let mut cluster = Cluster { data: matroska::cluster(ROOM), ..Cluster::new(from, lasts, lines) };
        Maker { walk: film.walk(mark, from, &mut cluster), cluster }
    }

    /// For who takes the packets: all there are from `start` to the end of the film.
    fn unpacks(film: &Film, start: Start, lines: Vec<Line>) -> Self {
        let from = Some(start.time);
        // Nothing is ever compared with more than twice of that.
        let mut cluster = Cluster { packets: Some(Vec::new()), ..Cluster::new(from, i64::MAX / 4, lines) };
        Maker { walk: film.walk(Mark::at(start.pos), from, &mut cluster), cluster }
    }

    /// Nothing at all, for so many bytes.
    fn nothing(film: &Remux, len: u64) -> Self {
        let mut maker = Maker::new(&film.film, Mark::at(0), None, 0, Vec::new());
        maker.cluster.data = matroska::void(len);
        maker.cluster.whole = true;
        maker
    }
}

/// What is shown or heard at `time`, in milliseconds, of the track with this number.
struct Piece {
    track: u8,
    time: i64,
    key: bool,
    /// See [`packets::Packet::setup`].
    setup: Option<Vec<u8>>,
    data: Vec<u8>,
}

/// A cluster, as far as it is made.
struct Cluster {
    data: Vec<u8>,
    /// For who takes packets, these are what comes of it, and there is no data.
    packets: Option<Vec<Piece>>,
    /// The time that others count from, in milliseconds.
    base: Option<i64>,
    /// How long it is to last.
    lasts: i64,
    /// What is shown or heard before is left out.
    from: i64,
    /// By the numbers of the sounds.
    lines: Vec<Line>,
    /// Where the next one begins, once there is one.
    end: Option<Mark>,
    whole: bool,
}

impl Cluster {
    fn new(from: Option<i64>, lasts: i64, lines: Vec<Line>) -> Self {
        Cluster {
            data: Vec::new(),
            packets: None,
            base: None,
            lasts,
            from: from.unwrap_or(0),
            lines,
            end: None,
            whole: false,
        }
    }

    /// The sounds on their way into the next one.
    fn go_on(&mut self) -> Vec<Line> {
        let whole = self.whole;
        let line = |line: &mut Line| match line {
            Line::Plain => Line::Plain,
            Line::Decoded(plan, decoding) if whole => Line::Decoded(plan.clone(), decoding.go_on()),
            Line::Decoded(plan, _) => Line::Decoded(plan.clone(), Decoding::default()),
            Line::Tried(_) | Line::Left => Line::Left,
        };
        self.lines.iter_mut().map(line).collect()
    }

    /// Whether the sound with this number stays as it is.
    fn keeps(&self, number: usize) -> bool {
        matches!(self.lines[number], Line::Plain)
    }

    /// Whether it ends in front of what begins at `mark` and is shown at `time`.
    fn ends(&mut self, time: Option<i64>, lasts: i64, mark: Mark) -> bool {
        let Some(base) = self.base else {
            return false;
        };
        let after = time.map_or(0, |time| time - base);
        if after >= lasts || after < -lasts || self.data.len() >= FULL {
            self.end = Some(mark);
        }
        self.end.is_some()
    }

    fn close(&mut self) {
        for number in 0..self.lines.len() {
            self.decode(number, |plan, decoding, write| decoding.end(plan, write));
        }
        self.whole = true;
        self.data.extend(matroska::void(ROOM - self.data.len() as u64));
    }

    /// Adds a picture of up to `most` bytes, which `write` writes.
    fn show(&mut self, time: i64, key: bool, most: usize, write: impl FnOnce(&mut Vec<u8>)) {
        self.add(1, time, if key { KEY } else { 0 }, most, write);
    }

    /// Adds a packet of a sound, heard at `time` in parts of a [`kadro_sound::SECOND`]. One
    /// without a time is behind the one before it.
    fn hear(&mut self, number: usize, time: Option<i64>, packet: &[u8]) {
        match &mut self.lines[number] {
            Line::Plain => {
                if let Some(time) = time.map(rounded) {
                    self.copy(number, time, 0, packet);
                }
            }
            Line::Decoded(..) => {
                let from = self.from * MS;
                self.decode(number, |plan, decoding, write| decoding.take(plan, packet, time, from, write));
            }
            Line::Tried(trial) => trial.take(packet),
            Line::Left => {}
        }
    }

    /// The same for a packet of a sound that has become another: see [`packets::Packet::setup`].
    fn hear_other(&mut self, setup: Option<Vec<u8>>, number: usize, time: Option<i64>, packet: &[u8]) {
        let had = self.packets.as_ref().map_or(0, Vec::len);
        self.hear(number, time, packet);
        if let Some(piece) = self.packets.as_mut().and_then(|packets| packets.get_mut(had)) {
            piece.setup = setup;
        }
    }

    /// Adds what a block of a sound holds, which may be several packets in one of the ways
    /// Matroska has for that. Its time is in milliseconds.
    fn copy(&mut self, number: usize, time: i64, laced: u8, packets: &[u8]) {
        if time >= self.from {
            let write = |made: &mut Vec<u8>| made.extend_from_slice(packets);
            self.add(number as u8 + 2, time, KEY | laced, packets.len(), write);
        }
    }

    /// Has a sound that is decoded do so, and adds the blocks it writes.
    fn decode(
        &mut self,
        number: usize,
        with: impl FnOnce(&Plan, &mut Decoding, &mut dyn FnMut(i64, &[i16])),
    ) {
        let Line::Decoded(plan, decoding) = &mut self.lines[number] else {
            return;
        };
        let (plan, mut decoding) = (plan.clone(), std::mem::take(decoding));
        with(&plan, &mut decoding, &mut |time, samples| {
            let write =
                |made: &mut Vec<u8>| made.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
            self.add(number as u8 + 2, rounded(time), KEY, size_of_val(samples), write);
        });
        self.lines[number] = Line::Decoded(plan, decoding);
    }

    /// Adds a block of up to `most` bytes, unless there is no room for it.
    fn add(&mut self, track: u8, time: i64, flags: u8, most: usize, write: impl FnOnce(&mut Vec<u8>)) {
        if let Some(packets) = &mut self.packets {
            let mut data = Vec::with_capacity(most);
            write(&mut data);
            packets.push(Piece { track, time, key: flags & KEY != 0, setup: None, data });
            return;
        }
        if (self.data.len() + most) as u64 + 64 + LEAST > ROOM || time < 0 {
            return;
        }
        let base = *self.base.get_or_insert_with(|| {
            self.data.extend(matroska::timestamp(time as u64));
            time
        });
        if let Ok(after) = i16::try_from(time - base) {
            matroska::block(&mut self.data, track, after, flags, write);
        }
    }
}

/// A sound's time in milliseconds.
fn rounded(time: i64) -> i64 {
    (time + MS / 2).div_euclid(MS)
}
