//! AAC.

mod core;
mod filter;

use kadro_aac::{Head, Speakers, find, latm, packets};
use oxideav_core::{ChannelPosition, CodecId, CodecParameters, Decoder};

use self::core::{Core, Failed, Frame};
use crate::{Coded, Piece, frames, speaker::*, usual, weave};

pub struct Aac {
    /// What its file says of it.
    setup: Vec<u8>,
    way: Option<Way>,
    /// What the last frame was: samples a second, speakers, and samples in a channel.
    last: Option<(u32, u32, usize)>,
    /// Whether frames have heads, as in transport streams, and what is known of their
    /// speakers.
    heads: bool,
    speakers: Speakers,
    /// The kind of AAC the last head told of, its rate and its speakers.
    told: Option<[u8; 3]>,
    /// The same where they have none, but come in LATM.
    latm: Option<latm::Told>,
    /// The first bytes of a frame whose others are still to come, and when it is heard.
    begun: (Vec<u8>, Option<i64>),
}

/// What decodes the frames.
enum Way {
    /// For AAC of low complexity, as nearly all of it is.
    Core(Core),
    /// For any other.
    Other(Box<dyn Decoder>),
}

impl Way {
    fn new(core: Option<Core>, setup: &[u8]) -> Option<Way> {
        core.map(Way::Core).or_else(|| Way::other(setup))
    }

    fn other(setup: &[u8]) -> Option<Way> {
        let mut wanted = CodecParameters::audio(CodecId::new(oxideav_aac::codec_decoder::CODEC_ID_STR));
        wanted.extradata = setup.to_vec();
        wanted.options = wanted.options.set("sample_format", "f32");
        oxideav_aac::codec_decoder::make_decoder(&wanted).ok().map(Way::Other)
    }
}

impl Aac {
    pub fn new(setup: &[u8], heads: bool) -> Option<Aac> {
        let setup = known(setup.to_vec());
        Some(Aac {
            way: Some(Way::new(Core::by_setup(&setup), &setup)?),
            setup,
            last: None,
            heads,
            speakers: Speakers::default(),
            told: None,
            latm: None,
            begun: Default::default(),
        })
    }

    /// Decodes a frame that says it has so many channels.
    fn frame(
        &mut self,
        frame: &[u8],
        head: Option<&Head>,
        said: u32,
        time: Option<i64>,
        pieces: &mut Vec<Piece>,
    ) {
        let had = self.last.map_or(0, |(_, speakers, _)| speakers.count_ones());
        let mut made = self.pieces(frame, head, time);
        // Where there are fewer, the others were lost on the way.
        made.retain(|piece| piece.speakers.count_ones() >= said.min(had));
        if let Some(Piece { rate, speakers, samples, .. }) = made.last() {
            self.last = Some((*rate, *speakers, samples.len() / speakers.count_ones().max(1) as usize));
        } else if !frame.is_empty() {
            made.extend(self.silence(time));
        }
        pieces.append(&mut made);
    }

    /// As long as the last frame was.
    fn silence(&self, time: Option<i64>) -> Option<Piece> {
        let (rate, speakers, count) = self.last?;
        Some(Piece { time, rate, speakers, samples: vec![0.0; count * speakers.count_ones() as usize] })
    }

    fn pieces(&mut self, frame: &[u8], head: Option<&Head>, time: Option<i64>) -> Vec<Piece> {
        if let Some(head) = head {
            let told = [head.kind, head.rate, head.setting];
            if self.told.replace(told) != Some(told) {
                self.way = Way::new(Core::by_head(head), &self.setup);
            }
        }
        if let Some(Way::Core(core)) = &mut self.way {
            let decoded = match head {
                Some(head) if head.blocks > 1 => Err(Failed::Other),
                head => core.decode(&frame[head.map_or(0, |head| head.own)..]),
            };
            match decoded {
                Ok(Frame { channels, positions }) => {
                    let speakers = placed(positions.as_deref(), channels.len(), core.setting());
                    let count = channels.first().map_or(0, Vec::len);
                    let sample = |channel: usize, at: usize| (channels[channel][at] / 32768.0) as f32;
                    let (speakers, samples) = weave(&speakers, count, sample);
                    return vec![Piece { time, rate: core.rate(), speakers, samples }];
                }
                Err(Failed::Damaged(error)) => {
                    log::debug!("aac at {time:?}: {error}");
                    core.forget();
                    return Vec::new();
                }
                Err(Failed::Other) => self.way = Way::other(&self.setup),
            }
        }
        let mut pieces = Vec::new();
        if let Some(Way::Other(decoder)) = &mut self.way {
            let setting = self.told.map_or_else(|| kadro_aac::setting(&self.setup), |told| Some(told[2]));
            frames::decode(&mut **decoder, frame, time, |decoder, time, count, samples| {
                let channels = samples.len().checked_div(count).unwrap_or(0);
                let told = decoder.output_params();
                let rate = told.as_ref().and_then(|told| told.sample_rate).unwrap_or_default();
                let positions = told.and_then(|told| told.channel_layout).map(|layout| layout.positions());
                let speakers = placed(positions, channels, setting.unwrap_or(0));
                let (speakers, samples) =
                    weave(&speakers, count, |channel, at| samples[at * channels + channel]);
                pieces.push(Piece { time, rate, speakers, samples });
            });
        }
        pieces
    }
}

impl Aac {
    /// Decodes the frames that begin with a head, and leaves the rest.
    fn with_heads<'a>(
        &mut self,
        mut rest: &'a [u8],
        times: &mut dyn Iterator<Item = Option<i64>>,
        pieces: &mut Vec<Piece>,
    ) -> &'a [u8] {
        while let Some(from) = find(rest) {
            rest = &rest[from..];
            let Some((head, frame)) = packets(rest).next() else {
                break;
            };
            let channels = self.speakers.channels(&head, frame);
            let whole = self.speakers.complete(frame);
            let frame = whole.as_deref().unwrap_or(frame);
            let time = times.next().flatten();
            self.frame(frame, Head::read(frame).as_ref(), channels, time, pieces);
            rest = &rest[head.len..];
        }
        rest
    }

    /// The same with frames of LATM. Before one has said what they are, there is nothing
    /// to be made of them.
    fn in_latm<'a>(
        &mut self,
        mut rest: &'a [u8],
        times: &mut dyn Iterator<Item = Option<i64>>,
        pieces: &mut Vec<Piece>,
    ) -> &'a [u8] {
        while let Some((frame, behind)) = latm::first(rest) {
            rest = behind;
            let mut time = times.next().flatten();
            let usual = self.latm.as_ref().map_or(0, |told| told.packets);
            let Some((told, packets)) = latm::packets(frame, usual) else {
                pieces.extend(self.silence(time));
                continue;
            };
            if let Some(told) = told
                && self.latm.as_ref() != Some(&told)
            {
                self.setup = known(told.setup.clone());
                self.way = Way::new(Core::by_setup(&self.setup), &self.setup);
                self.latm = Some(told);
            }
            let channels = self.latm.as_ref().map_or(0, |told| told.channels);
            for packet in &packets {
                self.frame(packet, None, channels, time.take(), pieces);
            }
        }
        rest
    }
}

impl Coded for Aac {
    fn decode(&mut self, packet: &[u8], time: Option<i64>, pieces: &mut Vec<Piece>) {
        if !self.heads {
            // Some files have them all the same.
            let head = Head::read(packet).filter(|head| head.len == packet.len());
            return self.frame(packet, head.as_ref(), 0, time, pieces);
        }
        let (mut data, due) = std::mem::take(&mut self.begun);
        let late = !data.is_empty();
        data.extend(packet);
        // The time is that of the first frame that begins here.
        let mut times = late.then_some(due).into_iter().chain([time]);
        // It is the one or the other from beginning to end.
        let in_latm = self.latm.is_some() || self.told.is_none() && find(&data).is_none();
        let rest = if in_latm {
            self.in_latm(&data, &mut times, pieces)
        } else {
            self.with_heads(&data, &mut times, pieces)
        };
        if Head::may_begin(rest) || in_latm && latm::may_begin(rest) {
            self.begun = (rest.to_vec(), times.next().flatten());
        }
    }
}

/// The speakers of a frame's channels, as far as it tells whose they are.
fn placed(positions: Option<&[ChannelPosition]>, channels: usize, setting: u8) -> Vec<u32> {
    let mut speakers = match positions {
        // Those with speakers beside the one in the middle have not what they say.
        Some(told) if told.len() == channels && !told.contains(&ChannelPosition::FrontLeftOfCenter) => {
            told.iter().map(|&position| speaker(position)).collect()
        }
        _ if setting != 0 && channels == EIGHT.len() => EIGHT.to_vec(),
        _ => usual(channels).to_vec(),
    };
    speakers.truncate(channels);
    speakers
}

/// The speakers of the setting with eight channels, in the order the decoders have
/// them. The standard has five of them in front, as large cinemas do. Encoders use it
/// for what films have, a pair at the sides and one in the back; nobody plays it
/// otherwise.
const EIGHT: [u32; 8] =
    [SIDE_LEFT, SIDE_RIGHT, FRONT_CENTER, LOW, FRONT_LEFT, FRONT_RIGHT, BACK_LEFT, BACK_RIGHT];

/// Setting 12 was added to the standard for that, with channels in the same order as
/// in 7, the one with eight that the decoder knows.
fn known(mut setup: Vec<u8>) -> Vec<u8> {
    if kadro_aac::setting(&setup) == Some(12) {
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
