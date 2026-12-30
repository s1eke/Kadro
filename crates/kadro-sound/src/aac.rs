//! AAC.

use kadro_aac::{Head, Speakers, find, packets, setting};
use oxideav_core::{ChannelPosition, CodecId, CodecParameters, Decoder};

use crate::{Coded, Piece, frames, speaker::*, usual, weave};

pub struct Aac {
    decoder: Box<dyn Decoder>,
    /// What the last frame was: samples a second, speakers, and samples in a channel.
    last: Option<(u32, u32, usize)>,
    /// The number the sound has for its speakers. It may list them instead, with 0 here.
    setting: u8,
    /// Whether frames have heads, as in transport streams. The first bytes of one whose
    /// others are still to come, when it is heard, and what is known of their speakers.
    heads: bool,
    begun: (Vec<u8>, Option<i64>),
    speakers: Speakers,
}

impl Aac {
    pub fn new(setup: &[u8], heads: bool) -> Option<Aac> {
        let mut wanted = CodecParameters::audio(CodecId::new(oxideav_aac::codec_decoder::CODEC_ID_STR));
        wanted.extradata = known(setup.to_vec());
        wanted.options = wanted.options.set("sample_format", "f32");
        let decoder = oxideav_aac::codec_decoder::make_decoder(&wanted).ok()?;
        Some(Aac {
            decoder,
            last: None,
            setting: setting(setup).unwrap_or(0),
            heads,
            begun: Default::default(),
            speakers: Speakers::default(),
        })
    }

    /// Decodes a frame, with its head or without, that says it has so many channels.
    fn frame(&mut self, frame: &[u8], said: u32, time: Option<i64>, pieces: &mut Vec<Piece>) {
        let before = pieces.len();
        let had = self.last.map_or(0, |(_, speakers, _)| speakers.count_ones());
        frames::decode(&mut *self.decoder, frame, time, |decoder, time, count, samples| {
            let channels = samples.len().checked_div(count).unwrap_or(0);
            if channels < said.min(had) as usize {
                // The others were lost on the way.
                return;
            }
            let told = decoder.output_params();
            let rate = told.as_ref().and_then(|told| told.sample_rate).unwrap_or_default();
            let layout = told.and_then(|told| told.channel_layout);
            let speakers = match layout {
                Some(layout) if layout.positions().len() == channels => {
                    layout.positions().iter().map(|&position| speaker(position)).collect()
                }
                _ if self.setting != 0 && channels == EIGHT.len() => EIGHT.to_vec(),
                _ => usual(channels).to_vec(),
            };
            let channels = channels.min(speakers.len());
            let (speakers, samples) =
                weave(&speakers[..channels], count, |channel, at| samples[at * channels + channel]);
            self.last = Some((rate, speakers, count));
            pieces.push(Piece { time, rate, speakers, samples });
        });
        if let Some((rate, speakers, count)) = self.last
            && pieces.len() == before
            && !frame.is_empty()
        {
            let samples = vec![0.0; count * speakers.count_ones() as usize];
            pieces.push(Piece { time, rate, speakers, samples });
        }
    }
}

impl Coded for Aac {
    fn decode(&mut self, packet: &[u8], time: Option<i64>, pieces: &mut Vec<Piece>) {
        if !self.heads {
            return self.frame(packet, 0, time, pieces);
        }
        let (mut data, due) = std::mem::take(&mut self.begun);
        let late = !data.is_empty();
        data.extend(packet);
        // The time is that of the first frame that begins here.
        let mut times = late.then_some(due).into_iter().chain([time]);
        let mut rest = &data[..];
        while let Some(from) = find(rest) {
            rest = &rest[from..];
            let Some((head, frame)) = packets(rest).next() else {
                break;
            };
            self.setting = head.setting;
            let channels = self.speakers.channels(&head, frame);
            let whole = self.speakers.complete(frame);
            self.frame(whole.as_deref().unwrap_or(frame), channels, times.next().flatten(), pieces);
            rest = &rest[head.len..];
        }
        if Head::may_begin(rest) {
            self.begun = (rest.to_vec(), times.next().flatten());
        }
    }
}

/// The speakers of the setting with eight channels, in the order the decoder has
/// them. The standard has five of them in front, as large cinemas do. Encoders use it
/// for what films have, a pair at the sides and one in the back; nobody plays it
/// otherwise.
const EIGHT: [u32; 8] =
    [SIDE_LEFT, SIDE_RIGHT, FRONT_CENTER, LOW, FRONT_LEFT, FRONT_RIGHT, BACK_LEFT, BACK_RIGHT];

/// Setting 12 was added to the standard for that, with channels in the same order as
/// in 7, the one with eight that the decoder knows.
fn known(mut setup: Vec<u8>) -> Vec<u8> {
    if setting(&setup) == Some(12) {
        setup[1] = setup[1] & !(15 << 3) | 7 << 3;
    }
    setup
}

fn speaker(position: ChannelPosition) -> u32 {
    use ChannelPosition as At;
    match position {
        At::FrontLeft => FRONT_LEFT,
        At::FrontRight => FRONT_RIGHT,
        At::FrontCenter => FRONT_CENTER,
        At::LowFrequency => LOW,
        At::BackLeft => BACK_LEFT,
        At::BackRight => BACK_RIGHT,
        At::FrontLeftOfCenter => FRONT_LEFT_OF_CENTER,
        At::FrontRightOfCenter => FRONT_RIGHT_OF_CENTER,
        At::BackCenter => BACK_CENTER,
        At::SideLeft => SIDE_LEFT,
        At::SideRight => SIDE_RIGHT,
        // Speakers nobody has a name for elsewhere.
        _ => 0,
    }
}
