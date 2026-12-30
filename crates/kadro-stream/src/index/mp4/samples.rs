//! Where the samples of a track are, and their times (ISO/IEC 14496-12, 8.6 and 8.7).
//!
//! In plain sound each sample is one of these, and a film may have half a billion of them:
//! nothing here goes through them one by one.

use std::{ops::Range, time::Duration};

use kadro_sound::SECOND;

use super::{find, header_times, shift};
use crate::index::{
    Cursor, Point,
    texts::{Listed, Place},
};

/// No film says more. A damaged table may claim billions.
pub(super) const MOST_TEXTS: usize = 200_000;
/// Android's player takes so many samples of plain sound in a chunk for one packet, at the
/// most.
const MOST_VALUES: u32 = 8192;
/// Here so many are taken at once.
const FRAMES: u32 = 1024;

/// The samples of a track.
#[derive(Default)]
pub(crate) struct Samples {
    /// How many there are.
    pub count: u32,
    /// Parts of a second in which it counts.
    scale: i64,
    /// How much later than it says they are shown, in parts of a [`SECOND`].
    later: i64,
    /// From which one on, and from which time, each lasts so long.
    runs: Vec<(u32, i64, u32)>,
    /// Most of them last so long. The last one is often odd.
    usual: u32,
    /// From which one on each is shown so much after its turn.
    waits: Vec<(u32, i32)>,
    /// The numbers of the keyframes. Without them it is all.
    keys: Option<Vec<u32>>,
    sizes: Sizes,
    /// The first one in each chunk, and where that is.
    chunks: Vec<(u32, u64)>,
    /// So many are taken at once.
    most: u32,
}

enum Sizes {
    Same(u32),
    Each(Vec<u32>),
}

impl Default for Sizes {
    fn default() -> Self {
        Sizes::Same(0)
    }
}

/// Where somebody is among them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct At {
    pub number: u32,
    pub pos: u64,
    chunk: usize,
}

/// Parts of a [`SECOND`] in seconds.
fn seconds(time: i64) -> f64 {
    time as f64 / SECOND as f64
}

impl Samples {
    /// Those of a track. `scale` is the movie's. In plain sound each takes so many bytes in a
    /// `frame`, whatever the tables say.
    pub fn of(trak: &[u8], scale: f64, frame: Option<u32>) -> Option<Self> {
        let later = shift(trak, scale);
        let media = find(trak, &[b"mdia"])?;
        let (scale, _) = header_times(find(media, &[b"mdhd"])?)?;
        let tables = find(media, &[b"minf", b"stbl"])?;
        // Every table starts with a version, and the number of its rows.
        let table = |name| {
            let mut cursor = Cursor(find(tables, &[name])?);
            cursor.u32()?;
            let rows = cursor.u32()? as usize;
            Some((cursor.0, rows))
        };
        let pairs = |name, width: usize| -> Option<Vec<(u32, u32)>> {
            let (data, rows) = table(name)?;
            let row = |row: &[u8]| {
                let mut cursor = Cursor(row);
                Some((cursor.u32()?, cursor.u32()?))
            };
            data.chunks_exact(width).take(rows).map(row).collect()
        };
        let mut sizes = Cursor(find(tables, &[b"stsz"])?);
        sizes.u32()?;
        let (same, told) = (sizes.u32()?, sizes.u32()?);
        let (sizes, known) = match (frame, same) {
            (Some(frame), _) => (Sizes::Same(frame), u32::MAX),
            (None, 0) => {
                let sizes: Vec<_> =
                    sizes.0.as_chunks().0.iter().map(|size| u32::from_be_bytes(*size)).collect();
                let known = sizes.len() as u32;
                (Sizes::Each(sizes), known)
            }
            (None, same) => (Sizes::Same(same), told),
        };

        let places: Vec<u64> = match (table(b"stco"), table(b"co64")) {
            (Some((data, _)), _) => {
                data.as_chunks().0.iter().map(|place| u32::from_be_bytes(*place).into()).collect()
            }
            (_, Some((data, _))) => {
                data.as_chunks().0.iter().map(|place| u64::from_be_bytes(*place)).collect()
            }
            _ => return None,
        };
        // From which chunk on there are so many in each.
        let mut counts = pairs(b"stsc", 12)?.into_iter().peekable();
        let (mut chunks, mut count, mut each) = (Vec::with_capacity(places.len()), 0u32, 0);
        for (number, place) in (1..).zip(places) {
            while let Some((_, samples)) = counts.next_if(|(first, _)| *first <= number) {
                each = samples;
            }
            if count >= known {
                break;
            }
            if each > 0 {
                chunks.push((count, place));
            }
            count = count.saturating_add(each);
        }

        let durations = pairs(b"stts", 8)?;
        let (_, usual) = durations.iter().copied().max_by_key(|(count, _)| *count).unwrap_or_default();
        let (mut runs, mut lasts, mut time) = (Vec::with_capacity(durations.len()), 0u32, 0i64);
        for (samples, each) in durations {
            runs.push((lasts, time, each));
            lasts = lasts.saturating_add(samples);
            time = time.saturating_add(i64::from(samples) * i64::from(each));
        }
        let mut from = 0u32;
        let waits = pairs(b"ctts", 8).unwrap_or_default().into_iter().map(|(samples, wait)| {
            let first = from;
            from = from.saturating_add(samples);
            // Some write negative ones where the format knows none.
            (first, wait.cast_signed())
        });
        let waits = waits.collect();
        let count = count.min(known).min(lasts);
        let keys = table(b"stss").map(|(data, rows)| {
            // They are counted from 1.
            let keys = data.as_chunks().0.iter().take(rows);
            let keys = keys.filter_map(|number| u32::from_be_bytes(*number).checked_sub(1));
            keys.filter(|number| *number < count).collect()
        });
        (count > 0).then_some(Samples {
            count,
            scale: scale.into(),
            later: (later * SECOND as f64).round() as i64,
            runs,
            usual,
            waits,
            keys,
            sizes,
            chunks,
            most: if frame.is_some() { FRAMES } else { 1 },
        })
    }

    /// Ticks in parts of a [`SECOND`].
    fn ticks(&self, ticks: i64) -> i64 {
        let (whole, rest) = (ticks.div_euclid(self.scale), ticks.rem_euclid(self.scale));
        whole.saturating_mul(SECOND).saturating_add(rest * SECOND / self.scale)
    }

    /// When it is the turn of a sample, in parts of a [`SECOND`]. Behind the last one that is
    /// the end of the track.
    pub fn turn(&self, number: u32) -> i64 {
        let run = self.runs.partition_point(|(first, ..)| *first <= number);
        let (first, time, each) = self.runs[run.saturating_sub(1)];
        let ticks = time.saturating_add(i64::from(number - first) * i64::from(each));
        self.ticks(ticks).saturating_add(self.later)
    }

    /// When it is shown.
    pub fn shown(&self, number: u32) -> i64 {
        let run = self.waits.partition_point(|(first, _)| *first <= number);
        let wait = run.checked_sub(1).map_or(0, |run| self.waits[run].1);
        self.turn(number).saturating_add(self.ticks(wait.into()))
    }

    pub fn is_key(&self, number: u32) -> bool {
        self.keys.as_ref().is_none_or(|keys| keys.binary_search(&number).is_ok())
    }

    /// The numbers of the keyframes. Where every picture is one, it is some of them, so far
    /// `apart`.
    pub fn keys(&self, apart: i64) -> impl Iterator<Item = u32> {
        let mut listed = self.keys.iter().flatten().copied();
        let mut next = self.keys.is_none().then_some(0);
        std::iter::from_fn(move || {
            let Some(number) = next else {
                return listed.next();
            };
            let after = self.turn(number).saturating_add(apart);
            next = Some(self.first(|turn| turn >= after).max(number + 1));
            (number < self.count).then_some(number)
        })
    }

    /// The first one that is late enough, by its turn. Its number is that behind the last one
    /// if there is none.
    fn first(&self, is_late: impl Fn(i64) -> bool) -> u32 {
        let (mut least, mut most) = (0, self.count);
        while least < most {
            let middle = least + (most - least) / 2;
            if is_late(self.turn(middle)) {
                most = middle;
            } else {
                least = middle + 1;
            }
        }
        least
    }

    /// The end of a chunk.
    fn end(&self, chunk: usize) -> u32 {
        self.chunks.get(chunk + 1).map_or(self.count, |(first, _)| *first)
    }

    /// The bytes these samples of a chunk have.
    fn size(&self, numbers: Range<u32>) -> u64 {
        match &self.sizes {
            Sizes::Same(size) => u64::from(numbers.end - numbers.start) * u64::from(*size),
            Sizes::Each(sizes) => {
                let sizes = &sizes[numbers.start as usize..numbers.end as usize];
                sizes.iter().map(|size| u64::from(*size)).sum()
            }
        }
    }

    /// Where a sample is. There is none behind the last.
    pub fn at(&self, number: u32) -> Option<At> {
        let chunk = self.chunks.partition_point(|(first, _)| *first <= number).checked_sub(1)?;
        let (first, pos) = self.chunks[chunk];
        (number < self.count).then(|| {
            let pos = pos.saturating_add(self.size(first..number));
            At { number, chunk, pos }
        })
    }

    /// The same for one who was at another before.
    fn after(&self, before: Option<At>, number: u32) -> Option<At> {
        match before {
            Some(at) if (at.number..self.end(at.chunk)).contains(&number) => {
                Some(At { number, pos: at.pos.saturating_add(self.size(at.number..number)), ..at })
            }
            _ => self.at(number),
        }
    }

    /// Where those begin whose turn does not come before `time`. In plain sound it is the next
    /// packet of those that are taken at once.
    pub fn from(&self, time: i64) -> Option<At> {
        let number = self.first(|turn| turn >= time);
        let at = self.at(number)?;
        let (first, _) = self.chunks[at.chunk];
        let number = first.saturating_add((number - first).next_multiple_of(self.most));
        self.at(number.min(self.end(at.chunk)))
    }

    /// How many are taken at once from there on, and how many bytes they have.
    pub fn packet(&self, at: At) -> (u32, u64) {
        let count = self.most.min(self.end(at.chunk) - at.number);
        (count, self.size(at.number..at.number + count))
    }

    /// What comes behind them.
    pub fn next(&self, at: At) -> Option<At> {
        let (count, len) = self.packet(at);
        let number = at.number + count;
        if number < self.end(at.chunk) {
            return Some(At { number, pos: at.pos.saturating_add(len), ..at });
        }
        let (_, pos) = self.chunks.get(at.chunk + 1)?;
        (number < self.count).then_some(At { number, chunk: at.chunk + 1, pos: *pos })
    }

    /// What to read at once from there on, up to `most` bytes: what follows in the same chunk
    /// as well.
    pub fn piece(&self, at: At, most: u64) -> Range<u64> {
        let (count, mut len) = self.packet(at);
        let (mut number, end) = (at.number + count, self.end(at.chunk));
        match &self.sizes {
            Sizes::Same(_) => len = len.max(self.size(at.number..end).min(most)),
            Sizes::Each(sizes) => {
                while number < end && len + u64::from(sizes[number as usize]) <= most {
                    len += u64::from(sizes[number as usize]);
                    number += 1;
                }
            }
        }
        at.pos..at.pos.saturating_add(len)
    }

    /// Its keyframes. Where every picture is one, a point a second is plenty.
    pub fn points(&self) -> Vec<Point> {
        let mut at = None;
        let point = |number| {
            at = self.after(at, number);
            at.map(|at| Point { time: seconds(self.shown(number)), pos: at.pos })
        };
        self.keys(SECOND).filter_map(point).collect()
    }

    /// Moves points back to where these samples are for them: a player reads all its tracks
    /// from the earliest place on.
    pub fn include(&self, points: &mut [Point]) {
        let mut at = None;
        for point in points {
            let time = (point.time * SECOND as f64).round() as i64;
            let behind = self.first(|turn| turn > time);
            if behind == self.count {
                return;
            }
            at = self.after(at, behind.saturating_sub(1));
            point.pos = at.map_or(point.pos, |at| at.pos.min(point.pos));
        }
    }

    /// The same as texts, each of which stays until the next one.
    pub(in crate::index) fn texts(&self) -> Vec<Listed> {
        let (mut texts, mut at) = (Vec::new(), self.at(0));
        while let Some(this) = at.filter(|_| texts.len() < MOST_TEXTS) {
            let [time, end] = [this.number, this.number + 1].map(|number| seconds(self.turn(number)));
            let len = self.packet(this).1 as u32;
            texts.push(Listed { time, end: Some(end), place: Place::Bytes { pos: this.pos, len } });
            at = self.next(this);
        }
        // Many only say that there is nothing now: a length of 0.
        texts.retain(|text| !matches!(text.place, Place::Bytes { len: ..=2, .. }));
        texts
    }

    /// How many seconds most of them last.
    fn usual(&self) -> Option<f64> {
        (self.usual > 0).then(|| f64::from(self.usual) / self.scale as f64)
    }

    /// Pictures in a second.
    pub fn frame_rate(&self) -> Option<f64> {
        self.usual().map(|time| 1.0 / time)
    }

    /// How long a packet of sound plays that is in `format`.
    pub fn lasts(&self, format: &str) -> Option<Duration> {
        let samples = match format {
            "PCM" => {
                let counts =
                    self.chunks.iter().enumerate().map(|(chunk, (first, _))| self.end(chunk) - first);
                counts.max()?.min(MOST_VALUES)
            }
            _ => 1,
        };
        Duration::try_from_secs_f64(self.usual()? * f64::from(samples)).ok()
    }
}
