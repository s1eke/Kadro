//! The index of Matroska and WebM files (RFC 9559).

use super::{Cursor, Found, LARGEST, Point, Source};
use crate::Result;

const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114d_9b74;
const SEEK: u32 = 0x4dbb;
const SEEK_ID: u32 = 0x53ab;
const SEEK_POSITION: u32 = 0x53ac;
const INFO: u32 = 0x1549_a966;
const TIMESTAMP_SCALE: u32 = 0x2a_d7b1;
const DURATION: u32 = 0x4489;
const TRACKS: u32 = 0x1654_ae6b;
const TRACK: u32 = 0xae;
const TRACK_NUMBER: u32 = 0xd7;
const TRACK_TYPE: u32 = 0x83;
const DEFAULT_DURATION: u32 = 0x23_e383;
const CUES: u32 = 0x1c53_bb6b;
const CUE_POINT: u32 = 0xbb;
const CUE_TIME: u32 = 0xb3;
const CUE_POSITIONS: u32 = 0xb7;
const CUE_TRACK: u32 = 0xf7;
const CUE_CLUSTER: u32 = 0xf1;
const CLUSTER: u32 = 0x1f43_b675;

/// An element's header: its id, how long the header is, and how long what is
/// in it, when that is known.
struct Head {
    id: u32,
    header: u64,
    len: Option<u64>,
}

impl Head {
    fn read(data: &[u8]) -> Option<Self> {
        let first = *data.first()?;
        let id_len = first.leading_zeros() as usize + 1;
        if id_len > 4 {
            return None;
        }
        let mut cursor = Cursor(data);
        let id = cursor.number(id_len)? as u32;
        let first = *cursor.0.first()?;
        let len_len = first.leading_zeros() as usize + 1;
        if len_len > 8 {
            return None;
        }
        // The first bit set only says how long the number is.
        let mask = (1u64 << (7 * len_len)) - 1;
        let len = cursor.number(len_len)? & mask;
        Some(Head {
            id,
            header: (id_len + len_len) as u64,
            // All ones: not known, as in a live recording.
            len: (len != mask).then_some(len),
        })
    }
}

pub async fn read(source: &Source<'_>) -> Result<Option<Found>> {
    let element = async |pos: u64| -> Result<Option<Head>> {
        if pos >= source.size() {
            return Ok(None);
        }
        Ok(Head::read(&source.bytes(pos, 12).await?))
    };
    let Some(ebml) = element(0).await? else {
        return Ok(None);
    };
    let start = ebml.header + ebml.len.unwrap_or_default();
    let Some(segment) = element(start).await?.filter(|head| head.id == SEGMENT) else {
        return Ok(None);
    };
    // Places in the file are counted from here.
    let base = start + segment.header;

    let mut info = Info::default();
    let mut cues = None;
    let mut cues_at = None;
    let mut pos = base;
    // What comes before the pictures.
    while let Some(head) = element(pos).await? {
        let Some(len) = head.len.filter(|_| head.id != CLUSTER) else {
            break;
        };
        let data = pos + head.header;
        match head.id {
            SEEK_HEAD if len <= LARGEST => {
                let list = source.bytes(data, len).await?;
                cues_at = cues_at.or(find_cues(&list));
            }
            INFO if len <= LARGEST => info.read_info(&source.bytes(data, len).await?),
            TRACKS if len <= LARGEST => info.read_tracks(&source.bytes(data, len).await?),
            CUES if len <= LARGEST => cues = Some(source.bytes(data, len).await?),
            _ => {}
        }
        pos = data + len;
    }
    if cues.is_none()
        && let Some(at) = cues_at
        && let Some(head) = element(base.saturating_add(at)).await?
        && head.id == CUES
        && let Some(len) = head.len.filter(|len| *len <= LARGEST)
    {
        cues = Some(source.bytes(base + at + head.header, len).await?);
    }
    let points = cues.map_or_else(Vec::new, |cues| info.points(&cues, base));
    Ok(Some(Found {
        duration: info.duration.map(|length| length * info.tick()),
        frame_rate: info.frame_rate,
        points,
    }))
}

/// How long the film is, in seconds.
pub async fn length(source: &Source<'_>) -> Result<Option<f64>> {
    let mut pos = 0;
    // The file's own header, the segment, and what may stand before `Info`.
    for _ in 0..16 {
        let Some(head) = Head::read(&source.bytes(pos, 12).await?) else {
            break;
        };
        let data = pos + head.header;
        match (head.id, head.len) {
            (SEGMENT, _) => pos = data,
            (INFO, Some(len)) if len <= LARGEST => {
                let mut info = Info::default();
                info.read_info(&source.bytes(data, len).await?);
                return Ok(info.duration.map(|length| length * info.tick()));
            }
            (CLUSTER, _) | (_, None) => break,
            (_, Some(len)) => pos = data.saturating_add(len),
        }
    }
    Ok(None)
}

/// The elements in an element, with what is in them.
fn elements(data: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut data = data;
    std::iter::from_fn(move || {
        let head = Head::read(data)?;
        let start = head.header as usize;
        let end = start.checked_add(usize::try_from(head.len?).ok()?)?;
        let this = data.get(start..end)?;
        data = &data[end..];
        Some((head.id, this))
    })
}

fn number(data: &[u8]) -> u64 {
    data.iter()
        .take(8)
        .fold(0, |n, byte| n << 8 | u64::from(*byte))
}

/// Where the list of important places says the cues are.
fn find_cues(list: &[u8]) -> Option<u64> {
    elements(list)
        .filter(|(id, _)| *id == SEEK)
        .find_map(|(_, seek)| {
            let find = |wanted| elements(seek).find(|(id, _)| *id == wanted).map(|e| e.1);
            (number(find(SEEK_ID)?) == u64::from(CUES)).then(|| find(SEEK_POSITION).map(number))?
        })
}

#[derive(Default)]
struct Info {
    /// Nanoseconds in a tick, when not a million.
    scale: Option<u64>,
    /// In ticks.
    duration: Option<f64>,
    video: Option<u64>,
    frame_rate: Option<f64>,
}

impl Info {
    /// Seconds in a tick.
    fn tick(&self) -> f64 {
        self.scale.unwrap_or(1_000_000) as f64 / 1e9
    }

    fn read_info(&mut self, data: &[u8]) {
        for (id, data) in elements(data) {
            match id {
                TIMESTAMP_SCALE => self.scale = Some(number(data)).filter(|scale| *scale > 0),
                DURATION => {
                    self.duration = match data.len() {
                        4 => Some(f64::from(f32::from_bits(number(data) as u32))),
                        8 => Some(f64::from_bits(number(data))),
                        _ => None,
                    }
                }
                _ => {}
            }
        }
    }

    fn read_tracks(&mut self, data: &[u8]) {
        for (_, track) in elements(data).filter(|(id, _)| *id == TRACK) {
            let find = |wanted| elements(track).find(|(id, _)| *id == wanted);
            let find = |wanted| find(wanted).map(|(_, data)| number(data));
            if find(TRACK_TYPE) == Some(1) && self.video.is_none() {
                self.video = find(TRACK_NUMBER);
                self.frame_rate = find(DEFAULT_DURATION)
                    .filter(|nanoseconds| *nanoseconds > 0)
                    .map(|nanoseconds| 1e9 / nanoseconds as f64);
            }
        }
    }

    fn points(&self, cues: &[u8], base: u64) -> Vec<Point> {
        let mut points = Vec::new();
        for (_, cue) in elements(cues).filter(|(id, _)| *id == CUE_POINT) {
            let time = elements(cue).find(|(id, _)| *id == CUE_TIME);
            let Some((_, time)) = time else { continue };
            for (_, place) in elements(cue).filter(|(id, _)| *id == CUE_POSITIONS) {
                let find = |wanted| elements(place).find(|(id, _)| *id == wanted);
                let find = |wanted| find(wanted).map(|(_, data)| number(data));
                // Subtitles have cues of their own.
                if self.video.is_some() && find(CUE_TRACK) != self.video {
                    continue;
                }
                if let Some(cluster) = find(CUE_CLUSTER) {
                    points.push(Point {
                        time: number(time) as f64 * self.tick(),
                        pos: base.saturating_add(cluster),
                    });
                    break;
                }
            }
        }
        points
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(id: u32, data: &[u8]) -> Vec<u8> {
        let id: Vec<u8> = id.to_be_bytes().into_iter().skip_while(|b| *b == 0).collect();
        // Lengths in eight bytes, as `mkvmerge` leaves room for.
        let len = (data.len() as u64 | 1 << 56).to_be_bytes();
        [&id[..], &len, data].concat()
    }

    fn cue(time: u16, track: u8, cluster: u32) -> Vec<u8> {
        let place = [
            element(CUE_TRACK, &[track]),
            element(CUE_CLUSTER, &cluster.to_be_bytes()),
        ]
        .concat();
        let parts = [
            element(CUE_TIME, &time.to_be_bytes()),
            element(CUE_POSITIONS, &place),
        ];
        element(CUE_POINT, &parts.concat())
    }

    fn info() -> Info {
        let mut info = Info::default();
        info.read_info(
            &[
                element(TIMESTAMP_SCALE, &1_000_000u32.to_be_bytes()),
                element(DURATION, &90_000f64.to_bits().to_be_bytes()),
            ]
            .concat(),
        );
        let track = |number: u8, kind: u8, frame: u32| {
            let parts = [
                element(TRACK_NUMBER, &[number]),
                element(TRACK_TYPE, &[kind]),
                element(DEFAULT_DURATION, &frame.to_be_bytes()),
            ];
            element(TRACK, &parts.concat())
        };
        info.read_tracks(&[track(1, 2, 0), track(2, 1, 40_000_000)].concat());
        info
    }

    #[test]
    fn reads_times_tracks_and_cues() {
        let info = info();
        assert_eq!(info.duration, Some(90_000.0));
        assert_eq!(info.video, Some(2));
        assert_eq!(info.frame_rate, Some(25.0));
        let cues = [cue(0, 2, 500), cue(1000, 3, 600), cue(5000, 2, 9000)].concat();
        let points = info.points(&cues, 50);
        let places: Vec<_> = points.iter().map(|p| (p.time, p.pos)).collect();
        assert_eq!(places, [(0.0, 550), (5.0, 9050)]);
    }

    #[test]
    fn finds_the_cues_in_the_list_of_places() {
        let seek = |id: u32, at: u16| {
            let parts = [
                element(SEEK_ID, &id.to_be_bytes()),
                element(SEEK_POSITION, &at.to_be_bytes()),
            ];
            element(SEEK, &parts.concat())
        };
        let list = [seek(INFO, 100), seek(CUES, 4321)].concat();
        assert_eq!(find_cues(&list), Some(4321));
        assert_eq!(find_cues(&seek(INFO, 100)), None);
    }

    #[test]
    fn does_not_trip_over_damage() {
        let cues = [cue(0, 2, 500), cue(5000, 2, 9000)].concat();
        for len in 0..cues.len() {
            info().points(&cues[..len], 0);
        }
        assert!(Head::read(&[]).is_none());
        assert!(Head::read(&[0]).is_none());
        assert!(Head::read(&[0x81, 0]).is_none());
        // A length that is not known.
        assert_eq!(Head::read(&[0xae, 0xff]).unwrap().len, None);
    }
}
