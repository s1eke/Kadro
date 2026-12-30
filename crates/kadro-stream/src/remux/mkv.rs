//! Matroska. Android's player reads it well, but plays few of the sounds in it.

use std::{ops::Range, sync::Arc};

use kadro_sound::{Format, Pcm};

use super::{
    APART, Cluster, ENTRIES, FIELD, MS, Mark, PIECE, Start,
    matroska::{self, KEY, LACED},
    sounds::{Voice, Way},
};
use crate::{
    Index, Result,
    index::{
        Point, Source,
        mkv::{
            AUDIO, BLOCK, BLOCK_GROUP, Beginning, CLUSTER, CODEC_ID, CODEC_PRIVATE, ENCODINGS, Head,
            LANGUAGE, SEGMENT, SIMPLE_BLOCK, TIMESTAMP, TRACK, TRACK_NUMBER, TRACK_TYPE,
            blocks::{Packing, begin},
            elements, find, number, packing_of, text, track,
        },
        tracks::{Kind, Sound},
    },
};

const EBML: u32 = 0x1a45_dfa3;
const VOID: u32 = 0xec;
const CHECKSUM: u32 = 0xbf;
const BIT_DEPTH: u32 = 0x6264;
const CODEC_DELAY: u32 = 0x56aa;
const REFERENCE_BLOCK: u32 = 0xfb;
/// What else there may be among clusters, and in them.
const OTHERS: [u32; 11] = [
    0x114d_9b74, // Places.
    0x1549_a966, // About the film.
    0x1654_ae6b, // Tracks.
    0x1c53_bb6b, // Cues.
    0x1043_a770, // Chapters.
    0x1254_c367, // Tags.
    0x1941_a469, // Files that come with it.
    VOID,
    CHECKSUM,
    0xa7, // The place of the cluster.
    0xab, // How long the one before is.
];

/// The longest head of an element, and of a block.
const HEAD: usize = 12;
/// No block is larger.
const LARGEST: u64 = 32 * 1024 * 1024;

pub struct Film {
    /// Nanoseconds in a tick.
    scale: i64,
    /// In seconds.
    pub duration: f64,
    picture: Track,
    /// Its sounds, by the numbers they have in a cluster.
    sounds: Vec<Track>,
    /// The keyframes a player can go to, the first one from the beginning.
    starts: Vec<Start>,
    pub index: Arc<Index>,
}

/// One of its tracks.
struct Track {
    number: u64,
    entry: Vec<u8>,
    /// What is for its decoder, and how the rest is packed.
    setup: Vec<u8>,
    packing: Packing,
    /// What its decoder gives first is not part of it, for so long, in parts of a
    /// [`kadro_sound::SECOND`].
    early: i64,
}

impl Track {
    fn new(entry: &[u8]) -> Self {
        let (packing, packed) = packing_of(entry);
        let setup = find(entry, CODEC_PRIVATE).unwrap_or_default();
        Track {
            number: find(entry, TRACK_NUMBER).map_or(0, number),
            entry: entry.to_vec(),
            setup: if packed { Packing::Zlib.open(setup).unwrap_or_default() } else { setup.to_vec() },
            packing,
            early: find(entry, CODEC_DELAY).map_or(0, number).min(1_000_000_000) as i64 / 100,
        }
    }

    /// Its entry under another number, when what it says is packed is not any more.
    fn entry(&self, id: u8) -> Vec<u8> {
        let mut parts = vec![matroska::number(TRACK_NUMBER, u64::from(id))];
        for (what, data) in elements(&self.entry) {
            match what {
                TRACK_NUMBER | ENCODINGS | CODEC_PRIVATE | CHECKSUM | VOID => {}
                _ => parts.push(matroska::element(what, data)),
            }
        }
        if !self.setup.is_empty() {
            parts.push(matroska::element(CODEC_PRIVATE, &self.setup));
        }
        matroska::element(TRACK, &parts.concat())
    }
}

/// How a sound comes along. Android's player plays it as it is if it knows the format and
/// has the channels in the right order.
fn way(entry: &[u8], setup: &[u8], sound: Sound) -> Way {
    let Sound { channels, sample_rate: rate, .. } = sound;
    let codec = find(entry, CODEC_ID).and_then(text).unwrap_or_default();
    let is =
        |name: &str| codec.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    let format = match &codec[..] {
        "A_AAC" => match kadro_aac::setting(setup) {
            // It has a number for its speakers, or a list of them, which players do not read.
            Some(0) if channels > 2 => Format::Aac { setup: setup.to_vec(), heads: false },
            Some(7..) => Format::Aac { setup: setup.to_vec(), heads: false },
            _ => return Way::Plain,
        },
        _ if is("A_AAC") => match told(&codec, rate, channels) {
            Some(setup) => Format::Aac { setup, heads: false },
            None => return Way::Not,
        },
        "A_OPUS" | "A_VORBIS" if channels <= 2 => return Way::Plain,
        "A_OPUS" => Format::Opus(setup.to_vec()),
        "A_VORBIS" => match packets(1 << 1, setup).as_deref() {
            Some([head, _, setup]) => Format::Vorbis { head: head.to_vec(), setup: setup.to_vec() },
            _ => return Way::Plain,
        },
        "A_PCM/INT/LIT" | "A_PCM/INT/BIG" | "A_PCM/FLOAT/IEEE" => {
            let bits = find(entry, AUDIO).and_then(|audio| find(audio, BIT_DEPTH)).map_or(16, number) as u32;
            let (float, big) = (codec.ends_with("IEEE"), codec.ends_with("BIG"));
            if bits == 16 && !big {
                return Way::Plain;
            }
            Format::Pcm(Pcm { rate, channels, bits, float, big })
        }
        // As in an AVI (`WAVEFORMATEX`), or in the longer form.
        "A_MS/ACM" => {
            let word = |at: usize| Some(u16::from_le_bytes(*setup.get(at..)?.first_chunk()?));
            match word(0).filter(|tag| *tag != 0xfffe).or_else(|| word(24)) {
                Some(0x2000) => Format::Ac3,
                Some(0x2001) => Format::Dts,
                Some(tag @ (1 | 3)) => {
                    let bits = word(14).unwrap_or(16).into();
                    Format::Pcm(Pcm { rate, channels, bits, float: tag == 3, big: false })
                }
                _ => return Way::Plain,
            }
        }
        "A_MPEG/L3" | "A_MPEG/L2" | "A_FLAC" => return Way::Plain,
        "A_ALAC" => Format::Alac(setup.to_vec()),
        _ if is("A_AC3") || is("A_EAC3") => Format::Ac3,
        _ if is("A_DTS") => Format::Dts,
        _ if is("A_TRUEHD") || is("A_MLP") => Format::TrueHd,
        _ => return Way::Not,
    };
    Way::Decoded(format)
}

/// What a decoder of AAC has to know, where the name of the codec says it: old files have
/// it nowhere else.
fn told(codec: &str, rate: u32, channels: u32) -> Option<Vec<u8>> {
    let kind = match codec.split('/').nth(2)? {
        "MAIN" => 1,
        "LC" => 2,
        "LTP" => 4,
        _ => return None,
    };
    let rate = kadro_aac::RATES.iter().position(|one| *one == rate)? as u16;
    let setting = match channels {
        8 => 7,
        1..=6 => channels as u16,
        _ => return None,
    };
    Some((kind << 11 | rate << 7 | setting << 3).to_be_bytes().to_vec())
}

/// The packets in what a block with these flags holds.
pub(super) fn packets(flags: u8, data: &[u8]) -> Option<Vec<&[u8]>> {
    if flags & LACED == 0 {
        return Some(vec![data]);
    }
    let (count, mut rest) = data.split_first()?;
    let others = usize::from(*count);
    let mut sizes = Vec::with_capacity(others);
    match flags & LACED {
        // As in Ogg: it goes on as long as a byte is full.
        0x02 => {
            for _ in 0..others {
                let full = rest.iter().position(|byte| *byte != 255)?;
                sizes.push(full * 255 + usize::from(rest[full]));
                rest = &rest[full + 1..];
            }
        }
        // The first one, then how much more or less each of the others has.
        0x06 => {
            let mut size = 0;
            for at in 0..others {
                let len = rest.first()?.leading_zeros() + 1;
                let (bytes, others) = rest.split_at_checked(len as usize)?;
                let value = number(bytes) as i64 & ((1i64 << (7 * len.min(8))) - 1);
                size = if at == 0 { value } else { size + value - ((1 << (7 * len.min(8) - 1)) - 1) };
                sizes.push(usize::try_from(size).ok()?);
                rest = others;
            }
        }
        // All are alike.
        _ => sizes.resize(others, rest.len() / (others + 1)),
    }
    let mut packets = Vec::with_capacity(others + 1);
    for size in sizes {
        let (packet, others) = rest.split_at_checked(size)?;
        packets.push(packet);
        rest = others;
    }
    packets.push(rest);
    Some(packets)
}

/// Several packets as a block holds them, the way Ogg does.
pub(super) fn laced(packets: &[Vec<u8>]) -> Vec<u8> {
    let (_, others) = packets.split_last().expect("there are some");
    let mut made = vec![others.len() as u8];
    for packet in others {
        made.extend(std::iter::repeat_n(255, packet.len() / 255));
        made.push((packet.len() % 255) as u8);
    }
    made.extend(packets.iter().flatten());
    made
}

impl Film {
    pub async fn open(source: &Source) -> Result<Option<(Self, Vec<Voice>)>> {
        let Some(beginning) = Beginning::read(source).await? else {
            return Ok(None);
        };
        let kind = |entry: &[u8]| find(entry, TRACK_TYPE).map(number);
        let picture = beginning.entries().find(|entry| kind(entry) == Some(1)).map(Track::new);
        let (mut sounds, mut voices) = (Vec::new(), Vec::new());
        for entry in beginning.entries() {
            let Some((told, sound)) = track(entry).and_then(|told| match told.kind {
                Kind::Sound(sound) => Some((told, sound)),
                _ => None,
            }) else {
                continue;
            };
            let track = Track::new(entry);
            let way =
                if track.packing == Packing::Unknown { Way::Not } else { way(entry, &track.setup, sound) };
            voices.push(Voice {
                format: told.format,
                lost: way != Way::Plain,
                way,
                rate: sound.sample_rate,
                channels: sound.channels,
                language: find(entry, LANGUAGE).and_then(text),
            });
            sounds.push(track);
        }
        // Its index is read only if that is worth it.
        let decoded = voices.iter().any(|voice| matches!(voice.way, Way::Decoded(_)));
        let Some(picture) = picture.filter(|picture| decoded && picture.packing != Packing::Unknown) else {
            return Ok(None);
        };
        let (scale, first) = (beginning.scale() as i64, beginning.first);
        let (found, size) = (beginning.found(source).await?, source.size());
        let Some(index) = Index::new(found.duration, found.points.clone(), size) else {
            return Ok(None);
        };
        let duration = index.duration;
        let apart = APART.max(((duration * 1000.0) as u64).div_ceil(ENTRIES)) as i64;
        // What comes before the first cue belongs to the film as well.
        let mut starts = vec![Start { time: 0, pos: first.min(index.points()[0].pos) }];
        for point in found.points {
            let (time, last) = ((point.time * 1000.0).round() as i64, starts[starts.len() - 1]);
            // Several may be in one cluster.
            if time - last.time >= apart && point.time <= duration && (last.pos..size).contains(&point.pos) {
                starts.push(Start { time, pos: point.pos });
            }
        }
        let point = |start: &Start| Point { time: start.time as f64 / 1000.0, pos: start.pos };
        let index = Index::new(Some(duration), starts.iter().map(point).collect(), size);
        let Some(index) = index.map(Arc::new) else {
            return Ok(None);
        };
        Ok(Some((Film { scale, duration, picture, sounds, starts, index }, voices)))
    }

    /// Leaves out the sounds that do not come along.
    pub fn keep(&mut self, mut comes: impl FnMut(usize) -> bool) {
        let sounds = std::mem::take(&mut self.sounds).into_iter().enumerate();
        self.sounds = sounds.filter(|(at, _)| comes(*at)).map(|(_, sound)| sound).collect();
    }

    /// The moments of the index, in milliseconds.
    pub fn moments(&self) -> Vec<u64> {
        self.starts.iter().map(|start| start.time as u64).collect()
    }

    pub fn picture(&self) -> Vec<u8> {
        self.picture.entry(1)
    }

    pub fn sound(&self, number: usize, id: u8) -> Vec<u8> {
        self.sounds[number].entry(id)
    }

    /// Where a way begins. Times are counted in whole ticks, and a cue may be off by one.
    pub fn start(&self, way: u64) -> Start {
        let Start { time, pos } = self.starts[way as usize];
        Start { time: (time - 1).max(0), pos }
    }
}

/// Goes through a stretch of the file, element by element.
pub struct Walk {
    /// Where the element is that comes next, and what is here from there on.
    pos: u64,
    held: Vec<u8>,
    /// The time that the blocks of its cluster count from, in ticks.
    base: i64,
    /// When the keyframe is shown that the way begins with, once that came.
    begins: Option<i64>,
    /// Something is damaged: it goes on with the next cluster.
    lost: bool,
}

impl Walk {
    /// The first one of a way `begins` with a keyframe.
    pub fn new(mark: Mark, begins: bool) -> Self {
        Walk { pos: mark.pos, held: Vec::new(), base: mark.base, begins: (!begins).then_some(0), lost: false }
    }

    pub fn wants(&self) -> Range<u64> {
        let next = self.pos + self.held.len() as u64;
        next..next + PIECE
    }

    /// Takes in the bytes that follow. There are none at the end of the film.
    pub fn feed(&mut self, film: &Film, bytes: &[u8], cluster: &mut Cluster) {
        if bytes.is_empty() {
            cluster.close();
            return;
        }
        let mut held = std::mem::take(&mut self.held);
        held.extend_from_slice(bytes);
        let mut done = 0;
        while !cluster.whole
            && let Some(rest) = held.get(done as usize..).filter(|rest| !rest.is_empty())
            && let Some(len) = self.step(film, self.pos + done, rest, cluster)
        {
            done += len;
        }
        self.pos += done;
        held.drain(..held.len().min(done as usize));
        self.held = held;
    }

    /// Takes in the element at `pos`, or its head if there are others in it. Tells where
    /// the next one is from there. `None` if there is more of this one to come.
    fn step(&mut self, film: &Film, pos: u64, data: &[u8], cluster: &mut Cluster) -> Option<u64> {
        if self.lost {
            let mark = CLUSTER.to_be_bytes();
            let next = data.windows(mark.len()).position(|bytes| bytes == mark);
            self.lost = next.is_none();
            return next
                .or(data.len().checked_sub(mark.len() - 1))
                .filter(|len| *len > 0 || !self.lost)
                .map(|len| len as u64);
        }
        let Some(head) = Head::read(data) else {
            if data.len() < HEAD {
                return None;
            }
            self.lost = true;
            return Some(1);
        };
        let whole = head.len.map(|len| head.header.saturating_add(len));
        let inside = || data.get(head.header as usize..usize::try_from(whole?).ok()?);
        match (head.id, whole) {
            (CLUSTER, _) => return Some(head.header),
            // Another film is behind this one.
            (EBML | SEGMENT, _) => cluster.close(),
            (TIMESTAMP, Some(len)) if len <= HEAD as u64 => self.base = number(inside()?) as i64,
            (SIMPLE_BLOCK, Some(len)) if len <= LARGEST => {
                // Whose it is shows at its beginning.
                let block = &data[head.header as usize..];
                if block.len() < HEAD && data.len() < len as usize {
                    return None;
                }
                let wanted = begin(block).is_some_and(|(track, ..)| film.has(track));
                if wanted {
                    let block = inside()?;
                    self.block(film, pos, block, None, cluster);
                }
            }
            (BLOCK_GROUP, Some(len)) if len <= LARGEST => {
                let group = inside()?;
                let key = find(group, REFERENCE_BLOCK).is_none();
                if let Some(block) = find(group, BLOCK) {
                    self.block(film, pos, block, Some(key), cluster);
                }
            }
            (SIMPLE_BLOCK | BLOCK_GROUP, Some(_)) => {}
            (other, Some(_)) if OTHERS.contains(&other) => {}
            _ => {
                self.lost = true;
                return Some(1);
            }
        }
        whole
    }

    /// Takes in a block, on its own or out of a group at `pos`: only that knows then whether
    /// it is a `key`.
    fn block(&mut self, film: &Film, pos: u64, block: &[u8], key: Option<bool>, cluster: &mut Cluster) {
        let Some((track, ticks, flags, data)) = begin(block) else {
            return;
        };
        let mark = Mark { pos, base: self.base };
        // In parts of a second, as sounds have it.
        let time = (self.base.saturating_add(i64::from(ticks))).saturating_mul(film.scale) / 100;
        let shown = (time + MS / 2).div_euclid(MS);
        if track == film.picture.number {
            let key = key.unwrap_or(flags & KEY != 0);
            if cluster.ends(Some(shown), cluster.lasts.max(FIELD), mark) {
                return cluster.close();
            }
            if self.begins.is_none() && key && shown >= cluster.from {
                self.begins = Some(shown);
            }
            // Those behind the first keyframe that are shown before it are made from others
            // that are not here.
            if self.begins.is_none_or(|begins| shown < begins) {
                return;
            }
            for picture in packets(flags, data).unwrap_or_default() {
                if let Some(picture) = film.picture.packing.open(picture) {
                    let len = picture.len();
                    cluster.show(shown, key, len, |made| made.extend(picture));
                }
            }
        } else if let Some(number) = film.sounds.iter().position(|sound| sound.number == track)
            && cluster.lasts > 0
        {
            if cluster.ends(Some(shown), 2 * cluster.lasts, mark) {
                return cluster.close();
            }
            film.sounds[number].hear(number, time, flags, data, cluster);
        }
    }
}

impl Track {
    /// Adds what a block of a sound holds to a cluster.
    fn hear(&self, number: usize, time: i64, flags: u8, data: &[u8], cluster: &mut Cluster) {
        if cluster.keeps(number) && self.packing == Packing::None {
            return cluster.copy(number, (time + MS / 2).div_euclid(MS), flags & LACED, data);
        }
        let opened = |packet| self.packing.open(packet);
        let Some(packets) = packets(flags, data).unwrap_or_default().into_iter().map(opened).collect() else {
            return;
        };
        let packets: Vec<Vec<u8>> = packets;
        if cluster.keeps(number) {
            let (laced, data) = match &packets[..] {
                [one] => (0, one.clone()),
                several => (1 << 1, laced(several)),
            };
            return cluster.copy(number, (time + MS / 2).div_euclid(MS), laced, &data);
        }
        for (at, packet) in packets.iter().enumerate() {
            // The others are behind the first one.
            cluster.hear(number, (at == 0).then_some(time - self.early), packet);
        }
    }
}

impl Film {
    fn has(&self, track: u64) -> bool {
        track == self.picture.number || self.sounds.iter().any(|sound| sound.number == track)
    }
}
