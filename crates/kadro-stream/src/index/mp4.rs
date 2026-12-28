//! The index of MP4 and QuickTime files (ISO/IEC 14496-12).

use std::time::Duration;

use super::{
    Cursor, Found, LARGEST, Point, Source,
    texts::{Coding, Listed, Place, Subtitle},
    tracks::{self, Kind, Picture, Sound},
};
use crate::Result;

/// Boxes at the top of a file. More than a few means fragments.
const MOST_BOXES: usize = 64;
/// No film says more. A damaged table may claim billions.
const MOST_TEXTS: usize = 200_000;
/// Of plain PCM every value is a sample of its own. Android's player takes so
/// many of a chunk for one packet, at the most.
const MOST_VALUES: u32 = 8192;

pub async fn read(source: &Source) -> Result<Option<Found>> {
    let mut pos = 0;
    let mut segments = None;
    for _ in 0..MOST_BOXES {
        if pos + 8 > source.size() {
            break;
        }
        let head = source.bytes(pos, 16).await?;
        let Some((kind, header, len)) = box_head(&head, source.size() - pos) else {
            break;
        };
        match &kind {
            b"moov" if len <= LARGEST => {
                let moov = source.bytes(pos + header, len - header).await?;
                let found = movie(&moov);
                if found.as_ref().is_some_and(|found| found.points.len() > 1) {
                    return Ok(found);
                }
                // A fragmented file: its samples are in the fragments, and a
                // segment index, if there is one, says where those are.
                segments = segments.or(found);
            }
            b"sidx" if len <= LARGEST => {
                let sidx = source.bytes(pos + header, len - header).await?;
                if let Some((points, duration)) = segment_index(&sidx, pos + len) {
                    let known = segments.unwrap_or_default();
                    return Ok(Some(Found {
                        duration: Some(duration),
                        points,
                        ..known
                    }));
                }
            }
            b"moof" => break,
            _ => {}
        }
        pos += len;
    }
    Ok(segments)
}

/// How long the movie is, in seconds, by its header alone: the first thing
/// among the tables, which may be megabytes long.
pub async fn length(source: &Source) -> Result<Option<f64>> {
    let mut pos = 0;
    for _ in 0..MOST_BOXES {
        let head = source.bytes(pos, 16).await?;
        let Some((kind, header, len)) = box_head(&head, source.size().saturating_sub(pos)) else {
            break;
        };
        if &kind == b"moov" {
            let start = source.bytes(pos + header, (len - header).min(4096)).await?;
            let times = find(&start, &[b"mvhd"]).and_then(header_times);
            return Ok(times.map(|(scale, length)| length as f64 / f64::from(scale)));
        }
        pos = pos.saturating_add(len);
    }
    Ok(None)
}

/// A box's type, and the lengths of its header and of all of it.
fn box_head(head: &[u8], rest: u64) -> Option<([u8; 4], u64, u64)> {
    let mut cursor = Cursor(head);
    let short = cursor.u32()?;
    let kind = cursor.take(4)?.try_into().ok()?;
    let (header, len) = match short {
        // To the end of the file.
        0 => (8, rest),
        1 => (16, cursor.u64()?),
        len => (8, u64::from(len)),
    };
    (len >= header).then_some((kind, header, len))
}

/// The boxes in a box, with what is in them.
fn boxes(data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut data = data;
    std::iter::from_fn(move || {
        let (kind, header, len) = box_head(data, data.len() as u64)?;
        let (this, rest) = data.split_at_checked(len as usize)?;
        data = rest;
        Some((kind, &this[header as usize..]))
    })
}

fn find<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(data, |data, wanted| {
        boxes(data).find(|(kind, _)| kind == *wanted).map(|b| b.1)
    })
}

fn movie(moov: &[u8]) -> Option<Found> {
    let times = find(moov, &[b"mvhd"]).and_then(header_times);
    let duration = times.map(|(scale, length)| length as f64 / f64::from(scale));
    let scale = times.map_or(1000.0, |(scale, _)| f64::from(scale));
    let mut video = None;
    let mut others = Vec::new();
    let traks = || boxes(moov).filter(|(kind, _)| kind == b"trak").map(|(_, trak)| trak);
    for trak in traks() {
        match handler(trak) {
            Some(b"vide") if video.is_none() => video = Track::read(trak, scale),
            Some(b"soun") => others.extend(Track::read(trak, scale)),
            _ => {}
        }
    }
    // The names of chapters are a track like subtitles, which others name.
    let chapters: Vec<u32> = traks()
        .filter_map(|trak| find(trak, &[b"tref", b"chap"]))
        .flat_map(|ids| ids.as_chunks().0.iter().map(|id| u32::from_be_bytes(*id)))
        .collect();
    let named = |trak: &&[u8]| number_of(trak).is_none_or(|number| !chapters.contains(&number));
    let tracks = traks().filter(named).filter_map(|trak| describe(trak, scale)).collect();
    let Some(video) = video else {
        return Some(Found {
            duration,
            tracks,
            ..Found::default()
        });
    };
    let mut points = video.keyframes();
    // A film that was cut may begin in the middle of what is shown from one
    // keyframe on. That is where a player begins, too.
    let hidden = points.iter().take_while(|point| point.time <= 0.0).count();
    points.drain(..hidden.saturating_sub(1));
    if let Some(first) = points.first_mut() {
        first.time = first.time.max(0.0);
    }
    for track in &others {
        track.include(&mut points);
    }
    Some(Found {
        duration,
        frame_rate: video.frame_rate(),
        points,
        tracks,
        ..Found::default()
    })
}

/// What a track is for: `vide`, `soun`.
fn handler(trak: &[u8]) -> Option<&[u8; 4]> {
    find(trak, &[b"mdia", b"hdlr"])?.get(8..)?.first_chunk()
}

/// The number a track goes by.
fn number_of(trak: &[u8]) -> Option<u32> {
    let mut cursor = Cursor(find(trak, &[b"tkhd"])?);
    let long = cursor.u32()? >> 24 == 1;
    cursor.take(if long { 16 } else { 8 })?;
    cursor.u32()
}

/// What a track's boxes say of it. `scale` is the movie's.
fn describe(trak: &[u8], scale: f64) -> Option<tracks::Track> {
    let media = find(trak, &[b"mdia"])?;
    // A version, how many there are, and the first of them.
    let samples = find(media, &[b"minf", b"stbl", b"stsd"])?.get(8..)?;
    let (code, entry) = boxes(samples).next()?;
    let mut format = tracks::of_code(&code);
    let kind = match handler(trak)? {
        b"vide" => {
            let mut size = Cursor(entry.get(24..)?);
            let (width, height) = (size.number(2)? as u32, size.number(2)? as u32);
            let parts = entry.get(78..).unwrap_or_default();
            if let Some(known) = find(parts, &[b"esds"]).and_then(of_descriptor) {
                format = known.to_owned();
            }
            let setups: [&[u8; 4]; 3] = [b"avcC", b"hvcC", b"av1C"];
            let setup = setups.iter().find_map(|kind| find(parts, &[kind]));
            // Its kind, the primaries, how values become light.
            let colour = find(parts, &[b"colr"]).filter(|colour| colour.starts_with(b"ncl"));
            let transfer = colour.and_then(|colour| Cursor(colour.get(6..)?).number(2));
            Kind::Picture(Picture {
                width,
                height,
                bits: setup.and_then(|setup| tracks::bits(&format, setup)),
                transfer: transfer.map(|transfer| transfer as u32),
            })
        }
        b"soun" => {
            let number = |at: usize, len: usize| Cursor(entry.get(at..)?).number(len);
            // QuickTime has longer ones.
            let version = number(8, 2)?;
            let start = [28, 44, 64].get(version as usize).copied().unwrap_or(28);
            let parts = entry.get(start..).unwrap_or_default();
            let known = find(parts, &[b"esds"]).or_else(|| find(parts, &[b"wave", b"esds"]));
            if let Some(known) = known.and_then(of_descriptor) {
                format = known.to_owned();
            }
            let (channels, sample_rate) = match version {
                2 => (number(40, 4)? as u32, f64::from_bits(number(32, 8)?) as u32),
                _ => (number(16, 2)? as u32, number(24, 2)? as u32),
            };
            let packet = Track::read(trak, scale).and_then(|track| track.packet(&format));
            Kind::Sound(Sound {
                channels,
                sample_rate,
                packet: packet.or_else(|| tracks::packet(&format, sample_rate, &[])),
            })
        }
        b"sbtl" | b"subt" | b"text" => {
            let coding = match &code {
                b"tx3g" | b"text" => Coding::Timed,
                b"wvtt" => Coding::Mp4Vtt,
                _ => Coding::Other,
            };
            let texts = Track::read(trak, scale).map(|track| track.texts());
            Kind::Subtitle(Subtitle {
                forced: &code == b"tx3g" && entry.get(8).is_some_and(|flags| flags & 0x80 != 0),
                listed: texts.unwrap_or_default().into(),
                ..Subtitle::new(number_of(trak)?, coding)
            })
        }
        _ => return None,
    };
    Some(tracks::Track {
        format,
        language: language(media),
        title: find(trak, &[b"udta", b"name"]).and_then(|name| {
            let name = String::from_utf8_lossy(name);
            let name = name.trim_matches(|c: char| c == '\0' || c.is_whitespace());
            (!name.is_empty()).then(|| name.to_owned())
        }),
        kind,
    })
}

/// How many seconds later than its samples say a track is shown, by its list
/// of edits. `scale` is the movie's.
fn shift(trak: &[u8], scale: f64) -> f64 {
    let read = || {
        let media = f64::from(header_times(find(trak, &[b"mdia", b"mdhd"])?)?.0);
        let mut cursor = Cursor(find(trak, &[b"edts", b"elst"])?);
        let width = if cursor.u32()? >> 24 == 1 { 8 } else { 4 };
        let mut waits = 0.0;
        for _ in 0..cursor.u32()? {
            let (length, from) = (cursor.number(width)?, cursor.number(width)?);
            cursor.u32()?;
            // All ones: nothing is shown for as long.
            if from != u64::MAX >> (64 - 8 * width) {
                return Some(waits - from as f64 / media);
            }
            waits += length as f64 / scale;
        }
        None
    };
    read().unwrap_or(0.0)
}

/// The language a track's media has.
fn language(media: &[u8]) -> Option<String> {
    if let Some(tag) = find(media, &[b"elng"]) {
        return tracks::language(std::str::from_utf8(tag.get(4..)?).ok()?);
    }
    let times = find(media, &[b"mdhd"])?;
    let at = if *times.first()? == 1 { 32 } else { 20 };
    let packed = Cursor(times.get(at..)?).number(2)?;
    // Three letters of five bits. QuickTime also has numbers for languages.
    let letters = [10, 5, 0].map(|shift| (packed >> shift) as u8 & 0x1f);
    if letters.iter().any(|letter| !(1..=26).contains(letter)) {
        return None;
    }
    tracks::language(&letters.map(|letter| char::from(letter + 0x60)).iter().collect::<String>())
}

/// What an `mp4a` or `mp4v` really is, by the type in its `esds` box.
fn of_descriptor(esds: &[u8]) -> Option<&'static str> {
    /// Goes into the descriptor `tag`, past its length of up to four bytes.
    fn enter(cursor: &mut Cursor, tag: u64) -> Option<()> {
        (cursor.number(1)? == tag).then_some(())?;
        while cursor.number(1)? & 0x80 != 0 {}
        Some(())
    }
    let mut cursor = Cursor(esds.get(4..)?);
    enter(&mut cursor, 3)?;
    cursor.take(2)?;
    let more = cursor.number(1)?;
    if more & 0x80 != 0 {
        cursor.take(2)?;
    }
    if more & 0x40 != 0 {
        let len = cursor.number(1)?;
        cursor.take(len as usize)?;
    }
    if more & 0x20 != 0 {
        cursor.take(2)?;
    }
    enter(&mut cursor, 4)?;
    Some(match cursor.number(1)? {
        0x20 => "MPEG-4",
        0x21 => "H.264",
        0x23 => "H.265",
        0x60..=0x65 => "MPEG-2",
        0x6a => "MPEG-1",
        0x6c => "Motion JPEG",
        0x40 | 0x66..=0x68 => "AAC",
        0x69 | 0x6b => "MP3",
        0xa5 => "AC-3",
        0xa6 => "E-AC-3",
        0xa9 => "DTS",
        0xaa..=0xac => "DTS-HD",
        0xad => "Opus",
        0xdd => "Vorbis",
        _ => return None,
    })
}

/// The time scale and duration in an `mvhd` or `mdhd` box.
fn header_times(data: &[u8]) -> Option<(u32, u64)> {
    let mut cursor = Cursor(data);
    let long = cursor.u32()? >> 24 == 1;
    // When it was made and changed.
    cursor.take(if long { 16 } else { 8 })?;
    let scale = cursor.u32().filter(|scale| *scale > 0)?;
    let length = cursor.number(if long { 8 } else { 4 })?;
    Some((scale, length))
}

/// A track's sample tables.
struct Track<'a> {
    scale: f64,
    /// How many seconds later than that it is shown, see [`shift`].
    later: f64,
    /// Runs of samples of the same duration: how many, how long.
    durations: Vec<(u32, u32)>,
    /// The same of how long each waits after its turn, when they are not shown
    /// in the order they are in.
    waits: Vec<(u32, u32)>,
    /// The numbers of the keyframes, from 1. All are when there is no table.
    keyframes: Option<Vec<u32>>,
    /// From which chunk on how many samples there are in each.
    chunk_runs: Vec<(u32, u32)>,
    sizes: Sizes<'a>,
    chunks: Chunks<'a>,
}

enum Sizes<'a> {
    Same(u64, u32),
    Table(&'a [u8]),
}

enum Chunks<'a> {
    Short(&'a [u8]),
    Long(&'a [u8]),
}

impl<'a> Track<'a> {
    /// Reads the tables of a track. `scale` is the movie's.
    fn read(trak: &'a [u8], scale: f64) -> Option<Self> {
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
        let sizes = {
            let mut cursor = Cursor(find(tables, &[b"stsz"])?);
            cursor.u32()?;
            let (same, count) = (cursor.u32()?, cursor.u32()?);
            match same {
                0 => Sizes::Table(cursor.0),
                size => Sizes::Same(u64::from(size), count),
            }
        };
        Some(Track {
            scale: f64::from(scale),
            later,
            durations: pairs(b"stts", 8)?,
            waits: pairs(b"ctts", 8).unwrap_or_default(),
            keyframes: table(b"stss").map(|(data, rows)| {
                let (numbers, _) = data.as_chunks();
                let numbers = numbers.iter().take(rows);
                numbers.map(|n| u32::from_be_bytes(*n)).collect()
            }),
            chunk_runs: pairs(b"stsc", 12)?,
            sizes,
            chunks: match (table(b"stco"), table(b"co64")) {
                (Some((data, _)), _) => Chunks::Short(data),
                (_, Some((data, _))) => Chunks::Long(data),
                _ => return None,
            },
        })
    }

    /// Calls `f` with each sample's number, the time of its turn and its place,
    /// until it returns `false`.
    fn each(&self, mut f: impl FnMut(u32, f64, u64) -> bool) {
        let mut number = 0;
        let mut durations = self.durations.iter().copied();
        let mut run = durations.next().unwrap_or((0, 0));
        let mut time = 0u64;
        for chunk in 0u32.. {
            let Some(start) = self.chunks.get(chunk) else {
                return;
            };
            let after = self.chunk_runs.partition_point(|(first, _)| *first <= chunk + 1);
            let Some((_, samples)) = after.checked_sub(1).map(|i| self.chunk_runs[i]) else {
                return;
            };
            let mut pos = start;
            for _ in 0..samples {
                let Some(size) = self.sizes.get(number) else {
                    return;
                };
                if !f(number + 1, time as f64 / self.scale + self.later, pos) {
                    return;
                }
                pos = pos.saturating_add(size);
                number += 1;
                while run.0 == 0 {
                    match durations.next() {
                        Some(next) => run = next,
                        None => return,
                    }
                }
                run.0 -= 1;
                time += u64::from(run.1);
            }
        }
    }

    /// How many seconds after its turn a sample is shown, for one that asks by
    /// rising numbers.
    fn wait(&self) -> impl FnMut(u32) -> f64 {
        let mut runs = self.waits.iter();
        let (mut until, mut wait) = (0, 0);
        move |number| {
            while u64::from(number) > until {
                let Some((count, next)) = runs.next() else {
                    return 0.0;
                };
                until += u64::from(*count);
                // Some write negative ones where the format knows none.
                wait = next.cast_signed();
            }
            f64::from(wait) / self.scale
        }
    }

    /// Its samples as texts.
    fn texts(&self) -> Vec<Listed> {
        let mut texts: Vec<Listed> = Vec::new();
        self.each(|number, time, pos| {
            if let Some(before) = texts.last_mut() {
                before.end = Some(time);
            }
            let len = self.sizes.get(number - 1).unwrap_or(0) as u32;
            texts.push(Listed {
                time,
                end: None,
                place: Place::Bytes { pos, len },
            });
            texts.len() < MOST_TEXTS
        });
        // The end of the last is that of the track.
        let length: u64 = self.durations.iter().map(|(count, each)| u64::from(*count) * u64::from(*each)).sum();
        if let Some(last) = texts.last_mut() {
            last.end = Some(length as f64 / self.scale + self.later);
        }
        // Many only say that there is nothing now: a length of 0.
        texts.retain(|text| !matches!(text.place, Place::Bytes { len: ..=2, .. }));
        texts
    }

    fn keyframes(&self) -> Vec<Point> {
        let mut points = Vec::new();
        let mut wait = self.wait();
        match &self.keyframes {
            Some(numbers) => {
                let mut wanted = numbers.iter().copied().peekable();
                self.each(|number, time, pos| {
                    if wanted.next_if_eq(&number).is_some() {
                        let time = time + wait(number);
                        points.push(Point { time, pos });
                    }
                    wanted.peek().is_some()
                });
            }
            None => {
                // Every frame is one: a point a second is plenty.
                let mut next = f64::MIN;
                self.each(|_, time, pos| {
                    if time >= next {
                        points.push(Point { time, pos });
                        next = time + 1.0;
                    }
                    true
                });
            }
        }
        points
    }

    /// Moves points back to where this track's samples for them begin: a
    /// player reads all its tracks from the earliest place on.
    fn include(&self, points: &mut [Point]) {
        let mut points = points.iter_mut().peekable();
        let mut last = None;
        self.each(|_, time, pos| {
            while let Some(point) = points.next_if(|point| point.time < time) {
                point.pos = point.pos.min(last.unwrap_or(pos));
            }
            last = Some(pos);
            points.peek().is_some()
        });
    }

    /// How many seconds most of its samples take: the last one is often odd.
    fn usual(&self) -> Option<f64> {
        let (_, duration) = self.durations.iter().max_by_key(|(count, _)| *count)?;
        (*duration > 0).then(|| f64::from(*duration) / self.scale)
    }

    fn frame_rate(&self) -> Option<f64> {
        self.usual().map(|time| 1.0 / time)
    }

    /// How long a packet of sound plays that is in `format`.
    fn packet(&self, format: &str) -> Option<Duration> {
        let samples = match format {
            "PCM" => self.chunk_runs.iter().map(|(_, samples)| *samples).max()?.min(MOST_VALUES),
            _ => 1,
        };
        Duration::try_from_secs_f64(self.usual()? * f64::from(samples)).ok()
    }
}

impl Sizes<'_> {
    fn get(&self, sample: u32) -> Option<u64> {
        match self {
            Sizes::Same(size, count) => (sample < *count).then_some(*size),
            Sizes::Table(data) => {
                let start = sample as usize * 4;
                Cursor(data.get(start..start + 4)?).u32().map(u64::from)
            }
        }
    }
}

impl Chunks<'_> {
    fn get(&self, chunk: u32) -> Option<u64> {
        let (data, width) = match self {
            Chunks::Short(data) => (data, 4),
            Chunks::Long(data) => (data, 8),
        };
        let start = chunk as usize * width;
        Cursor(data.get(start..start + width)?).number(width)
    }
}

/// Where the fragments of a file are, and how long it plays, from its `sidx`
/// box. `after` is where that box ends.
fn segment_index(data: &[u8], after: u64) -> Option<(Vec<Point>, f64)> {
    let mut cursor = Cursor(data);
    let long = cursor.u32()? >> 24 == 1;
    cursor.u32()?;
    let scale = f64::from(cursor.u32().filter(|scale| *scale > 0)?);
    let width = if long { 8 } else { 4 };
    let mut time = cursor.number(width)?;
    let mut pos = after + cursor.number(width)?;
    let count = cursor.u32()? & 0xffff;
    let start = time;
    let mut points = Vec::new();
    for _ in 0..count {
        let (reference, duration) = (cursor.u32()?, cursor.u32()?);
        cursor.u32()?;
        if reference >> 31 == 1 {
            // An index of indexes.
            return None;
        }
        points.push(Point {
            time: (time - start) as f64 / scale,
            pos,
        });
        pos += u64::from(reference);
        time += u64::from(duration);
    }
    let duration = (time - start) as f64 / scale;
    (points.len() > 1).then_some((points, duration))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atom(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
        let data = parts.concat();
        let mut atom = (data.len() as u32 + 8).to_be_bytes().to_vec();
        atom.extend_from_slice(kind);
        atom.extend(data);
        atom
    }

    fn numbers(numbers: &[u32]) -> Vec<u8> {
        numbers.iter().flat_map(|n| n.to_be_bytes()).collect()
    }

    fn track(kind: &[u8; 4], scale: u32, tables: &[&[u8]]) -> Vec<u8> {
        let hdlr = atom(b"hdlr", &[&numbers(&[0, 0]), kind, &[0; 12]]);
        let mdhd = atom(b"mdhd", &[&numbers(&[0, 0, 0, scale, 1000, 0])]);
        let minf = atom(b"minf", &[&atom(b"stbl", tables)]);
        atom(b"trak", &[&atom(b"mdia", &[&mdhd, &hdlr, &minf])])
    }

    /// Four frames a second in chunks of four, a keyframe every other second,
    /// each second's sound in front of the second after it.
    fn sample_movie() -> Vec<u8> {
        let mvhd = atom(b"mvhd", &[&numbers(&[0, 0, 0, 1000, 8000]), &[0; 80]]);
        let video = track(
            b"vide",
            100,
            &[
                &atom(b"stts", &[&numbers(&[0, 1, 32, 25])]),
                &atom(b"stss", &[&numbers(&[0, 4, 1, 9, 17, 25])]),
                &atom(b"stsc", &[&numbers(&[0, 1, 1, 4, 1])]),
                &atom(b"stsz", &[&numbers(&[0, 0, 32]), &numbers(&[10; 32])]),
                &atom(
                    b"stco",
                    &[&numbers(&[0, 8, 1100, 1200, 1300, 1400, 1500, 1600, 1700, 1800])],
                ),
            ],
        );
        let sound = track(
            b"soun",
            1,
            &[
                &atom(b"stts", &[&numbers(&[0, 1, 8, 1])]),
                &atom(b"stsc", &[&numbers(&[0, 1, 1, 1, 1])]),
                &atom(b"stsz", &[&numbers(&[0, 60, 8])]),
                &atom(
                    b"co64",
                    &[&numbers(&[
                        0, 8, 0, 1040, 0, 1140, 0, 1240, 0, 1340, 0, 1440, 0, 1540, 0, 1640, 0,
                        1740,
                    ])],
                ),
            ],
        );
        [mvhd, video, sound].concat()
    }

    #[test]
    fn follows_the_sample_tables() {
        let found = movie(&sample_movie()).unwrap();
        assert_eq!(found.duration, Some(8.0));
        assert_eq!(found.frame_rate, Some(4.0));
        // The sound for second 2 is at 1240, in front of the picture at 1300.
        let places: Vec<_> = found.points.iter().map(|p| (p.time, p.pos)).collect();
        assert_eq!(
            places,
            [(0.0, 1040), (2.0, 1240), (4.0, 1440), (6.0, 1640)]
        );
    }

    /// What is left of a film after its beginning was cut off without encoding it
    /// anew: it begins with the keyframe before that, which is not shown.
    #[test]
    fn knows_what_was_cut_off() {
        let mvhd = atom(b"mvhd", &[&numbers(&[0, 0, 0, 1000, 5000]), &[0; 80]]);
        // The first two seconds and a half are hidden, and one picture that is
        // decoded before it is shown.
        let edits = atom(b"elst", &[&numbers(&[0, 1, 5000, 275, 1 << 16])]);
        let tables = [
            atom(b"stts", &[&numbers(&[0, 1, 32, 25])]),
            // The last keyframe has to wait for more of them.
            atom(b"ctts", &[&numbers(&[0, 3, 24, 25, 1, 75, 7, 25])]),
            atom(b"stss", &[&numbers(&[0, 4, 1, 9, 17, 25])]),
            atom(b"stsc", &[&numbers(&[0, 1, 1, 4, 1])]),
            atom(b"stsz", &[&numbers(&[0, 0, 32]), &numbers(&[10; 32])]),
            atom(b"stco", &[&numbers(&[0, 8, 1100, 1200, 1300, 1400, 1500, 1600, 1700, 1800])]),
        ];
        let hdlr = atom(b"hdlr", &[&numbers(&[0, 0]), b"vide", &[0; 12]]);
        let mdhd = atom(b"mdhd", &[&numbers(&[0, 0, 0, 100, 800, 0])]);
        let minf = atom(b"minf", &[&atom(b"stbl", &[&tables.concat()])]);
        let mdia = atom(b"mdia", &[&mdhd, &hdlr, &minf]);
        let trak = atom(b"trak", &[&atom(b"edts", &[&edits]), &mdia]);
        let found = movie(&[mvhd, trak].concat()).unwrap();
        let places: Vec<_> = found.points.iter().map(|p| (p.time, p.pos)).collect();
        assert_eq!(places, [(0.0, 1300), (1.5, 1500), (4.0, 1700)]);
    }

    /// A track of `kind` whose samples are `code`, with `entry` in it.
    fn told(kind: &[u8; 4], number: u32, code: &[u8; 4], entry: &[&[u8]], more: &[&[u8]]) -> Vec<u8> {
        let tkhd = atom(b"tkhd", &[&numbers(&[0, 0, 0, number])]);
        // Japanese: `jpn` in letters of five bits.
        let mdhd = atom(b"mdhd", &[&numbers(&[0, 0, 0, 1000, 1000, 0x2a0e_0000])]);
        let hdlr = atom(b"hdlr", &[&numbers(&[0, 0]), kind, &[0; 12]]);
        let stsd = atom(b"stsd", &[&numbers(&[0, 1]), &atom(code, entry)]);
        let minf = atom(b"minf", &[&atom(b"stbl", &[&stsd])]);
        let mdia = atom(b"mdia", &[&mdhd, &hdlr, &minf]);
        atom(b"trak", &[&tkhd, &mdia, &more.concat()])
    }

    /// Tracks of every kind, as MP4 and QuickTime describe them.
    fn told_movie() -> Vec<u8> {
        let size = [&[0; 24][..], &[0x0f, 0, 0x08, 0x70], &[0; 50]].concat();
        let mut setup = [0; 23];
        setup[17] = 0xfa;
        let colour = atom(b"colr", &[b"nclx", &[0, 9, 0, 16, 0, 9, 0x80]]);
        let chapters = atom(b"tref", &[&atom(b"chap", &[&numbers(&[5])])]);
        let sound = |channels: u8| [&[0; 16][..], &[0, channels], &[0; 6], &[0xbb, 0x80, 0, 0]].concat();
        // An object of type 0x69 with lengths in one byte and in four.
        let esds = atom(b"esds", &[&[0, 0, 0, 0, 3, 25, 0, 1, 0, 4, 0x80, 0x80, 0x80, 17, 0x69]]);
        let name = atom(b"udta", &[&atom(b"name", &["导演评论".as_bytes()])]);
        let long = [
            &[0, 0, 0, 0, 0, 0, 0, 1, 0, 2][..],
            &[0; 22],
            &96_000f64.to_bits().to_be_bytes(),
            &8u32.to_be_bytes(),
            &[0; 20],
        ]
        .concat();
        [
            told(b"vide", 1, b"hvc1", &[&size, &atom(b"hvcC", &[&setup]), &colour], &[&chapters]),
            told(b"soun", 2, b"mp4a", &[&sound(2), &esds], &[&name]),
            told(b"soun", 3, b"dtsc", &[&sound(6)], &[]),
            told(b"soun", 4, b"lpcm", &[&long], &[]),
            told(b"text", 5, b"text", &[], &[]),
            told(b"sbtl", 6, b"tx3g", &[&[0, 0, 0, 0, 0, 0, 0, 1, 0xc0, 0, 0, 0]], &[]),
            told(b"tmcd", 7, b"tmcd", &[], &[]),
        ]
        .concat()
    }

    #[test]
    fn tells_what_the_tracks_are() {
        let tracks = movie(&told_movie()).unwrap().tracks;
        let told: Vec<_> = tracks.iter().map(|track| (track.format.as_str(), &track.kind)).collect();
        let picture = Picture { width: 3840, height: 2160, bits: Some(10), transfer: Some(16) };
        let sound = |channels, sample_rate, packet| Kind::Sound(Sound { channels, sample_rate, packet });
        // They have no samples to tell by.
        let packet = |samples: f64| Some(Duration::from_secs_f64(samples / 48_000.0));
        let texts = Subtitle {
            forced: true,
            ..Subtitle::new(6, Coding::Timed)
        };
        assert_eq!(
            told,
            [
                ("H.265", &Kind::Picture(picture)),
                ("MP3", &sound(2, 48_000, packet(1152.0))),
                ("DTS", &sound(6, 48_000, packet(512.0))),
                ("PCM", &sound(8, 96_000, None)),
                ("Timed Text", &Kind::Subtitle(texts)),
            ]
        );
        assert_eq!(tracks[1].title.as_deref(), Some("导演评论"));
        assert!(tracks.iter().all(|track| track.language.as_deref() == Some("ja")));
    }

    #[test]
    fn tells_how_long_a_packet_of_sound_plays() {
        let ms = |format, samples: [u32; 2], in_a_chunk: u32| {
            let tables = [
                atom(b"stts", &[&numbers(&[0, 2, samples[0], samples[1], 1, 7])]),
                atom(b"stsc", &[&numbers(&[0, 2, 1, in_a_chunk, 1, 9, 2, 1])]),
                atom(b"stsz", &[&numbers(&[0, 4, samples[0] + 1])]),
                atom(b"stco", &[&numbers(&[0, 1, 100])]),
            ];
            let trak = track(b"soun", 44_100, &[&tables.concat()]);
            let packet = Track::read(&trak[8..], 1000.0).unwrap().packet(format);
            packet.map(|time| time.as_millis())
        };
        assert_eq!(ms("MP3", [3000, 1152], 5), Some(26));
        // Every value is a sample: as many as there are in a chunk, up to 8192.
        assert_eq!(ms("PCM", [100_000, 1], 4096), Some(92));
        assert_eq!(ms("PCM", [100_000, 1], 44_100), Some(185));
        assert_eq!(ms("AAC", [3, 0], 5), None);
    }

    /// Subtitles of which each lies in a chunk of its own, with gaps between.
    fn said_track() -> Vec<u8> {
        let tkhd = atom(b"tkhd", &[&numbers(&[0, 0, 0, 3])]);
        // Nothing for two seconds of the movie, then from half a second on.
        let edits = atom(b"elst", &[&numbers(&[0, 2, 2000, u32::MAX, 1 << 16, 8000, 50, 1 << 16])]);
        let tables = [
            atom(b"stsd", &[&numbers(&[0, 1]), &atom(b"tx3g", &[&[0; 12]])]),
            atom(b"stts", &[&numbers(&[0, 3, 1, 150, 2, 200, 1, 30])]),
            atom(b"stsc", &[&numbers(&[0, 1, 1, 1, 1])]),
            atom(b"stsz", &[&numbers(&[0, 0, 4, 2, 12, 2, 7])]),
            atom(b"stco", &[&numbers(&[0, 4, 100, 5000, 9000, 9500])]),
        ];
        let hdlr = atom(b"hdlr", &[&numbers(&[0, 0]), b"sbtl", &[0; 12]]);
        let mdhd = atom(b"mdhd", &[&numbers(&[0, 0, 0, 100, 580, 0])]);
        let minf = atom(b"minf", &[&atom(b"stbl", &[&tables.concat()])]);
        let mdia = atom(b"mdia", &[&mdhd, &hdlr, &minf]);
        atom(b"trak", &[&tkhd, &atom(b"edts", &[&edits]), &mdia])
    }

    #[test]
    fn lists_the_texts_of_subtitles() {
        let mvhd = atom(b"mvhd", &[&numbers(&[0, 0, 0, 1000, 8000]), &[0; 80]]);
        let tracks = movie(&[mvhd, said_track()].concat()).unwrap().tracks;
        let Kind::Subtitle(texts) = &tracks[0].kind else {
            panic!("{tracks:?}");
        };
        let listed: Vec<_> = texts.listed.iter().map(|text| (text.time, text.end, text.place)).collect();
        // Those that say nothing are left out.
        let place = |pos, len| Place::Bytes { pos, len };
        assert_eq!(listed, [(3.0, Some(5.0), place(5000, 12)), (7.0, Some(7.3), place(9500, 7))]);
    }

    #[test]
    fn does_not_believe_in_billions_of_texts() {
        let many = u32::MAX;
        let tables = [
            atom(b"stts", &[&numbers(&[0, 1, many, 1])]),
            atom(b"stsc", &[&numbers(&[0, 1, 1, many, 1])]),
            atom(b"stsz", &[&numbers(&[0, 30, many])]),
            atom(b"stco", &[&numbers(&[0, 1, 100])]),
        ];
        let trak = track(b"sbtl", 1000, &[&tables.concat()]);
        // `atom` gives it a header.
        assert_eq!(Track::read(&trak[8..], 1000.0).unwrap().texts().len(), MOST_TEXTS);
    }

    #[test]
    fn does_not_trip_over_damage() {
        let whole = [sample_movie(), told_movie(), said_track()].concat();
        for len in (0..whole.len()).step_by(7) {
            let _ = movie(&whole[..len]);
        }
        let mut dice = 1u64;
        for _ in 0..4000 {
            let mut damaged = whole.clone();
            for _ in 0..4 {
                dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let at = (dice >> 33) as usize % damaged.len();
                damaged[at] = (dice >> 20) as u8;
            }
            let _ = movie(&damaged);
        }
    }

    #[test]
    fn reads_a_segment_index() {
        let mut sidx = numbers(&[0, 1, 1000, 0, 50, 3]);
        for size in [700, 800, 900] {
            sidx.extend(numbers(&[size, 4000, 0x9000_0000]));
        }
        let (points, duration) = segment_index(&sidx, 200).unwrap();
        let places: Vec<_> = points.iter().map(|p| (p.time, p.pos)).collect();
        assert_eq!(places, [(0.0, 250), (4.0, 950), (8.0, 1750)]);
        assert_eq!(duration, 12.0);
    }
}
