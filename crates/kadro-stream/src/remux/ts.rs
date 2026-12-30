//! Transport streams: recordings of television, and the films of Blu-rays.
//!
//! There is no index in them. Where a moment is shows when somebody goes there: the
//! keyframe it begins with is looked for, a step or two on the way, and kept in mind.

use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    sync::{Arc, Mutex, MutexGuard},
};

use kadro_aac::latm;
use kadro_sound::Format;

use super::{
    APART, Can, Cluster, ENTRIES, FIELD, Mark, PIECE, Start, matroska,
    sounds::{Voice, Way},
};
use crate::{
    Index, Result,
    index::{
        Keyframes, Point, Source,
        ts::{
            self as stream, SECOND,
            packets::{Packet, Packets, Unit, ticks},
            pictures::{Shape, is_key, repack},
            sounds::{First, Next, first_frame, frame},
            tables::Coding,
        },
    },
    plan::BLOCK,
};

/// Read at once at the most, where more than a piece is needed.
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

pub struct Film {
    pub stream: stream::Film,
    /// Its sounds, by the numbers they have in a cluster.
    voices: Vec<stream::Voice>,
    /// How far the moments of the index are apart, in milliseconds, and how many there
    /// are.
    pub every: i64,
    ways: u64,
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

impl Known {
    /// The marks before and after a moment. Outside of the film, they are the
    /// same.
    fn around(&self, time: i64) -> (Start, Start) {
        let start = |(time, pos): (&i64, &u64)| Start { time: *time, pos: *pos };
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

/// How a sound comes along. Android's player knows no AC-3 and no DTS in Matroska. Nor
/// does it play a film whose AAC lists its speakers, unless there are two of them; of
/// eight with a number it takes some for others.
fn way(voice: &stream::Voice, can: Can) -> Way {
    let listed = kadro_aac::setting(&voice.setup) == Some(0);
    let format = match voice.coding {
        Coding::Aac | Coding::AacLatm
            if listed && !(1..=2).contains(&voice.channels) || voice.channels > 6 && can.samples =>
        {
            Format::Aac { setup: voice.setup.clone(), heads: false }
        }
        Coding::Aac | Coding::AacLatm => return Way::Plain,
        Coding::Mpeg if voice.frame.sort > 1 => return Way::Plain,
        // On Blu-rays TrueHD has the same as AC-3 beside it.
        Coding::Ac3 | Coding::Eac3 | Coding::TrueHd => Format::Ac3,
        Coding::Dts | Coding::DtsHd => Format::Dts,
        _ => return Way::Not,
    };
    if can.samples { Way::Decoded(format) } else { Way::Not }
}

impl Film {
    pub async fn open(source: &Source, can: Can) -> Result<Option<(Self, Vec<Voice>)>> {
        let Some(stream) = stream::Film::open(source).await? else {
            return Ok(None);
        };
        if !matches!(stream.coding, Coding::H264 | Coding::H265) {
            return Ok(None);
        }
        let voices = stream.sounds.iter().map(|voice| Voice {
            format: voice.format().to_owned(),
            way: way(voice, can),
            lost: true,
            rate: voice.frame.rate,
            channels: voice.channels,
            language: voice.language.clone(),
        });
        let voices = voices.collect();
        let length = ((stream.duration * 1000.0) as u64).max(1);
        let every = APART.max(length.div_ceil(ENTRIES));
        let ms = |seconds: f64| (seconds * 1000.0) as i64;
        let marks = stream.marks.iter().map(|point| (ms(point.time), point.pos));
        let known = Known {
            marks: marks.chain([(ms(stream.duration), source.size())]).collect(),
            starts: HashMap::from([(0, Start { time: 0, pos: stream.marks[0].pos })]),
            glimpses: HashMap::new(),
            apart: ms(stream.apart),
            behind: ms(stream.behind).min(BEHIND),
            index: None,
        };
        let film = Film {
            voices: stream.sounds.clone(),
            every: every as i64,
            ways: length.div_ceil(every),
            size: source.size(),
            known: Mutex::new(known),
            stream,
        };
        Ok(Some((film, voices)))
    }

    /// Leaves out the sounds that do not come along.
    pub fn keep(&mut self, mut comes: impl FnMut(usize) -> bool) {
        let voices = std::mem::take(&mut self.voices).into_iter().enumerate();
        self.voices = voices.filter(|(at, _)| comes(*at)).map(|(_, voice)| voice).collect();
    }

    /// The moments of the index, in milliseconds.
    pub fn moments(&self) -> Vec<u64> {
        (0..self.ways).map(|way| way * self.every as u64).collect()
    }

    /// The entry of its picture in the list of tracks.
    pub fn picture(&self) -> Vec<u8> {
        let film = &self.stream;
        let Shape { width, height, pixel, bits, colour, .. } = film.setup.shape;
        let mut video =
            vec![matroska::number(0xb0, u64::from(width)), matroska::number(0xba, u64::from(height))];
        if let Some((wide, high)) = pixel {
            let shown = u64::from(width) * u64::from(wide) / u64::from(high);
            video.extend([matroska::number(0x54b0, shown), matroska::number(0x54ba, u64::from(height))]);
        }
        if let Some(colour) = colour {
            let parts = [
                matroska::number(0x55b1, u64::from(colour.matrix)),
                matroska::number(0x55b2, u64::from(bits)),
                matroska::number(0x55b9, if colour.full { 2 } else { 1 }),
                matroska::number(0x55ba, u64::from(colour.transfer)),
                matroska::number(0x55bb, u64::from(colour.primaries)),
            ];
            video.push(matroska::element(0x55b0, &parts.concat()));
        }
        let mut more = Vec::new();
        more.extend(film.rate.map(|rate| matroska::number(0x23_e383, (1e9 / rate) as u64)));
        more.push(matroska::element(0xe0, &video.concat()));
        let codec = match film.coding {
            Coding::H265 => "V_MPEGH/ISO/HEVC",
            _ => "V_MPEG4/ISO/AVC",
        };
        matroska::track(1, matroska::PICTURE, codec, &film.setup.record, &more)
    }

    /// The entry of a sound that comes along as it is.
    pub fn sound(&self, number: usize, id: u8) -> Vec<u8> {
        let voice = &self.voices[number];
        let frame = &voice.frame;
        let audio =
            [matroska::float(0xb5, f64::from(frame.rate)), matroska::number(0x9f, u64::from(voice.channels))];
        let mut more = Vec::new();
        more.extend(voice.language.as_deref().map(|language| matroska::text(0x22_b59c, language)));
        more.push(matroska::number(0x23_e383, frame.lasts().as_nanos() as u64));
        more.push(matroska::element(0xe1, &audio.concat()));
        let (codec, setup) = match voice.coding {
            Coding::Aac | Coding::AacLatm => ("A_AAC", &voice.setup[..]),
            _ if frame.sort == 3 => ("A_MPEG/L3", &[][..]),
            _ => ("A_MPEG/L2", &[][..]),
        };
        matroska::track(id, matroska::SOUND, codec, setup, &more)
    }

    fn lock(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Milliseconds from the beginning to a time in the stream.
    pub fn time_of(&self, time: u64) -> i64 {
        (self.stream.seconds(time) * 1000.0).round() as i64
    }

    /// The way a player takes to a moment, in milliseconds.
    fn way_at(&self, time: i64) -> u64 {
        ((time / self.every).max(0) as u64).min(self.ways - 1)
    }

    /// Finds the place a player begins at to show `time`, in seconds.
    pub async fn find(&self, source: &Source, time: f64) -> Result<()> {
        self.start(source, self.way_at((time * 1000.0) as i64)).await.map(drop)
    }

    /// Finds out about where that is, which takes less. It is what
    /// [`find`](Self::find) begins with.
    pub async fn approach(&self, source: &Source, time: f64) -> Result<()> {
        let moment = self.way_at((time * 1000.0) as i64) as i64 * self.every;
        self.before(source, self.looks_from(moment)).await.map(drop)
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
        let point = |(time, pos): (&i64, &u64)| Point { time: *time as f64 / 1000.0, pos: *pos };
        let starts = known.starts.iter().map(|(way, start)| (*way, point((&start.time, &start.pos))));
        let keyframes = Keyframes::Found {
            every: self.every as f64 / 1000.0,
            count: self.ways,
            starts: starts.collect(),
            apart: known.apart as f64 / 1000.0,
        };
        let points = known.marks.iter().map(point).collect();
        let index =
            Index::found(self.stream.duration, self.size, points, keyframes, known.behind as f64 / 1000.0);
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
    pub async fn start(&self, source: &Source, way: u64) -> Result<Start> {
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
            from = self.stream.layout.align(usual.unwrap_or(back)).max(first.pos);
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
    pub async fn glimpse(&self, source: &Source, way: u64) -> Result<Start> {
        let moment = way as i64 * self.every;
        let known = |known: &Known| known.glimpses.get(&way).or_else(|| known.starts.get(&way)).copied();
        let found = known(&self.lock());
        let start = match found {
            Some(start) => start,
            None => {
                let from = self.looks_from(moment);
                let slack = (self.stream.duration as i64 * 1000 / PARTS).clamp(SLACK.start, SLACK.end);
                self.near(source, from, |low, high| (from - low.time).min(high.time - from) <= slack).await?;
                let (from, about) = {
                    let known = self.lock();
                    (self.stream.layout.align(known.place(from)), known.place(from + known.apart))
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
    async fn near(
        &self,
        source: &Source,
        wanted: i64,
        enough: impl Fn(Start, Start) -> bool,
    ) -> Result<Start> {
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
            match self.shown(source, guess..high.pos).await? {
                Some(found) if found.pos > low.pos => {
                    self.met(found);
                    if found.time <= wanted {
                        low = found;
                    } else {
                        high = Start { time: found.time, pos: guess };
                    }
                }
                // None begins from there on.
                _ => high.pos = guess,
            }
        }
        Ok(low)
    }

    /// The first picture that begins in a stretch.
    async fn shown(&self, source: &Source, stretch: Range<u64>) -> Result<Option<Start>> {
        // Enough for one or two of them: on the network, several requests take
        // as long as one.
        let piece = (self.size as f64 / self.stream.duration * GLANCE) as u64;
        let mut pos = self.stream.layout.align(stretch.start);
        let mut packets = Packets::new(self.stream.layout, pos);
        while pos < stretch.end {
            let data = source.bytes(pos, piece.clamp(PIECE, STRETCH)).await?;
            if data.is_empty() {
                break;
            }
            pos += data.len() as u64;
            packets.feed(&data);
            while let Some(packet) = packets.next() {
                if packet.stream != self.stream.pictures || !packet.begins {
                    continue;
                }
                if packet.pos >= stretch.end {
                    return Ok(None);
                }
                if let Some(time) = Unit::new(&packet).and_then(|unit| unit.time()) {
                    return Ok(Some(Start { time: self.time_of(time), pos: packet.pos }));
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
        let mut packets = Packets::new(self.stream.layout, pos);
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
                if packet.stream != self.stream.pictures {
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
                        self.met(Start { time: *time, pos: unit.pos });
                    }
                } else if let Some((unit, _)) = &mut coming {
                    unit.take(&packet);
                }
                let sort = coming.as_ref().and_then(|(unit, _)| is_key(self.stream.coding, unit.data()));
                let Some((unit, time)) = coming.take_if(|_| sort.is_some()) else {
                    continue;
                };
                if sort == Some(true) {
                    let start = Start { time, pos: unit.pos };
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
}

/// Goes through a stretch of the stream. What begins there belongs to its cluster, and
/// nothing else.
pub struct Walk {
    packets: Packets,
    /// Where the bytes are that it needs next.
    next: u64,
    units: Units,
}

impl Walk {
    pub fn new(film: &Film, mark: Mark) -> Self {
        Walk {
            packets: Packets::new(film.stream.layout, mark.pos),
            next: mark.pos,
            units: Units {
                picture: None,
                last: 0,
                latest: None,
                sounds: film.voices.iter().map(|_| Coming::default()).collect(),
            },
        }
    }

    pub fn wants(&self) -> Range<u64> {
        self.next..self.next + PIECE
    }

    /// Takes in the bytes that follow. There are none at the end of the film.
    pub fn feed(&mut self, film: &Film, bytes: &[u8], cluster: &mut Cluster) {
        if bytes.is_empty() {
            self.units.end(film, cluster);
            return;
        }
        self.next += bytes.len() as u64;
        self.packets.feed(bytes);
        while let Some(packet) = self.packets.next() {
            self.units.take(film, &packet, cluster);
            if cluster.whole {
                return;
            }
        }
    }
}

/// What is coming in.
struct Units {
    /// The picture, and when the one before was shown.
    picture: Option<Unit>,
    last: i64,
    /// The latest time at which one that came in is shown.
    latest: Option<i64>,
    /// By the number of the sound.
    sounds: Vec<Coming>,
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
    /// AAC in LATM said that it is of another kind from there on.
    other: bool,
}

impl Units {
    fn take(&mut self, film: &Film, packet: &Packet<'_>, cluster: &mut Cluster) {
        if packet.stream == film.stream.pictures {
            if packet.begins {
                if let Some(unit) = self.picture.take() {
                    self.show(film, &unit, cluster);
                }
                let unit = Unit::new(packet);
                let time = unit.as_ref().and_then(Unit::time).map(|time| film.time_of(time));
                if cluster.lasts == 0
                    && let Some((base, time)) = cluster.base.zip(time)
                    && (time - base).abs() >= FIELD
                {
                    self.end(film, cluster);
                    return;
                }
                self.latest = self.latest.max(time);
                let lasts = cluster.lasts.max(FIELD);
                if cluster.end.is_none() && !cluster.ends(time, lasts, Mark::at(packet.pos)) {
                    self.picture = unit;
                }
            } else if let Some(unit) = &mut self.picture {
                unit.take(packet);
            }
        } else if cluster.lasts > 0
            && let Some(number) = film.voices.iter().position(|voice| voice.stream == packet.stream)
        {
            if packet.begins {
                self.play(film, number, cluster);
                let unit = Unit::new(packet);
                // Where there are no pictures any more.
                let time = unit.as_ref().and_then(Unit::time).map(|time| film.time_of(time));
                if cluster.end.is_none() {
                    cluster.ends(time, 2 * cluster.lasts, Mark::at(packet.pos));
                }
                let coming = &mut self.sounds[number];
                coming.ending = cluster.end.is_some();
                coming.unit = unit.filter(|_| !coming.ending || !coming.rest.is_empty());
            } else if let Some(unit) = &mut self.sounds[number].unit {
                unit.take(packet);
            }
            if self.sounds[number].unit.as_ref().is_some_and(Unit::is_whole) {
                self.play(film, number, cluster);
            }
        }
        if let Some(end) = cluster.end {
            let through = |coming: &Coming| coming.unit.is_none() && coming.rest.is_empty();
            if self.picture.is_none() && self.sounds.iter().all(through) || packet.pos > end.pos + TAIL {
                self.end(film, cluster);
            }
        }
    }

    /// Nothing more belongs to the cluster.
    fn end(&mut self, film: &Film, cluster: &mut Cluster) {
        if let Some(unit) = self.picture.take() {
            self.show(film, &unit, cluster);
        }
        for number in 0..self.sounds.len() {
            self.play(film, number, cluster);
        }
        cluster.close();
    }

    /// Adds a picture.
    fn show(&mut self, film: &Film, unit: &Unit, cluster: &mut Cluster) {
        let one = 1000.0 / film.stream.rate.unwrap_or(25.0);
        let time = unit.time().map_or(self.last + one as i64, |time| film.time_of(time));
        self.last = time;
        // Those that come behind the first keyframe, but are shown before it,
        // are made from others that are not here.
        if time < cluster.from {
            return;
        }
        film.met(Start { time, pos: unit.pos });
        let (coding, data) = (film.stream.coding, unit.data());
        cluster.show(time, is_key(coding, data) == Some(true), data.len() * 2, |made| {
            repack(coding, data, made)
        });
    }

    /// Adds the sound that came in, as far as its frames are complete.
    fn play(&mut self, film: &Film, number: usize, cluster: &mut Cluster) {
        let coming = &mut self.sounds[number];
        let Some(unit) = coming.unit.take() else {
            return;
        };
        let voice = &film.voices[number];
        let coding = voice.coding;
        let mut data = std::mem::take(&mut coming.rest);
        let begins = data.len();
        data.extend_from_slice(unit.data());
        if let Some((shown, heard)) = self.latest.zip(unit.time()) {
            film.lags(shown - film.time_of(heard));
        }
        // The time of a unit is that of the first frame that begins in it.
        let mut told = unit.time().map(|time| ticks(film.stream.zero, time) as f64);
        let (mut at, mut time) = (0, coming.time);
        let ending = coming.ending;
        let mut found: Vec<(Option<f64>, Range<usize>)> = Vec::new();
        while at < data.len() && !(ending && at >= begins) {
            if at >= begins && told.is_some() {
                time = told.take();
            }
            match frame(coding, &data[at..], Some(&voice.frame)) {
                Next::Frame(frame) if coming.found => {
                    if data.len() < at + frame.len {
                        // It goes on in the next unit.
                        break;
                    }
                    if coding == Coding::Eac3 && frame.sort > 10 && data[at + 2] >> 6 == 1 {
                        // What more speakers need: it belongs to the frame before it.
                        if let Some((_, before)) = found.last_mut().filter(|(_, before)| before.end == at) {
                            before.end += frame.len;
                        }
                    } else {
                        found.push((time, at + frame.header..at + frame.len));
                        let lasts = f64::from(frame.samples) / f64::from(frame.rate) * SECOND;
                        time = time.map(|time| time + lasts);
                    }
                    at += frame.len;
                }
                Next::More if coming.found => break,
                _ => {
                    let first = first_frame(coding, &data[at..], Some(&voice.frame));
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
            let time = time.map(|time| time / SECOND);
            let mut hear = |time: Option<f64>, packet: &[u8]| {
                let time = time.map(|time| (time * kadro_sound::SECOND as f64).round() as i64);
                cluster.hear(number, time, packet);
            };
            if coding != Coding::AacLatm {
                hear(time, &data[range]);
                continue;
            }
            let Some((told, packets)) = latm::packets(&data[range], voice.frame.samples / 1024) else {
                continue;
            };
            coming.other = told.map_or(coming.other, |told| told.setup != voice.setup);
            // The player was told once what it gets.
            for (packet, at) in packets.iter().zip(0..).filter(|_| !coming.other) {
                hear(time.map(|time| time + f64::from(at * 1024) / f64::from(voice.frame.rate)), packet);
            }
        }
    }
}
