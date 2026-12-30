//! Dolby Digital and Dolby Digital Plus.

use oxideav_core::{CodecId, CodecParameters, SampleFormat};

use crate::{Coded, Piece, frames, speaker::*, usual, weave};

pub struct Ac3 {
    decoder: Box<dyn oxideav_core::Decoder>,
    head: Option<Head>,
}

/// What a frame's head tells, and the decoder does not.
#[derive(Clone)]
struct Head {
    rate: u32,
    /// In the order the decoder has the channels in.
    speakers: Vec<u32>,
}

impl Ac3 {
    pub fn new() -> Option<Ac3> {
        let mut wanted = CodecParameters::audio(CodecId::new(oxideav_ac3::CODEC_ID_STR));
        wanted.sample_format = Some(SampleFormat::F32);
        // Films with 7.1 channels have a mix of 5.1 in them, and the rest beside it.
        wanted.channels = Some(6);
        let decoder = oxideav_ac3::decoder::make_decoder(&wanted).ok()?;
        Some(Ac3 { decoder, head: None })
    }
}

impl Coded for Ac3 {
    fn decode(&mut self, packet: &[u8], time: Option<i64>, pieces: &mut Vec<Piece>) {
        if let Some(head) = head_of(packet) {
            self.head = Some(head);
        }
        frames::decode(&mut *self.decoder, packet, time, |_, time, count, samples| {
            let Some(head) = &self.head else { return };
            let channels = samples.len().checked_div(count).unwrap_or(0);
            let speakers = match &head.speakers {
                told if told.len() == channels => told,
                _ => usual(channels),
            };
            let channels = channels.min(speakers.len());
            let (speakers, samples) =
                weave(&speakers[..channels], count, |channel, at| samples[at * channels + channel]);
            pieces.push(Piece { time, rate: head.rate, speakers, samples });
        });
    }
}

/// The head of the frame a packet begins with.
fn head_of(packet: &[u8]) -> Option<Head> {
    let frame = oxideav_ac3::container::parse_sync_frame(packet)?;
    if !frame.program_start {
        return None;
    }
    let (mode, low) = if frame.eac3 {
        (packet[4] >> 1 & 7, packet[4] & 1 != 0)
    } else {
        let bits = *packet.get(6)?;
        let mode = bits >> 5;
        // Between the two it says how loud a centre and surrounds are in a mix, or
        // whether a stereo has surrounds in it.
        let between = match mode {
            0 | 1 => 0,
            5 | 7 => 4,
            _ => 2,
        };
        (mode, bits >> (4 - between) & 1 != 0)
    };
    Some(Head { rate: frame.sample_rate, speakers: speakers(mode, low) })
}

/// The decoder has the low channel behind the centre where there are no surrounds or
/// a pair of them behind three fronts, and last otherwise.
fn speakers(mode: u8, low: bool) -> Vec<u32> {
    let mut speakers = match mode {
        1 => vec![FRONT_CENTER],
        3 => vec![FRONT_LEFT, FRONT_RIGHT, FRONT_CENTER],
        4 => vec![FRONT_LEFT, FRONT_RIGHT, BACK_CENTER],
        5 => vec![FRONT_LEFT, FRONT_RIGHT, FRONT_CENTER, BACK_CENTER],
        6 => vec![FRONT_LEFT, FRONT_RIGHT, SIDE_LEFT, SIDE_RIGHT],
        7 => vec![FRONT_LEFT, FRONT_RIGHT, FRONT_CENTER, SIDE_LEFT, SIDE_RIGHT],
        // Two channels that have nothing to do with each other (0) are played as two.
        _ => vec![FRONT_LEFT, FRONT_RIGHT],
    };
    if low {
        speakers.insert(if mode == 7 { 3 } else { speakers.len() }, LOW);
    }
    speakers
}
