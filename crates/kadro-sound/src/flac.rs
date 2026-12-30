//! FLAC.

use std::io::Cursor;

use claxon::frame::FrameReader;

use crate::{Coded, Piece, wave, weave};

pub struct Flac {
    rate: u32,
    channels: usize,
    /// How long the last frame was. All but the last one of a film are alike.
    last: usize,
    /// For the samples of the next frame.
    buffer: Vec<i32>,
}

impl Flac {
    pub fn new(rate: u32) -> Flac {
        Flac { rate, channels: 0, last: 0, buffer: Vec::new() }
    }
}

impl Coded for Flac {
    fn decode(&mut self, packet: &[u8], time: Option<i64>, pieces: &mut Vec<Piece>) {
        // A frame, or what a file has before the first one.
        let Some(bits) = bits(packet) else { return };
        let buffer = std::mem::take(&mut self.buffer);
        let decoded = FrameReader::new(Cursor::new(packet)).read_next_or_eof(buffer);
        let (speakers, samples) = match &decoded {
            Ok(Some(block)) => {
                (self.channels, self.last) = (block.channels() as usize, block.duration() as usize);
                let loudest = (1u32 << (bits - 1)) as f32;
                let channels: Vec<&[i32]> =
                    (0..block.channels()).map(|channel| block.channel(channel)).collect();
                weave(wave(self.channels), self.last, |channel, at| channels[channel][at] as f32 / loudest)
            }
            other => {
                if let Err(error) = other {
                    log::debug!("FLAC at {time:?}: {error}");
                }
                weave(wave(self.channels), self.last, |_, _| 0.0)
            }
        };
        pieces.push(Piece { time, rate: self.rate, speakers, samples });
        if let Ok(Some(block)) = decoded {
            self.buffer = block.into_buffer();
        }
    }
}

/// The bits of the samples in the frame a packet begins with.
fn bits(packet: &[u8]) -> Option<u32> {
    let [0xff, 0xf8 | 0xf9, _, format, ..] = packet else {
        return None;
    };
    [None, Some(8), Some(12), None, Some(16), Some(20), Some(24), None][(format >> 1 & 7) as usize]
}
