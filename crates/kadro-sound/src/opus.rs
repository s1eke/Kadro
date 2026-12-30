//! Opus.

use rusty_opus::multistream::{ChannelLayout, OpusMSDecoder};

use crate::{Coded, Piece, SECOND, length, speaker::*, weave};

/// Opus is always decoded at this rate.
const RATE: u32 = 48_000;

/// The most samples a packet has in a channel: 120 ms.
const LONGEST: usize = 5760;

pub struct Opus {
    decoder: OpusMSDecoder,
    speakers: &'static [u32],
    channels: usize,
    /// How much louder it is played than it is coded.
    gain: f32,
    /// How long before their time the packets' sound begins.
    early: i64,
    /// How long the last packet was.
    last: usize,
}

impl Opus {
    pub fn new(head: &[u8]) -> Option<Opus> {
        let layout = ChannelLayout::from_opus_head(head).ok()?;
        let channels = layout.nb_channels;
        if channels > 8 {
            return None;
        }
        let decoder = OpusMSDecoder::with_layout(RATE as i32, layout).ok()?;
        let two = |at: usize| [head[at], head[at + 1]];
        // In 256ths of a decibel.
        let gain = i16::from_le_bytes(two(16)) as f32 / 256.0;
        Some(Opus {
            decoder,
            speakers: speakers(channels),
            channels,
            gain: 10f32.powf(gain / 20.0),
            early: length(u16::from_le_bytes(two(10)) as usize, RATE).min(SECOND),
            last: 0,
        })
    }
}

impl Coded for Opus {
    fn decode(&mut self, packet: &[u8], time: Option<i64>, pieces: &mut Vec<Piece>) {
        // An empty packet is one that got lost, to the decoder.
        if packet.is_empty() {
            return;
        }
        let mut samples = vec![0.0; LONGEST * self.channels];
        let count = match self.decoder.decode(packet, LONGEST, &mut samples) {
            Ok(count) => count,
            Err(error) => {
                log::debug!("Opus at {time:?}: {error}");
                self.decoder.decode(&[], self.last, &mut samples).unwrap_or(0)
            }
        };
        self.last = count;
        let (speakers, samples) =
            weave(self.speakers, count, |channel, at| samples[at * self.channels + channel] * self.gain);
        pieces.push(Piece { time: time.map(|time| time - self.early), rate: RATE, speakers, samples });
    }
}

/// The speakers of so many channels, in Opus' order, which is Vorbis'.
pub fn speakers(channels: usize) -> &'static [u32] {
    match channels {
        0 => &[],
        1 => &[FRONT_CENTER],
        2 => &[FRONT_LEFT, FRONT_RIGHT],
        3 => &[FRONT_LEFT, FRONT_CENTER, FRONT_RIGHT],
        4 => &[FRONT_LEFT, FRONT_RIGHT, BACK_LEFT, BACK_RIGHT],
        5 => &[FRONT_LEFT, FRONT_CENTER, FRONT_RIGHT, BACK_LEFT, BACK_RIGHT],
        6 => &[FRONT_LEFT, FRONT_CENTER, FRONT_RIGHT, BACK_LEFT, BACK_RIGHT, LOW],
        7 => &[FRONT_LEFT, FRONT_CENTER, FRONT_RIGHT, SIDE_LEFT, SIDE_RIGHT, BACK_CENTER, LOW],
        _ => &[FRONT_LEFT, FRONT_CENTER, FRONT_RIGHT, SIDE_LEFT, SIDE_RIGHT, BACK_LEFT, BACK_RIGHT, LOW],
    }
}
