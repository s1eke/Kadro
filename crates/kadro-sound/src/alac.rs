//! ALAC, Apple's sound that loses nothing.
//!
//! A packet has its channels one after the other, or two at once where they are much the
//! same. Each sample is guessed by those before it, and what is written is how far off the
//! guess is. Nothing tells of all that but the decoder Apple gave away.

use std::array;

use crate::{Coded, Piece, bits::Bits, speaker::*, weave};

/// What a packet goes on with: a channel, two, the low one, or nothing.
const ONE: u32 = 0;
const PAIR: u32 = 1;
const LOWEST: u32 = 3;
const END: u32 = 7;

/// No packet is longer. Those of all encoders I know of have 4096 samples.
const LONGEST: usize = 1 << 16;
/// So many weights are none: each sample is guessed to be like the one before.
const SAME: usize = 31;

/// What a decoder has to know of all packets.
#[derive(Clone, Copy)]
pub struct Alac {
    /// The samples of a packet in each channel, if it does not say otherwise.
    samples: usize,
    /// The bits of a sample.
    bits: u32,
    /// How large the errors are as a rule tells how they are written. It is learnt on the way:
    /// how fast, what it begins with, and how many bits that makes at the most.
    pace: u32,
    first: u32,
    most: u32,
    channels: usize,
    /// Samples a second.
    rate: u32,
}

impl Alac {
    /// By what a file has for the decoder (`ALACSpecificConfig`), in a box or without.
    pub fn new(mut told: &[u8]) -> Option<Alac> {
        for name in [b"frma", b"alac"] {
            if told.get(4..8)? == name {
                told = told.get(12..)?;
            }
        }
        let told = told.first_chunk::<24>()?;
        let word = |at: usize| u32::from_be_bytes(array::from_fn(|byte| told[at + byte]));
        let [_, bits, pace, first, most, channels] = array::from_fn(|at| u32::from(told[4 + at]));
        let samples = word(0) as usize;
        let known = (1..=LONGEST).contains(&samples)
            && matches!(bits, 16 | 20 | 24 | 32)
            && (1..=31).contains(&most)
            && (1..=8).contains(&channels);
        known.then(|| Alac { samples, bits, pace, first, most, channels: channels as usize, rate: word(20) })
    }

    /// The samples a packet has in each channel.
    pub fn count(&self, packet: &[u8]) -> usize {
        // Behind what the first channel is, its number, and bits nobody uses.
        let mut bits = Bits::new(packet, 19);
        let shorter = bits.take(1) == 1;
        bits.skip(3);
        match bits.take(32) as usize {
            _ if packet.is_empty() => 0,
            // It is the last one of a film.
            count if shorter && count <= self.samples => count,
            _ => self.samples,
        }
    }

    /// The channels of a packet with so many samples in each. Nothing for a damaged one.
    fn channels(&self, packet: &[u8], count: usize) -> Option<Vec<Vec<i32>>> {
        let mut bits = Bits::new(packet, 0);
        let mut channels = Vec::with_capacity(self.channels);
        while channels.len() < self.channels {
            match bits.take(3) {
                ONE | LOWEST => channels.extend(self.read::<1>(&mut bits, count)?),
                PAIR => channels.extend(self.read::<2>(&mut bits, count)?),
                END => break,
                _ => return None,
            }
            bits.place()?;
        }
        channels.resize(self.channels, vec![0; count]);
        Some(channels)
    }

    /// Reads one channel, or two.
    fn read<const N: usize>(&self, bits: &mut Bits, count: usize) -> Option<[Vec<i32>; N]> {
        // Its number, and bits nobody uses.
        if bits.take(16) & 0xfff != 0 {
            return None;
        }
        let shorter = bits.take(1) == 1;
        // How many of the lowest bits are written as they are: they are nothing but noise.
        let lower = bits.take(2) * 8;
        let plain = bits.take(1) == 1;
        let samples = if shorter { bits.take(32) as usize } else { self.samples };
        if samples != count {
            return None;
        }
        let mut channels = array::from_fn(|_| vec![0; count]);
        if plain {
            for at in 0..count {
                for channel in &mut channels {
                    channel[at] = signed(bits.take(self.bits).cast_signed(), self.bits);
                }
            }
            return Some(channels);
        }

        // Of two channels one may be how much they differ, for which it takes a bit more.
        let width = self.bits.checked_sub(lower).filter(|width| *width > 0)? + N as u32 - 1;
        let (shift, share) = (bits.take(8), i32::from(bits.take(8) as u8 as i8));
        let shared = N == 2 && share != 0;
        if width > 32 || shared && shift > 31 {
            return None;
        }
        let ways: [Way; N] = array::from_fn(|_| Way::read(bits));
        let mut lowest = bits.clone();
        bits.skip(lower as usize * N * count);
        for (channel, way) in channels.iter_mut().zip(ways) {
            self.errors(bits, width, self.pace * way.pace / 4, channel)?;
            if way.twice {
                add_up(channel, width);
            }
            way.guess(channel, width)?;
        }
        if shared && let [first, second] = &mut channels[..] {
            for (first, second) in first.iter_mut().zip(second) {
                let right = first.wrapping_sub(second.wrapping_mul(share) >> shift);
                (*first, *second) = (right.wrapping_add(*second), right);
            }
        }
        if lower > 0 {
            for at in 0..count {
                for channel in &mut channels {
                    channel[at] = channel[at] << lower | lowest.take(lower).cast_signed();
                }
            }
        }
        Some(channels)
    }

    /// Reads how far off each guess is, which has so many bits at the most.
    fn errors(&self, bits: &mut Bits, width: u32, pace: u32, errors: &mut [i32]) -> Option<()> {
        // How large they are as a rule, 512 times.
        let mut usual = self.first;
        let mut behind_zeros = 0;
        let mut at = 0;
        while at < errors.len() {
            let size = ((usual >> 9) + 3).ilog2().min(self.most);
            let code = number(bits, size, (1 << size) - 1, width);
            // The lowest bit is the sign. Zeros in a row end with something else.
            let value = code.wrapping_add(behind_zeros);
            errors[at] = (value >> 1).cast_signed() ^ -(value & 1).cast_signed();
            at += 1;
            behind_zeros = 0;
            let forgotten = pace.wrapping_mul(usual) >> 9;
            usual = match code {
                0..=0xffff => pace.wrapping_mul(value).wrapping_add(usual).wrapping_sub(forgotten),
                _ => 0xffff,
            };
            // Where it is quiet, next comes how many zeros there are.
            if usual < 128 && at < errors.len() {
                let size = usual.leading_zeros() - 24 + ((usual + 16) >> 6);
                let zeros = number(bits, size, (1 << size.min(self.most)) - 1, 16);
                at += zeros as usize;
                if at > errors.len() {
                    return None;
                }
                behind_zeros = u32::from(zeros < 0xffff);
                usual = 0;
            }
        }
        bits.place().map(|_| ())
    }
}

/// How the samples of a channel are guessed.
struct Way {
    /// What is written is how much each error differs from the one before.
    twice: bool,
    pace: u32,
    /// How many times each of the samples before counts, the last one at the end. So many bits
    /// of that are behind the point.
    weights: Vec<i16>,
    shift: u32,
}

impl Way {
    fn read(bits: &mut Bits) -> Way {
        let (kind, shift, pace) = (bits.take(4), bits.take(4), bits.take(3));
        let mut weights: Vec<_> = (0..bits.take(5)).map(|_| bits.take(16) as u16 as i16).collect();
        weights.reverse();
        Way { twice: kind != 0, pace, weights, shift }
    }

    /// Makes samples of the errors.
    fn guess(mut self, samples: &mut [i32], width: u32) -> Option<()> {
        let count = self.weights.len();
        match count {
            // Nothing is guessed.
            0 => return Some(()),
            SAME => {
                add_up(samples, width);
                return Some(());
            }
            _ if self.shift == 0 => return None,
            _ => {}
        }
        let first = samples.len().min(count + 1);
        add_up(&mut samples[..first], width);
        let half = 1 << (self.shift - 1);
        for at in count + 1..samples.len() {
            // All is counted from the one before those that have a weight.
            let [base, before @ .., sample] = &mut samples[at - count - 1..=at] else {
                return None;
            };
            let base = *base;
            let weighed = before
                .iter()
                .zip(&self.weights)
                .map(|(one, weight)| one.wrapping_sub(base).wrapping_mul((*weight).into()));
            let guess = base.wrapping_add(weighed.fold(half, i32::wrapping_add) >> self.shift);
            let error = *sample;
            *sample = signed(guess.wrapping_add(error), width);
            // The weights learn from it one by one, until it is made up for.
            let mut left = error;
            for ((number, one), weight) in (1..).zip(&*before).zip(&mut self.weights) {
                if left == 0 || left.signum() != error.signum() {
                    break;
                }
                let apart = base.wrapping_sub(*one);
                let turn = apart.signum() * error.signum();
                *weight = weight.wrapping_sub(turn as i16);
                left = left.wrapping_sub((apart.wrapping_mul(turn) >> self.shift).wrapping_mul(number));
            }
        }
        Some(())
    }
}

/// Each one is how much it differs from the one before.
fn add_up(samples: &mut [i32], width: u32) {
    let mut last = 0;
    for sample in samples {
        last = signed(sample.wrapping_add(last), width);
        *sample = last;
    }
}

/// The lowest bits of a value, the first of which is its sign.
fn signed(value: i32, width: u32) -> i32 {
    value << (32 - width) >> (32 - width)
}

/// Reads a number: how often there is a `step` in it as so many ones, then the rest with
/// `size` bits, or one less where they are all zero. One that is far larger is written with
/// `width` bits.
fn number(bits: &mut Bits, size: u32, step: u32, width: u32) -> u32 {
    let next = bits.next();
    let steps = next.leading_ones();
    if steps > 8 {
        bits.skip(9);
        return bits.take(width);
    }
    let rest = next << (steps + 1) >> (32 - size);
    bits.skip((steps + size + u32::from(rest > 1)) as usize);
    steps * step + rest.saturating_sub(1)
}

/// The speakers of so many channels, in the order a packet has them.
pub fn speakers(channels: usize) -> &'static [u32] {
    match channels {
        0 => &[],
        1 => &[FRONT_CENTER],
        2 => &[FRONT_LEFT, FRONT_RIGHT],
        3 => &[FRONT_CENTER, FRONT_LEFT, FRONT_RIGHT],
        4 => &[FRONT_CENTER, FRONT_LEFT, FRONT_RIGHT, BACK_CENTER],
        5 => &[FRONT_CENTER, FRONT_LEFT, FRONT_RIGHT, BACK_LEFT, BACK_RIGHT],
        6 => &[FRONT_CENTER, FRONT_LEFT, FRONT_RIGHT, BACK_LEFT, BACK_RIGHT, LOW],
        7 => &[FRONT_CENTER, FRONT_LEFT, FRONT_RIGHT, BACK_LEFT, BACK_RIGHT, BACK_CENTER, LOW],
        _ => &[
            FRONT_CENTER,
            FRONT_LEFT_OF_CENTER,
            FRONT_RIGHT_OF_CENTER,
            FRONT_LEFT,
            FRONT_RIGHT,
            BACK_LEFT,
            BACK_RIGHT,
            LOW,
        ],
    }
}

impl Coded for Alac {
    fn decode(&mut self, packet: &[u8], time: Option<i64>, pieces: &mut Vec<Piece>) {
        let count = self.count(packet);
        let channels = self.channels(packet, count).unwrap_or_else(|| {
            log::debug!("ALAC at {time:?} is damaged");
            vec![vec![0; count]; self.channels]
        });
        let loudest = (1u32 << (self.bits - 1)) as f32;
        let sample = |channel: usize, at: usize| channels[channel][at] as f32 / loudest;
        let (speakers, samples) = weave(speakers(self.channels), count, sample);
        pieces.push(Piece { time, rate: self.rate, speakers, samples });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a file says whose packets have twelve samples.
    fn told(bits: u8, channels: u8) -> [u8; 24] {
        let mut told = [0; 24];
        told[..12].copy_from_slice(&[0, 0, 0, 12, 0, bits, 40, 10, 14, channels, 0, 255]);
        told[20..].copy_from_slice(&48_000u32.to_be_bytes());
        told
    }

    #[test]
    fn what_a_file_says_may_be_in_boxes() {
        let known = told(16, 2);
        let boxed = [&[0, 0, 0, 36][..], b"alac", &[0; 4], &known].concat();
        let twice = [&[0, 0, 0, 12][..], b"frmaalac", &boxed].concat();
        for told in [&known[..], &boxed, &twice] {
            let alac = Alac::new(told).unwrap();
            assert_eq!((alac.samples, alac.bits, alac.channels, alac.rate), (12, 16, 2, 48_000));
        }
        for unknown in [&[][..], &known[..23], &boxed[..35], &told(8, 2), &told(16, 0), &told(16, 9)] {
            assert!(Alac::new(unknown).is_none(), "{unknown:?}");
        }
    }

    /// Encoders do not write packets like these. This is what Apple's decoder makes of them.
    #[test]
    fn rare_packets_are_known() {
        let codes = "ff07d0f5c510000007827ffa98000400bce2b8";
        let film = |name, bits, channels, packet: String, samples: Vec<[i32; 12]>| {
            let packet = (0..packet.len()).step_by(2).map(|at| u8::from_str_radix(&packet[at..at + 2], 16));
            let packet: Vec<u8> = packet.map(Result::unwrap).collect();
            let made = Alac::new(&told(bits, channels)).unwrap().channels(&packet, 12);
            assert_eq!(made.unwrap(), samples, "{name}");
        };
        film(
            "the samples themselves",
            16,
            1,
            format!("00000004001301{codes}"),
            vec![[1000, -300, 40, 0, 0, 0, 7, -2, 30_000, -1, 5, -2500]],
        );
        film(
            "like the one before",
            16,
            1,
            format!("0000000400013e{}01{codes}", "00".repeat(61)),
            vec![[1000, 700, 740, 740, 740, 740, 747, 745, 30_745, 30_744, 30_749, 28_249]],
        );
        film(
            "guessed twice",
            16,
            1,
            format!("0000000401f3080981f8c1ff800001{codes}"),
            vec![[1000, 1700, 2440, 3180, 3920, 4544, 5007, 5310, -29_999, 16_746, -4540, -6709]],
        );
        film(
            "six weights",
            16,
            1,
            format!("0000000400130c0981f8c1ff8000000033fff3{codes}"),
            vec![[1000, 700, 740, 740, 740, 740, 747, 892, 31_067, 7013, 26_264, -21_703]],
        );
        film(
            "two that share less than nothing",
            32,
            2,
            "20000805fa130c0981f8c1ff8000000033fff212cc0981f8c1ff8000000033fff20000000e07d007de0fa00fae1770177e1f401f4e27\
             10271e2ee02eee36b036be3e803e8e4650465e4e204e2e55f055ffff03e87ae288000003c13feea60001002f38aff8009c003fe0708f\
             f81c2bfe070b038070"
                .into(),
            vec![
                [
                    63_242_240, 43_582_440, 46_204_880, 46_205_880, 46_206_880, 46_207_880, 46_667_632,
                    159_390_552, -1_912_660_160, 995_238_696, 732_505_872, 1_359_293_176,
                ],
                [
                    64_552_967, 44_893_167, 47_515_607, 47_516_607, 47_517_607, 47_518_607, 47_978_359,
                    101_718_879, -2_110_513_337, 689_185_583, 372_385_559, 1_084_435_199,
                ],
            ],
        );
        film(
            "as they are",
            20,
            2,
            "200002007d1fffd9ffda80000000050000000000000000000000000000000000000000e00001ffffc007080ea600070bfffffff8f400\
             00a00007fec7800001c0"
                .into(),
            vec![
                [1000, -300, 40, 0, 0, 0, 7, -2, 30_000, -1, 5, -2500],
                [-20, 0, 0, 0, 0, 0, 0, 900, 901, -902, 3, 0],
            ],
        );
    }
}
