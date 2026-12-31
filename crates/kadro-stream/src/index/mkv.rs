//! The index of Matroska and WebM files (RFC 9559).

pub(crate) mod blocks;
pub(super) mod keys;

use std::{collections::HashMap, time::Duration};

use self::{
    blocks::{Blocks, Packing},
    keys::Keys,
};
use super::{
    Cursor, Found, LARGEST, Point, Source,
    texts::{Coding, Listed, Place, Subtitle},
    tracks::{self, Kind, Picture, Sound, Track},
};
use crate::Result;

pub(crate) const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114d_9b74;
const SEEK: u32 = 0x4dbb;
const SEEK_ID: u32 = 0x53ab;
const SEEK_POSITION: u32 = 0x53ac;
const INFO: u32 = 0x1549_a966;
const TIMESTAMP_SCALE: u32 = 0x2a_d7b1;
const DURATION: u32 = 0x4489;
const TRACKS: u32 = 0x1654_ae6b;
pub(crate) const TRACK: u32 = 0xae;
pub(crate) const TRACK_NUMBER: u32 = 0xd7;
pub(crate) const TRACK_TYPE: u32 = 0x83;
const FORCED: u32 = 0x55aa;
pub(crate) const DEFAULT_DURATION: u32 = 0x23_e383;
const NAME: u32 = 0x536e;
pub(crate) const LANGUAGE: u32 = 0x22_b59c;
const LANGUAGE_BCP47: u32 = 0x22_b59d;
pub(crate) const CODEC_ID: u32 = 0x86;
pub(crate) const CODEC_PRIVATE: u32 = 0x63a2;
const VIDEO: u32 = 0xe0;
const WIDTH: u32 = 0xb0;
const HEIGHT: u32 = 0xba;
const COLOUR: u32 = 0x55b0;
const BITS: u32 = 0x55b2;
const TRANSFER: u32 = 0x55ba;
pub(crate) const AUDIO: u32 = 0xe1;
const SAMPLE_RATE: u32 = 0xb5;
const CHANNELS: u32 = 0x9f;
pub(crate) const ENCODINGS: u32 = 0x6d80;
const ENCODING: u32 = 0x6240;
const SCOPE: u32 = 0x5032;
const COMPRESSION: u32 = 0x5034;
const ALGORITHM: u32 = 0x4254;
const SETTINGS: u32 = 0x4255;
const CUES: u32 = 0x1c53_bb6b;
const CUE_POINT: u32 = 0xbb;
const CUE_TIME: u32 = 0xb3;
const CUE_POSITIONS: u32 = 0xb7;
const CUE_TRACK: u32 = 0xf7;
const CUE_CLUSTER: u32 = 0xf1;
const CUE_WITHIN: u32 = 0xf0;
const CUE_DURATION: u32 = 0xb2;
pub(crate) const CLUSTER: u32 = 0x1f43_b675;
pub(crate) const TIMESTAMP: u32 = 0xe7;
pub(crate) const SIMPLE_BLOCK: u32 = 0xa3;
pub(crate) const BLOCK_GROUP: u32 = 0xa0;
pub(crate) const BLOCK: u32 = 0xa1;
pub(crate) const BLOCK_DURATION: u32 = 0x9b;

/// An element's header: its id, how long the header is, and how long what is
/// in it, when that is known.
pub(crate) struct Head {
    pub id: u32,
    pub header: u64,
    pub len: Option<u64>,
}

impl Head {
    pub fn read(data: &[u8]) -> Option<Self> {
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

pub async fn read(source: &Source) -> Result<Option<Found>> {
    Ok(match Beginning::read(source).await? {
        Some(beginning) => Some(beginning.found(source).await?),
        None => None,
    })
}

/// What it says before its pictures, if its index comes after them.
pub async fn before_index(source: &Source) -> Result<Option<Found>> {
    let beginning = Beginning::read(source).await?;
    Ok(beginning.filter(|beginning| beginning.cues.is_none()).map(Beginning::told))
}

/// What a file says before its pictures.
pub(crate) struct Beginning {
    info: Info,
    /// What it says of the film, and the entries of its tracks, as they are.
    pub about: Vec<u8>,
    pub tracks: Vec<u8>,
    /// Its cues, if they are there, or where they are.
    cues: Option<Vec<u8>>,
    cues_at: Option<u64>,
    /// Places in the file are counted from here.
    base: u64,
    /// The first cluster, as a rule.
    pub first: u64,
}

/// The head of the element at a place in a file.
pub(crate) async fn head_at(source: &Source, pos: u64) -> Result<Option<Head>> {
    if pos >= source.size() {
        return Ok(None);
    }
    Ok(Head::read(&source.bytes(pos, 12).await?))
}

impl Beginning {
    pub async fn read(source: &Source) -> Result<Option<Self>> {
        Beginning::read_until(source, |_| false).await
    }

    /// The same, or less of it: up to where that is `enough`.
    pub async fn read_until(source: &Source, enough: impl Fn(&Self) -> bool) -> Result<Option<Self>> {
        let Some(ebml) = head_at(source, 0).await? else {
            return Ok(None);
        };
        let start = ebml.header + ebml.len.unwrap_or_default();
        let Some(segment) = head_at(source, start).await?.filter(|head| head.id == SEGMENT) else {
            return Ok(None);
        };
        let base = start + segment.header;
        let mut this = Beginning {
            info: Info::default(),
            about: Vec::new(),
            tracks: Vec::new(),
            cues: None,
            cues_at: None,
            base,
            first: base,
        };
        while !enough(&this)
            && let Some(head) = head_at(source, this.first).await?
        {
            let Some(len) = head.len.filter(|_| head.id != CLUSTER) else {
                break;
            };
            let data = this.first + head.header;
            match head.id {
                SEEK_HEAD if len <= LARGEST => {
                    let list = source.bytes(data, len).await?;
                    this.cues_at = this.cues_at.or(find_cues(&list));
                }
                INFO if len <= LARGEST => {
                    this.about = source.bytes(data, len).await?;
                    this.info.read_info(&this.about);
                }
                TRACKS if len <= LARGEST => {
                    this.tracks = source.bytes(data, len).await?;
                    this.info.read_tracks(&this.tracks);
                }
                CUES if len <= LARGEST => this.cues = Some(source.bytes(data, len).await?),
                _ => {}
            }
            this.first = data.saturating_add(len);
        }
        Ok(Some(this))
    }

    /// Nanoseconds in a tick.
    pub fn scale(&self) -> u64 {
        self.info.scale.unwrap_or(1_000_000)
    }

    /// The entries of its tracks.
    pub fn entries(&self) -> impl Iterator<Item = &[u8]> {
        elements(&self.tracks).filter(|(id, _)| *id == TRACK).map(|(_, entry)| entry)
    }

    /// Whether it has an index, or says where that is.
    pub fn has_index(&self) -> bool {
        self.cues.is_some() || self.cues_at.is_some()
    }

    /// Whether its index can be read right away. It may have none, or one that comes after
    /// all the rest.
    pub fn is_listed(&self, source: &Source) -> bool {
        let soon = |at| source.comes_soon(self.base.saturating_add(at));
        self.cues.is_some() || self.cues_at.is_some_and(soon)
    }

    /// How many seconds it says that it plays.
    pub fn duration(&self) -> Option<f64> {
        self.info.seconds()
    }

    /// All it says, with its index.
    pub async fn found(mut self, source: &Source) -> Result<Found> {
        if self.cues.is_none()
            && let Some(at) = self.cues_at
            && let Some(head) = head_at(source, self.base.saturating_add(at)).await?
            && head.id == CUES
            && let Some(len) = head.len.filter(|len| *len <= LARGEST)
        {
            self.cues = Some(source.bytes(self.base + at + head.header, len).await?);
        }
        Ok(self.told())
    }

    /// What is known by now.
    pub fn told(self) -> Found {
        let Beginning { mut info, cues, base, first, .. } = self;
        // Going through the file begins at the first cluster.
        let cues = cues.unwrap_or_default();
        info.place_texts(&cues, base, first);
        let points = info.points(&cues, base);
        Found {
            duration: info.seconds(),
            frame_rate: info.frame_rate,
            points,
            tracks: info.tracks,
            keys: info.keys,
        }
    }
}

/// How long the film is, in seconds.
pub async fn length(source: &Source) -> Result<Option<f64>> {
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
                return Ok(info.seconds());
            }
            (CLUSTER, _) | (_, None) => break,
            (_, Some(len)) => pos = data.saturating_add(len),
        }
    }
    Ok(None)
}

/// The elements in an element, with what is in them.
pub(crate) fn elements(data: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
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

/// What is in the element `wanted` of those in `data`.
pub(crate) fn find(data: &[u8], wanted: u32) -> Option<&[u8]> {
    elements(data).find(|(id, _)| *id == wanted).map(|(_, data)| data)
}

pub(crate) fn number(data: &[u8]) -> u64 {
    data.iter().take(8).fold(0, |n, byte| n << 8 | u64::from(*byte))
}

fn float(data: &[u8]) -> Option<f64> {
    match data.len() {
        4 => Some(f64::from(f32::from_bits(number(data) as u32))),
        8 => Some(f64::from_bits(number(data))),
        _ => None,
    }
}

pub(crate) fn text(data: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(data);
    let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    (!text.is_empty()).then(|| text.to_owned())
}

/// Where the list of important places says the cues are.
fn find_cues(list: &[u8]) -> Option<u64> {
    elements(list).filter(|(id, _)| *id == SEEK).find_map(|(_, seek)| {
        let cues = number(find(seek, SEEK_ID)?) == u64::from(CUES);
        cues.then(|| find(seek, SEEK_POSITION).map(number))?
    })
}

#[derive(Default)]
struct Info {
    /// Nanoseconds in a tick, when not a million.
    scale: Option<u64>,
    /// In ticks.
    duration: Option<f64>,
    /// Those of the first track of pictures.
    keys: Option<Keys>,
    frame_rate: Option<f64>,
    tracks: Vec<Track>,
}

impl Info {
    /// Seconds in a tick.
    fn tick(&self) -> f64 {
        self.scale.unwrap_or(1_000_000) as f64 / 1e9
    }

    /// How long the film is.
    fn seconds(&self) -> Option<f64> {
        self.duration.map(|ticks| ticks * self.tick())
    }

    fn read_info(&mut self, data: &[u8]) {
        for (id, data) in elements(data) {
            match id {
                TIMESTAMP_SCALE => self.scale = Some(number(data)).filter(|scale| *scale > 0),
                // It is zero where nobody came back to say it.
                DURATION => self.duration = float(data).filter(|ticks| ticks.is_finite() && *ticks > 0.0),
                _ => {}
            }
        }
    }

    fn read_tracks(&mut self, data: &[u8]) {
        for (_, entry) in elements(data).filter(|(id, _)| *id == TRACK) {
            let find = |wanted| find(entry, wanted).map(number);
            if find(TRACK_TYPE) == Some(1)
                && self.keys.is_none()
                && let Some(track) = find(TRACK_NUMBER)
            {
                self.keys = Some(Keys { entry: entry.to_vec(), track, ..Keys::default() });
                self.frame_rate = find(DEFAULT_DURATION)
                    .filter(|nanoseconds| *nanoseconds > 0)
                    .map(|nanoseconds| 1e9 / nanoseconds as f64);
            }
            self.tracks.extend(track(entry));
        }
    }

    fn points(&mut self, cues: &[u8], base: u64) -> Vec<Point> {
        let tick = self.tick();
        let mut keys = self.keys.as_mut();
        if let Some(keys) = &mut keys {
            keys.tick = tick;
        }
        let mut points = Vec::new();
        for (_, cue) in elements(cues).filter(|(id, _)| *id == CUE_POINT) {
            let Some(time) = find(cue, CUE_TIME) else {
                continue;
            };
            for (_, place) in elements(cue).filter(|(id, _)| *id == CUE_POSITIONS) {
                let find = |wanted| find(place, wanted).map(number);
                // Subtitles have cues of their own.
                if keys.as_ref().is_some_and(|keys| find(CUE_TRACK) != Some(keys.track)) {
                    continue;
                }
                if let Some(cluster) = find(CUE_CLUSTER) {
                    let pos = base.saturating_add(cluster);
                    if let Some((keys, within)) = keys.as_mut().zip(find(CUE_WITHIN)) {
                        keys.within.entry(pos).or_insert(within);
                    }
                    points.push(Point { time: number(time) as f64 * tick, pos });
                    break;
                }
            }
        }
        points
    }
}

impl Info {
    /// Notes where the texts of each track are: at the places the cues name, or
    /// somewhere from the cluster at `first` on.
    fn place_texts(&mut self, cues: &[u8], base: u64, first: u64) {
        let tick = self.tick();
        // `None` where a cue only names the cluster: there may be more in it.
        let mut listed: HashMap<u32, Option<Vec<Listed>>> = HashMap::new();
        for track in &self.tracks {
            if let Kind::Subtitle(subtitle) = &track.kind {
                listed.insert(subtitle.number, Some(Vec::new()));
            }
        }
        if listed.is_empty() {
            return;
        }
        for (_, cue) in elements(cues).filter(|(id, _)| *id == CUE_POINT) {
            let Some(time) = find(cue, CUE_TIME) else {
                continue;
            };
            let time = number(time) as f64 * tick;
            for (_, place) in elements(cue).filter(|(id, _)| *id == CUE_POSITIONS) {
                let find = |wanted| find(place, wanted).map(number);
                let track = find(CUE_TRACK).and_then(|track| u32::try_from(track).ok());
                let Some(list) = track.and_then(|track| listed.get_mut(&track)) else {
                    continue;
                };
                let place = find(CUE_CLUSTER).zip(find(CUE_WITHIN));
                match (place, &mut *list) {
                    (Some((cluster, within)), Some(list)) => list.push(Listed {
                        time,
                        end: find(CUE_DURATION).map(|ticks| time + ticks as f64 * tick),
                        place: Place::Block { cluster: base.saturating_add(cluster), within },
                    }),
                    _ => *list = None,
                }
            }
        }
        for track in &mut self.tracks {
            if let Kind::Subtitle(subtitle) = &mut track.kind {
                let mut list = listed.remove(&subtitle.number).flatten().unwrap_or_default();
                list.sort_by(|a, b| a.time.total_cmp(&b.time));
                subtitle.listed = list.into();
                if let Some(blocks) = &mut subtitle.blocks {
                    (blocks.tick, blocks.first) = (tick, first);
                }
            }
        }
    }
}

/// How the blocks of a track are packed, and whether its setup is as well.
pub(crate) fn packing_of(entry: &[u8]) -> (Packing, bool) {
    let mut encodings = elements(find(entry, ENCODINGS).unwrap_or_default());
    let Some((_, encoding)) = encodings.find(|(id, _)| *id == ENCODING) else {
        return (Packing::None, false);
    };
    let scope = find(encoding, SCOPE).map_or(1, number);
    // Anything but compression is a lock.
    let Some(compression) = find(encoding, COMPRESSION) else {
        return (Packing::Unknown, false);
    };
    let packing = match find(compression, ALGORITHM).map_or(0, number) {
        _ if encodings.any(|(id, _)| id == ENCODING) => Packing::Unknown,
        0 => Packing::Zlib,
        3 => Packing::Stripped(find(compression, SETTINGS).unwrap_or_default().into()),
        _ => Packing::Unknown,
    };
    match scope & 1 {
        0 => (Packing::None, scope & 2 != 0 && packing == Packing::Zlib),
        _ => (packing.clone(), scope & 2 != 0 && packing == Packing::Zlib),
    }
}

/// What an entry of subtitles says.
fn subtitle(entry: &[u8], codec: &str, setup: &[u8]) -> Option<Subtitle> {
    let (packing, packed_setup) = packing_of(entry);
    let coding = match codec {
        _ if packing == Packing::Unknown => Coding::Other,
        "S_TEXT/UTF8" | "S_TEXT/ASCII" => Coding::Srt,
        "S_TEXT/ASS" | "S_TEXT/SSA" | "S_ASS" | "S_SSA" => Coding::Ass,
        "S_TEXT/WEBVTT" => Coding::WebVtt,
        _ if codec.starts_with("D_WEBVTT/") => Coding::WebmVtt,
        "S_HDMV/PGS" => Coding::Pgs,
        _ => Coding::Other,
    };
    let setup = match packed_setup {
        true => Packing::Zlib.open(setup).unwrap_or_default().into(),
        false => setup.into(),
    };
    let track = number(find(entry, TRACK_NUMBER)?).try_into().ok()?;
    Some(Subtitle {
        setup,
        forced: find(entry, FORCED).is_some_and(|forced| number(forced) == 1),
        blocks: Some(Blocks { packing, tick: 0.0, first: 0 }),
        ..Subtitle::new(track, coding)
    })
}

/// What an entry in the list of tracks says.
pub(crate) fn track(entry: &[u8]) -> Option<Track> {
    let codec = text(find(entry, CODEC_ID)?)?;
    let setup = find(entry, CODEC_PRIVATE).unwrap_or_default();
    let format = format_of(&codec, setup);
    let whole = |data: &[u8], wanted| find(data, wanted).map(|data| number(data) as u32);
    let kind = match find(entry, TRACK_TYPE).map(number)? {
        1 => {
            let video = find(entry, VIDEO)?;
            let colour = find(video, COLOUR).unwrap_or_default();
            Kind::Picture(Picture {
                width: whole(video, WIDTH)?,
                height: whole(video, HEIGHT)?,
                bits: whole(colour, BITS).filter(|bits| *bits > 0).or_else(|| tracks::bits(&format, setup)),
                transfer: whole(colour, TRANSFER),
            })
        }
        2 => {
            let audio = find(entry, AUDIO).unwrap_or_default();
            let sample_rate = find(audio, SAMPLE_RATE).and_then(float).unwrap_or(8000.0) as u32;
            let packet = find(entry, DEFAULT_DURATION).map(number).filter(|time| *time > 0);
            Kind::Sound(Sound {
                channels: whole(audio, CHANNELS).unwrap_or(1),
                sample_rate,
                packet: packet
                    .map(Duration::from_nanos)
                    .or_else(|| tracks::packet(&format, sample_rate, setup)),
            })
        }
        17 => Kind::Subtitle(subtitle(entry, &codec, setup)?),
        _ => return None,
    };
    let language = find(entry, LANGUAGE_BCP47).or_else(|| find(entry, LANGUAGE));
    Some(Track {
        format,
        language: language.and_then(text).and_then(|text| tracks::language(&text)),
        title: find(entry, NAME).and_then(text),
        kind,
    })
}

/// What people call a codec of Matroska's list. `setup` is what its decoder
/// gets with it.
fn format_of(codec: &str, setup: &[u8]) -> String {
    // What comes after the name is a variant.
    let starts =
        |name: &str| codec.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    const NAMES: &[(&str, &str)] = &[
        ("V_MPEG4/ISO/AVC", "H.264"),
        ("V_MPEGH/ISO/HEVC", "H.265"),
        ("V_MPEGI/ISO/VVC", "H.266"),
        ("V_AV1", "AV1"),
        ("V_VP8", "VP8"),
        ("V_VP9", "VP9"),
        ("V_MPEG4", "MPEG-4"),
        ("V_MPEG2", "MPEG-2"),
        ("V_MPEG1", "MPEG-1"),
        ("V_THEORA", "Theora"),
        ("V_PRORES", "ProRes"),
        ("V_MJPEG", "Motion JPEG"),
        ("V_REAL", "RealVideo"),
        ("A_AAC", "AAC"),
        ("A_EAC3", "E-AC-3"),
        ("A_AC3", "AC-3"),
        ("A_AC4", "AC-4"),
        ("A_DTS/LOSSLESS", "DTS-HD"),
        ("A_DTS", "DTS"),
        ("A_TRUEHD", "TrueHD"),
        ("A_MLP", "MLP"),
        ("A_OPUS", "Opus"),
        ("A_VORBIS", "Vorbis"),
        ("A_FLAC", "FLAC"),
        ("A_ALAC", "ALAC"),
        ("A_MPEG/L3", "MP3"),
        ("A_MPEG/L2", "MP2"),
        ("A_PCM", "PCM"),
        ("A_WAVPACK4", "WavPack"),
        ("A_REAL", "RealAudio"),
        ("S_TEXT/UTF8", "SRT"),
        ("S_TEXT/ASS", "ASS"),
        ("S_TEXT/SSA", "SSA"),
        ("S_ASS", "ASS"),
        ("S_SSA", "SSA"),
        ("S_TEXT/WEBVTT", "WebVTT"),
        ("D_WEBVTT", "WebVTT"),
        ("S_HDMV/PGS", "PGS"),
        ("S_VOBSUB", "VobSub"),
        ("S_DVBSUB", "DVB"),
    ];
    if let Some((_, name)) = NAMES.iter().find(|(name, _)| starts(name)) {
        return (*name).to_owned();
    }
    match codec {
        // As in an AVI: what the picture's header has for its compression.
        "V_MS/VFW/FOURCC" => tracks::of_code(setup.get(16..20).unwrap_or_default()),
        "V_QUICKTIME" => tracks::of_code(setup.get(4..8).unwrap_or_default()),
        "A_MS/ACM" => match setup.first_chunk().map(|tag| u16::from_le_bytes(*tag)) {
            Some(0x50) => "MP2",
            Some(0x55) => "MP3",
            Some(0xff) => "AAC",
            Some(0x160..=0x163) => "WMA",
            Some(0x2000) => "AC-3",
            Some(0x2001) => "DTS",
            _ => "PCM",
        }
        .to_owned(),
        // `V_`, `A_`, `S_`.
        _ => codec.get(2..).unwrap_or(codec).to_owned(),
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
        let place = [element(CUE_TRACK, &[track]), element(CUE_CLUSTER, &cluster.to_be_bytes())].concat();
        let parts = [element(CUE_TIME, &time.to_be_bytes()), element(CUE_POSITIONS, &place)];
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
        let mut info = info();
        assert_eq!(info.duration, Some(90_000.0));
        assert_eq!(info.keys.as_ref().map(|keys| keys.track), Some(2));
        assert_eq!(info.frame_rate, Some(25.0));
        let cues = [cue(0, 2, 500), cue(1000, 3, 600), cue(5000, 2, 9000)].concat();
        let points = info.points(&cues, 50);
        let places: Vec<_> = points.iter().map(|p| (p.time, p.pos)).collect();
        assert_eq!(places, [(0.0, 550), (5.0, 9050)]);
    }

    /// A list of tracks of every kind.
    fn told_tracks() -> Vec<u8> {
        let entry = |kind: u8, codec: &str, more: &[Vec<u8>]| {
            let head = [element(TRACK_TYPE, &[kind]), element(CODEC_ID, codec.as_bytes())];
            element(TRACK, &[head.concat(), more.concat()].concat())
        };
        let film = element(
            VIDEO,
            &[
                element(WIDTH, &3840u16.to_be_bytes()),
                element(HEIGHT, &2160u16.to_be_bytes()),
                element(COLOUR, &[element(TRANSFER, &[16]), element(BITS, &[10])].concat()),
            ]
            .concat(),
        );
        let old = element(VIDEO, &[element(WIDTH, &[1, 0]), element(HEIGHT, &[200])].concat());
        let sound = |channels: u8, rate: f32| {
            let parts = [element(CHANNELS, &[channels]), element(SAMPLE_RATE, &rate.to_be_bytes())];
            element(AUDIO, &parts.concat())
        };
        [
            entry(1, "V_MPEGH/ISO/HEVC", &[film]),
            entry(1, "V_MS/VFW/FOURCC", &[old, element(CODEC_PRIVATE, b"0123456789abcdefXVID")]),
            entry(2, "A_DTS", &[sound(6, 48_000.0), element(LANGUAGE, b"jpn")]),
            entry(
                2,
                "A_AAC/MPEG4/LC",
                &[
                    sound(2, 44_100.0),
                    element(NAME, "评论音轨".as_bytes()),
                    element(LANGUAGE, b"chi"),
                    element(LANGUAGE_BCP47, b"zh-Hant"),
                ],
            ),
            entry(
                17,
                "S_TEXT/ASS",
                &[
                    element(TRACK_NUMBER, &[6]),
                    element(LANGUAGE, b"und"),
                    element(CODEC_PRIVATE, b"[Script Info]"),
                    element(FORCED, &[1]),
                ],
            ),
            // Buttons, and one of no known kind.
            entry(18, "B_VOBBTN", &[]),
            element(TRACK, &[]),
        ]
        .concat()
    }

    #[test]
    fn tells_what_the_tracks_are() {
        let mut info = Info::default();
        info.read_tracks(&told_tracks());
        let track = |format: &str, language: Option<&str>, title: Option<&str>, kind| Track {
            format: format.to_owned(),
            language: language.map(str::to_owned),
            title: title.map(str::to_owned),
            kind,
        };
        let picture =
            |width, height, bits, transfer| Kind::Picture(Picture { width, height, bits, transfer });
        let sound = |channels, sample_rate, samples: u32| {
            let packet = f64::from(samples) / f64::from(sample_rate);
            Kind::Sound(Sound { channels, sample_rate, packet: Some(Duration::from_secs_f64(packet)) })
        };
        let texts = Subtitle {
            setup: b"[Script Info]"[..].into(),
            forced: true,
            blocks: Some(Blocks { packing: Packing::None, tick: 0.0, first: 0 }),
            ..Subtitle::new(6, Coding::Ass)
        };
        assert_eq!(
            info.tracks,
            [
                track("H.265", None, None, picture(3840, 2160, Some(10), Some(16))),
                track("Xvid", None, None, picture(256, 200, None, None)),
                track("DTS", Some("ja"), None, sound(6, 48_000, 512)),
                track("AAC", Some("zh-Hant"), Some("评论音轨"), sound(2, 44_100, 1024)),
                track("ASS", None, None, Kind::Subtitle(texts)),
            ]
        );
    }

    #[test]
    fn knows_formats_by_their_names() {
        for (codec, name) in [
            ("A_AC3/BSID9", "AC-3"),
            ("A_DTS/LOSSLESS", "DTS-HD"),
            ("A_EAC3", "E-AC-3"),
            ("A_PCM/INT/LIT", "PCM"),
            ("V_MPEG4/ISO/ASP", "MPEG-4"),
            ("V_VP9", "VP9"),
            ("V_VP90", "VP90"),
            ("S_HDMV/PGS", "PGS"),
            ("V_DIRAC", "DIRAC"),
            ("", ""),
        ] {
            assert_eq!(format_of(codec, &[]), name, "{codec}");
        }
        assert_eq!(format_of("A_MS/ACM", &[0x01, 0x20, 2, 0]), "DTS");
    }

    #[test]
    fn finds_the_cues_in_the_list_of_places() {
        let seek = |id: u32, at: u16| {
            let parts = [element(SEEK_ID, &id.to_be_bytes()), element(SEEK_POSITION, &at.to_be_bytes())];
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
        let tracks = told_tracks();
        for len in 0..tracks.len() {
            Info::default().read_tracks(&tracks[..len]);
        }
        let mut dice = 1u64;
        for _ in 0..4000 {
            let mut damaged = tracks.clone();
            for _ in 0..4 {
                dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let at = (dice >> 33) as usize % damaged.len();
                damaged[at] = (dice >> 20) as u8;
            }
            Info::default().read_tracks(&damaged);
        }
        assert!(Head::read(&[]).is_none());
        assert!(Head::read(&[0]).is_none());
        assert!(Head::read(&[0x81, 0]).is_none());
        // A length that is not known.
        assert_eq!(Head::read(&[0xae, 0xff]).unwrap().len, None);
    }
}
