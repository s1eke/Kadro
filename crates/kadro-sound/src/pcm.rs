//! Sound that is not coded at all.

use crate::{Coded, Piece, wave, weave};

/// What the samples are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pcm {
    pub rate: u32,
    pub channels: u32,
    /// 8 (from 0 to 255), 16, 24 or 32. Those of 32 may be floats.
    pub bits: u32,
    pub float: bool,
    /// The first byte of a sample is its largest.
    pub big: bool,
}

impl Pcm {
    pub fn known(self) -> bool {
        (1..=8).contains(&self.channels)
            && matches!(self.bits, 8 | 16 | 24 | 32)
            && (self.bits == 32 || !self.float)
    }

    fn sample(self, bytes: &[u8]) -> f32 {
        if let [byte] = bytes {
            return (*byte as f32 - 128.0) / 128.0;
        }
        // The largest byte first, and zeros behind the smallest.
        let mut all = [0; 4];
        for (at, to) in all[..bytes.len()].iter_mut().enumerate() {
            *to = bytes[if self.big { at } else { bytes.len() - 1 - at }];
        }
        if self.float { f32::from_be_bytes(all) } else { i32::from_be_bytes(all) as f32 / 2_147_483_648.0 }
    }
}

impl Coded for Pcm {
    fn decode(&mut self, packet: &[u8], time: Option<i64>, pieces: &mut Vec<Piece>) {
        let (channels, size) = (self.channels as usize, self.bits as usize / 8);
        let count = packet.len() / (channels * size);
        let (speakers, samples) = weave(wave(channels), count, |channel, at| {
            let from = (at * channels + channel) * size;
            // Floats may be anything.
            Some(self.sample(&packet[from..from + size])).filter(|sample| sample.is_finite()).unwrap_or(0.0)
        });
        pieces.push(Piece { time, rate: self.rate, speakers, samples });
    }
}
