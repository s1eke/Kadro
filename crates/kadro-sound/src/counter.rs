//! How many samples there are in a packet.

use lewton::{
    audio::get_decoded_sample_count,
    header::{IdentHeader, SetupHeader},
};
use oxideav_ac3::container::parse_sync_frame;

use crate::{Format, alac::Alac, dts, mp2, vorbis};

/// Tells how many samples a packet has, by nothing but the packet: it is not decoded.
/// What a [`Decoder`](crate::Decoder) gives for the same packet is as long, unless the
/// packet is damaged, or needs others before it that the decoder did not get.
pub struct Counter {
    way: Way,
    /// Samples of what the packets of its format are made of.
    each: usize,
}

enum Way {
    /// All packets are alike.
    Same,
    Ac3,
    Dts,
    TrueHd,
    Opus,
    Vorbis(Box<(IdentHeader, SetupHeader)>),
    Alac(Alac),
    Mp2,
    /// So many bytes are one sample of all channels.
    Pcm(usize),
}

impl Counter {
    /// For a sound with so many samples a second, one of whose packets has `each` in a
    /// channel. Nothing for FLAC, whose packets are not counted.
    pub fn new(format: &Format, rate: u32, each: usize) -> Option<Counter> {
        let way = match format {
            Format::Ac3 => Way::Ac3,
            Format::Dts => Way::Dts,
            Format::TrueHd => Way::TrueHd,
            Format::Aac { heads: false, .. } => Way::Same,
            Format::Opus(_) => Way::Opus,
            Format::Vorbis { head, setup } => Way::Vorbis(Box::new(vorbis::heads(head, setup)?)),
            Format::Alac(told) => Way::Alac(Alac::new(told)?),
            Format::Mp2 => Way::Mp2,
            Format::Pcm(pcm) => Way::Pcm(pcm.known().then_some((pcm.channels * pcm.bits / 8) as usize)?),
            Format::Aac { heads: true, .. } | Format::Flac { .. } => return None,
        };
        let each = match way {
            // There are 1200 of its units in a second, but for a few rates of CDs.
            Way::TrueHd => 40 * (rate as usize / 44_100).max(1),
            _ => each,
        };
        Some(Counter { way, each })
    }

    /// The samples a packet has in each channel.
    pub fn count(&self, packet: &[u8]) -> usize {
        match &self.way {
            Way::Same => self.each,
            Way::Ac3 => {
                let mut rest = packet;
                let mut count = 0;
                while let Some(frame) = parse_sync_frame(rest) {
                    // The others hold what more channels need.
                    count += if frame.program_start { frame.samples as usize } else { 0 };
                    rest = rest.get(frame.len..).unwrap_or_default();
                }
                count
            }
            Way::Dts => dts::samples(packet),
            Way::TrueHd => {
                let mut rest = packet;
                let mut count = 0;
                while let Some(head) = rest.first_chunk() {
                    let len = usize::from(u16::from_be_bytes(*head) & 0xfff) * 2;
                    if len < 4 {
                        break;
                    }
                    count += self.each;
                    rest = rest.get(len..).unwrap_or_default();
                }
                count
            }
            Way::Opus => opus(packet).unwrap_or(0),
            Way::Vorbis(heads) => get_decoded_sample_count(&heads.0, &heads.1, packet).unwrap_or(0),
            Way::Alac(alac) => alac.count(packet),
            Way::Mp2 => mp2::samples(packet),
            Way::Pcm(size) => packet.len() / size,
        }
    }
}

/// The samples in a packet of Opus at 48 kHz (RFC 6716, 3.1). Those for more channels
/// begin with one of the same length.
fn opus(packet: &[u8]) -> Option<usize> {
    let first = *packet.first()?;
    let each = match first >> 3 {
        kind @ 0..12 => [480, 960, 1920, 2880][usize::from(kind & 3)],
        kind @ 12..16 => [480, 960][usize::from(kind & 1)],
        kind => [120, 240, 480, 960][usize::from(kind & 3)],
    };
    let frames = match first & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => usize::from(*packet.get(1)? & 0x3f),
    };
    // None lasts longer than 120 ms.
    Some(each * frames).filter(|count| *count <= 5760)
}
