//! Dolby TrueHD, and the MLP it comes from.

use std::collections::VecDeque;

use ::truehd::{
    process::stream::{StreamDecoder, StreamError},
    structs::channel::ChannelLabel,
};

use crate::{Coded, Piece, speaker::*, weave};

/// Which of the mixes in a film: the one with at most 7.1 channels. The next has
/// objects that move through the room.
const MIX: usize = 2;

/// The decoder's samples have 24 bits.
const LOUDEST: f32 = 8_388_608.0;

pub struct TrueHd {
    decoder: StreamDecoder,
    /// Where in all the decoder got a packet begins, and its time.
    packets: VecDeque<(u64, Option<i64>)>,
}

impl TrueHd {
    pub fn new() -> Option<TrueHd> {
        let decoder = StreamDecoder::for_presentation(MIX).ok()?;
        Some(TrueHd { decoder, packets: VecDeque::new() })
    }
}

impl Coded for TrueHd {
    fn decode(&mut self, packet: &[u8], time: Option<i64>, pieces: &mut Vec<Piece>) {
        self.packets.push_back((self.decoder.bytes_received(), time));
        let packets = &mut self.packets;
        let decoded = self.decoder.push_bytes_with(packet, |frame| {
            // The packet it begins in, whose time is used up with it.
            let mut time = None;
            while packets.front().is_some_and(|(begin, _)| *begin <= frame.byte_offset) {
                time = packets.pop_front().and_then(|(_, time)| time);
            }
            for mix in frame.presentations.iter().filter(|mix| !mix.decoded.is_duplicate) {
                let sound = mix.decoded;
                let speakers = speakers(&sound.channel_labels);
                let count = sound.sample_length.min(sound.pcm_data.len());
                let (speakers, samples) =
                    weave(&speakers, count, |channel, at| sound.pcm_data[at][channel] as f32 / LOUDEST);
                pieces.push(Piece { time, rate: sound.sampling_frequency, speakers, samples });
            }
            Ok::<(), StreamError>(())
        });
        if let Err(error) = decoded {
            log::debug!("TrueHD at {time:?}: {error}");
            // It goes on where the next frame does that needs none before it: they
            // come every tenth of a second or so.
            self.decoder.reset();
            self.packets.clear();
        }
    }
}

fn speakers(labels: &[ChannelLabel]) -> Vec<u32> {
    let mut speakers: Vec<u32> = labels
        .iter()
        .take(16)
        .map(|label| match label {
            ChannelLabel::L => FRONT_LEFT,
            ChannelLabel::R => FRONT_RIGHT,
            ChannelLabel::C => FRONT_CENTER,
            ChannelLabel::LFE => LOW,
            ChannelLabel::Ls => SIDE_LEFT,
            ChannelLabel::Rs => SIDE_RIGHT,
            ChannelLabel::Lb => BACK_LEFT,
            ChannelLabel::Rb => BACK_RIGHT,
            ChannelLabel::Cb => BACK_CENTER,
            ChannelLabel::Lsc => FRONT_LEFT_OF_CENTER,
            ChannelLabel::Rsc => FRONT_RIGHT_OF_CENTER,
            ChannelLabel::Tc => TOP_CENTER,
            ChannelLabel::Tfl | ChannelLabel::Tsl => TOP_FRONT_LEFT,
            ChannelLabel::Tfr | ChannelLabel::Tsr => TOP_FRONT_RIGHT,
            ChannelLabel::Tfc => TOP_FRONT_CENTER,
            ChannelLabel::Tbl => TOP_BACK_LEFT,
            ChannelLabel::Tbr => TOP_BACK_RIGHT,
            // Speakers nobody has a name for elsewhere.
            _ => 0,
        })
        .collect();
    // A single channel is the middle, whatever it is called.
    if let [one] = &mut speakers[..] {
        *one = FRONT_CENTER;
    }
    speakers
}
