//! The sounds of a film that its player knows no decoder for: it gets them as samples.
//!
//! What is read of a file twice has to be the same, down to where it is. So how many
//! samples a packet makes is told by the packet ([`Counter`]), whatever a decoder gives:
//! what is missing is silence. That is not much. One that begins in the middle of a film
//! needs a packet or two to be right.

use std::sync::Arc;

use kadro_sound::{Counter, Decoder, Format, SECOND, STEREO};

use super::matroska;

/// How many samples a block has at 48 kHz. Players take in so many blocks at a time,
/// however long they are, and are made for those of AAC.
const BLOCK: u32 = 1024;
/// The bytes of one at the most. Android's player takes 64 KiB.
const LARGEST: usize = 32 * 1024;
/// A packet whose time is further off than this comes behind a gap. Files round their
/// times.
const SLACK: i64 = SECOND * 40 / 1000;
/// Decoders have a clock of their own, which is none of our business: it begins at a
/// time from which nothing goes back beyond zero.
const HOUR: i64 = 3600 * SECOND;
/// So many packets tell what a sound is. The first one may be incomplete.
const TOLD: usize = 3;
/// How long before the first sample that is wanted a decoder begins. TrueHD can begin
/// about ten times a second, the others everywhere.
const WARM: i64 = SECOND / 5;

/// The speakers every player knows: one, 5.1 and 7.1, with the bits WAVE files have for
/// them.
const ONE: u32 = 1 << 2;
const SIX: u32 = 0x3f;
const EIGHT: u32 = 0x63f;
const BACK: u32 = 0x30;
const SIDES: u32 = 0x600;

/// How a sound of a film comes along.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    /// As it is.
    Plain,
    /// As samples.
    Decoded(Format),
    /// Not at all: nobody can play it.
    Not,
}

/// A sound of a film, and what the film says of it.
#[derive(Clone, Debug)]
pub struct Voice {
    /// What people call its format.
    pub format: String,
    pub way: Way,
    /// The player does not play it out of the film as it is, or not right.
    pub lost: bool,
    /// Samples a second, and channels. 0 where nobody knows.
    pub rate: u32,
    pub channels: u32,
    /// By the three letters of ISO 639-2, or a tag.
    pub language: Option<String>,
}

/// A sound that comes along decoded.
pub struct Plan {
    format: Format,
    counter: Counter,
    rate: u32,
    speakers: u32,
    /// The samples of a block, in each channel.
    block: usize,
}

impl Plan {
    /// For a sound that has so many samples a second for these speakers, and `each` in a
    /// packet, where all are alike.
    fn new(format: Format, rate: u32, speakers: u32, each: usize) -> Option<Self> {
        // What the system's players take.
        if !(8000..=192_000).contains(&rate) {
            return None;
        }
        let speakers = match speakers.count_ones() {
            0 => return None,
            1 => ONE,
            2 => STEREO,
            _ if speakers & SIDES == SIDES && speakers & BACK == BACK => EIGHT,
            _ => SIX,
        };
        let block = (u64::from(rate) * u64::from(BLOCK) / 48_000) as usize;
        let most = LARGEST / (speakers.count_ones() as usize * size_of::<i16>());
        Some(Plan {
            counter: Counter::new(&format, rate, each)?,
            format,
            rate,
            speakers,
            block: block.min(most),
        })
    }

    fn channels(&self) -> usize {
        self.speakers.count_ones() as usize
    }

    /// Bytes a second.
    pub fn bitrate(&self) -> u64 {
        u64::from(self.rate) * self.channels() as u64 * size_of::<i16>() as u64
    }

    /// Its entry in the list of tracks.
    pub fn entry(&self, id: u8, language: Option<&str>) -> Vec<u8> {
        matroska::samples(id, language, self.rate, self.channels() as u32)
    }

    /// How long so many samples are.
    fn length(&self, samples: usize) -> i64 {
        samples as i64 * SECOND / i64::from(self.rate)
    }
}

/// Finds out what a decoder makes of a sound, by its first packets.
pub struct Trial {
    format: Format,
    decoder: Option<Decoder>,
    /// The packets it got, and those something came of.
    got: usize,
    made: usize,
    /// What came of the last one: samples a second, speakers, and samples.
    last: Option<(u32, u32, usize)>,
}

impl Trial {
    pub fn new(format: &Format) -> Self {
        Trial { decoder: Decoder::new(format.clone()), format: format.clone(), got: 0, made: 0, last: None }
    }

    pub fn take(&mut self, packet: &[u8]) {
        let Some(decoder) = self.decoder.as_mut().filter(|_| self.made < TOLD) else {
            return;
        };
        self.got += 1;
        let made = decoder.decode(packet, Some(HOUR));
        if let Some(sound) = made.last() {
            let samples = made.iter().map(|sound| sound.samples.len() / sound.channels().max(1)).sum();
            self.last = Some((sound.rate, sound.speakers, samples));
            self.made += 1;
        }
    }

    /// Whether it needs no more of them.
    pub fn is_over(&self) -> bool {
        self.made >= TOLD || self.decoder.is_none()
    }

    /// What it found out. One that came by no packet goes by what the film says of the
    /// sound: samples a second, and channels. Nothing if the sound cannot be decoded.
    pub fn plan(self, rate: u32, channels: u32) -> Option<Plan> {
        self.decoder?;
        let (rate, speakers, each) = match self.last {
            Some(found) => found,
            None if self.got == 0 => (rate, self.format.speakers(channels), BLOCK as usize),
            None => return None,
        };
        Plan::new(self.format, rate, speakers, each)
    }
}

/// A sound that is decoded on its way into a cluster. In each cluster its clock begins
/// anew, and it has a block of its own at the end: so they are alike whenever they are
/// made.
#[derive(Default)]
pub struct Decoding {
    decoder: Option<Decoder>,
    /// When the first sample behind the last gap is heard, in parts of a [`SECOND`], and
    /// how many there were from there on.
    began: Option<i64>,
    given: usize,
    /// The last of them, which are in no block yet.
    held: Vec<i16>,
}

impl Decoding {
    /// For the cluster behind this one, which is complete: the decoder goes on there.
    pub fn go_on(&mut self) -> Self {
        Decoding { decoder: self.decoder.take(), ..Decoding::default() }
    }

    /// Decodes the packet heard at `time`, or behind the one before it. What is heard
    /// before `from` is left out. `write` gets each block, and when it is heard.
    pub fn take(
        &mut self,
        plan: &Plan,
        packet: &[u8],
        time: Option<i64>,
        from: i64,
        mut write: impl FnMut(i64, &[i16]),
    ) {
        let clock = self.began.map(|began| began + plan.length(self.given));
        let now = match (time, clock) {
            (Some(time), Some(clock)) if (time - clock).abs() <= SLACK => clock,
            (Some(time), _) => {
                self.end(plan, &mut write);
                (self.began, self.given) = (Some(time), 0);
                time
            }
            (None, Some(clock)) => clock,
            (None, None) => return,
        };
        let channels = plan.channels();
        let count = plan.counter.count(packet);
        self.given += count;
        if now + plan.length(count) + WARM < from {
            return;
        }
        let begins = self.held.len();
        let decoder = match &mut self.decoder {
            Some(decoder) => Some(decoder),
            none => {
                *none = Decoder::new(plan.format.clone());
                none.as_mut()
            }
        };
        for sound in decoder.map(|decoder| decoder.decode(packet, Some(HOUR + now))).unwrap_or_default() {
            // The film says once how many samples a second it has.
            if sound.rate == plan.rate {
                let samples = sound.on(plan.speakers).samples;
                self.held.extend(samples.iter().map(|sample| (sample * 32_768.0).round() as i16));
            }
        }
        self.held.resize(begins + count * channels, 0);
        if now < from {
            let second = SECOND as u64;
            let early = ((from - now) as u64 * u64::from(plan.rate) + second / 2) / second;
            self.held.drain(begins..begins + count.min(early as usize) * channels);
        }
        let block = plan.block * channels;
        while self.held.len() >= block {
            write(self.time(plan), &self.held[..block]);
            self.held.drain(..block);
        }
    }

    /// Writes what is left.
    pub fn end(&mut self, plan: &Plan, mut write: impl FnMut(i64, &[i16])) {
        if !self.held.is_empty() {
            write(self.time(plan), &self.held);
            self.held.clear();
        }
    }

    /// When the first sample that is held is heard.
    fn time(&self, plan: &Plan) -> i64 {
        self.began.unwrap_or(0) + plan.length(self.given - self.held.len() / plan.channels())
    }
}

/// A sound on its way into a cluster.
pub enum Line {
    Plain,
    Decoded(Arc<Plan>, Decoding),
    /// Only to find out what it is.
    Tried(Trial),
    /// Whoever reads the film has no use for it.
    Left,
}
