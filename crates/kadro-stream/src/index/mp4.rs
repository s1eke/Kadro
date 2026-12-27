//! The index of MP4 and QuickTime files (ISO/IEC 14496-12).

use super::{Cursor, Found, LARGEST, Point, Source};
use crate::Result;

/// Boxes at the top of a file. More than a few means fragments.
const MOST_BOXES: usize = 64;

pub async fn read(source: &Source<'_>) -> Result<Option<Found>> {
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
                        frame_rate: known.frame_rate,
                        points,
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
pub async fn length(source: &Source<'_>) -> Result<Option<f64>> {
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
    let duration = find(moov, &[b"mvhd"]).and_then(header_times);
    let duration = duration.map(|(scale, length)| length as f64 / f64::from(scale));
    let mut video = None;
    let mut others = Vec::new();
    for (kind, trak) in boxes(moov) {
        if &kind != b"trak" {
            continue;
        }
        let handler = find(trak, &[b"mdia", b"hdlr"]).and_then(|h| h.get(8..12));
        match handler {
            Some(b"vide") if video.is_none() => video = Track::read(trak),
            Some(b"soun") => others.extend(Track::read(trak)),
            _ => {}
        }
    }
    let Some(video) = video else {
        return Some(Found {
            duration,
            ..Found::default()
        });
    };
    let mut points = video.keyframes();
    for track in &others {
        track.include(&mut points);
    }
    Some(Found {
        duration,
        frame_rate: video.frame_rate(),
        points,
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
    /// Runs of samples of the same duration: how many, how long.
    durations: Vec<(u32, u32)>,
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
    fn read(trak: &'a [u8]) -> Option<Self> {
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
            durations: pairs(b"stts", 8)?,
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

    /// Calls `f` with each sample's number, time and place, until it returns
    /// `false`.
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
                if !f(number + 1, time as f64 / self.scale, pos) {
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

    fn keyframes(&self) -> Vec<Point> {
        let mut points = Vec::new();
        match &self.keyframes {
            Some(numbers) => {
                let mut wanted = numbers.iter().copied().peekable();
                self.each(|number, time, pos| {
                    if wanted.next_if_eq(&number).is_some() {
                        points.push(Point { time, pos });
                    }
                    wanted.peek().is_some()
                });
            }
            None => {
                // Every frame is one: a point a second is plenty.
                let mut next = 0.0;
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

    fn frame_rate(&self) -> Option<f64> {
        // What most frames take: the last one is often odd.
        let (_, duration) = self.durations.iter().max_by_key(|(count, _)| *count)?;
        (*duration > 0).then(|| self.scale / f64::from(*duration))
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

    #[test]
    fn does_not_trip_over_damage() {
        let whole = sample_movie();
        for len in (0..whole.len()).step_by(7) {
            let _ = movie(&whole[..len]);
        }
        let mut dice = 1u64;
        for _ in 0..2000 {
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
