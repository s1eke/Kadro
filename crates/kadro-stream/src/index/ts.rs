//! MPEG transport streams (ISO/IEC 13818-1): recordings of television, the
//! films of Blu-rays, and what was kept of live streams.
//!
//! They are made to be joined anywhere, so there is no index in them, and
//! nothing says how long they are. Every picture and every piece of sound says
//! when its turn is, and that is all there is to find a moment by.

pub mod packets;
pub mod pictures;
pub mod sounds;
pub mod tables;

use std::collections::HashMap;

use futures_util::future::join3;
use kadro_aac::Speakers;

use self::{
    packets::{Layout, Packet, Packets, Unit, ticks},
    pictures::{Setup, is_key},
    sounds::{First, Frame, first_frame, told},
    tables::{Coding, Listed, PROGRAMS, Sort, Table},
};
use super::{
    Found, Point, Source,
    texts::{self, Subtitle},
    tracks::{self, Kind, Picture, Sound, Track},
};
use crate::Result;

/// Ticks in a second.
pub const SECOND: f64 = 90_000.0;
/// Read at once.
const PIECE: u64 = 64 * 1024;
/// How far to look for all there is in a stream: as a rule, and at the most.
const USUALLY: u64 = 512 * 1024;
const BEGINNING: u64 = 12 * 1024 * 1024;
/// How far to look for its last picture, at first and at the most.
const END: u64 = 256 * 1024;
const FURTHEST: u64 = 16 * 1024 * 1024;
/// How far to look for one in the middle.
const MIDDLE: u64 = 128 * 1024;
/// So many pictures tell how many there are in a second.
const PICTURES: usize = 24;
/// The time in which everything shows that there is, in seconds.
const SHOWN: f64 = 1.5;
/// How far keyframes are apart when nothing is known of it, in seconds.
const APART: f64 = 2.0;

/// A stream with pictures, and where it begins and ends.
#[derive(Clone, Debug)]
pub struct Film {
    pub layout: Layout,
    /// The stream with its pictures.
    pub pictures: u16,
    pub coding: Coding,
    pub setup: Setup,
    pub sounds: Vec<Voice>,
    /// The time of its first keyframe, in ticks.
    pub zero: u64,
    /// In seconds.
    pub duration: f64,
    /// Pictures a second.
    pub rate: Option<f64>,
    /// How far its keyframes are apart, in seconds, as far as that shows.
    pub apart: f64,
    /// The same of how far the sound of a moment lies behind its picture.
    pub behind: f64,
    /// Where some moments are: the first keyframe, a picture in the middle, and
    /// the last one.
    pub marks: Vec<Point>,
}

/// A stream with sound.
#[derive(Clone, Debug)]
pub struct Voice {
    pub stream: u16,
    pub coding: Coding,
    /// By the three letters of ISO 639-2.
    pub language: Option<String>,
    /// What its packets are like.
    pub frame: Frame,
    /// 0 where nobody knows.
    pub channels: u32,
    /// What a decoder has to know before they come.
    pub setup: Vec<u8>,
}

impl Voice {
    /// What people call its format.
    pub fn format(&self) -> &'static str {
        match (self.coding, self.frame.sort) {
            (Coding::Mpeg, 1) => "MP1",
            (Coding::Mpeg, 3) => "MP3",
            _ => self.coding.name(),
        }
    }
}

impl Film {
    /// Finds out what is in a file. `None` when it is no transport stream, or
    /// one in which no moment can be found.
    pub async fn open(source: &Source) -> Result<Option<Self>> {
        Ok(look(source).await?.and_then(|(_, film)| film))
    }

    /// The seconds from its beginning to a time in ticks.
    pub fn seconds(&self, time: u64) -> f64 {
        ticks(self.zero, time) as f64 / SECOND
    }
}

pub(super) async fn read(source: &Source) -> Result<Option<Found>> {
    Ok(look(source).await?.map(|(tracks, film)| Found {
        duration: film.as_ref().map(|film| film.duration),
        frame_rate: film.as_ref().and_then(|film| film.rate),
        tracks,
        ..Found::default()
    }))
}

/// How long the film is, in seconds.
pub async fn length(source: &Source) -> Result<Option<f64>> {
    Ok(Film::open(source).await?.map(|film| film.duration))
}

/// What there is in a file, and the film if there is one.
async fn look(source: &Source) -> Result<Option<(Vec<Track>, Option<Film>)>> {
    let Some(layout) = Layout::of(&source.bytes(0, Layout::HEAD).await?) else {
        return Ok(None);
    };
    let size = source.size();
    let stretch = |pos: u64, len: u64| async move {
        let pos = layout.align(pos);
        Ok::<_, crate::Error>((pos, source.bytes(pos, len).await?))
    };
    // On the network, three requests take as long as one.
    let (beginning, middle, end) = join3(
        Beginning::read(source, layout),
        stretch(size / 2, MIDDLE),
        stretch(size.saturating_sub(END), END),
    )
    .await;
    let (beginning, middle, mut end) = (beginning?, middle?, end?);
    let tracks = beginning.tracks();
    let Some((pictures, coding, start, setup)) = beginning.found() else {
        return Ok(Some((tracks, None)));
    };

    let zero = start.time;
    let seconds = |mark: &Mark| ticks(zero, mark.time) as f64 / SECOND;
    let last = loop {
        let marks = marks(layout, end.0, &end.1, pictures);
        let last = marks.into_iter().max_by(|a, b| seconds(a).total_cmp(&seconds(b)));
        let more = (size - end.0) * 4;
        if last.is_some() || end.0 <= start.pos || more > FURTHEST {
            break last;
        }
        end = stretch(size.saturating_sub(more), more).await?;
    };
    let rate = beginning.rate();
    let one = 1.0 / rate.unwrap_or(25.0);
    let Some(last) = last.filter(|last| seconds(last) > 0.0) else {
        return Ok(Some((tracks, None)));
    };
    let duration = seconds(&last) + one;
    // Where several were put together, time begins anew in the middle.
    let middle = marks(layout, middle.0, &middle.1, pictures).into_iter().next();
    let middle = middle.filter(|middle| middle.pos > start.pos && middle.pos < last.pos);
    let sane = duration * 0.005..duration * 0.995;
    if middle.as_ref().is_some_and(|middle| !sane.contains(&seconds(middle))) {
        log::debug!("the times in it make no sense");
        return Ok(Some((tracks, None)));
    }
    let marks = [Some(start), middle, Some(last)]
        .into_iter()
        .flatten()
        .map(|mark| Point { time: seconds(&mark), pos: mark.pos });
    let film = Film {
        layout,
        pictures,
        coding,
        setup,
        sounds: beginning.voices(),
        zero,
        duration,
        rate,
        apart: beginning.apart(),
        behind: beginning.behind as f64 / SECOND,
        marks: marks.collect(),
    };
    Ok(Some((tracks, Some(film))))
}

/// Where a picture begins, and its time in ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub pos: u64,
    pub time: u64,
}

/// The pictures that begin in a stretch of the file.
fn marks(layout: Layout, pos: u64, data: &[u8], stream: u16) -> Vec<Mark> {
    let mut packets = Packets::new(layout, pos);
    packets.feed(data);
    let mut marks = Vec::new();
    while let Some(packet) = packets.next() {
        if packet.stream == stream && packet.begins {
            let mark = |unit: Unit| Some(Mark { pos: unit.pos, time: unit.time()? });
            marks.extend(Unit::new(&packet).and_then(mark));
        }
    }
    marks
}

/// What the beginning of a stream shows of it.
#[derive(Default)]
struct Beginning {
    programs: Table,
    tables: HashMap<u16, Table>,
    listed: Vec<Listed>,
    units: HashMap<u16, Unit>,
    /// The first keyframe, and what it says.
    start: Option<(Mark, Setup)>,
    /// The times of the pictures behind it, and of the keyframes among them, in
    /// ticks from there.
    times: Vec<i64>,
    keys: Vec<i64>,
    /// How far sound lies behind the pictures, in ticks.
    behind: i64,
    sounds: HashMap<u16, Voice>,
    /// What may be sounds: another frame like it will tell. The speakers of AAC may be listed
    /// in its first packet only.
    maybe: HashMap<u16, (Voice, Speakers)>,
}

impl Beginning {
    /// Goes through the beginning until all has shown itself.
    async fn read(source: &Source, layout: Layout) -> Result<Self> {
        let mut this = Beginning::default();
        let mut pos = layout.align(0);
        let mut packets = Packets::new(layout, pos);
        let mut ahead = None;
        while pos < BEGINNING && !this.is_enough() {
            if pos >= PIECE && ahead.is_none() {
                // The rest comes side by side.
                ahead = source.ahead(pos..USUALLY);
            }
            let data = source.bytes(pos, PIECE).await?;
            if data.is_empty() {
                break;
            }
            pos += data.len() as u64;
            packets.feed(&data);
            while let Some(packet) = packets.next() {
                this.take(&packet);
            }
        }
        for (stream, unit) in std::mem::take(&mut this.units) {
            this.seen(stream, unit);
        }
        Ok(this)
    }

    fn is_enough(&self) -> bool {
        let sounds = self.of(Sort::Sound).all(|one| self.sounds.contains_key(&one.stream));
        let shown = self.times.iter().max().is_some_and(|time| *time as f64 >= SHOWN * SECOND);
        let rate = self.told_rate().is_some() || self.times.len() >= PICTURES;
        self.start.is_some() && rate && (sounds || shown)
    }

    /// Pictures a second, as the film says itself, if that makes sense.
    fn told_rate(&self) -> Option<f64> {
        let (_, setup) = self.start.as_ref()?;
        setup.shape.rate.filter(|rate| (5.0..=240.0).contains(rate))
    }

    fn of(&self, sort: Sort) -> impl Iterator<Item = &Listed> {
        self.listed.iter().filter(move |one| one.coding.sort() == sort)
    }

    fn take(&mut self, packet: &Packet<'_>) {
        let Packet { stream, begins, data, .. } = *packet;
        if stream == PROGRAMS {
            for table in self.programs.take(begins, data) {
                for program in tables::programs(&table) {
                    self.tables.entry(program).or_default();
                }
            }
            return;
        }
        if let Some(table) = self.tables.get_mut(&stream) {
            let listed = table.take(begins, data);
            for listed in listed.iter().filter_map(|table| tables::program(table)) {
                let seen = |listed: &[Listed]| listed.iter().any(|one| one.coding.sort() == Sort::Picture);
                // A whole channel has several programs: the first one it is.
                if self.listed.is_empty() || !seen(&self.listed) && seen(&listed) {
                    self.listed = listed;
                }
            }
            return;
        }
        if !self.listed.iter().any(|one| one.stream == stream) {
            return;
        }
        if begins {
            let next = Unit::new(packet);
            let before = match next {
                Some(next) => self.units.insert(stream, next),
                None => self.units.remove(&stream),
            };
            if let Some(unit) = before {
                self.seen(stream, unit);
            }
        } else if let Some(unit) = self.units.get_mut(&stream) {
            unit.take(packet);
        }
    }

    /// Takes note of a picture or some sound.
    fn seen(&mut self, stream: u16, unit: Unit) {
        let Some(listed) = self.listed.iter().find(|one| one.stream == stream) else {
            return;
        };
        let coding = listed.coding;
        let since = self.start.as_ref().zip(unit.time()).map(|((start, _), time)| ticks(start.time, time));
        match coding.sort() {
            Sort::Picture if self.of(Sort::Picture).next().is_some_and(|one| one.stream == stream) => {
                let Some(time) = unit.time() else { return };
                let key = is_key(coding, unit.data()) == Some(true);
                match since {
                    Some(since) => {
                        self.times.push(since);
                        if key {
                            self.keys.push(since);
                        }
                    }
                    None if key => {
                        let mark = Mark { pos: unit.pos, time };
                        self.start = pictures::setup(coding, unit.data()).map(|setup| (mark, setup));
                    }
                    None => {}
                }
            }
            Sort::Sound => {
                if let Some((shown, heard)) = self.times.iter().max().zip(since) {
                    self.behind = self.behind.max(shown - heard);
                }
                if self.sounds.contains_key(&stream) {
                    return;
                }
                let maybe = self.maybe.get(&stream);
                let first = first_frame(coding, unit.data(), maybe.map(|(voice, _)| &voice.frame));
                let (First::At(at, frame) | First::Maybe(at, Some(frame))) = first else {
                    return;
                };
                let like = maybe.filter(|(voice, _)| voice.frame.is_like(&frame));
                let mut speakers = like.map(|(_, speakers)| speakers.clone()).unwrap_or_default();
                let (channels, setup) = told(coding, &frame, &unit.data()[at..], &mut speakers)
                    .or_else(|| maybe.map(|(voice, _)| (voice.channels, voice.setup.clone())))
                    .unwrap_or_default();
                let voice =
                    Voice { stream, coding, language: listed.language.clone(), frame, channels, setup };
                if matches!(first, First::At(..)) {
                    self.sounds.insert(stream, voice);
                } else {
                    self.maybe.insert(stream, (voice, speakers));
                }
            }
            Sort::Picture | Sort::Subtitle => {}
        }
    }

    /// The film, when it has a beginning.
    fn found(&self) -> Option<(u16, Coding, Mark, Setup)> {
        let listed = self.of(Sort::Picture).next()?;
        let (start, setup) = self.start.clone()?;
        Some((listed.stream, listed.coding, start, setup))
    }

    fn voices(&self) -> Vec<Voice> {
        self.of(Sort::Sound).filter_map(|listed| self.sounds.get(&listed.stream)).cloned().collect()
    }

    /// Pictures a second.
    fn rate(&self) -> Option<f64> {
        if let Some(rate) = self.told_rate() {
            return Some(rate);
        }
        let mut times = self.times.clone();
        times.push(0);
        times.sort_unstable();
        let mut steps: Vec<_> =
            times.windows(2).map(|pair| pair[1] - pair[0]).filter(|step| *step > 0).collect();
        steps.sort_unstable();
        steps.get(steps.len() / 2).map(|step| SECOND / *step as f64)
    }

    /// How far its keyframes are apart, in seconds.
    fn apart(&self) -> f64 {
        let last = self.times.iter().max().map_or(0.0, |time| *time as f64 / SECOND);
        match self.keys.len() {
            0 => APART.max(last),
            keys => self.keys[keys - 1] as f64 / SECOND / keys as f64,
        }
    }

    fn tracks(&self) -> Vec<Track> {
        let track = |listed: &Listed| {
            let coding = listed.coding;
            let voice = self.sounds.get(&listed.stream);
            let kind = match coding.sort() {
                Sort::Picture => {
                    let shape = self.start.as_ref().map(|(_, setup)| setup.shape).unwrap_or_default();
                    Kind::Picture(Picture {
                        width: shape.width,
                        height: shape.height,
                        bits: Some(shape.bits).filter(|bits| *bits > 0),
                        transfer: shape.colour.map(|colour| colour.transfer),
                    })
                }
                Sort::Sound => Kind::Sound(Sound {
                    channels: voice.map_or(0, |voice| voice.channels),
                    sample_rate: voice.map_or(0, |voice| voice.frame.rate),
                    packet: voice.map(|voice| voice.frame.lasts()),
                }),
                Sort::Subtitle => {
                    Kind::Subtitle(Subtitle::new(u32::from(listed.stream), texts::Coding::Other))
                }
            };
            Track {
                format: voice.map_or(coding.name(), Voice::format).to_owned(),
                language: listed.language.as_deref().and_then(tracks::language),
                title: None,
                kind,
            }
        };
        let first = self.of(Sort::Picture).next().map(|one| one.stream);
        let shown = |one: &&Listed| match one.coding {
            // Subtitles may go by the same number.
            Coding::Dts => self.sounds.contains_key(&one.stream),
            coding => coding.sort() != Sort::Picture || Some(one.stream) == first,
        };
        self.listed.iter().filter(shown).map(track).collect()
    }
}
