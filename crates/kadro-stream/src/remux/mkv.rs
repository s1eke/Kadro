//! Matroska. Android's player reads it well, but plays few of the sounds in it.
//!
//! It also wants its index before it begins. Some films have none, and most have it behind
//! all the rest: from a server that sends a file in order, that is the last to come. There
//! the player gets one all the same, and the keyframe that a moment of it leads to is looked
//! for when somebody goes there.

use std::{ops::Range, sync::Arc};

use kadro_sound::{Format, Pcm};

use super::{
    APART, Can, Cluster, ENTRIES, FIELD, MS, Mark, PIECE, Start,
    matroska::{self, Entry, KEY, LACED},
    moments::Moments,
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
            elements, find, head_at, number, packing_of, text, track,
        },
        tracks::{Kind, Sound},
    },
    session::Reader,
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

/// Keyframes are so far apart until some were seen, in milliseconds.
const USUAL: i64 = 2000;
/// A cluster so long before a moment, in milliseconds, or so many bytes, is close enough to
/// go from one to the next.
const NEAR: i64 = 10_000;
const CLOSE: u64 = 1024 * 1024;
/// From further away it goes to a guess first, which aims at a place so far before the
/// moment: few clusters are longer.
const AIMED: i64 = 5000;
/// So many guesses go by how far it is. Where that does not help, the others halve the way.
const STEPS: usize = 5;
/// Read at once where a cluster is looked for.
const STRETCH: u64 = 512 * 1024;
/// The time of a cluster is among so many elements at its beginning.
const FEW: usize = 8;

pub struct Film {
    /// Nanoseconds in a tick.
    scale: i64,
    /// In seconds.
    pub duration: f64,
    picture: Track,
    /// Its sounds, by the numbers they have in a cluster.
    sounds: Vec<Track>,
    places: Places,
}

/// Where a player can go to in it.
enum Places {
    /// The keyframes its index lists, the first one from the beginning.
    Listed(Vec<Start>, Arc<Index>),
    /// It has none, or that is a while off.
    Sought(Moments),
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
fn way(entry: &[u8], setup: &[u8], sound: Sound, can: Can) -> Way {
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
                Some(0x50) if !can.plays_mp2() => Format::Mp2,
                Some(0x2000) => Format::Ac3,
                Some(0x2001) => Format::Dts,
                Some(tag @ (1 | 3)) => {
                    let bits = word(14).unwrap_or(16).into();
                    Format::Pcm(Pcm { rate, channels, bits, float: tag == 3, big: false })
                }
                _ => return Way::Plain,
            }
        }
        "A_MPEG/L2" if !can.plays_mp2() => Format::Mp2,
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
    pub async fn open(source: &Source, can: Can) -> Result<Option<(Self, Vec<Voice>)>> {
        // Who plays it as it is lacks nothing but the index.
        let enough = |beginning: &Beginning| can.as_it_is && beginning.is_listed(source);
        let beginning = Beginning::read_until(source, enough).await?;
        let Some(beginning) = beginning.filter(|beginning| !enough(beginning)) else {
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
            let way = if track.packing == Packing::Unknown {
                Way::Not
            } else {
                way(entry, &track.setup, sound, can)
            };
            voices.push(Voice {
                format: told.format,
                lost: way != Way::Plain,
                way: if way == Way::Plain || can.samples { way } else { Way::Not },
                rate: sound.sample_rate,
                channels: sound.channels,
                language: find(entry, LANGUAGE).and_then(text),
            });
            sounds.push(track);
        }
        // Its index is read only if that is worth it.
        let decoded = voices.iter().any(|voice| matches!(voice.way, Way::Decoded(_)));
        let listed = beginning.is_listed(source);
        let worth = |picture: &Track| (decoded || !listed) && picture.packing != Packing::Unknown;
        let Some(picture) = picture.filter(worth) else {
            return Ok(None);
        };
        let (scale, first, size) = (beginning.scale() as i64, beginning.first, source.size());
        let sought = |duration: f64| {
            let marks = [Point { time: 0.0, pos: first }];
            let mut moments = Moments::new(duration, size, first, marks, USUAL);
            if can.as_it_is {
                // The pictures up to the moment are passed over, and the sounds with them.
                moments.within = 1;
            }
            Places::Sought(moments)
        };
        let duration = beginning.duration();
        let points = if listed { beginning.found(source).await? } else { beginning.told() }.points;
        let mut film = Film { scale, duration: 0.0, picture, sounds, places: sought(1.0) };
        let duration = match duration {
            Some(duration) => Some(duration),
            // Who plays it as it is can begin without, and stay on its way.
            None if can.as_it_is && !source.comes_soon(size.saturating_sub(1)) => None,
            None => film.ends(source, first).await?,
        };
        let Some(duration) = duration else {
            return Ok(None);
        };
        film.duration = duration;
        film.places = Places::listed(duration, points, first, size).unwrap_or_else(|| sought(duration));
        if film.is_sought() && film.cluster(source, first).await?.is_none() {
            return Ok(None);
        }
        Ok(Some((film, voices)))
    }

    /// Whether where its moments are has to be looked for.
    pub fn is_sought(&self) -> bool {
        matches!(self.places, Places::Sought(_))
    }

    /// Leaves out the sounds that do not come along.
    pub fn keep(&mut self, mut comes: impl FnMut(usize) -> bool) {
        let sounds = std::mem::take(&mut self.sounds).into_iter().enumerate();
        self.sounds = sounds.filter(|(at, _)| comes(*at)).map(|(_, sound)| sound).collect();
    }

    /// The moments of the index, in milliseconds.
    pub fn moments(&self) -> Vec<u64> {
        match &self.places {
            Places::Listed(starts, _) => starts.iter().map(|start| start.time as u64).collect(),
            Places::Sought(moments) => moments.all(),
        }
    }

    /// Where they are, as far as that is known by now.
    pub fn index(&self) -> Arc<Index> {
        match &self.places {
            Places::Listed(_, index) => index.clone(),
            Places::Sought(moments) => moments.index(),
        }
    }

    pub fn picture(&self) -> Vec<u8> {
        self.picture.entry(1)
    }

    /// What the film says before its first cluster, with an index that has each of its
    /// moments `step` bytes behind the one before. `None` if it has one of its own.
    pub async fn front(&self, source: &Source, step: u64) -> Result<Option<Vec<u8>>> {
        let beginning = Beginning::read(source).await?;
        let Some((beginning, moments)) = beginning.filter(|_| self.is_sought()).zip(Some(self.moments()))
        else {
            return Ok(None);
        };
        let ticks = |ms: u64| (ms * 1_000_000).div_ceil(self.scale.max(1) as u64);
        let entries = moments.into_iter().zip(0..);
        let entries: Vec<_> =
            entries.map(|(time, way)| Entry { time: ticks(time), pos: way * step }).collect();
        let mut about = beginning.about.clone();
        if beginning.duration().is_none() {
            about.extend(matroska::duration(self.duration * 1e9 / self.scale.max(1) as f64));
        }
        Ok(Some(matroska::front(&about, &beginning.tracks, self.picture.number, &entries)))
    }

    pub fn sound(&self, number: usize, id: u8) -> Vec<u8> {
        self.sounds[number].entry(id)
    }

    /// Where a way begins.
    pub async fn start(&self, source: &Source, way: u64) -> Result<Start> {
        let Start { time, pos } = match &self.places {
            Places::Listed(starts, _) => starts[way as usize],
            Places::Sought(moments) => self.look(source, moments, way).await?,
        };
        // Times are counted in whole ticks, and a cue may be off by one.
        Ok(Start { time: (time - 1).max(0), pos })
    }

    /// Finds the place a player begins at to show `time`, in seconds.
    pub async fn find(&self, source: &Source, time: f64) -> Result<()> {
        if let Places::Sought(moments) = &self.places {
            self.look(source, moments, moments.way_at((time * 1000.0) as i64)).await?;
        }
        Ok(())
    }

    /// Finds out about where that is, which takes less. It is what
    /// [`find`](Self::find) begins with.
    pub async fn approach(&self, source: &Source, time: f64) -> Result<()> {
        if let Places::Sought(moments) = &self.places {
            let moment = moments.way_at((time * 1000.0) as i64) as i64 * moments.every;
            self.cluster_at(source, moments, moment).await?;
        }
        Ok(())
    }

    /// When something is shown, in milliseconds, given its ticks.
    fn shown(&self, ticks: i64) -> i64 {
        (ticks.saturating_mul(self.scale) / 100).saturating_add(MS / 2).div_euclid(MS)
    }
}

impl Places {
    /// Where the keyframes are that the index of the film lists, if it lists some.
    fn listed(duration: f64, points: Vec<Point>, first: u64, size: u64) -> Option<Self> {
        let begins = Index::new(Some(duration), points.clone(), size)?.points()[0].pos;
        let apart = APART.max(((duration * 1000.0) as u64).div_ceil(ENTRIES)) as i64;
        // What comes before the first cue belongs to the film as well.
        let mut starts = vec![Start { time: 0, pos: first.min(begins) }];
        for point in points {
            let (time, last) = ((point.time * 1000.0).round() as i64, starts[starts.len() - 1]);
            // Several may be in one cluster.
            if time - last.time >= apart && point.time <= duration && (last.pos..size).contains(&point.pos) {
                starts.push(Start { time, pos: point.pos });
            }
        }
        let point = |start: &Start| Point { time: start.time as f64 / 1000.0, pos: start.pos };
        let index = Index::new(Some(duration), starts.iter().map(point).collect(), size)?;
        Some(Places::Listed(starts, Arc::new(index)))
    }
}

/// Looking for a moment, where no index tells.
impl Film {
    /// The keyframe a way begins with: the first one from its moment on, if that
    /// comes [soon enough](Moments::within). Else the last one before it.
    async fn look(&self, source: &Source, moments: &Moments, way: u64) -> Result<Start> {
        let moment = way as i64 * moments.every;
        let (first, mut back) = {
            let known = moments.lock();
            if let Some(start) = known.starts.get(&way) {
                return Ok(*start);
            }
            (known.starts[&0], known.apart)
        };
        let mut from = self.cluster_at(source, moments, moment).await?;
        let mut until = source.size();
        let start = loop {
            let wanted = moment..moment + moments.within;
            if let Some(start) = self.key(source, from.pos..until, wanted).await? {
                break start;
            }
            until = from.pos;
            from = self.cluster_at(source, moments, from.time.min(moment - back) - 1).await?;
            if from.pos >= until {
                break first;
            }
            back *= 2;
        };
        moments.begins(way, start);
        Ok(start)
    }

    /// The last cluster that begins at `wanted` or before that.
    async fn cluster_at(&self, source: &Source, moments: &Moments, wanted: i64) -> Result<Start> {
        let (mut low, mut high) = moments.lock().around(wanted);
        let mut step = 0;
        while wanted - low.time > NEAR && high.pos.saturating_sub(low.pos) > CLOSE {
            let share = (wanted - AIMED - low.time) as f64 / (high.time - low.time).max(1) as f64;
            let share = if step < STEPS { share } else { 0.5 };
            step += 1;
            let guess = low.pos + ((high.pos - low.pos) as f64 * share) as u64;
            let guess = guess.clamp(low.pos + PIECE, high.pos - PIECE);
            match self.first(source, guess..high.pos).await? {
                Some(found) => {
                    moments.met(found);
                    match found.time <= wanted {
                        true => low = found,
                        false => high = Start { time: found.time, pos: guess },
                    }
                }
                // None begins from there on.
                None => high.pos = guess,
            }
        }
        while let Some(next) = self.behind(source, low.pos).await?.filter(|next| next.time <= wanted) {
            moments.met(next);
            low = next;
        }
        Ok(low)
    }

    /// The first keyframe in a stretch that is one of those `moments`, or else the
    /// last one before them. The stretch begins with a cluster.
    async fn key(&self, source: &Source, stretch: Range<u64>, moments: Range<i64>) -> Result<Option<Start>> {
        let (mut blocks, mut found) = (Blocks::new(stretch), None);
        while let Some(block) = blocks.next(self, source).await? {
            // All that follow are shown later still.
            if self.shown(blocks.base) >= moments.end {
                break;
            }
            if !block.key || block.track != self.picture.number {
                continue;
            }
            if block.time >= moments.end {
                break;
            }
            found = Some(Start { time: block.time, pos: blocks.cluster });
            if block.time >= moments.start {
                break;
            }
        }
        Ok(found)
    }

    /// When it is over, in seconds, for a film that does not say so: whoever recorded it did
    /// not get to that. It begins at `first`.
    async fn ends(&self, source: &Source, first: u64) -> Result<Option<f64>> {
        let size = source.size();
        let mut back = STRETCH;
        let mut last = loop {
            let from = size.saturating_sub(back).max(first);
            if let Some(found) = self.first(source, from..size).await? {
                break found;
            }
            if from == first || back > LARGEST {
                return Ok(None);
            }
            back *= 2;
        };
        while let Some(next) = self.behind(source, last.pos).await? {
            last = next;
        }
        let mut blocks = Blocks::new(last.pos..size);
        // The last two pictures, as they are shown.
        let (mut end, mut pictures) = (last.time, [last.time; 2]);
        while let Some(block) = blocks.next(self, source).await? {
            end = end.max(block.time);
            if block.track == self.picture.number {
                let [before, latest] = pictures;
                pictures = [before.max(block.time.min(latest)), latest.max(block.time)];
            }
        }
        // The last one stays as long as the one before it.
        let [before, latest] = pictures;
        let end = end.max(latest + (latest - before).min(USUAL));
        Ok((end > 0).then_some(end as f64 / 1000.0))
    }

    /// What a block says of itself. It may be in a group, and what is in that begins at `data`.
    async fn block(&self, source: &Source, head: &Head, data: u64) -> Result<Option<(u64, i16, bool)>> {
        let (mut block, mut key) = ((head.id == SIMPLE_BLOCK).then_some(data), None);
        if head.id == BLOCK_GROUP {
            let (mut pos, end) = (data, data.saturating_add(head.len.unwrap_or_default()));
            key = Some(true);
            while pos < end
                && let Some(part) = head_at(source, pos).await?
            {
                pos += part.header;
                match part.id {
                    BLOCK => block = Some(pos),
                    REFERENCE_BLOCK => key = Some(false),
                    _ => {}
                }
                pos = pos.saturating_add(part.len.unwrap_or(end));
            }
        }
        let Some(block) = block else {
            return Ok(None);
        };
        let block = source.bytes(block, HEAD as u64).await?;
        Ok(begin(&block).map(|(track, ticks, flags, _)| (track, ticks, key.unwrap_or(flags & KEY != 0))))
    }

    /// The first cluster that begins in a stretch, wherever that is.
    async fn first(&self, source: &Source, stretch: Range<u64>) -> Result<Option<Start>> {
        let mark = CLUSTER.to_be_bytes();
        let mut pos = stretch.start;
        while pos < stretch.end {
            let data = source.bytes(pos, STRETCH).await?;
            for (at, _) in data.windows(mark.len()).enumerate().filter(|(_, bytes)| *bytes == mark) {
                let begins = pos + at as u64;
                if begins >= stretch.end {
                    return Ok(None);
                }
                // Something else may look like one.
                if let Some(start) = self.cluster(source, begins).await? {
                    return Ok(Some(start));
                }
            }
            if (data.len() as u64) < STRETCH {
                break;
            }
            // One may begin with its last bytes.
            pos += STRETCH - (mark.len() as u64 - 1);
        }
        Ok(None)
    }

    /// The cluster behind the one at `pos`.
    async fn behind(&self, source: &Source, pos: u64) -> Result<Option<Start>> {
        let (mut next, mut ahead) = (pos, None);
        while let Some((begins, head)) = self.element(source, next).await? {
            let data = begins + head.header;
            next = match (head.id, head.len) {
                (CLUSTER, _) if begins != pos => return self.cluster(source, begins).await,
                // It does not say how long it is, and is read bit by bit.
                (CLUSTER, None) => {
                    ahead = Some(Ahead::default());
                    data
                }
                (EBML | SEGMENT, _) | (_, None) => break,
                (_, Some(len)) => data.saturating_add(len),
            };
            if let Some(ahead) = &mut ahead {
                ahead.at(source, next);
            }
        }
        Ok(None)
    }

    /// The element at `pos`, or the first cluster behind that if something is damaged there:
    /// where it is, and its head.
    async fn element(&self, source: &Source, pos: u64) -> Result<Option<(u64, Head)>> {
        const KNOWN: [u32; 6] = [CLUSTER, TIMESTAMP, SIMPLE_BLOCK, BLOCK_GROUP, EBML, SEGMENT];
        let head = head_at(source, pos).await?;
        if let Some(head) = head.filter(|head| KNOWN.contains(&head.id) || OTHERS.contains(&head.id)) {
            return Ok(Some((pos, head)));
        }
        let Some(next) = self.first(source, pos.saturating_add(1)..source.size()).await? else {
            return Ok(None);
        };
        Ok(head_at(source, next.pos).await?.map(|head| (next.pos, head)))
    }

    /// The cluster at `pos`, if there is one: when it begins, and where.
    async fn cluster(&self, source: &Source, pos: u64) -> Result<Option<Start>> {
        let Some(head) = head_at(source, pos).await?.filter(|head| head.id == CLUSTER) else {
            return Ok(None);
        };
        let mut next = pos + head.header;
        for _ in 0..FEW {
            let Some(part) = head_at(source, next).await? else {
                break;
            };
            let data = next + part.header;
            match (part.id, part.len) {
                (TIMESTAMP, Some(len)) if len <= 8 => {
                    let ticks = number(&source.bytes(data, len).await?);
                    let time = self.shown(i64::try_from(ticks).unwrap_or(i64::MAX));
                    return Ok(Some(Start { time, pos }));
                }
                (other, Some(len)) if OTHERS.contains(&other) => next = data.saturating_add(len),
                _ => break,
            }
        }
        Ok(None)
    }
}

/// Has fetched what is read bit by bit.
#[derive(Default)]
struct Ahead {
    until: u64,
    reader: Option<Reader>,
}

impl Ahead {
    fn at(&mut self, source: &Source, pos: u64) {
        if pos >= self.until {
            self.until = pos.saturating_add(STRETCH);
            self.reader = source.ahead(pos..self.until);
        }
    }
}

/// Goes through a stretch of the file from block to block, without what is in them.
struct Blocks {
    pos: u64,
    end: u64,
    /// The cluster it is in, and the time that those in it count from, in ticks.
    cluster: u64,
    base: i64,
    ahead: Ahead,
}

/// What a block says of itself: whose it is, when that is shown, in milliseconds, and
/// whether others are needed for it.
struct Told {
    track: u64,
    time: i64,
    key: bool,
}

impl Blocks {
    /// The stretch begins with a cluster.
    fn new(stretch: Range<u64>) -> Self {
        let Range { start, end } = stretch;
        Blocks { pos: start, end, cluster: start, base: 0, ahead: Ahead::default() }
    }

    async fn next(&mut self, film: &Film, source: &Source) -> Result<Option<Told>> {
        while self.pos < self.end {
            self.ahead.at(source, self.pos);
            let Some((begins, head)) = film.element(source, self.pos).await? else {
                break;
            };
            let data = begins + head.header;
            self.pos = match (head.id, head.len) {
                (CLUSTER, _) => {
                    self.cluster = begins;
                    data
                }
                (EBML | SEGMENT, _) | (_, None) => break,
                (_, Some(len)) => data.saturating_add(len),
            };
            match (head.id, head.len) {
                (TIMESTAMP, Some(len)) if len <= 8 => {
                    self.base = number(&source.bytes(data, len).await?) as i64;
                }
                (SIMPLE_BLOCK | BLOCK_GROUP, _) => {
                    if let Some((track, ticks, key)) = film.block(source, &head, data).await? {
                        let time = film.shown(self.base.saturating_add(i64::from(ticks)));
                        return Ok(Some(Told { track, time, key }));
                    }
                }
                _ => {}
            }
        }
        self.pos = self.end;
        Ok(None)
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
