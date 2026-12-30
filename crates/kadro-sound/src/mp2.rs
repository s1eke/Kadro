//! MPEG audio, layer II (ISO/IEC 11172-3, and 13818-3 for half the rates): the sound of
//! television in many countries. Layer III is MP3, which every system plays.

use std::{array, f64::consts::PI, sync::LazyLock};

use crate::{Coded, Piece, bits::Bits, usual, weave};

/// The samples a frame has in each channel.
const SAMPLES: usize = 1152;

/// The bands sound is cut into. As many samples come of one value of each.
const BANDS: usize = 32;

/// A frame has three parts, each with volumes of its own, and so many groups in each.
const PARTS: usize = 3;
const GROUPS: usize = 4;

/// Among how many steps a band's values are, for each number that may choose it but 0:
/// that says there are none.
type Steps = &'static [u32];

/// The bands' steps from the lowest on, and up to which band each holds.
type Table = &'static [(usize, Steps)];

const USUAL: Table = &[
    (3, &[3, 7, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383, 32767, 65535]),
    (11, &[3, 5, 7, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 65535]),
    (23, &[3, 5, 7, 9, 15, 31, 65535]),
    (BANDS, &[3, 5, 65535]),
];

/// For very few bits.
const SCARCE: Table = &[
    (2, &[3, 5, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383, 32767]),
    (BANDS, &[3, 5, 9, 15, 31, 63, 127]),
];

/// For half the rates.
const HALF: Table = &[
    (4, &[3, 5, 7, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383]),
    (11, &[3, 5, 9, 15, 31, 63, 127]),
    (BANDS, &[3, 5, 9]),
];

/// What a frame begins with.
#[derive(Clone, Copy)]
struct Head {
    /// In bytes, all of it.
    len: usize,
    rate: u32,
    channels: usize,
    /// How many bands have anything, and from which one on both channels have the same
    /// values, each at its own volume.
    bands: usize,
    shared: usize,
    table: Table,
    /// Whether a checksum follows.
    checked: bool,
}

impl Head {
    const LEN: usize = 4;

    fn of(bytes: &[u8]) -> Option<Head> {
        const KILOBITS: [[u32; 14]; 2] = [
            [32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
            [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
        ];
        let bits = u32::from_be_bytes(*bytes.first_chunk()?);
        // Those of half and of a quarter of the rates are alike.
        let (version, layer) = (bits >> 19 & 3, bits >> 17 & 3);
        if bits >> 21 != 0x7ff || version == 1 || layer != 2 {
            return None;
        }
        let whole = version == 3;
        let rate = *[44_100, 48_000, 32_000].get((bits >> 10 & 3) as usize)? >> (3 - version).min(2);
        // The first number says that it has as many as it likes.
        let kilobits = *KILOBITS[usize::from(!whole)].get((bits >> 12 & 15).checked_sub(1)? as usize)?;
        let (mode, more) = (bits >> 6 & 3, bits >> 4 & 3);
        let channels = if mode == 3 { 1 } else { 2 };
        let (table, bands) = match kilobits / channels {
            _ if !whole => (HALF, 30),
            ..56 => (SCARCE, if rate == 32_000 { 12 } else { 8 }),
            96.. if rate != 48_000 => (USUAL, 30),
            _ => (USUAL, 27),
        };
        Some(Head {
            len: (144_000 * kilobits / rate + (bits >> 9 & 1)) as usize,
            rate,
            channels: channels as usize,
            bands,
            shared: if mode == 1 { bands.min(more as usize * 4 + 4) } else { bands },
            table,
            checked: bits >> 16 & 1 == 0,
        })
    }
}

/// The frames of a packet. The last one may be cut short.
fn frames(mut packet: &[u8]) -> impl Iterator<Item = (Head, &[u8])> {
    std::iter::from_fn(move || {
        let head = Head::of(packet)?;
        let (frame, others) = packet.split_at(head.len.min(packet.len()));
        packet = others;
        Some((head, frame))
    })
}

/// The samples in the frames of a packet.
pub fn samples(packet: &[u8]) -> usize {
    frames(packet).count() * SAMPLES
}

/// The values of all the bands of a channel, one behind the other.
type Values = [[f32; BANDS]; SAMPLES / BANDS];

#[derive(Default)]
pub struct Mp2 {
    channels: [Channel; 2],
}

impl Coded for Mp2 {
    fn decode(&mut self, packet: &[u8], mut time: Option<i64>, pieces: &mut Vec<Piece>) {
        for (head, frame) in frames(packet) {
            let values = values(&head, frame).unwrap_or_else(|| {
                log::debug!("MP2 at {time:?}: the frame ends too early");
                Box::new([[[0.0; BANDS]; SAMPLES / BANDS]; 2])
            });
            let channels = self.channels.iter_mut().zip(&*values).take(head.channels);
            let samples: Vec<Vec<f32>> = channels
                .map(|(channel, values)| values.iter().flat_map(|bands| channel.next(bands)).collect())
                .collect();
            let (speakers, samples) =
                weave(usual(head.channels), SAMPLES, |channel, at| samples[channel][at]);
            pieces.push(Piece { time: time.take(), rate: head.rate, speakers, samples });
        }
    }
}

/// What a frame has for the bands of its channels. Nothing when it ends too early.
fn values(head: &Head, frame: &[u8]) -> Option<Box<[Values; 2]>> {
    let mut bits = Bits::new(frame, (Head::LEN + if head.checked { 2 } else { 0 }) * 8);
    let (channels, bands) = (head.channels, head.bands);
    // Which channels of a band are told something of their own.
    let own = |band: usize| if band < head.shared { channels } else { 1 };

    let mut steps = [[0; 2]; BANDS];
    for (band, steps) in steps[..bands].iter_mut().enumerate() {
        let (_, among) = head.table.iter().find(|(end, _)| band < *end)?;
        for steps in &mut steps[..own(band)] {
            let chosen = bits.take((among.len() + 1).ilog2()) as usize;
            *steps = chosen.checked_sub(1).map_or(0, |chosen| among[chosen]);
        }
        if own(band) < channels {
            steps[1] = steps[0];
        }
    }

    let some = |band: usize, channel: usize| steps[band][channel] > 0;
    let mut told = [[0; 2]; BANDS];
    for (band, told) in told[..bands].iter_mut().enumerate() {
        for channel in (0..channels).filter(|&channel| some(band, channel)) {
            told[channel] = bits.take(2);
        }
    }
    let mut volumes = [[[0.0; PARTS]; 2]; BANDS];
    for (band, volumes) in volumes[..bands].iter_mut().enumerate() {
        for channel in (0..channels).filter(|&channel| some(band, channel)) {
            // Some of the parts may have the same.
            let first = volume(bits.take(6));
            volumes[channel] = match told[band][channel] {
                0 => [first, volume(bits.take(6)), volume(bits.take(6))],
                1 => [first, first, volume(bits.take(6))],
                2 => [first; PARTS],
                _ => {
                    let others = volume(bits.take(6));
                    [first, others, others]
                }
            };
        }
    }

    let mut values = Box::new([[[0.0; BANDS]; SAMPLES / BANDS]; 2]);
    for group in 0..PARTS * GROUPS {
        for band in 0..bands {
            for channel in (0..own(band)).filter(|&channel| some(band, channel)) {
                let three = three(&mut bits, steps[band][channel]);
                let heard = if own(band) < channels { 0..channels } else { channel..channel + 1 };
                for channel in heard {
                    let volume = volumes[band][channel][group / GROUPS];
                    for (at, value) in three.into_iter().enumerate() {
                        values[channel][group * 3 + at][band] = value * volume;
                    }
                }
            }
        }
    }
    bits.place().map(|_| values)
}

/// Every third one is half as loud. The last number means nothing.
fn volume(number: u32) -> f32 {
    static VOLUMES: LazyLock<[f32; 64]> = LazyLock::new(|| {
        array::from_fn(|number| if number < 63 { 2f64.powf(1.0 - number as f64 / 3.0) as f32 } else { 0.0 })
    });
    VOLUMES[number as usize & 63]
}

/// The next three values of a band, between -1 and 1.
fn three(bits: &mut Bits, steps: u32) -> [f32; 3] {
    let value = |step: u32| (2.0 * step as f32 - (steps - 1) as f32) / steps as f32;
    // So few steps leave most of their bits' values unused, but for three in one number.
    let together = match steps {
        3 => 5,
        5 => 7,
        9 => 10,
        _ => return array::from_fn(|_| value(bits.take((steps + 1).ilog2()))),
    };
    let mut number = bits.take(together);
    array::from_fn(|_| {
        let step = number % steps;
        number /= steps;
        value(step)
    })
}

/// Makes the sound of a channel out of its bands.
#[derive(Default)]
struct Channel {
    /// What came of the last bands, two for each sample of theirs. The newest is `at`.
    waves: [Wave; 16],
    at: usize,
}

struct Wave([f32; BANDS * 2]);

impl Default for Wave {
    fn default() -> Self {
        Wave([0.0; BANDS * 2])
    }
}

impl Channel {
    /// The samples that follow, out of one value of each band.
    fn next(&mut self, bands: &[f32; BANDS]) -> [f32; BANDS] {
        /// How much each band has of each wave.
        static WAVES: LazyLock<[[f32; BANDS]; BANDS]> = LazyLock::new(|| {
            array::from_fn(|wave| {
                array::from_fn(|band| ((2 * band + 1) as f64 * wave as f64 * PI / 64.0).cos() as f32)
            })
        });
        let count = self.waves.len();
        self.at = (self.at + count - 1) % count;
        let waves: [f32; BANDS] = array::from_fn(|wave| {
            // Eight sums side by side are what processors are good at.
            let mut sums = [0.0; 8];
            for (bands, parts) in bands.as_chunks::<8>().0.iter().zip(WAVES[wave].as_chunks::<8>().0) {
                for ((sum, band), part) in sums.iter_mut().zip(bands).zip(parts) {
                    *sum += band * part;
                }
            }
            sums.iter().sum()
        });
        // The waves are the same forwards and backwards.
        self.waves[self.at] = Wave(array::from_fn(|at| match at + BANDS / 2 {
            wave @ ..32 => waves[wave],
            32 => 0.0,
            wave @ 33..64 => -waves[64 - wave],
            wave => -waves[wave - 64],
        }));
        let mut samples = [0.0; BANDS];
        for (age, window) in WINDOW_OF_ALL.as_chunks::<BANDS>().0.iter().enumerate() {
            // One half of each is heard while its age is even, the other one while it is odd.
            let wave = &self.waves[(self.at + age) % count].0[age % 2 * BANDS..];
            for ((sample, part), weight) in samples.iter_mut().zip(wave).zip(window) {
                *sample += part * weight;
            }
        }
        samples
    }
}

/// The window all is seen through, with the signs the waves need.
static WINDOW_OF_ALL: LazyLock<[f32; 512]> = LazyLock::new(|| {
    array::from_fn(|at| {
        let part = WINDOW[at.min(512 - at)] as f32 / 65536.0;
        if at / 64 % 2 == 0 { part } else { -part }
    })
});

/// The first half of the window, and its middle, in parts of 65536. The other half is
/// the same backwards.
#[rustfmt::skip]
const WINDOW: [i32; 257] = [
    0, -1, -1, -1, -1, -1, -1, -2, -2, -2, -2, -3, -3, -4, -4, -5,
    -5, -6, -7, -7, -8, -9, -10, -11, -13, -14, -16, -17, -19, -21, -24, -26,
    -29, -31, -35, -38, -41, -45, -49, -53, -58, -63, -68, -73, -79, -85, -91, -97,
    -104, -111, -117, -125, -132, -139, -147, -154, -161, -169, -176, -183, -190, -196, -202, -208,
    -213, -218, -222, -225, -227, -228, -228, -227, -224, -221, -215, -208, -200, -189, -177, -163,
    -146, -127, -106, -83, -57, -29, 2, 36, 72, 111, 153, 197, 244, 294, 347, 401,
    459, 519, 581, 645, 711, 779, 848, 919, 991, 1064, 1137, 1210, 1283, 1356, 1428, 1498,
    1567, 1634, 1698, 1759, 1817, 1870, 1919, 1962, 2001, 2032, 2057, 2075, 2085, 2087, 2080, 2063,
    2037, 2000, 1952, 1893, 1822, 1739, 1644, 1535, 1414, 1280, 1131, 970, 794, 605, 402, 185,
    -45, -288, -545, -814, -1095, -1388, -1692, -2006, -2330, -2663, -3004, -3351, -3705, -4063, -4425, -4788,
    -5153, -5517, -5879, -6237, -6589, -6935, -7271, -7597, -7910, -8209, -8491, -8755, -8998, -9219, -9416, -9585,
    -9727, -9838, -9916, -9959, -9966, -9935, -9863, -9750, -9592, -9389, -9139, -8840, -8492, -8092, -7640, -7134,
    -6574, -5959, -5288, -4561, -3776, -2935, -2037, -1082, -70, 998, 2122, 3300, 4533, 5818, 7154, 8540,
    9975, 11455, 12980, 14548, 16155, 17799, 19478, 21189, 22929, 24694, 26482, 28289, 30112, 31947, 33791, 35640,
    37489, 39336, 41176, 43006, 44821, 46617, 48390, 50137, 51853, 53534, 55178, 56778, 58333, 59838, 61289, 62684,
    64019, 65290, 66494, 67629, 68692, 69679, 70590, 71420, 72169, 72835, 73415, 73908, 74313, 74630, 74856, 74992,
    75038,
];

#[cfg(test)]
mod tests {
    use super::*;

    fn head(bytes: [u8; 4]) -> Option<(usize, u32, usize, usize, usize)> {
        Head::of(&bytes).map(|head| (head.len, head.rate, head.channels, head.bands, head.shared))
    }

    #[test]
    fn a_head_tells_what_a_frame_has() {
        // 192 kbit/s at 48 kHz, as most of television has it.
        assert_eq!(head([0xff, 0xfd, 0xa4, 0x00]), Some((576, 48_000, 2, 27, 27)));
        // At 44.1 kHz every other one has a byte more.
        assert_eq!(head([0xff, 0xfd, 0xa0, 0x00]), Some((626, 44_100, 2, 30, 30)));
        assert_eq!(head([0xff, 0xfd, 0xa2, 0x00]), Some((627, 44_100, 2, 30, 30)));
        // Both channels have what is above the eighth band in common.
        assert_eq!(head([0xff, 0xfd, 0xa4, 0x50]), Some((576, 48_000, 2, 27, 8)));
        // One channel, with few bits: at 32 kHz it has more bands.
        assert_eq!(head([0xff, 0xfd, 0x24, 0xc0]), Some((144, 48_000, 1, 8, 8)));
        assert_eq!(head([0xff, 0xfd, 0x28, 0xc0]), Some((216, 32_000, 1, 12, 12)));
        // Half and a quarter of the rates.
        assert_eq!(head([0xff, 0xf5, 0x84, 0x00]), Some((384, 24_000, 2, 30, 30)));
        assert_eq!(head([0xff, 0xe5, 0x18, 0xc0]), Some((144, 8_000, 1, 30, 30)));
    }

    #[test]
    fn what_is_no_head_is_none() {
        for bytes in [
            // MP3, the first layer, and none.
            [0xff, 0xfb, 0xa4, 0x00],
            [0xff, 0xff, 0xa4, 0x00],
            [0xff, 0xf9, 0xa4, 0x00],
            // No such version, no such rate, and two bitrates that say nothing.
            [0xff, 0xed, 0xa4, 0x00],
            [0xff, 0xfd, 0xac, 0x00],
            [0xff, 0xfd, 0x04, 0x00],
            [0xff, 0xfd, 0xf4, 0x00],
            [0xfe, 0xfd, 0xa4, 0x00],
        ] {
            assert_eq!(head(bytes), None, "{bytes:x?}");
        }
        assert!(Head::of(&[0xff, 0xfd, 0xa4]).is_none());
    }

    #[test]
    fn a_frame_that_ends_too_early_is_silent() {
        // Every band of its two channels has as many steps as can be: there is no room for that.
        let mut packet = vec![0xff; 576];
        packet[..4].copy_from_slice(&[0xff, 0xfd, 0xa4, 0x00]);
        let mut pieces = Vec::new();
        Mp2::default().decode(&packet, Some(5), &mut pieces);
        assert_eq!((pieces.len(), pieces[0].time, pieces[0].samples.len()), (1, Some(5), SAMPLES * 2));
        assert!(pieces[0].samples.iter().all(|sample| *sample == 0.0));
    }
}
