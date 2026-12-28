//! A film in a wrapping the system's player does not get along with, as one it
//! does.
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

pub(crate) mod matroska;
#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    ops::Range,
    sync::{Arc, Mutex, MutexGuard},
};

use self::matroska::{Entry, LEAST};
use crate::{
    Descriptor, Error, Index, Result, Role, Session,
    index::{
        Keyframes, Point, Source, Track,
        ts::{
            Film, SECOND, Voice,
            packets::{Packet, Packets, Unit, ticks},
            pictures::{is_key, repack},
            sounds::{First, Next, first_frame, frame},
            tables::Coding,
        },
    },
    plan::BLOCK,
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
/// Read at once, and at the most where more is needed.
const PIECE: u64 = 32 * 1024;
const STRETCH: u64 = 2 * 1024 * 1024;
/// How much film to read for one of its pictures, in seconds.
const GLANCE: f64 = 0.1;
/// How far behind a cluster the end of a sound in it may be.
const TAIL: u64 = 4 * 1024 * 1024;
/// A picture so long before a moment, in milliseconds, is close enough to go on
/// from there: another step towards it would take as long. Each step aims at one
/// so far before it.
const NEAR: i64 = 1200;
const AIMED: i64 = 400;
/// The place of a moment is known about so well, in milliseconds.
const ABOUT: i64 = 250;
/// A picture for the seek bar is taken near a moment. How near a place has to be
/// that is known, in parts of the film and in milliseconds: from there to the
/// moment it goes by how far it is.
const PARTS: i64 = 300;
const SLACK: Range<i64> = NEAR..10_000;
/// So many steps towards a moment go by how far it is. Where that does not help,
/// the others halve the way.
const STEPS: usize = 5;
/// How far apart the places are that are kept in mind, in milliseconds.
const MARKS: i64 = 400;
/// The sound of a moment is not further behind its picture, in milliseconds.
const BEHIND: i64 = 3000;

/// Where a film is.
#[derive(Clone)]
pub enum Place {
    Stream(Session),
    /// On this device.
    File(Arc<File>),
}

impl Place {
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

/// A film that is given another wrapping.
pub struct Remux {
    place: Place,
    film: Film,
    /// The sounds that come along.
    voices: Vec<Voice>,
    /// The beginning of the file it seems to be.
    header: Vec<u8>,
    /// How far the moments of the index are apart, in milliseconds.
    every: i64,
    /// How many there are, and the clusters there is room for on the way from
    /// each.
    ways: u64,
    clusters: u64,
    /// Bytes of the film as it is.
    size: u64,
    known: Mutex<Known>,
}

/// What is known of where the moments of a film are.
struct Known {
    /// Some of its pictures: when they are shown, and where they begin. The last
    /// mark is the end of the film.
    marks: BTreeMap<i64, u64>,
    /// The keyframe each way begins with, as far as somebody asked.
    starts: HashMap<u64, Start>,
    /// The same for who wants a picture for the seek bar.
    glimpses: HashMap<u64, Start>,
    /// How far keyframes are apart, in milliseconds.
    apart: i64,
    /// How far the sound of a moment lies behind its picture, in milliseconds of
    /// film.
    behind: i64,
    index: Option<Arc<Index>>,
}

/// A picture, a keyframe as a rule: when it is shown, in milliseconds, and where
/// it is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Start {
    time: i64,
    pos: u64,
}

impl Known {
    /// The marks before and after a moment. Outside of the film, they are the
    /// same.
    fn around(&self, time: i64) -> (Start, Start) {
        let start = |(time, pos): (&i64, &u64)| Start {
            time: *time,
            pos: *pos,
        };
        let before = self.marks.range(..=time).next_back().map(start);
        let after = self.marks.range(time + 1..).next().map(start);
        let one = before.or(after).expect("a film has a beginning");
        (before.unwrap_or(one), after.unwrap_or(one))
    }

    /// About where a moment is.
    fn place(&self, time: i64) -> u64 {
        let (before, after) = self.around(time);
        let share = (time - before.time) as f64 / (after.time - before.time).max(1) as f64;
        before.pos + ((after.pos - before.pos) as f64 * share.clamp(0.0, 1.0)) as u64
    }
}

impl Remux {
    /// Finds out whether the film at `place` is one that needs another wrapping,
    /// and gets one. `None` if not.
    pub async fn open(place: Place) -> Result<Option<Self>> {
        let source = place.source(Role::Index)?;
        let Some(film) = Film::open(&source).await? else {
            return Ok(None);
        };
        if !matches!(film.coding, Coding::H264 | Coding::H265) {
            return Ok(None);
        }
        Ok(Some(Remux::new(place, film, source.size())))
    }

    fn new(place: Place, film: Film, size: u64) -> Self {
        let voices: Vec<_> = film.sounds.iter().filter(|voice| matroska::carries(voice)).cloned().collect();
        let length = ((film.duration * 1000.0) as u64).max(1);
        let every = APART.max(length.div_ceil(ENTRIES));
        let ways = length.div_ceil(every);
        // One ends when it is full, or lasted long enough.
        let clusters = length / LASTS as u64 + size / FULL as u64 + 16;
        let entries: Vec<_> = (0..ways)
            .map(|way| Entry {
                time: way * every,
                pos: way * clusters * ROOM,
            })
            .collect();
        let header = matroska::header(&film, &voices, &entries, ways * clusters * ROOM);
        let ms = |seconds: f64| (seconds * 1000.0) as i64;
        let marks = film.marks.iter().map(|point| (ms(point.time), point.pos));
        let known = Known {
            marks: marks.chain([(ms(film.duration), size)]).collect(),
            starts: HashMap::from([(0, Start {
                time: 0,
                pos: film.marks[0].pos,
            })]),
            glimpses: HashMap::new(),
            apart: ms(film.apart),
            behind: ms(film.behind).min(BEHIND),
            index: None,
        };
        Remux {
            place,
            voices,
            header,
            every: every as i64,
            ways,
            clusters,
            size,
            known: Mutex::new(known),
            film,
        }
    }

    /// What there is in the film, also what does not come along.
    pub fn tracks(&self) -> &[Track] {
        &self.film.tracks
    }

    /// The formats of its sounds, and whether each of them comes along.
    pub fn sounds(&self) -> impl Iterator<Item = (&'static str, bool)> {
        self.film.sounds.iter().map(|voice| (voice.format(), matroska::carries(voice)))
    }

    /// The size of the file it seems to be.
    pub fn size(&self) -> u64 {
        self.header.len() as u64 + self.ways * self.clusters * ROOM
    }

    /// Opens that file.
    pub fn read(self: &Arc<Self>, role: Role) -> Result<Reader> {
        // A player that is sent somewhere waits for the place to be found.
        let looks = if role == Role::Player { Role::Index } else { role };
        let file = match &self.place {
            Place::Stream(session) => Some(Descriptor::new(session.clone(), role)),
            Place::File(_) => None,
        };
        Ok(Reader {
            film: self.clone(),
            input: Input {
                source: self.place.source(looks)?,
                file,
            },
            role,
            ways: Vec::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Milliseconds from the beginning to a time in the stream.
    fn time_of(&self, time: u64) -> i64 {
        (self.film.seconds(time) * 1000.0).round() as i64
    }

    /// The way a player takes to a moment, in milliseconds.
    fn way_at(&self, time: i64) -> u64 {
        ((time / self.every).max(0) as u64).min(self.ways - 1)
    }

    /// Finds the place a player begins at to show `time`, in seconds.
    pub async fn find(&self, time: f64, role: Role) -> Result<()> {
        let source = self.place.source(role)?;
        self.start(&source, self.way_at((time * 1000.0) as i64)).await.map(drop)
    }

    /// Finds out about where that is, which takes less. It is what
    /// [`find`](Self::find) begins with.
    pub async fn approach(&self, time: f64, role: Role) -> Result<()> {
        let source = self.place.source(role)?;
        let moment = self.way_at((time * 1000.0) as i64) as i64 * self.every;
        self.before(&source, self.looks_from(moment)).await.map(drop)
    }

    /// From where on the keyframe for a moment is looked for, in milliseconds.
    /// It may be anywhere between the one before it and the moment.
    fn looks_from(&self, moment: i64) -> i64 {
        moment - self.lock().apart / 2
    }

    /// Where the moments of the film are, as far as that is known by now.
    pub fn index(&self) -> Arc<Index> {
        let mut known = self.lock();
        if let Some(index) = &known.index {
            return index.clone();
        }
        let point = |(time, pos): (&i64, &u64)| Point {
            time: *time as f64 / 1000.0,
            pos: *pos,
        };
        let starts = known.starts.iter().map(|(way, start)| (*way, point((&start.time, &start.pos))));
        let keyframes = Keyframes::Found {
            every: self.every as f64 / 1000.0,
            count: self.ways,
            starts: starts.collect(),
            apart: known.apart as f64 / 1000.0,
        };
        let points = known.marks.iter().map(point).collect();
        let index = Index::found(self.film.duration, self.size, points, keyframes, known.behind as f64 / 1000.0);
        known.index.insert(Arc::new(index)).clone()
    }

    /// Takes note of a picture.
    fn met(&self, picture: Start) {
        let Start { time, pos } = picture;
        let mut known = self.lock();
        let before = known.marks.range(..=time).next_back().map(|(time, pos)| (*time, *pos));
        let after = known.marks.range(time..).next().map(|(time, pos)| (*time, *pos));
        // Not when it is close to another one, or time ran backwards.
        let new = before.is_none_or(|(at, before)| time - at >= MARKS && before < pos)
            && after.is_none_or(|(at, after)| at - time >= MARKS && pos < after);
        if new {
            known.marks.insert(time, pos);
            known.index = None;
        }
    }

    /// Takes note of how far some sound lies behind its picture.
    fn lags(&self, behind: i64) {
        let mut known = self.lock();
        if behind > known.behind && behind <= BEHIND {
            known.behind = behind;
            known.index = None;
        }
    }

    /// The keyframe a way begins with: the first one from its moment on, if that
    /// comes before the next moment. Else the last one before it.
    async fn start(&self, source: &Source, way: u64) -> Result<Start> {
        let moment = way as i64 * self.every;
        let first = {
            let known = self.lock();
            if let Some(start) = known.starts.get(&way) {
                return Ok(*start);
            }
            known.starts[&0]
        };
        // A player needs all from the keyframe on, but nothing before that. So
        // it is looked for from the moment back, a little further each time. At
        // first to where it is if keyframes are as far apart as elsewhere.
        let mut from = self.before(source, self.looks_from(moment)).await?.pos;
        let mut until = self.size;
        let mut usual = {
            let known = self.lock();
            Some(known.place(moment - known.apart - ABOUT))
        };
        let start = loop {
            let moments = moment..moment + self.every;
            let about = self.lock().place(moments.end);
            let (found, end) = self.key(source, from..until, about, moments).await?;
            if let Some(start) = found {
                break start;
            }
            if from <= first.pos {
                break first;
            }
            until = from;
            let back = from.saturating_sub(2 * (end - from).max(PIECE));
            let usual = usual.take().filter(|usual| (back..from.saturating_sub(PIECE)).contains(usual));
            from = self.film.layout.align(usual.unwrap_or(back)).max(first.pos);
        };
        let mut known = self.lock();
        known.apart = known.apart.max(moment - start.time);
        // It is the one for all moments in between as well, and for its own.
        for way in self.way_at(start.time)..=way {
            known.starts.entry(way).or_insert(start);
        }
        known.index = None;
        Ok(start)
    }

    /// The keyframe whose picture stands for the moment of a way over the seek
    /// bar: the first one from about there on. The one a player begins with
    /// takes twice as much to find, as a rule.
    async fn glimpse(&self, source: &Source, way: u64) -> Result<Start> {
        let moment = way as i64 * self.every;
        let known = |known: &Known| known.glimpses.get(&way).or_else(|| known.starts.get(&way)).copied();
        let found = known(&self.lock());
        let start = match found {
            Some(start) => start,
            None => {
                let from = self.looks_from(moment);
                let slack = (self.film.duration as i64 * 1000 / PARTS).clamp(SLACK.start, SLACK.end);
                self.near(source, from, |low, high| (from - low.time).min(high.time - from) <= slack).await?;
                let (from, about) = {
                    let known = self.lock();
                    (self.film.layout.align(known.place(from)), known.place(from + known.apart))
                };
                match self.key(source, from..self.size, about, i64::MIN..i64::MAX).await?.0 {
                    Some(start) => start,
                    // There is none up to the end.
                    None => self.start(source, way).await?,
                }
            }
        };
        // What was read of the way has to stay what it is.
        Ok(*self.lock().glimpses.entry(way).or_insert(start))
    }

    /// A picture shortly before `wanted`.
    async fn before(&self, source: &Source, wanted: i64) -> Result<Start> {
        self.near(source, wanted, |low, _| wanted - low.time <= NEAR).await
    }

    /// Looks for pictures around `wanted` until those known before and after it
    /// are `enough`. Gives the one before.
    async fn near(&self, source: &Source, wanted: i64, enough: impl Fn(Start, Start) -> bool) -> Result<Start> {
        let (mut low, mut high) = self.lock().around(wanted);
        let mut step = 0;
        while !enough(low, high) && high.pos.saturating_sub(low.pos) > 2 * PIECE {
            let share = (wanted - AIMED - low.time) as f64 / (high.time - low.time).max(1) as f64;
            let share = if step < STEPS { share } else { 0.5 };
            step += 1;
            let guess = low.pos + ((high.pos - low.pos) as f64 * share.max(0.0)) as u64;
            let guess = guess.clamp(low.pos + PIECE, high.pos - PIECE);
            // What is in front of it in its block would come first.
            let guess = Some(guess / BLOCK * BLOCK).filter(|begins| *begins > low.pos).unwrap_or(guess);
            match self.picture(source, guess..high.pos).await? {
                Some(found) if found.pos > low.pos => {
                    self.met(found);
                    if found.time <= wanted {
                        low = found;
                    } else {
                        high = Start {
                            time: found.time,
                            pos: guess,
                        };
                    }
                }
                // None begins from there on.
                _ => high.pos = guess,
            }
        }
        Ok(low)
    }

    /// The first picture that begins in a stretch.
    async fn picture(&self, source: &Source, stretch: Range<u64>) -> Result<Option<Start>> {
        // Enough for one or two of them: on the network, several requests take
        // as long as one.
        let piece = (self.size as f64 / self.film.duration * GLANCE) as u64;
        let mut pos = self.film.layout.align(stretch.start);
        let mut packets = Packets::new(self.film.layout, pos);
        while pos < stretch.end {
            let data = source.bytes(pos, piece.clamp(PIECE, STRETCH)).await?;
            if data.is_empty() {
                break;
            }
            pos += data.len() as u64;
            packets.feed(&data);
            while let Some(packet) = packets.next() {
                if packet.stream != self.film.pictures || !packet.begins {
                    continue;
                }
                if packet.pos >= stretch.end {
                    return Ok(None);
                }
                if let Some(time) = Unit::new(&packet).and_then(|unit| unit.time()) {
                    return Ok(Some(Start {
                        time: self.time_of(time),
                        pos: packet.pos,
                    }));
                }
            }
        }
        Ok(None)
    }

    /// The first keyframe in a stretch that is one of those `moments`, or else the
    /// last one before them. And how far the stretch was looked through: as a
    /// rule, that takes it up to `about`.
    async fn key(
        &self,
        source: &Source,
        stretch: Range<u64>,
        about: u64,
        moments: Range<i64>,
    ) -> Result<(Option<Start>, u64)> {
        let mut pos = stretch.start;
        let mut packets = Packets::new(self.film.layout, pos);
        let mut coming: Option<(Unit, i64)> = None;
        let mut found: Option<Start> = None;
        let len = about.min(stretch.end).saturating_sub(pos).clamp(PIECE, STRETCH);
        let mut ahead = (pos, None);
        loop {
            if pos >= ahead.0 {
                // It comes side by side, and is looked through as it comes.
                ahead = (pos + len, source.ahead(pos..pos + len));
            }
            let data = source.bytes(pos, PIECE).await?;
            if data.is_empty() {
                return Ok((found, pos));
            }
            pos += data.len() as u64;
            packets.feed(&data);
            while let Some(packet) = packets.next() {
                if packet.stream != self.film.pictures {
                    continue;
                }
                if packet.begins {
                    if packet.pos >= stretch.end {
                        return Ok((found, packet.pos));
                    }
                    let unit = Unit::new(&packet);
                    coming = unit.and_then(|unit| unit.time().map(|time| (unit, self.time_of(time))));
                    if let Some((unit, time)) = &coming {
                        if *time >= moments.end {
                            // Every keyframe from here on is shown later still.
                            return Ok((found, unit.pos));
                        }
                        self.met(Start {
                            time: *time,
                            pos: unit.pos,
                        });
                    }
                } else if let Some((unit, _)) = &mut coming {
                    unit.take(&packet);
                }
                let sort = coming.as_ref().and_then(|(unit, _)| is_key(self.film.coding, unit.data()));
                let Some((unit, time)) = coming.take_if(|_| sort.is_some()) else {
                    continue;
                };
                if sort == Some(true) {
                    let start = Start {
                        time,
                        pos: unit.pos,
                    };
                    if let Some(before) = found.replace(start) {
                        self.lock().apart = (time - before.time).max(100);
                    }
                    if time >= moments.start {
                        return Ok((found, unit.pos));
                    }
                }
            }
        }
    }

    /// Where a byte of the file it seems to be belongs.
    fn part(&self, pos: u64) -> Part {
        let Some(behind) = pos.checked_sub(self.header.len() as u64) else {
            return Part::Header(pos as usize);
        };
        let (cluster, offset) = (behind / ROOM, behind % ROOM);
        match cluster / self.clusters {
            way if way < self.ways => Part::Cluster {
                way,
                number: (cluster % self.clusters) as usize,
                offset: offset as usize,
            },
            _ => Part::End,
        }
    }
}

enum Part {
    Header(usize),
    Cluster {
        way: u64,
        number: usize,
        offset: usize,
    },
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
        match self.ways.iter().position(|one| one.number == way) {
            Some(at) => {
                let way = self.ways.remove(at);
                self.ways.push(way);
            }
            None => {
                let source = &self.input.source;
                let start = match self.role {
                    Role::Glimpse => self.film.glimpse(source, way).await?,
                    _ => self.film.start(source, way).await?,
                };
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
                    start,
                    clusters,
                    lasts,
                    begins: vec![start.pos],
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
    /// Fills `into`. Tells with how much: less only at the end.
    async fn read(&mut self, pos: u64, into: &mut [u8]) -> Result<usize> {
        if let Some(file) = &mut self.file {
            return file.read(pos, into).await;
        }
        let data = self.source.bytes(pos, into.len() as u64).await?;
        into[..data.len()].copy_from_slice(&data);
        Ok(data.len())
    }
}

/// The way from one keyframe to the end of the film.
struct Way {
    number: u64,
    start: Start,
    /// The clusters there is room for, and how long each lasts, in milliseconds. One
    /// that does not last has the picture it begins with, and nothing else.
    clusters: u64,
    lasts: i64,
    /// Where in the film each of its clusters begins, as far as they were made.
    begins: Vec<u64>,
    /// How many there are, once the end was reached.
    len: Option<usize>,
    /// Those kept, by their number. The one read last is at the end.
    made: Vec<(usize, Maker)>,
}

impl Way {
    /// What is in the cluster `number`, at least up to `until` if there is so
    /// much.
    async fn made(&mut self, film: &Arc<Remux>, input: &mut Input, number: usize, until: usize) -> Result<&[u8]> {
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
    async fn make(&mut self, film: &Arc<Remux>, input: &mut Input, number: usize, until: usize) -> Result<()> {
        let one = match self.made.iter().position(|(made, _)| *made == number) {
            Some(at) => self.made.remove(at),
            None => {
                let from = (number == 0).then_some(self.start.time);
                (number, Maker::new(film, self.begins[number], from, self.lasts))
            }
        };
        self.made.push(one);
        let size = |made: &[(usize, Maker)]| made.iter().map(|(_, maker)| maker.cluster.data.len()).sum::<usize>();
        while self.made.len() > 2 && size(&self.made) > KEPT {
            self.made.remove(0);
        }
        let (_, maker) = self.made.last_mut().expect("the one just added");
        let mut data = vec![0; PIECE as usize];
        while !maker.cluster.whole && maker.cluster.data.len() < until {
            let len = input.read(maker.next, &mut data).await?;
            maker.feed(film, &data[..len]);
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
    packets: Packets,
    /// Where the bytes are that it needs next.
    next: u64,
    cluster: Cluster,
}

impl Maker {
    /// From `pos` on. What is shown before `from` is left out.
    fn new(film: &Arc<Remux>, pos: u64, from: Option<i64>, lasts: i64) -> Self {
        Maker {
            packets: Packets::new(film.film.layout, pos),
            next: pos,
            cluster: Cluster {
                data: matroska::cluster(ROOM),
                base: None,
                lasts,
                from: from.unwrap_or(0),
                picture: None,
                last: 0,
                latest: None,
                sounds: film.voices.iter().map(|_| Coming::default()).collect(),
                end: None,
                whole: false,
            },
        }
    }

    /// Nothing at all, for so many bytes.
    fn nothing(film: &Arc<Remux>, len: u64) -> Self {
        let mut maker = Maker::new(film, 0, None, 0);
        maker.cluster.data = matroska::void(len);
        maker.cluster.whole = true;
        maker
    }

    /// Takes in the bytes that follow. There are none at the end of the film.
    fn feed(&mut self, film: &Remux, bytes: &[u8]) {
        if bytes.is_empty() {
            self.cluster.close(film);
            return;
        }
        self.next += bytes.len() as u64;
        self.packets.feed(bytes);
        while let Some(packet) = self.packets.next() {
            self.cluster.take(film, &packet);
            if self.cluster.whole {
                return;
            }
        }
    }
}

/// A cluster, as far as it is made. What begins in its stretch of the film
/// belongs to it, and nothing else.
struct Cluster {
    data: Vec<u8>,
    /// The time that others count from, in milliseconds.
    base: Option<i64>,
    /// How long it is to last.
    lasts: i64,
    from: i64,
    /// The picture that is coming in, and when the one before was shown.
    picture: Option<Unit>,
    last: i64,
    /// The latest time at which one that came in is shown.
    latest: Option<i64>,
    /// By the number of the sound.
    sounds: Vec<Coming>,
    /// Where the next one begins, once there is one.
    end: Option<u64>,
    whole: bool,
}

/// The sound that is coming in.
#[derive(Default)]
struct Coming {
    unit: Option<Unit>,
    /// The beginning of a frame that goes on in the next unit, and its time, in
    /// ticks.
    rest: Vec<u8>,
    time: Option<f64>,
    /// Where frames begin is known: one follows on the other.
    found: bool,
    /// Only the rest still belongs to the cluster.
    ending: bool,
}

impl Cluster {
    fn take(&mut self, film: &Remux, packet: &Packet<'_>) {
        if packet.stream == film.film.pictures {
            if packet.begins {
                if let Some(unit) = self.picture.take() {
                    self.show(film, &unit);
                }
                let unit = Unit::new(packet);
                let time = unit.as_ref().and_then(Unit::time).map(|time| film.time_of(time));
                if self.lasts == 0
                    && let Some((base, time)) = self.base.zip(time)
                    && (time - base).abs() >= FIELD
                {
                    self.close(film);
                    return;
                }
                self.latest = self.latest.max(time);
                if self.end.is_none() && !self.ends(time, self.lasts.max(FIELD), packet.pos) {
                    self.picture = unit;
                }
            } else if let Some(unit) = &mut self.picture {
                unit.take(packet);
            }
        } else if self.lasts > 0
            && let Some(number) = film.voices.iter().position(|voice| voice.stream == packet.stream)
        {
            if packet.begins {
                self.play(film, number);
                let unit = Unit::new(packet);
                // Where there are no pictures any more.
                let time = unit.as_ref().and_then(Unit::time).map(|time| film.time_of(time));
                if self.end.is_none() {
                    self.ends(time, 2 * self.lasts, packet.pos);
                }
                let coming = &mut self.sounds[number];
                coming.ending = self.end.is_some();
                coming.unit = unit.filter(|_| !coming.ending || !coming.rest.is_empty());
            } else if let Some(unit) = &mut self.sounds[number].unit {
                unit.take(packet);
            }
            if self.sounds[number].unit.as_ref().is_some_and(Unit::is_whole) {
                self.play(film, number);
            }
        }
        if let Some(end) = self.end {
            let through = |coming: &Coming| coming.unit.is_none() && coming.rest.is_empty();
            if self.picture.is_none() && self.sounds.iter().all(through) || packet.pos > end + TAIL {
                self.close(film);
            }
        }
    }

    /// Whether it ends in front of what begins at `pos` and is shown at `time`.
    fn ends(&mut self, time: Option<i64>, lasts: i64, pos: u64) -> bool {
        let Some(base) = self.base else {
            return false;
        };
        let after = time.map_or(0, |time| time - base);
        if after >= lasts || after < -lasts || self.data.len() >= FULL {
            self.end = Some(pos);
        }
        self.end.is_some()
    }

    fn close(&mut self, film: &Remux) {
        if let Some(unit) = self.picture.take() {
            self.show(film, &unit);
        }
        for number in 0..self.sounds.len() {
            self.play(film, number);
        }
        self.whole = true;
        self.data.extend(matroska::void(ROOM - self.data.len() as u64));
    }

    /// Adds a picture.
    fn show(&mut self, film: &Remux, unit: &Unit) {
        let one = 1000.0 / film.film.rate.unwrap_or(25.0);
        let time = unit.time().map_or(self.last + one as i64, |time| film.time_of(time));
        self.last = time;
        // Those that come behind the first keyframe, but are shown before it,
        // are made from others that are not here.
        if time < self.from {
            return;
        }
        film.met(Start {
            time,
            pos: unit.pos,
        });
        let (coding, data) = (film.film.coding, unit.data());
        self.add(1, time, is_key(coding, data) == Some(true), data.len() * 2, |made| repack(coding, data, made));
    }

    /// Adds the sound that came in, as far as its frames are complete.
    fn play(&mut self, film: &Remux, number: usize) {
        let coming = &mut self.sounds[number];
        let Some(unit) = coming.unit.take() else {
            return;
        };
        let (coding, known) = (film.voices[number].coding, &film.voices[number].frame);
        let mut data = std::mem::take(&mut coming.rest);
        let begins = data.len();
        data.extend_from_slice(unit.data());
        if let Some((shown, heard)) = self.latest.zip(unit.time()) {
            film.lags(shown - film.time_of(heard));
        }
        // The time of a unit is that of the first frame that begins in it.
        let mut told = unit.time().map(|time| ticks(film.film.zero, time) as f64);
        let (mut at, mut time) = (0, coming.time);
        let ending = coming.ending;
        let mut found = Vec::new();
        while at < data.len() && !(ending && at >= begins) {
            if at >= begins && told.is_some() {
                time = told.take();
            }
            match frame(coding, &data[at..]) {
                Next::Frame(frame) if coming.found => {
                    if data.len() < at + frame.len {
                        // It goes on in the next unit.
                        break;
                    }
                    found.push((time, at + frame.header..at + frame.len));
                    time = time.map(|time| time + f64::from(frame.samples) / f64::from(frame.rate) * SECOND);
                    at += frame.len;
                }
                Next::More if coming.found => break,
                _ => {
                    let first = first_frame(coding, &data[at..], Some(known));
                    let (First::At(after, _) | First::Maybe(after, _)) = first;
                    at += after;
                    coming.found = matches!(first, First::At(..));
                    if !coming.found {
                        break;
                    }
                }
            }
        }
        if !ending {
            coming.rest = data.split_off(at.min(data.len()));
            coming.time = if at >= begins && told.is_some() { told } else { time };
        }
        for (time, range) in found {
            let Some(time) = time.map(|time| (time / SECOND * 1000.0).round() as i64) else {
                continue;
            };
            let sound = &data[range];
            if time >= self.from {
                self.add(number as u8 + 2, time, true, sound.len(), |made| made.extend_from_slice(sound));
            }
        }
    }

    /// Adds a block of up to `most` bytes, unless there is no room for it.
    fn add(&mut self, track: u8, time: i64, key: bool, most: usize, write: impl FnOnce(&mut Vec<u8>)) {
        if (self.data.len() + most) as u64 + 64 + LEAST > ROOM || time < 0 {
            return;
        }
        let base = *self.base.get_or_insert_with(|| {
            self.data.extend(matroska::timestamp(time as u64));
            time
        });
        if let Ok(after) = i16::try_from(time - base) {
            matroska::block(&mut self.data, track, after, key, write);
        }
    }
}
