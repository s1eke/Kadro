//! The packets of sound in a transport stream: each one says how long it is.

use std::time::Duration;

use kadro_aac::{Head, Speakers, latm};

use super::tables::Coding;

/// What a decoder takes in at a time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// In bytes, with its header.
    pub len: usize,
    /// So many bytes in front are only for those who look for it.
    pub header: usize,
    pub samples: u32,
    /// Samples a second.
    pub rate: u32,
    /// 0 when it does not say.
    pub channels: u32,
    /// Which kind of the coding it is: the layer of MPEG audio, the profile of
    /// AAC.
    pub sort: u8,
}

impl Frame {
    /// How long it plays.
    pub fn lasts(&self) -> Duration {
        Duration::from_secs_f64(f64::from(self.samples) / f64::from(self.rate))
    }

    /// Whether both may be of the same sound: only their lengths differ then.
    pub fn is_like(&self, other: &Frame) -> bool {
        let sort = |frame: &Frame| (frame.sort, frame.rate, frame.channels, frame.samples);
        sort(self) == sort(other)
    }
}

/// What stands at the beginning of some bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Next {
    Frame(Frame),
    /// It takes more bytes to tell.
    More,
    /// Something else.
    Nothing,
}

/// The frame that begins `data`. AAC in LATM says only now and then what it is: in between,
/// it is like the one `known`.
pub fn frame(coding: Coding, data: &[u8], known: Option<&Frame>) -> Next {
    let needs = match coding {
        Coding::Aac => Head::ENOUGH,
        // What it says may take any number of bytes.
        Coding::AacLatm => latm::len(data).unwrap_or(latm::MARK),
        Coding::Mpeg => 4,
        Coding::Ac3 | Coding::Eac3 | Coding::TrueHd => 8,
        Coding::Dts | Coding::DtsHd => 12,
        _ => return Next::Nothing,
    };
    if data.len() < needs {
        return Next::More;
    }
    let found = match coding {
        Coding::Aac => aac(data),
        Coding::AacLatm => aac_latm(data, known),
        Coding::Mpeg => mpeg(data),
        Coding::Dts | Coding::DtsHd => dts(data),
        _ => ac3(data),
    };
    match found.filter(|frame| frame.rate > 0 && frame.len > frame.header) {
        Some(frame) => Next::Frame(frame),
        None => Next::Nothing,
    }
}

/// Whether a packet of MPEG audio is MP2, by the four bytes it begins with.
pub fn is_mp2(head: &[u8]) -> bool {
    matches!(frame(Coding::Mpeg, head, None), Next::Frame(Frame { sort: 2, .. }))
}

/// Where the first frame begins among some bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum First {
    At(usize, Frame),
    /// Something that looks like one begins there: what follows will tell. There
    /// is nothing before it.
    Maybe(usize, Option<Frame>),
}

/// Looks for the first frame in `data`, which may begin in the middle of one. A
/// few of the bytes there look like the header of a frame as well, more often
/// than not of a long one. So it takes a second frame behind it, or that it is
/// like the one `known` already.
pub fn first_frame(coding: Coding, data: &[u8], known: Option<&Frame>) -> First {
    let mut maybe = None;
    for at in 0..data.len() {
        match frame(coding, &data[at..], known) {
            Next::Frame(found) => {
                let next = data.get(at + found.len..).map(|next| frame(coding, next, Some(&found)));
                // One in LATM may say nothing but its length, which has to be right then.
                let like = known.is_some_and(|known| known.is_like(&found))
                    && (next.is_some() || coding != Coding::AacLatm);
                match next {
                    Some(Next::Frame(_)) => return First::At(at, found),
                    Some(Next::Nothing) => {}
                    _ if like => return First::At(at, found),
                    _ => maybe = maybe.or(Some(First::Maybe(at, Some(found)))),
                }
            }
            Next::More => maybe = maybe.or(Some(First::Maybe(at, None))),
            Next::Nothing => {}
        }
    }
    maybe.unwrap_or(First::Maybe(data.len(), None))
}

/// AAC as television has it in most of the world.
fn aac(data: &[u8]) -> Option<Frame> {
    let head = Head::read(data)?;
    Some(Frame {
        len: head.len,
        header: head.own,
        samples: 1024 * head.blocks,
        rate: head.rate(),
        channels: head.channels(),
        sort: head.kind,
    })
}

/// The same as Europe has it.
fn aac_latm(data: &[u8], known: Option<&Frame>) -> Option<Frame> {
    let len = latm::len(data)?;
    match latm::told(&data[..len]) {
        Some(told) => Some(Frame {
            len,
            header: 0,
            samples: 1024 * told.packets,
            rate: told.rate,
            channels: told.channels,
            sort: 0,
        }),
        None => known.map(|known| Frame { len, ..*known }),
    }
}

/// How many channels a sound has, and what its decoder has to know (`AudioSpecificConfig`
/// of AAC), by the bytes a frame begins with and the `speakers` that were listed before.
/// Nothing if that frame does not say it.
pub fn told(coding: Coding, frame: &Frame, data: &[u8], speakers: &mut Speakers) -> Option<(u32, Vec<u8>)> {
    match coding {
        Coding::Aac => {
            let head = Head::read(data)?;
            let packet = &data[..head.len.min(data.len())];
            Some((speakers.channels(&head, packet), speakers.setup(&head, packet)))
        }
        Coding::AacLatm => latm::told(data).map(|told| (told.channels, told.setup)),
        _ => Some((frame.channels, Vec::new())),
    }
}

/// MPEG audio of all layers (ISO/IEC 11172-3 and 13818-3).
fn mpeg(data: &[u8]) -> Option<Frame> {
    if data[0] != 0xff || data[1] & 0xe0 != 0xe0 {
        return None;
    }
    let (version, layer) = (data[1] >> 3 & 3, 4 - (data[1] >> 1 & 3));
    if version == 1 || layer == 4 {
        return None;
    }
    let first = version == 3;
    const RATES: [[u16; 14]; 5] = [
        [32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
        [32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
        [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
        [32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256],
        [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    ];
    let rates = match (first, layer) {
        (true, layer) => &RATES[usize::from(layer) - 1],
        (false, 1) => &RATES[3],
        (false, _) => &RATES[4],
    };
    let bitrate = u32::from(*rates.get(usize::from(data[2] >> 4).checked_sub(1)?)?) * 1000;
    let rate = [44_100, 48_000, 32_000].get(usize::from(data[2] >> 2 & 3))? >> (3 - version).min(2);
    let more = u32::from(data[2] >> 1 & 1);
    let samples = match (layer, first) {
        (1, _) => 384,
        (3, false) => 576,
        _ => 1152,
    };
    let len = match layer {
        1 => (12 * bitrate / rate + more) * 4,
        _ => samples / 8 * bitrate / rate + more,
    };
    Some(Frame {
        len: len as usize,
        header: 0,
        samples,
        rate,
        channels: if data[3] >> 6 == 3 { 1 } else { 2 },
        sort: layer,
    })
}

/// AC-3 and E-AC-3 (ETSI TS 102 366).
fn ac3(data: &[u8]) -> Option<Frame> {
    if data[..2] != [0x0b, 0x77] {
        return None;
    }
    const RATES: [u32; 3] = [48_000, 44_100, 32_000];
    const CHANNELS: [u32; 8] = [2, 1, 2, 3, 3, 4, 4, 5];
    let version = data[5] >> 3;
    let (len, rate, blocks, channels) = match version {
        ..=10 => {
            const KILOBITS: [usize; 19] =
                [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640];
            let kilobits = KILOBITS.get(usize::from(data[4] & 0x3f) >> 1)?;
            let words = match data[4] >> 6 {
                0 => kilobits * 2,
                1 => kilobits * 320 / 147 + usize::from(data[4] & 1),
                2 => kilobits * 3,
                _ => return None,
            };
            let mode = data[6] >> 5;
            // What stands in front of the bit for the deep channel.
            let mut before = 3;
            before += if mode & 1 == 1 && mode != 1 { 2 } else { 0 };
            before += if mode & 4 == 4 { 2 } else { 0 };
            before += if mode == 2 { 2 } else { 0 };
            let bits = u16::from_be_bytes([data[6], data[7]]);
            let deep = u32::from(bits >> (15 - before) & 1);
            (words * 2, *RATES.get(usize::from(data[4] >> 6))?, 6, CHANNELS[usize::from(mode)] + deep)
        }
        11..=16 => {
            let len = (usize::from(data[2] & 7) << 8 | usize::from(data[3])) * 2 + 2;
            let (rate, blocks) = match (data[4] >> 6, data[4] >> 4 & 3) {
                (3, half) => (RATES.get(usize::from(half))? / 2, 6),
                (rate, blocks) => (RATES[usize::from(rate)], [1, 2, 3, 6][usize::from(blocks)]),
            };
            let deep = u32::from(data[4] & 1);
            (len, rate, blocks, CHANNELS[usize::from(data[4] >> 1 & 7)] + deep)
        }
        _ => return None,
    };
    Some(Frame { len, header: 0, samples: 256 * blocks, rate, channels, sort: version })
}

/// DTS (ETSI TS 102 114): what every decoder of it can play.
fn dts(data: &[u8]) -> Option<Frame> {
    if data[..4] != [0x7f, 0xfe, 0x80, 0x01] {
        return None;
    }
    let bits = data[4..12].iter().fold(0u64, |bits, byte| bits << 8 | u64::from(*byte));
    let part = |at: u32, len: u32| (bits >> (64 - at - len)) as u32 & ((1 << len) - 1);
    const RATES: [u32; 16] =
        [0, 8000, 16_000, 32_000, 0, 0, 11_025, 22_050, 44_100, 0, 0, 12_000, 24_000, 48_000, 0, 0];
    const CHANNELS: [u32; 16] = [1, 2, 2, 2, 2, 3, 3, 4, 4, 5, 6, 6, 6, 7, 8, 8];
    let deep = u32::from(part(53, 2) != 0);
    Some(Frame {
        len: part(14, 14) as usize + 1,
        header: 0,
        samples: (part(7, 7) + 1) * 32,
        rate: RATES[part(34, 4) as usize],
        channels: CHANNELS.get(part(28, 6) as usize).map_or(0, |count| count + deep),
        sort: 0,
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A frame of AAC: 48 kHz, stereo.
    pub fn adts(data: &[u8]) -> Vec<u8> {
        let len = data.len() + 7;
        let mut made =
            vec![0xff, 0xf1, 0x4c, 0x80 | (len >> 11) as u8, (len >> 3) as u8, (len << 5) as u8 | 0x1f, 0xfc];
        made.extend(data);
        made
    }

    /// Low complexity, 48 kHz, stereo.
    pub const STEREO: &[u8] = &[0x11, 0x90];

    /// The same in LATM: a frame that says what it is, or one that does not.
    pub fn loas(setup: Option<&[u8]>, data: &[u8]) -> Vec<u8> {
        let mut bits = Vec::new();
        let mut push = |value: u32, count: u32| bits.extend((0..count).rev().map(|at| value >> at & 1 == 1));
        push(u32::from(setup.is_none()), 1);
        if let Some(setup) = setup {
            // One packet at a time, of one sound.
            push(0b01, 2);
            push(0, 6 + 4 + 3);
            setup.iter().for_each(|byte| push(u32::from(*byte), 8));
            // Of any length, with nothing behind it.
            push(0, 3);
            push(0xff, 8);
            push(0, 2);
        }
        (0..data.len() / 255).for_each(|_| push(255, 8));
        push(data.len() as u32 % 255, 8);
        data.iter().for_each(|byte| push(u32::from(*byte), 8));
        let len = bits.len().div_ceil(8);
        let mut made = vec![0x56, 0xe0 | (len >> 8) as u8, len as u8];
        made.resize(3 + len, 0);
        for (at, _) in bits.iter().enumerate().filter(|(_, bit)| **bit) {
            made[3 + at / 8] |= 0x80 >> (at % 8);
        }
        made
    }

    fn read(coding: Coding, head: &[u8]) -> Option<(usize, u32, u32, u32)> {
        let mut data = head.to_vec();
        data.resize(16, 0);
        match frame(coding, &data, None) {
            Next::Frame(frame) => Some((frame.len, frame.samples, frame.rate, frame.channels)),
            _ => None,
        }
    }

    #[test]
    fn reads_the_headers_of_sound() {
        let made = adts(&[1; 100]);
        assert_eq!(read(Coding::Aac, &made[..16]), Some((107, 1024, 48_000, 2)));
        let Next::Frame(aac) = frame(Coding::Aac, &made, None) else { panic!() };
        let told = |coding, frame: &_, data: &[u8]| told(coding, frame, data, &mut Speakers::default());
        assert_eq!(told(Coding::Aac, &aac, &made), Some((2, STEREO.to_vec())));
        // Layer II at 192 kbit/s and 48 kHz, layer III at 128 and 44.1, padded.
        assert_eq!(read(Coding::Mpeg, &[0xff, 0xfd, 0xa4, 0]), Some((576, 1152, 48_000, 2)));
        assert_eq!(read(Coding::Mpeg, &[0xff, 0xfb, 0x92, 0xc0]), Some((418, 1152, 44_100, 1)));
        // AC-3: 448 kbit/s, 5.1. E-AC-3: 768 bytes, 5.1.
        assert_eq!(
            read(Coding::Ac3, &[0x0b, 0x77, 0, 0, 0x1e, 0x40, 0xe1, 0]),
            Some((1792, 1536, 48_000, 6))
        );
        assert_eq!(
            read(Coding::Eac3, &[0x0b, 0x77, 0x01, 0x7f, 0x3f, 0x80, 0, 0]),
            Some((768, 1536, 48_000, 6))
        );
        // DTS: 1536 kbit/s, 5.1.
        let dts = [0x7f, 0xfe, 0x80, 0x01, 0xfc, 0x3c, 0x7d, 0xb2, 0x77, 0x00, 0x02, 0x80];
        let Next::Frame(read) = frame(Coding::Dts, &dts, None) else { panic!() };
        assert_eq!((read.samples, read.rate), (512, 48_000));
        assert_eq!(told(Coding::Dts, &read, &dts), Some((read.channels, Vec::new())));
    }

    /// AAC in LATM says now and then what it is.
    #[test]
    fn a_frame_that_says_nothing_is_like_the_one_before() {
        let latm = Coding::AacLatm;
        let told = |coding, frame: &_, data: &[u8]| told(coding, frame, data, &mut Speakers::default());
        let (first, second) = (loas(Some(STEREO), &[1; 300]), loas(None, &[2; 90]));
        let Next::Frame(one) = frame(latm, &first, None) else { panic!() };
        let usual = Frame { len: first.len(), header: 0, samples: 1024, rate: 48_000, channels: 2, sort: 0 };
        assert_eq!(one, usual);
        assert_eq!(told(latm, &one, &first), Some((2, STEREO.to_vec())));
        // It takes all of it.
        assert_eq!(frame(latm, &first[..first.len() - 1], None), Next::More);
        let other = Frame { len: second.len(), ..one };
        assert_eq!(frame(latm, &second, Some(&one)), Next::Frame(other));
        assert_eq!((frame(latm, &second, None), told(latm, &other, &second)), (Next::Nothing, None));

        // One is known by the next, or by its end. A mark alone may be anywhere.
        let mut noise = [3; 60];
        noise[20..23].copy_from_slice(&[0x56, 0xe8, 0]);
        let find = |parts: &[&[u8]]| first_frame(latm, &parts.concat(), Some(&one));
        assert_eq!(find(&[&noise, &second, &second[..5]]), First::At(60, other));
        assert_eq!(find(&[&noise, &second]), First::At(60, other));
        assert_eq!(find(&[&noise, &second[..50]]), First::Maybe(20, None));
        noise[21..23].copy_from_slice(&[0xe0, 4]);
        assert_eq!(find(&[&noise, &second[..50]]), First::Maybe(60, None));
    }

    #[test]
    fn finds_where_a_frame_begins() {
        let (first, second) = (adts(&[1; 100]), adts(&[2; 90]));
        let Next::Frame(one) = frame(Coding::Aac, &first, None) else { panic!() };
        // The end of the frame before, with what looks like a long one in it.
        let before = [&[3; 40][..], &[0xff, 0xf1, 0x50, 0x83, 0xff, 0xff, 0xfc], &[3; 30]].concat();
        let find = |parts: &[&[u8]], known| first_frame(Coding::Aac, &parts.concat(), known);
        assert_eq!(find(&[&before, &first, &second], None), First::At(77, one));
        assert_eq!(find(&[&before, &first], Some(&one)), First::At(77, one));
        assert_eq!(find(&[&before, &first[..20]], Some(&one)), First::At(77, one));
        // Nobody knows by this alone.
        assert!(matches!(find(&[&before, &first[..20]], None), First::Maybe(40, Some(_))));
        // Its header may begin in the last bytes.
        assert_eq!(find(&[&before[..40], &first[..5]], Some(&one)), First::Maybe(39, None));
        assert_eq!(find(&[&[3; 40]], None), First::Maybe(34, None));
        assert_eq!(find(&[], None), First::Maybe(0, None));
        assert_eq!(first_frame(Coding::Pcm, &[3; 40], None), First::Maybe(40, None));
    }

    #[test]
    fn waits_for_what_is_missing() {
        assert_eq!(frame(Coding::Aac, &[0xff, 0xf1], None), Next::More);
        assert_eq!(frame(Coding::Aac, &[0; 20], None), Next::Nothing);
        assert_eq!(frame(Coding::AacLatm, &[0x56, 0xe0], None), Next::More);
        assert_eq!(frame(Coding::AacLatm, &[0x56; 20], None), Next::Nothing);
        assert_eq!(frame(Coding::Ac3, &[0xff; 20], None), Next::Nothing);
        assert_eq!(frame(Coding::Pcm, &[0xff; 20], None), Next::Nothing);
        for coding in [Coding::Aac, Coding::AacLatm, Coding::Mpeg, Coding::Ac3, Coding::Dts] {
            let mut noise = 1u32;
            for _ in 0..20_000 {
                let mut data: Vec<u8> = (0..16)
                    .map(|_| {
                        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        (noise >> 24) as u8
                    })
                    .collect();
                let start: &[u8] = match coding {
                    Coding::Aac => &[0xff, 0xf1],
                    Coding::AacLatm => &[0x56, 0xe0, 0x0d],
                    Coding::Mpeg => &[0xff, 0xfb],
                    Coding::Ac3 => &[0x0b, 0x77],
                    _ => &[0x7f, 0xfe, 0x80, 0x01],
                };
                data[..start.len()].copy_from_slice(start);
                if let Next::Frame(frame) = frame(coding, &data, None) {
                    assert!(frame.len > frame.header && frame.samples > 0 && frame.rate > 0);
                }
            }
        }
    }
}
