//! Vorbis.

use lewton::{
    audio::{PreviousWindowRight, read_audio_packet_generic},
    header::{IdentHeader, SetupHeader, read_header_ident, read_header_setup},
    samples::InterleavedSamples,
};

use crate::{Coded, Piece, opus::speakers, weave};

pub struct Vorbis {
    head: IdentHeader,
    setup: SetupHeader,
    /// Every packet overlaps with the one before it.
    before: PreviousWindowRight,
    /// How much the last packet added.
    last: usize,
}

impl Vorbis {
    pub fn new(head: &[u8], setup: &[u8]) -> Option<Vorbis> {
        let (head, setup) = heads(head, setup)?;
        Some(Vorbis { head, setup, before: PreviousWindowRight::new(), last: 0 })
    }
}

/// Reads the first and the third of the packets a file begins with.
pub fn heads(head: &[u8], setup: &[u8]) -> Option<(IdentHeader, SetupHeader)> {
    let head = read_header_ident(head).ok()?;
    let sizes = (head.blocksize_0, head.blocksize_1);
    let setup = read_header_setup(setup, head.audio_channels, sizes).ok()?;
    (1..=8).contains(&head.audio_channels).then_some((head, setup))
}

impl Coded for Vorbis {
    fn decode(&mut self, packet: &[u8], time: Option<i64>, pieces: &mut Vec<Piece>) {
        if packet.is_empty() {
            return;
        }
        let channels = self.head.audio_channels as usize;
        let decoded: Result<InterleavedSamples<f32>, _> =
            read_audio_packet_generic(&self.head, &self.setup, packet, &mut self.before);
        let samples = match decoded {
            Ok(decoded) => {
                self.last = decoded.samples.len() / channels;
                decoded.samples
            }
            Err(error) => {
                log::debug!("Vorbis at {time:?}: {error}");
                vec![0.0; self.last * channels]
            }
        };
        let count = samples.len() / channels;
        let (speakers, samples) =
            weave(speakers(channels), count, |channel, at| samples[at * channels + channel]);
        pieces.push(Piece { time, rate: self.head.audio_sample_rate, speakers, samples });
    }
}
