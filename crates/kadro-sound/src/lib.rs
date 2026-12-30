//! The sounds of films that not every system can play by itself, or plays badly:
//! Dolby Digital (AC-3, E-AC-3), Dolby TrueHD, DTS, Apple's ALAC, the MP2 of television,
//! and others where they have more channels than the system can do.
//!
//! A player plays what its system has decoders for, and may refuse the whole film
//! for a sound it knows none for: Windows' does. A [`Decoder`] makes samples of
//! such a sound; the crate that knows the player hands them to it (`kadro-mf` on
//! Windows, `kadro-stream` on Android).
//!
//! What cannot be told from the film itself is not made up: a damaged packet is
//! silence as long as it was, and a sound nothing can be made of gives nothing.

mod aac;
mod ac3;
mod alac;
mod bits;
mod counter;
mod dts;
mod flac;
mod frames;
mod mp2;
mod opus;
mod pcm;
mod truehd;
mod vorbis;

use std::panic::{AssertUnwindSafe, catch_unwind};

pub use counter::Counter;
pub use pcm::Pcm;

/// The unit times are told in: so many of them are a second.
pub const SECOND: i64 = 10_000_000;

/// How far a packet's own time may be off the time counted by samples. Containers
/// round their times, up to a millisecond; more than this is a gap or a jump.
const SLACK: i64 = SECOND * 40 / 1000;

/// Speakers, with the bits Windows and WAVE files have for them.
mod speaker {
    pub const FRONT_LEFT: u32 = 1;
    pub const FRONT_RIGHT: u32 = 1 << 1;
    pub const FRONT_CENTER: u32 = 1 << 2;
    pub const LOW: u32 = 1 << 3;
    pub const BACK_LEFT: u32 = 1 << 4;
    pub const BACK_RIGHT: u32 = 1 << 5;
    pub const FRONT_LEFT_OF_CENTER: u32 = 1 << 6;
    pub const FRONT_RIGHT_OF_CENTER: u32 = 1 << 7;
    pub const BACK_CENTER: u32 = 1 << 8;
    pub const SIDE_LEFT: u32 = 1 << 9;
    pub const SIDE_RIGHT: u32 = 1 << 10;
    pub const TOP_CENTER: u32 = 1 << 11;
    pub const TOP_FRONT_LEFT: u32 = 1 << 12;
    pub const TOP_FRONT_CENTER: u32 = 1 << 13;
    pub const TOP_FRONT_RIGHT: u32 = 1 << 14;
    pub const TOP_BACK_LEFT: u32 = 1 << 15;
    pub const TOP_BACK_RIGHT: u32 = 1 << 17;
}

/// What a sound is coded as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Format {
    /// AC-3 or E-AC-3: the packets themselves say which. Of what has more than 5.1
    /// channels the 5.1 are decoded, which is a mix of all of them.
    Ac3,
    /// DTS, and of its extensions (DTS-HD among them) the DTS they build on.
    Dts,
    TrueHd,
    /// AAC, with the `AudioSpecificConfig` its file has. In transport streams its frames
    /// have heads, and a packet may begin anywhere in one.
    Aac {
        setup: Vec<u8>,
        heads: bool,
    },
    /// Opus, with the `OpusHead` its file has.
    Opus(Vec<u8>),
    /// Vorbis, with the first and the third of the packets its file begins with.
    Vorbis {
        head: Vec<u8>,
        setup: Vec<u8>,
    },
    /// FLAC, with so many samples a second. Its packets are whole frames.
    Flac {
        rate: u32,
    },
    /// ALAC, with what its file has for the decoder (its "magic cookie").
    Alac(Vec<u8>),
    /// MP2, the second layer of MPEG audio. Its packets are whole frames.
    Mp2,
    /// Samples as they are.
    Pcm(Pcm),
}

impl Format {
    /// The speakers a sound of so many channels is most likely for, as in
    /// [`Sound::speakers`]. What is decoded may say otherwise.
    pub fn speakers(&self, channels: u32) -> u32 {
        let most = match self {
            Format::Mp2 => 2,
            Format::Ac3 | Format::Dts => 6,
            _ => 8,
        };
        let channels = channels.clamp(1, most) as usize;
        let speakers = match self {
            Format::Opus(_) | Format::Vorbis { .. } => opus::speakers(channels),
            Format::Flac { .. } | Format::Pcm(_) => wave(channels),
            Format::Alac(_) => alac::speakers(channels),
            Format::Ac3 | Format::Dts | Format::TrueHd | Format::Aac { .. } | Format::Mp2 => usual(channels),
        };
        speakers.iter().fold(0, |all, one| all | one)
    }
}

/// A stretch of sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    /// When it begins, in parts of a [`SECOND`].
    pub time: i64,
    /// Samples a second, in every channel.
    pub rate: u32,
    /// The speakers it is for, as the bits `WAVEFORMATEXTENSIBLE` has for them.
    pub speakers: u32,
    /// One sample for each speaker in the order of their bits, then the next ones.
    /// They are between -1 and 1, but for the loudest places of some films.
    pub samples: Vec<f32>,
}

/// The two speakers everybody has.
pub const STEREO: u32 = speaker::FRONT_LEFT | speaker::FRONT_RIGHT;

impl Sound {
    pub fn channels(&self) -> usize {
        self.speakers.count_ones() as usize
    }

    /// The same sound for two speakers.
    pub fn stereo(&self) -> Sound {
        self.on(STEREO)
    }

    /// The same sound for these speakers. Those it has already are as loud as they were,
    /// and what the others had is added to them, so voices stay as loud beside the
    /// music as they are meant to be; systems that turn everything down for it leave
    /// films far too quiet. The low channel is for a speaker of its own.
    pub fn on(&self, speakers: u32) -> Sound {
        if self.speakers == speakers {
            return self.clone();
        }
        let place = |speaker: u32| (speakers & (speaker - 1)).count_ones() as usize;
        // From where to where, and how loud.
        let mut parts = Vec::new();
        for (from, speaker) in each(self.speakers).enumerate() {
            let heard = shares(speaker, self.speakers, speakers).into_iter().flatten();
            parts.extend(heard.map(|(speaker, loud)| (from, place(speaker), loud)));
        }
        let (channels, wanted) = (self.channels().max(1), speakers.count_ones() as usize);
        let mut samples = vec![0.0; self.samples.len() / channels * wanted];
        let all = self.samples.chunks_exact(channels).zip(samples.chunks_exact_mut(wanted.max(1)));
        for (had, made) in all {
            for (from, to, loud) in &parts {
                made[*to] += had[*from] * loud;
            }
        }
        Sound { time: self.time, rate: self.rate, speakers, samples }
    }

    /// How long it is, in parts of a [`SECOND`].
    pub fn length(&self) -> i64 {
        length(self.samples.len() / self.channels().max(1), self.rate)
    }
}

/// The speakers in a set of them, in the order of their bits.
fn each(speakers: u32) -> impl Iterator<Item = u32> {
    (0..u32::BITS).map(|bit| 1 << bit).filter(move |speaker| speakers & speaker != 0)
}

/// Where what a speaker has, out of those a sound is for, is heard when there are only
/// the `wanted` ones, and how loud.
fn shares(speaker: u32, had: u32, wanted: u32) -> [Option<(u32, f32)>; 2] {
    use speaker::*;
    const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;
    const BACK: u32 = BACK_LEFT | BACK_RIGHT;
    const SIDES: u32 = SIDE_LEFT | SIDE_RIGHT;
    if wanted & speaker != 0 {
        return [Some((speaker, 1.0)), None];
    }
    if speaker == LOW {
        return [None; 2];
    }
    if wanted & STEREO != STEREO {
        // There is only one.
        return [each(wanted).next().map(|one| (one, HALF)), None];
    }
    // A pair of surrounds stands in for the other one, and is as loud where that has
    // nothing of its own.
    let other = match speaker {
        SIDE_LEFT => BACK_LEFT,
        SIDE_RIGHT => BACK_RIGHT,
        BACK_LEFT => SIDE_LEFT,
        BACK_RIGHT => SIDE_RIGHT,
        _ => 0,
    };
    if wanted & other != 0 {
        return [Some((other, if had & other == 0 { 1.0 } else { HALF })), None];
    }
    let behind = [BACK, SIDES].into_iter().find(|pair| wanted & pair == *pair);
    let (left, right, loud) = match speaker {
        // The only one there is.
        FRONT_CENTER if had & STEREO == 0 => (true, true, 1.0),
        FRONT_CENTER => (true, true, HALF),
        BACK_LEFT | SIDE_LEFT | FRONT_LEFT_OF_CENTER | TOP_FRONT_LEFT | TOP_BACK_LEFT => (true, false, HALF),
        BACK_RIGHT | SIDE_RIGHT | FRONT_RIGHT_OF_CENTER | TOP_FRONT_RIGHT | TOP_BACK_RIGHT => {
            (false, true, HALF)
        }
        BACK_CENTER if behind.is_some() => (true, true, HALF),
        _ => (true, true, HALF * HALF),
    };
    let pair = match (speaker, behind) {
        (BACK_CENTER | TOP_BACK_LEFT | TOP_BACK_RIGHT, Some(behind)) => behind,
        _ => STEREO,
    };
    let mut pair = each(pair);
    [left, right].map(|one| pair.next().filter(|_| one).map(|speaker| (speaker, loud)))
}

/// What a decoder of one format gives.
struct Piece {
    /// The time of the packet it begins in, for the first one that begins there.
    time: Option<i64>,
    rate: u32,
    speakers: u32,
    samples: Vec<f32>,
}

trait Coded: Send {
    /// Decodes a packet that is heard at `time`, and whatever of the packets before
    /// it was left.
    fn decode(&mut self, packet: &[u8], time: Option<i64>, pieces: &mut Vec<Piece>);
}

/// Decodes a film's sound, packet by packet.
pub struct Decoder {
    format: Format,
    coded: Box<dyn Coded>,
    clock: Option<Clock>,
}

/// Counts time by samples.
struct Clock {
    began: i64,
    rate: u32,
    samples: usize,
}

impl Clock {
    fn now(&self) -> i64 {
        self.began + length(self.samples, self.rate)
    }
}

impl Decoder {
    /// Nothing for what cannot be decoded.
    pub fn new(format: Format) -> Option<Decoder> {
        Some(Decoder { coded: coded(&format)?, format, clock: None })
    }

    pub fn format(&self) -> &Format {
        &self.format
    }

    /// What follows is from another place of the film.
    pub fn reset(&mut self) {
        // A decoder of the format was made before.
        if let Some(coded) = coded(&self.format) {
            self.coded = coded;
        }
        self.clock = None;
    }

    /// Decodes the next packet, heard at `time`: without one it is behind the packet
    /// before it. A container's packets are whole frames as a rule; what is cut
    /// otherwise is put together again.
    pub fn decode(&mut self, packet: &[u8], time: Option<i64>) -> Vec<Sound> {
        let mut pieces = Vec::new();
        // The decoders take what a file holds, and a file may hold anything. None is
        // known to panic; should one, it is worth a gap in the sound, not the film.
        let decoded = catch_unwind(AssertUnwindSafe(|| self.coded.decode(packet, time, &mut pieces)));
        if decoded.is_err() {
            log::error!("a sound's decoder failed at {time:?}");
            self.reset();
        }
        pieces.into_iter().filter_map(|piece| self.timed(piece)).collect()
    }

    fn timed(&mut self, piece: Piece) -> Option<Sound> {
        let Piece { time, rate, speakers, mut samples } = piece;
        let channels = speakers.count_ones() as usize;
        if rate == 0 || channels == 0 || samples.len() < channels {
            return None;
        }
        let counted = self.clock.as_ref().map(Clock::now);
        let mut time = match (time, counted) {
            (Some(time), Some(counted)) if (time - counted).abs() <= SLACK => counted,
            (Some(time), _) => time,
            (None, counted) => counted?,
        };
        let count = samples.len() / channels;
        match &mut self.clock {
            Some(clock) if Some(time) == counted && clock.rate == rate => clock.samples += count,
            clock => *clock = Some(Clock { began: time, rate, samples: count }),
        }
        // What an encoder put before the film's beginning.
        if time < 0 {
            let before = (time.unsigned_abs() as u128 * rate as u128).div_ceil(SECOND as u128) as usize;
            if before >= count {
                return None;
            }
            samples.drain(..before * channels);
            time += length(before, rate);
        }
        Some(Sound { time, rate, speakers, samples })
    }
}

fn coded(format: &Format) -> Option<Box<dyn Coded>> {
    Some(match format {
        Format::Ac3 => Box::new(ac3::Ac3::new()?),
        Format::Dts => Box::new(dts::Dts::default()),
        Format::TrueHd => Box::new(truehd::TrueHd::new()?),
        Format::Aac { setup, heads } => Box::new(aac::Aac::new(setup, *heads)?),
        Format::Opus(head) => Box::new(opus::Opus::new(head)?),
        Format::Vorbis { head, setup } => Box::new(vorbis::Vorbis::new(head, setup)?),
        Format::Flac { rate } => Box::new(flac::Flac::new(*rate)),
        Format::Alac(told) => Box::new(alac::Alac::new(told)?),
        Format::Mp2 => Box::new(mp2::Mp2::default()),
        Format::Pcm(pcm) => Box::new(pcm.known().then_some(*pcm)?),
    })
}

/// How long so many samples are.
fn length(samples: usize, rate: u32) -> i64 {
    (samples as i128 * SECOND as i128 / rate.max(1) as i128) as i64
}

/// The speakers films with so many channels have, in the order Dolby and DTS tell
/// them.
fn usual(channels: usize) -> &'static [u32] {
    use speaker::*;
    match channels {
        0 => &[],
        1 => &[FRONT_CENTER],
        2 => &[FRONT_LEFT, FRONT_RIGHT],
        3 => &[FRONT_LEFT, FRONT_RIGHT, FRONT_CENTER],
        4 => &[FRONT_LEFT, FRONT_RIGHT, SIDE_LEFT, SIDE_RIGHT],
        5 => &[FRONT_LEFT, FRONT_RIGHT, FRONT_CENTER, SIDE_LEFT, SIDE_RIGHT],
        6 => &[FRONT_LEFT, FRONT_RIGHT, FRONT_CENTER, LOW, SIDE_LEFT, SIDE_RIGHT],
        7 => &[FRONT_LEFT, FRONT_RIGHT, FRONT_CENTER, LOW, SIDE_LEFT, SIDE_RIGHT, BACK_CENTER],
        _ => &[FRONT_LEFT, FRONT_RIGHT, FRONT_CENTER, LOW, SIDE_LEFT, SIDE_RIGHT, BACK_LEFT, BACK_RIGHT],
    }
}

/// The speakers of so many channels in WAVE files, and in FLAC: both have them in the
/// order of their bits.
fn wave(channels: usize) -> &'static [u32] {
    use speaker::*;
    match channels {
        4 => &[FRONT_LEFT, FRONT_RIGHT, BACK_LEFT, BACK_RIGHT],
        5 => &[FRONT_LEFT, FRONT_RIGHT, FRONT_CENTER, BACK_LEFT, BACK_RIGHT],
        6 => &[FRONT_LEFT, FRONT_RIGHT, FRONT_CENTER, LOW, BACK_LEFT, BACK_RIGHT],
        7 => &[FRONT_LEFT, FRONT_RIGHT, FRONT_CENTER, LOW, BACK_CENTER, SIDE_LEFT, SIDE_RIGHT],
        8.. => &[FRONT_LEFT, FRONT_RIGHT, FRONT_CENTER, LOW, BACK_LEFT, BACK_RIGHT, SIDE_LEFT, SIDE_RIGHT],
        few => usual(few),
    }
}

/// No film is meant to be as loud as this. Damaged packets may tell of far more.
const LOUDEST: f32 = 4.0;

/// The samples of channels that are for `speakers`, in the order a [`Sound`] has
/// them. A channel without a speaker (0) is left out.
fn weave(speakers: &[u32], count: usize, sample: impl Fn(usize, usize) -> f32) -> (u32, Vec<f32>) {
    let mut order: Vec<usize> = (0..speakers.len()).filter(|&channel| speakers[channel] != 0).collect();
    order.sort_by_key(|&channel| speakers[channel]);
    order.dedup_by_key(|channel| speakers[*channel]);
    let all = order.iter().fold(0, |all, &channel| all | speakers[channel]);
    let mut samples = Vec::with_capacity(count * order.len());
    for at in 0..count {
        samples.extend(order.iter().map(|&channel| sample(channel, at).clamp(-LOUDEST, LOUDEST)));
    }
    (all, samples)
}
