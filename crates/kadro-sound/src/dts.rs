//! DTS.

mod codes;
mod core;

use oxideav_dts::{DtsFrameHeader, parse_frame_header};

use self::core::Core;
use crate::{Coded, Piece, speaker::*, weave};

/// What a frame begins with, and what a stretch of an extension does.
const FRAME: [u8; 4] = [0x7f, 0xfe, 0x80, 0x01];
const EXTENSION: [u8; 4] = [0x64, 0x58, 0x20, 0x25];

/// The most bytes a frame or an extension has.
const LARGEST: usize = 1 << 20;

/// The decoder's samples have 32 bits.
const LOUDEST: f32 = 2_147_483_648.0;

#[derive(Default)]
pub struct Dts {
    core: Option<Core>,
    /// The beginning of a frame the last packet did not have all of, and its time.
    rest: Vec<u8>,
    rest_time: Option<i64>,
}

impl Coded for Dts {
    fn decode(&mut self, packet: &[u8], mut time: Option<i64>, pieces: &mut Vec<Piece>) {
        // One that begins with a frame has nothing of the last one.
        if packet.starts_with(&FRAME) {
            self.rest.clear();
            self.rest_time = None;
        }
        let old = self.rest.len();
        let mut bytes = std::mem::take(&mut self.rest);
        bytes.extend_from_slice(packet);
        let mut rest_time = self.rest_time.take();
        let mut at = 0;
        while bytes.len() - at >= FRAME.len() {
            let here = &bytes[at..];
            if !here.starts_with(&EXTENSION) && !here.starts_with(&FRAME) {
                at += 1;
                continue;
            }
            let size = part(here).map(|(size, _)| size);
            // Damaged, or its head is not all there yet.
            let Some(size) = size.filter(|&size| size >= FRAME.len()) else {
                if here.len() < 32 {
                    break;
                }
                at += 1;
                continue;
            };
            if here.len() < size {
                break;
            }
            if here.starts_with(&FRAME) {
                let time = if at < old { rest_time.take() } else { time.take() };
                pieces.extend(self.frame(&here[..size], time));
            }
            at += size;
        }
        if bytes.len() - at < LARGEST {
            self.rest_time = if at < old { rest_time } else { time };
            self.rest = bytes.split_off(at);
        }
    }
}

impl Dts {
    fn frame(&mut self, bytes: &[u8], time: Option<i64>) -> Option<Piece> {
        let header = parse_frame_header(bytes).ok()?;
        let rate = header.sample_rate_hz()?;
        let mut speakers = speakers(&header)?;
        let count = samples_of(&header);
        let core = match &mut self.core {
            Some(core) if core.channels() == speakers.len() => core,
            core => core.insert(Core::new(speakers.len())),
        };
        let decoded = core.decode(bytes, &header);
        if header.lfe.is_present() {
            speakers.push(LOW);
        }
        let (speakers, samples) = match decoded {
            Ok(channels) => {
                let count = channels.iter().map(Vec::len).min().unwrap_or(0);
                weave(&speakers, count, |channel, at| channels[channel][at] as f32 / LOUDEST)
            }
            Err(error) => {
                log::debug!("DTS at {time:?}: {error}");
                weave(&speakers, count, |_, _| 0.0)
            }
        };
        Some(Piece { time, rate, speakers, samples })
    }
}

/// How long a frame or an extension is, and how many samples it has in each channel.
fn part(bytes: &[u8]) -> Option<(usize, usize)> {
    if bytes.starts_with(&EXTENSION) {
        return Some((extension_size(bytes)?, 0));
    }
    let header = parse_frame_header(bytes).ok()?;
    Some((header.frame_size_bytes as usize, samples_of(&header)))
}

fn samples_of(header: &DtsFrameHeader) -> usize {
    (header.blocks_per_frame as usize + 1) * header.sample_count_per_block as usize
}

/// The samples in the frames of a packet.
pub fn samples(packet: &[u8]) -> usize {
    let mut rest = packet;
    let mut count = 0;
    while let Some((size, samples)) = part(rest) {
        count += samples;
        rest = rest.get(size.max(FRAME.len())..).unwrap_or_default();
    }
    count
}

/// The speakers of a frame's channels but for the low one. What has more than two
/// surrounds is not known to be in any film.
fn speakers(header: &DtsFrameHeader) -> Option<Vec<u32>> {
    Some(match header.amode {
        0 => vec![FRONT_CENTER],
        // Two channels of their own, a stereo, one as sum and difference, and one
        // with surrounds mixed in.
        1..=4 => vec![FRONT_LEFT, FRONT_RIGHT],
        5 => vec![FRONT_CENTER, FRONT_LEFT, FRONT_RIGHT],
        6 => vec![FRONT_LEFT, FRONT_RIGHT, BACK_CENTER],
        7 => vec![FRONT_CENTER, FRONT_LEFT, FRONT_RIGHT, BACK_CENTER],
        8 => vec![FRONT_LEFT, FRONT_RIGHT, SIDE_LEFT, SIDE_RIGHT],
        9 => vec![FRONT_CENTER, FRONT_LEFT, FRONT_RIGHT, SIDE_LEFT, SIDE_RIGHT],
        _ => return None,
    })
}

/// How long a stretch of an extension is, all of it.
fn extension_size(bytes: &[u8]) -> Option<usize> {
    // Behind the mark: 8 bits for anything, 2 for its number, and 1 that says how
    // long the two lengths are that follow. The first is its head's.
    let bits = u64::from_be_bytes(bytes.get(4..12)?.try_into().ok()?);
    let (head, whole) = if bits >> 53 & 1 == 0 { (8, 16) } else { (12, 20) };
    let size = bits >> (53 - head - whole) & ((1 << whole) - 1);
    Some(size as usize + 1)
}
