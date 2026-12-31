//! MP4 and QuickTime. Android's player reads them well, but there are sounds in them that it
//! has no decoder for, and one kind keeps it from playing the film at all.
//!
//! Tables say where everything is. So nothing is looked for: each picture, and each packet
//! of a sound, is read where it is, in the order of their times.

use std::{ops::Range, sync::Arc};

use kadro_sound::{Format, Pcm, SECOND};

use super::{
    APART, Can, Cluster, ENTRIES, FIELD, MS, Mark, PIECE, Start,
    matroska::{self, PICTURE, SOUND, element, float, number, text},
    rounded,
    sounds::{Line, Voice, Way},
};
use crate::{
    Index, Result,
    index::{
        Source,
        mp4::{At, MP2, Samples, boxes, describe, descriptor, find, handler, movie, scale_of, shift, tables},
        tracks::Kind,
    },
};

/// How long before the sound that is wanted a decoder begins: it needs the packet before.
const LEAD: i64 = SECOND / 20;
/// A sound that comes so many seconds before its picture is noticed (EBU R 37).
const NOTICED: f64 = 0.04;
/// No picture is larger, and no packet.
const LARGEST: u64 = 32 * 1024 * 1024;

pub struct Film {
    /// In seconds.
    pub duration: f64,
    /// Its picture, then its sounds, by the numbers they have in a cluster.
    tracks: Vec<Track>,
    /// The keyframes a player can go to: their moments, and their numbers.
    starts: Vec<Start>,
    pub index: Arc<Index>,
    /// Whether the player finds its picture in an MP4, and gets as far as that.
    pub shows: bool,
}

/// The picture or a sound, and what a Matroska says of it.
struct Track {
    codec: &'static str,
    /// What is for its decoder.
    setup: Vec<u8>,
    more: Vec<Vec<u8>>,
    samples: Samples,
    /// What its decoder gives first is not part of it, for so long, in parts of a
    /// [`SECOND`]. A Matroska counts from there.
    early: i64,
}

impl Film {
    pub async fn open(source: &Source, can: Can) -> Result<Option<(Self, Vec<Voice>)>> {
        let Some(moov) = tables(source).await? else {
            return Ok(None);
        };
        Ok(Self::of(&moov, source.size(), can))
    }

    /// By what the file says of its tracks. Nothing if the player gets along with it.
    fn of(moov: &[u8], size: u64, can: Can) -> Option<(Self, Vec<Voice>)> {
        let (found, scale) = (movie(moov)?, scale_of(moov));
        let index = Index::new(found.duration, found.points, size)?;
        let traks = || boxes(moov).filter(|(kind, _)| kind == b"trak").map(|(_, trak)| trak);
        let shown = traks().find(|trak| handler(trak) == Some(b"vide")).filter(|trak| is_upright(trak))?;
        let (code, entry) = entry(shown)?;
        let shows = can.packets || (&code != b"vp09" || can.vp9_in_mp4) && !traks().any(has_alac);
        let sounds = traks().filter_map(|trak| sound(trak, scale, can));
        let (sounds, voices): (Vec<_>, Vec<_>) = sounds.unzip();
        let lost = voices.iter().any(|voice| voice.lost && voice.way != Way::Not);
        // Who takes packets passes over the lists of edits. But it may know a sound that does not
        // come along.
        let is_moved = |trak| shift(trak, scale).abs() > NOTICED;
        let moved = || is_moved(shown) || traks().filter(|trak| handler(trak) == Some(b"soun")).any(is_moved);
        let along = || voices.iter().all(|voice| voice.way != Way::Not);
        if shows && !lost && !(can.packets && along() && moved()) {
            return None;
        }
        let mut tracks = vec![picture(shown, scale, &code, entry)?];
        tracks.extend(sounds);
        let starts = starts(&tracks[0].samples, index.duration);
        let film = Film { duration: index.duration, tracks, starts, index: Arc::new(index), shows };
        (!film.starts.is_empty()).then_some((film, voices))
    }

    /// Leaves out the sounds that do not come along.
    pub fn keep(&mut self, mut comes: impl FnMut(usize) -> bool) {
        let tracks = std::mem::take(&mut self.tracks).into_iter().enumerate();
        self.tracks = tracks.filter(|(at, _)| *at == 0 || comes(at - 1)).map(|(_, track)| track).collect();
    }

    /// The moments of the index, in milliseconds.
    pub fn moments(&self) -> Vec<u64> {
        self.starts.iter().map(|start| start.time as u64).collect()
    }

    pub fn picture(&self) -> Vec<u8> {
        self.tracks[0].entry(1)
    }

    pub fn sound(&self, number: usize, id: u8) -> Vec<u8> {
        self.tracks[number + 1].entry(id)
    }

    /// The way a player takes to a moment, in milliseconds.
    pub fn way_at(&self, time: i64) -> u64 {
        Start::before(&self.starts, time)
    }

    /// Where a way begins: instead of a place there is the number of its keyframe.
    pub fn start(&self, way: u64) -> Start {
        self.starts[way as usize]
    }
}

impl Track {
    fn entry(&self, id: u8) -> Vec<u8> {
        let kind = if id == 1 { PICTURE } else { SOUND };
        matroska::track(id, kind, self.codec, &self.setup, &self.more)
    }
}

/// What a track is, if that is the same all along.
fn entry(trak: &[u8]) -> Option<([u8; 4], &[u8])> {
    let entries = find(trak, &[b"mdia", b"minf", b"stbl", b"stsd"])?;
    (word(entries, 4)? == 1).then(|| boxes(&entries[8..]).next())?
}

/// Whether a track is ALAC. Android's reader ends right away, and with it all that is played
/// on the device, if there is something behind the box for its decoder: FFmpeg writes how many
/// bits it has a second there.
fn has_alac(trak: &[u8]) -> bool {
    let entries = find(trak, &[b"mdia", b"minf", b"stbl", b"stsd"]).and_then(|entries| entries.get(8..));
    boxes(entries.unwrap_or_default()).any(|(kind, _)| &kind == b"alac")
}

fn half(data: &[u8], at: usize) -> Option<u32> {
    Some(u16::from_be_bytes(*data.get(at..)?.first_chunk()?).into())
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*data.get(at..)?.first_chunk()?))
}

/// Whether the picture of a track is shown the way it is stored: phones turn it. Readers of
/// Matroska do not.
fn is_upright(trak: &[u8]) -> bool {
    let read = || {
        let head = find(trak, &[b"tkhd"])?;
        let matrix = if *head.first()? == 1 { 52 } else { 40 };
        let part = |at: usize| Some(word(head, matrix + at * 4)?.cast_signed());
        Some(part(0)? >= 0 && part(1)? == 0 && part(3)? == 0 && part(4)? >= 0)
    };
    read().unwrap_or(false)
}

/// The picture of a film, if a player of Matroska knows it.
fn picture(trak: &[u8], scale: f64, code: &[u8; 4], entry: &[u8]) -> Option<Track> {
    let parts = entry.get(78..)?;
    let part = |kind| find(parts, &[kind]);
    let (codec, setup): (_, &[u8]) = match code {
        b"avc1" | b"avc3" => ("V_MPEG4/ISO/AVC", part(b"avcC")?),
        b"hvc1" | b"hev1" => ("V_MPEGH/ISO/HEVC", part(b"hvcC")?),
        b"av01" => ("V_AV1", part(b"av1C")?),
        b"vp09" => ("V_VP9", &[]),
        b"mp4v" => match descriptor(part(b"esds")?)? {
            (0x20, setup) => ("V_MPEG4/ISO/ASP", setup),
            _ => return None,
        },
        _ => return None,
    };
    let (width, height) = (half(entry, 24)?, half(entry, 26)?);
    let mut video = vec![number(0xb0, width.into()), number(0xba, height.into())];
    // The shape of a pixel, if that is no square.
    if let Some((wide, high)) = part(b"pasp").and_then(|shape| Some((word(shape, 0)?, word(shape, 4)?)))
        && wide != high
        && wide > 0
        && high > 0
    {
        let shown = u64::from(width) * u64::from(wide) / u64::from(high);
        video.extend([number(0x54b0, shown), number(0x54ba, height.into())]);
    }
    if let Some(colour) = part(b"colr").filter(|colour| colour.starts_with(b"ncl")) {
        let full = colour.starts_with(b"nclx") && colour.get(10).is_some_and(|flags| flags & 0x80 != 0);
        let parts = [
            number(0x55b1, half(colour, 8)?.into()),
            number(0x55b9, if full { 2 } else { 1 }),
            number(0x55ba, half(colour, 6)?.into()),
            number(0x55bb, half(colour, 4)?.into()),
        ];
        video.push(element(0x55b0, &parts.concat()));
    }
    Some(Track {
        codec,
        setup: setup.to_vec(),
        more: vec![element(0xe0, &video.concat())],
        samples: Samples::of(trak, scale, None)?,
        early: 0,
    })
}

/// A sound of a film, and what the film says of it. `scale` is the movie's.
fn sound(trak: &[u8], scale: f64, can: Can) -> Option<(Track, Voice)> {
    let told = describe(trak, scale)?;
    let Kind::Sound(sound) = told.kind else {
        return None;
    };
    let (rate, channels) = (sound.sample_rate, sound.channels);
    let coded = entry(trak).and_then(|(code, entry)| Coded::of(&code, entry, rate, channels, can));
    let mut coded = coded.unwrap_or_default();
    let mut pcm = None;
    if can.packets {
        (coded, pcm) = coded.plainly(&told.format);
        let unseen = entry(trak).is_some_and(|(code, entry)| is_unseen(&code, entry));
        coded.lost = unseen;
    }
    // What a sample of each channel takes, where they are not coded.
    let frame = match &coded.way {
        Way::Decoded(Format::Pcm(pcm)) => Some(pcm.channels * pcm.bits / 8),
        _ if let Some(pcm) = pcm => Some(pcm.channels * pcm.bits / 8),
        _ if coded.codec == PLAIN => Some(channels * 2),
        _ => None,
    };
    let samples = Samples::of(trak, scale, frame);
    let way = match coded.way {
        Way::Decoded(_) if !can.samples => Way::Not,
        Way::Plain if coded.codec == PLAIN && !can.samples && !can.packets => Way::Not,
        _ if samples.is_none() => Way::Not,
        way => way,
    };
    let mut audio = vec![float(0xb5, f64::from(rate)), number(0x9f, u64::from(channels))];
    let bits = pcm.map_or(16, |pcm| pcm.bits);
    audio.extend(coded.codec.starts_with("A_PCM").then(|| number(0x6264, bits.into())));
    let mut more = vec![element(0xe1, &audio.concat())];
    more.extend(told.language.as_deref().map(|language| text(0x22_b59c, language)));
    if coded.early > 0 {
        // Whoever begins in the middle needs 80 ms more in front.
        more.extend([number(0x56aa, coded.early as u64 * 100), number(0x56bb, 80_000_000)]);
    }
    let track = Track {
        codec: coded.codec,
        setup: coded.setup,
        more,
        samples: samples.unwrap_or_default(),
        early: coded.early,
    };
    let voice = Voice { format: told.format, way, lost: coded.lost, rate, channels, language: told.language };
    Some((track, voice))
}

/// Samples of 16 bits, the lower byte first.
const PLAIN: &str = "A_PCM/INT/LIT";

/// How the sound of a track is coded, and what a Matroska calls that if it comes along as
/// it is.
struct Coded {
    way: Way,
    codec: &'static str,
    setup: Vec<u8>,
    early: i64,
    lost: bool,
}

impl Default for Coded {
    fn default() -> Self {
        Coded { way: Way::Not, codec: "", setup: Vec::new(), early: 0, lost: true }
    }
}

impl Coded {
    /// By the entry of its track.
    fn of(code: &[u8; 4], entry: &[u8], rate: u32, channels: u32, can: Can) -> Option<Self> {
        // QuickTime has longer ones, and puts what is for the decoder into a box of its own.
        let start = [28, 44, 64].get(half(entry, 8)? as usize).copied().unwrap_or(28);
        let parts = entry.get(start..).unwrap_or_default();
        let part = |kind| find(parts, &[kind]).or_else(|| find(parts, &[b"wave", kind]));
        let plain = |codec, setup: Vec<u8>| {
            Some(Coded { way: Way::Plain, codec, setup, lost: false, ..Coded::default() })
        };
        let decoded = |format| Some(Coded { way: Way::Decoded(format), ..Coded::default() });
        // The system may have a decoder of its own for these.
        let ac3 = |name| {
            let lost = !(can.decodes)(name);
            Some(Coded { way: Way::Decoded(Format::Ac3), lost, ..Coded::default() })
        };
        // It takes this for MP3 in any case.
        let mp2 = || match can.plays_mp2() {
            true => Some(Coded { lost: true, ..plain("A_MPEG/L2", Vec::new())? }),
            false => decoded(Format::Mp2),
        };
        match code {
            b"mp4a" => match descriptor(part(b"esds")?)? {
                (0x40 | 0x66..=0x68, setup) => match kadro_aac::setting(setup) {
                    // It has a number for its speakers, or a list of them, which players do not
                    // read: then the film does not open.
                    Some(0) if channels > 2 => decoded(Format::Aac { setup: setup.to_vec(), heads: false }),
                    Some(7..) => decoded(Format::Aac { setup: setup.to_vec(), heads: false }),
                    _ => plain("A_AAC", setup.to_vec()),
                },
                (MP2, _) => mp2(),
                (0x69 | 0x6b, _) => plain("A_MPEG/L3", Vec::new()),
                (0xa5, _) => ac3("AC-3"),
                (0xa6, _) => ac3("E-AC-3"),
                (0xa9..=0xac, _) => decoded(Format::Dts),
                _ => None,
            },
            b".mp2" => mp2(),
            b".mp3" | b"ms\0\x55" => plain("A_MPEG/L3", Vec::new()),
            b"ac-3" => ac3("AC-3"),
            b"ec-3" => ac3("E-AC-3"),
            b"dtsc" | b"dtsh" | b"dtsl" | b"dtse" => decoded(Format::Dts),
            b"mlpa" => decoded(Format::TrueHd),
            b"Opus" => {
                let head = opus(part(b"dOps")?)?;
                if channels > 2 {
                    return decoded(Format::Opus(head));
                }
                let early = i64::from(u16::from_le_bytes([head[10], head[11]])) * SECOND / 48_000;
                Some(Coded { early, ..plain("A_OPUS", head)? })
            }
            b"fLaC" => plain("A_FLAC", [b"fLaC", part(b"dfLa")?.get(4..)?].concat()),
            b"alac" => decoded(Format::Alac(part(b"alac")?.get(4..)?.to_vec())),
            _ => {
                let pcm = pcm(code, entry, parts, rate, channels)?;
                // One it knows, by either name.
                let lost = pcm.bits != 16 || !matches!(code, b"sowt" | b"twos");
                if pcm.bits == 16 && !pcm.big {
                    return Some(Coded { lost, ..plain(PLAIN, Vec::new())? });
                }
                Some(Coded { lost, ..decoded(Format::Pcm(pcm))? })
            }
        }
    }
}

impl Coded {
    /// The same for who decodes it by itself, and takes it as a Matroska has it. If it is not
    /// coded, it tells how it is.
    fn plainly(self, format: &str) -> (Self, Option<Pcm>) {
        let Way::Decoded(coded) = self.way else {
            return (self, None);
        };
        let (codec, setup, pcm) = match coded {
            Format::Ac3 if format == "E-AC-3" => ("A_EAC3", Vec::new(), None),
            Format::Ac3 => ("A_AC3", Vec::new(), None),
            Format::Dts => ("A_DTS", Vec::new(), None),
            Format::TrueHd => ("A_TRUEHD", Vec::new(), None),
            Format::Mp2 => ("A_MPEG/L2", Vec::new(), None),
            Format::Aac { setup, .. } => ("A_AAC", setup, None),
            Format::Opus(head) => ("A_OPUS", head, None),
            Format::Alac(told) => ("A_ALAC", told, None),
            Format::Pcm(pcm) if pcm.float && !pcm.big => ("A_PCM/FLOAT/IEEE", Vec::new(), Some(pcm)),
            Format::Pcm(pcm) if !pcm.float && pcm.big => ("A_PCM/INT/BIG", Vec::new(), Some(pcm)),
            Format::Pcm(pcm) if !pcm.float => (PLAIN, Vec::new(), Some(pcm)),
            _ => return (Coded::default(), None),
        };
        (Coded { way: Way::Plain, codec, setup, ..self }, pcm)
    }
}

/// Whether Windows does not see a sound with this entry in an MP4, or does not open the film
/// for its sake.
fn is_unseen(code: &[u8; 4], entry: &[u8]) -> bool {
    let in_quicktime = half(entry, 8).is_some_and(|version| version > 0);
    matches!(code, b"alac" | b"dtsc" | b"dtsh" | b"dtsl" | b"dtse")
        || in_quicktime && matches!(code, b"ac-3" | b"ec-3" | b".mp2")
}

/// What Opus begins with elsewhere, out of its box here: there the lower bytes come first.
fn opus(told: &[u8]) -> Option<Vec<u8>> {
    let [_, channels, early @ .., _] = told.get(..11)? else {
        return None;
    };
    let mut head = b"OpusHead\x01".to_vec();
    head.push(*channels);
    let (early, rate, gain) = (&early[..2], &early[2..6], &early[6..8]);
    for number in [early, rate, gain] {
        head.extend(number.iter().rev());
    }
    // The family of its speakers, and where each of them is.
    head.extend(&told[10..]);
    Some(head)
}

/// Sound that is not coded, by its entry and the boxes in that.
fn pcm(code: &[u8; 4], entry: &[u8], parts: &[u8], rate: u32, channels: u32) -> Option<Pcm> {
    let lower_first = || {
        let told = find(parts, &[b"enda"]).or_else(|| find(parts, &[b"wave", b"enda"]));
        told.and_then(|told| half(told, 0)) == Some(1)
    };
    let (bits, float, big) = match code {
        b"sowt" | b"twos" => (half(entry, 18)?, false, code == b"twos"),
        b"in24" => (24, false, !lower_first()),
        b"in32" => (32, false, !lower_first()),
        b"fl32" => (32, true, !lower_first()),
        b"raw " => (half(entry, 18)?, false, true),
        b"lpcm" => {
            let flags = word(entry, 52)?;
            (word(entry, 48)?, flags & 1 != 0, flags & 2 != 0)
        }
        b"ipcm" | b"fpcm" => {
            let [.., flags, bits] = find(parts, &[b"pcmC"])?.get(..6)? else {
                return None;
            };
            (u32::from(*bits), code == b"fpcm", flags & 1 == 0)
        }
        _ => return None,
    };
    // Those of 8 bits have a sign in some of them, and Matroska has none.
    let known = matches!(bits, 16 | 24 | 32) || bits == 8 && code == b"raw ";
    known.then_some(Pcm { rate, channels, bits, float, big })
}

/// The keyframes to begin with in a film of so many seconds, by their moments.
fn starts(samples: &Samples, duration: f64) -> Vec<Start> {
    let length = (duration * 1000.0) as i64;
    let apart = APART.max((length as u64).div_ceil(ENTRIES)) as i64;
    let mut starts: Vec<Start> = Vec::new();
    for number in samples.keys(apart * MS) {
        let start = Start { time: rounded(samples.shown(number)), pos: number.into() };
        match starts.last() {
            // The first one is shown from the beginning on. Of a film that was cut some may be
            // hidden before that.
            None => starts.push(Start { time: 0, ..start }),
            Some(_) if start.time <= 0 => starts = vec![Start { time: 0, ..start }],
            Some(last) if start.time - last.time >= apart && start.time <= length => starts.push(start),
            _ => {}
        }
    }
    starts
}

/// Goes through a stretch of the film, by the times of what is in it.
pub struct Walk {
    /// Its picture and its sounds, as in [`Film::tracks`].
    lanes: Vec<Lane>,
    /// When the keyframe is shown that the way begins with.
    begins: i64,
    /// The time of the sound that came last.
    last: i64,
    /// Whose bytes it needs next, and which.
    wants: Option<(usize, Range<u64>)>,
}

/// A track on its way into a cluster.
struct Lane {
    /// Nothing when it is at its end, or nobody wants it.
    at: Option<At>,
    /// What is here of it, and from where on.
    held: Vec<u8>,
    from: u64,
}

impl Lane {
    fn data(&self, pos: u64, len: u64) -> Option<&[u8]> {
        let from = usize::try_from(pos.checked_sub(self.from)?).ok()?;
        self.held.get(from..from.checked_add(len as usize)?)
    }
}

impl Walk {
    /// Begins at `mark`: with the picture of that number, and the sounds that are not heard
    /// before its time. The first one of a way is told `from` when it goes, in milliseconds.
    pub fn new(film: &Film, mark: Mark, from: Option<i64>, cluster: &mut Cluster) -> Self {
        let tries = cluster.lines.iter().any(|line| matches!(line, Line::Tried(_)));
        let base = from.map_or(mark.base, |from| from * MS - LEAD);
        let lane = |(number, track): (usize, &Track)| {
            let at = match number.checked_sub(1) {
                None if tries => None,
                None => u32::try_from(mark.pos).ok().and_then(|number| track.samples.at(number)),
                Some(_) if cluster.lasts == 0 => None,
                Some(sound) => match cluster.lines.get(sound) {
                    None | Some(Line::Left) => None,
                    Some(_) => track.samples.from(base),
                },
            };
            Lane { at, held: Vec::new(), from: 0 }
        };
        let lanes: Vec<_> = film.tracks.iter().enumerate().map(lane).collect();
        let first = from.and(lanes[0].at).map(|at| film.tracks[0].samples.shown(at.number));
        let mut walk = Walk { lanes, begins: first.unwrap_or(i64::MIN), last: i64::MIN, wants: None };
        walk.go(film, cluster);
        walk
    }

    pub fn wants(&self) -> Range<u64> {
        self.wants.as_ref().map_or(0..0, |(_, stretch)| stretch.clone())
    }

    /// Takes in the bytes it wanted. There are fewer at the end of the file.
    pub fn feed(&mut self, film: &Film, bytes: &[u8], cluster: &mut Cluster) {
        if let Some((number, stretch)) = self.wants.take() {
            let lane = &mut self.lanes[number];
            (lane.held, lane.from) = (bytes.to_vec(), stretch.start);
            let needed = lane.at.map_or(0, |at| film.tracks[number].samples.packet(at).1);
            if (bytes.len() as u64) < needed {
                lane.at = None;
            }
        }
        self.go(film, cluster);
    }

    fn go(&mut self, film: &Film, cluster: &mut Cluster) {
        while !cluster.whole && self.step(film, cluster) {}
    }

    /// Takes in what comes next. Whether it had all it needs for that.
    fn step(&mut self, film: &Film, cluster: &mut Cluster) -> bool {
        let turns = self.lanes.iter().zip(&film.tracks).enumerate();
        let turns = turns.filter_map(|(number, (lane, track))| {
            let at = lane.at?;
            Some((track.samples.turn(at.number), number, at))
        });
        let Some((time, number, at)) = turns.min_by_key(|(time, number, _)| (*time, *number)) else {
            cluster.close();
            return true;
        };
        let track = &film.tracks[number];
        let samples = &track.samples;
        let shown = samples.shown(at.number);
        let picture = self.lanes[0].at.map_or(film.tracks[0].samples.count, |at| at.number);
        let mark = Mark { pos: picture.into(), base: time };
        // Of those that are heard at the same time all go into the same cluster.
        let ends = match number {
            0 => cluster.ends(Some(rounded(shown)), cluster.lasts.max(FIELD), mark),
            _ => time > self.last && cluster.ends(Some(rounded(time)), 2 * cluster.lasts, mark),
        };
        if ends {
            cluster.close();
            return true;
        }
        let (_, len) = samples.packet(at);
        // Pictures shown before the keyframe the way begins with are made from others that are
        // not here.
        if len <= LARGEST && (number > 0 || shown >= self.begins) {
            let Some(data) = self.lanes[number].data(at.pos, len) else {
                self.wants = Some((number, samples.piece(at, PIECE)));
                return false;
            };
            match number.checked_sub(1) {
                None => {
                    // Those that a cut hid are needed for others.
                    let write = |made: &mut Vec<u8>| made.extend_from_slice(data);
                    cluster.show(rounded(shown).max(0), samples.is_key(at.number), data.len(), write);
                }
                Some(sound) => cluster.hear(sound, Some(time + track.early), data),
            }
        }
        if number > 0 {
            self.last = time;
        }
        self.lanes[number].at = samples.next(at);
        true
    }
}
