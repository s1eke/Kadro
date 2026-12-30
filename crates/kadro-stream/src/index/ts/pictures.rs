//! What the pictures of a transport stream say of themselves: which one can be
//! begun with, and what a decoder has to know before it does.

use super::tables::Coding;

/// What a picture looks like.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
    /// How wide a pixel is, and how high, when it is not square.
    pub pixel: Option<(u32, u32)>,
    /// The bits of each colour value.
    pub bits: u32,
    pub colour: Option<Colour>,
    /// Pictures a second.
    pub rate: Option<f64>,
}

/// What the values of a picture mean, by the numbers of ITU-T H.273.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colour {
    pub primaries: u32,
    pub transfer: u32,
    pub matrix: u32,
    /// They go from 0 to the highest number there is.
    pub full: bool,
}

/// What a decoder has to know before the first picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    /// As MP4 and Matroska keep it.
    pub record: Vec<u8>,
    pub shape: Shape,
}

/// The kinds of units pictures come in, for H.264 and for H.265.
mod kinds {
    pub const SLICE: u8 = 1;
    pub const IDR: u8 = 5;
    pub const SPS: u8 = 7;
    pub const PPS: u8 = 8;
    /// The end of a stream, a mark between pictures, and what only fills up.
    pub const EMPTY: std::ops::RangeInclusive<u8> = 9..=12;

    pub const FIRST_WHOLE: u8 = 16;
    pub const LAST_WHOLE: u8 = 23;
    pub const LAST_SLICE: u8 = 31;
    pub const HEVC_VPS: u8 = 32;
    pub const HEVC_SPS: u8 = 33;
    pub const HEVC_PPS: u8 = 34;
    pub const HEVC_EMPTY: std::ops::RangeInclusive<u8> = 35..=38;
}

/// The units `data` is made of, which stand between marks (H.264, annex B).
fn units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    // Behind the next mark from `from` on, and where that begins.
    let mark = |from: usize| {
        let found = data.get(from..)?.windows(3).position(|bytes| bytes == [0, 0, 1])?;
        Some((from + found, from + found + 3))
    };
    let mut next = mark(0);
    std::iter::from_fn(move || {
        let (_, start) = next?;
        next = mark(start);
        let end = next.map_or(data.len(), |(end, _)| end);
        let unit = &data[start..end];
        // Zeros in front of a mark belong to nobody.
        let len = unit.iter().rposition(|byte| *byte != 0).map_or(0, |last| last + 1);
        Some(&unit[..len])
    })
    .filter(|unit| !unit.is_empty())
}

fn kind(coding: Coding, unit: &[u8]) -> u8 {
    match coding {
        Coding::H265 => unit[0] >> 1 & 0x3f,
        _ => unit[0] & 0x1f,
    }
}

/// Whether a player can begin with the picture that `data` is the beginning
/// of. `None` when it takes more of it to tell.
pub fn is_key(coding: Coding, data: &[u8]) -> Option<bool> {
    match coding {
        Coding::H264 => {
            let mut announced = false;
            for unit in units(data) {
                match kind(coding, unit) {
                    kinds::SPS => announced = true,
                    kinds::IDR => return Some(true),
                    // Television has pictures to begin with that are none of
                    // those: all of it is new, and comes with a setup.
                    kinds::SLICE if unit.len() < 8 => return None,
                    kinds::SLICE => {
                        let mut s = Syntax::new(&unit[1..unit.len().min(16)]);
                        let sort = s.ue().and_then(|_| s.ue())?;
                        return Some(announced && matches!(sort % 5, 2 | 4));
                    }
                    _ => {}
                }
            }
            None
        }
        Coding::H265 => units(data)
            .map(|unit| kind(coding, unit))
            .find(|kind| *kind <= kinds::LAST_SLICE)
            .map(|kind| (kinds::FIRST_WHOLE..=kinds::LAST_WHOLE).contains(&kind)),
        // The header of a sequence comes in front of those.
        Coding::Mpeg1 | Coding::Mpeg2 => units(data).find_map(|unit| match unit[0] {
            0xb3 => Some(true),
            0x00 => Some(false),
            _ => None,
        }),
        _ => Some(true),
    }
}

/// Writes the picture `data` as MP4 and Matroska keep it: its units with their
/// lengths in front.
pub fn repack(coding: Coding, data: &[u8], into: &mut Vec<u8>) {
    let empty = match coding {
        Coding::H265 => kinds::HEVC_EMPTY,
        _ => kinds::EMPTY,
    };
    for unit in units(data).filter(|unit| !empty.contains(&kind(coding, unit))) {
        into.extend((unit.len() as u32).to_be_bytes());
        into.extend(unit);
    }
}

/// What the keyframe `data` says to a decoder. `None` when there is something
/// missing.
pub fn setup(coding: Coding, data: &[u8]) -> Option<Setup> {
    let all = |wanted: u8| -> Vec<&[u8]> {
        let mut found: Vec<&[u8]> = Vec::new();
        for unit in units(data).filter(|unit| kind(coding, unit) == wanted) {
            if !found.contains(&unit) && unit.len() <= usize::from(u16::MAX) {
                found.push(unit);
            }
        }
        found
    };
    let list = |units: &[&[u8]]| -> Vec<u8> {
        let sized = units.iter().flat_map(|unit| [&(unit.len() as u16).to_be_bytes(), *unit].concat());
        sized.collect()
    };
    match coding {
        Coding::H264 => {
            let (sps, pps) = (all(kinds::SPS), all(kinds::PPS));
            let first = *sps.first()?;
            pps.first()?;
            let (shape, chroma) = avc(first)?;
            // `AVCDecoderConfigurationRecord` (ISO/IEC 14496-15).
            let mut record = vec![1, first[1], first[2], first[3], 0xff, 0xe0 | sps.len() as u8 & 31];
            record.extend(list(&sps));
            record.push(pps.len() as u8);
            record.extend(list(&pps));
            if RICH.contains(&first[1]) {
                let bits = 0xf8 | (shape.bits - 8) as u8;
                record.extend([0xfc | chroma as u8, bits, bits, 0]);
            }
            Some(Setup { record, shape })
        }
        Coding::H265 => {
            let sets = [kinds::HEVC_VPS, kinds::HEVC_SPS, kinds::HEVC_PPS].map(|kind| (kind, all(kind)));
            if sets.iter().any(|(_, units)| units.is_empty()) {
                return None;
            }
            let first = sets[1].1[0];
            let (shape, chroma, layers) = hevc(first)?;
            // `HEVCDecoderConfigurationRecord`: the profile stands in the unit
            // as it does here.
            let mut record = vec![1];
            let sps = Syntax::new(first).data;
            record.extend(sps.get(3..15)?);
            let bits = 0xf8 | (shape.bits - 8) as u8;
            record.extend([0xf0, 0, 0xfc, 0xfc | chroma as u8, bits, bits, 0, 0]);
            // As many layers, nested or not, and lengths of four bytes.
            record.push((layers as u8) << 3 | (sps[2] & 1) << 2 | 3);
            record.push(sets.len() as u8);
            for (kind, units) in &sets {
                record.push(0x80 | kind);
                record.extend((units.len() as u16).to_be_bytes());
                record.extend(list(units));
            }
            Some(Setup { record, shape })
        }
        Coding::Mpeg1 | Coding::Mpeg2 => {
            let units: Vec<_> = units(data).collect();
            let header = units.iter().find(|unit| unit[0] == 0xb3)?.get(1..5)?;
            let more = units.iter().find(|unit| unit[0] == 0xb5 && unit.len() > 6 && unit[1] >> 4 == 1);
            let more = more.map(|unit| (u32::from(unit[2]) << 8 | u32::from(unit[3])) >> 5);
            // The highest bits of both, for what is larger than 4095.
            let (wide, high) = more.map_or((0, 0), |bits| (bits >> 2 & 3, bits & 3));
            const RATES: [f64; 9] =
                [0.0, 24e3 / 1001.0, 24.0, 25.0, 30e3 / 1001.0, 30.0, 50.0, 60e3 / 1001.0, 60.0];
            let shape = Shape {
                width: wide << 12 | u32::from(header[0]) << 4 | u32::from(header[1] >> 4),
                height: high << 12 | u32::from(header[1] & 15) << 8 | u32::from(header[2]),
                bits: 8,
                rate: RATES.get(usize::from(header[3] & 15)).copied().filter(|rate| *rate > 0.0),
                ..Shape::default()
            };
            Some(Setup { record: Vec::new(), shape })
        }
        _ => None,
    }
}

/// The profiles of H.264 that tell of their colours.
const RICH: [u8; 12] = [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 144];

/// The shape a setup of H.264 tells of, and how much colour there is in it.
fn avc(sps: &[u8]) -> Option<(Shape, u32)> {
    let profile = *sps.get(1)?;
    let s = &mut Syntax::new(sps.get(4..)?);
    s.ue()?;
    let (mut chroma, mut bits, mut apart) = (1, 8, false);
    if RICH.contains(&profile) {
        chroma = s.ue()?;
        apart = chroma == 3 && s.bit()?;
        bits = s.ue()?.checked_add(8)?;
        s.ue()?;
        s.bit()?;
        if s.bit()? {
            for list in 0..if chroma == 3 { 12 } else { 8 } {
                if s.bit()? {
                    s.scaling(if list < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    s.ue()?;
    match s.ue()? {
        0 => drop(s.ue()?),
        1 => {
            s.bit()?;
            s.ue()?;
            s.ue()?;
            for _ in 0..s.ue()?.min(255) {
                s.ue()?;
            }
        }
        _ => {}
    }
    s.ue()?;
    s.bit()?;
    let (across, down) = (s.ue()?.checked_add(1)?, s.ue()?.checked_add(1)?);
    let frames = s.bit()?;
    if !frames {
        s.bit()?;
    }
    s.bit()?;
    // Fields have every other line.
    let lines = if frames { 1 } else { 2 };
    let mut shape = Shape {
        width: across.checked_mul(16)?,
        height: down.checked_mul(16 * lines)?,
        bits,
        ..Shape::default()
    };
    if s.bit()? {
        let (wide, high) = match chroma {
            _ if apart => (1, 1),
            1 => (2, 2),
            2 => (2, 1),
            _ => (1, 1),
        };
        crop(&mut shape, s, wide, high * lines)?;
    }
    if s.bit()? {
        looks(&mut shape, s, Coding::H264);
        // A picture is shown for two ticks.
        shape.rate = shape.rate.map(|rate| rate / 2.0);
    }
    sane(shape).map(|shape| (shape, chroma.min(3)))
}

/// The same of H.265, and how many layers it has.
fn hevc(sps: &[u8]) -> Option<(Shape, u32, u32)> {
    let s = &mut Syntax::new(sps);
    s.skip(16 + 4);
    let layers = s.bits(3)?;
    s.bit()?;
    s.skip(96);
    let mut there = Vec::new();
    for _ in 0..layers {
        there.push((s.bit()?, s.bit()?));
    }
    if layers > 0 {
        s.skip(2 * (8 - layers as usize));
    }
    for (profile, level) in there {
        s.skip(if profile { 88 } else { 0 } + if level { 8 } else { 0 });
    }
    s.ue()?;
    let chroma = s.ue()?;
    let apart = chroma == 3 && s.bit()?;
    let mut shape = Shape { width: s.ue()?, height: s.ue()?, ..Shape::default() };
    if s.bit()? {
        let (wide, high) = match chroma {
            _ if apart => (1, 1),
            1 => (2, 2),
            2 => (2, 1),
            _ => (1, 1),
        };
        crop(&mut shape, s, wide, high)?;
    }
    shape.bits = s.ue()?.checked_add(8)?;
    let shape = sane(shape)?;
    // The colours stand behind all the rest.
    let seen = (|| {
        s.ue()?;
        let order = s.ue()?.min(12) as usize + 4;
        for _ in if s.bit()? { 0 } else { layers }..=layers {
            for _ in 0..3 {
                s.ue()?;
            }
        }
        for _ in 0..6 {
            s.ue()?;
        }
        if s.bit()? && s.bit()? {
            for size in 0..4 {
                for _ in 0..if size == 3 { 2 } else { 6 } {
                    if !s.bit()? {
                        s.ue()?;
                    } else {
                        if size > 1 {
                            s.ue()?;
                        }
                        for _ in 0..(16 << (2 * size)).min(64) {
                            s.ue()?;
                        }
                    }
                }
            }
        }
        s.skip(2);
        if s.bit()? {
            s.skip(8);
            s.ue()?;
            s.ue()?;
            s.bit()?;
        }
        references(s)?;
        if s.bit()? {
            for _ in 0..s.ue()?.min(32) {
                s.skip(order + 1);
            }
        }
        s.skip(2);
        let mut seen = shape;
        if s.bit()? {
            looks(&mut seen, s, Coding::H265);
        }
        Some(seen)
    })();
    Some((seen.unwrap_or(shape), chroma.min(3), layers + 1))
}

/// Goes past the lists of pictures that others are made from.
fn references(s: &mut Syntax) -> Option<()> {
    let mut before = 0;
    for list in 0..s.ue()?.min(64) {
        before = if list > 0 && s.bit()? {
            s.bit()?;
            s.ue()?;
            let mut count = 0;
            for _ in 0..=before {
                // Used now, or later.
                if s.bit()? || s.bit()? {
                    count += 1;
                }
            }
            count
        } else {
            let count = s.ue()?.checked_add(s.ue()?)?;
            for _ in 0..count.min(32) {
                s.ue()?;
                s.bit()?;
            }
            count
        };
    }
    Some(())
}

/// Cuts the edges off that only fill up the last blocks.
fn crop(shape: &mut Shape, s: &mut Syntax, wide: u32, high: u32) -> Option<()> {
    let [left, right, top, bottom] = [s.ue()?, s.ue()?, s.ue()?, s.ue()?];
    shape.width = shape.width.checked_sub(left.checked_add(right)?.checked_mul(wide)?)?;
    shape.height = shape.height.checked_sub(top.checked_add(bottom)?.checked_mul(high)?)?;
    Some(())
}

/// Reads how a picture is to be shown, as far as it says so.
fn looks(shape: &mut Shape, s: &mut Syntax, coding: Coding) -> Option<()> {
    const PIXELS: [(u32, u32); 17] = [
        (0, 0),
        (1, 1),
        (12, 11),
        (10, 11),
        (16, 11),
        (40, 33),
        (24, 11),
        (20, 11),
        (32, 11),
        (80, 33),
        (18, 11),
        (15, 11),
        (64, 33),
        (160, 99),
        (4, 3),
        (3, 2),
        (2, 1),
    ];
    if s.bit()? {
        let pixel = match s.bits(8)? {
            255 => (s.bits(16)?, s.bits(16)?),
            known => PIXELS.get(known as usize).copied().unwrap_or_default(),
        };
        shape.pixel = Some(pixel).filter(|(wide, high)| wide != high && *wide > 0 && *high > 0);
    }
    if s.bit()? {
        s.bit()?;
    }
    if s.bit()? {
        s.bits(3)?;
        let full = s.bit()?;
        if s.bit()? {
            shape.colour =
                Some(Colour { primaries: s.bits(8)?, transfer: s.bits(8)?, matrix: s.bits(8)?, full });
        }
    }
    if s.bit()? {
        s.ue()?;
        s.ue()?;
    }
    if coding == Coding::H265 {
        s.skip(3);
        if s.bit()? {
            for _ in 0..4 {
                s.ue()?;
            }
        }
    }
    if s.bit()? {
        let (tick, second) = (s.bits(32)?, s.bits(32)?);
        shape.rate = (tick > 0).then(|| f64::from(second) / f64::from(tick));
    }
    Some(())
}

fn sane(shape: Shape) -> Option<Shape> {
    let side = 16..=16_384;
    (side.contains(&shape.width) && side.contains(&shape.height) && (8..=16).contains(&shape.bits))
        .then_some(shape)
}

/// Reads a unit bit by bit.
struct Syntax {
    data: Vec<u8>,
    /// In bits.
    at: usize,
}

impl Syntax {
    /// Leaves the bytes out that keep what is in it from looking like a mark.
    fn new(unit: &[u8]) -> Self {
        let mut data = Vec::with_capacity(unit.len());
        for (i, byte) in unit.iter().enumerate() {
            if *byte != 3 || i < 2 || unit[i - 2..i] != [0, 0] {
                data.push(*byte);
            }
        }
        Syntax { data, at: 0 }
    }

    fn bit(&mut self) -> Option<bool> {
        let bit = self.data.get(self.at / 8)? >> (7 - self.at % 8) & 1;
        self.at += 1;
        Some(bit == 1)
    }

    fn bits(&mut self, count: usize) -> Option<u32> {
        (0..count).try_fold(0, |number, _| Some(number << 1 | u32::from(self.bit()?)))
    }

    fn skip(&mut self, count: usize) {
        self.at += count;
    }

    /// A number that takes the fewer bits the smaller it is. Those with a sign
    /// take as many.
    fn ue(&mut self) -> Option<u32> {
        let mut len = 0;
        while !self.bit()? {
            len += 1;
        }
        if len > 31 {
            return None;
        }
        Some((1 << len) - 1 + self.bits(len)?)
    }

    fn se(&mut self) -> Option<i32> {
        let number = self.ue()?;
        let half = (number / 2 + number % 2) as i32;
        Some(if number % 2 == 1 { half } else { -half })
    }

    /// Goes past a list of H.264 that says how finely each detail is kept.
    fn scaling(&mut self, len: usize) -> Option<()> {
        let (mut last, mut next) = (8, 8);
        for _ in 0..len {
            if next != 0 {
                next = (last + self.se()?).rem_euclid(256);
            }
            if next != 0 {
                last = next;
            }
        }
        Some(())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        let digits: Vec<_> = text.bytes().filter(|byte| !byte.is_ascii_whitespace()).collect();
        let byte = |pair: &[u8]| u8::from_str_radix(str::from_utf8(pair).unwrap(), 16).unwrap();
        digits.chunks(2).map(byte).collect()
    }

    /// Puts units between marks.
    pub fn marked(units: &[&[u8]]) -> Vec<u8> {
        units.iter().flat_map(|unit| [&[0, 0, 0, 1], *unit].concat()).collect()
    }

    #[test]
    fn finds_the_units_of_a_picture() {
        let data =
            [&[0, 0, 0, 1, 9, 0x10][..], &[0, 0, 1, 7, 1, 2, 0, 0], &[0, 0, 1, 5, 0, 0, 3, 1]].concat();
        assert_eq!(units(&data).collect::<Vec<_>>(), [&[9, 0x10][..], &[7, 1, 2], &[5, 0, 0, 3, 1]]);
        assert_eq!(units(&[0, 0, 0]).count(), 0);
        assert_eq!(units(&[0, 0, 1]).count(), 0);
        assert_eq!(units(&[]).count(), 0);
        let mut packed = Vec::new();
        repack(Coding::H264, &data, &mut packed);
        assert_eq!(packed, [&[0, 0, 0, 3, 7, 1, 2][..], &[0, 0, 0, 5, 5, 0, 0, 3, 1]].concat());
    }

    #[test]
    fn knows_the_pictures_a_player_can_begin_with() {
        let avc = |units: &[&[u8]]| is_key(Coding::H264, &marked(units));
        // The first slice of a picture says which sort it is: I (7) or P (0).
        let (whole, change) = ([0x41, 0x88, 1, 2, 3, 4, 5, 6], [0x41, 0xe0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(avc(&[&[9, 0xf0], &[0x67, 1], &[0x68, 1], &[0x65]]), Some(true));
        assert_eq!(avc(&[&[9, 0xf0], &[0x67, 1], &whole]), Some(true));
        assert_eq!(avc(&[&[9, 0xf0], &whole]), Some(false));
        assert_eq!(avc(&[&[0x67, 1], &change]), Some(false));
        assert_eq!(avc(&[&[9, 0xf0], &[0x67, 1], &whole[..3]]), None);
        assert_eq!(avc(&[&[9, 0xf0]]), None);
        let hevc = |unit: u8| is_key(Coding::H265, &marked(&[&[35 << 1, 1], &[32 << 1, 1], &[unit << 1, 1]]));
        assert_eq!([hevc(1), hevc(19), hevc(21), hevc(33)], [Some(false), Some(true), Some(true), None]);
        assert_eq!(is_key(Coding::Mpeg2, &[0, 0, 1, 0xb3, 1]), Some(true));
        assert_eq!(is_key(Coding::Mpeg2, &[0, 0, 1, 0, 1]), Some(false));
    }

    #[test]
    fn tells_a_decoder_of_h264_what_it_needs() {
        // By x264: 1920 × 1080 at 25 pictures a second, High.
        let sps = hex("67 64 00 28 ac d9 40 78 02 27 e5 c0 44 00 00 03 00 04 00 00 03 00 c8 3c 60 c6 58");
        let pps = hex("68 eb e3 cb 22 c0");
        let setup = setup(Coding::H264, &marked(&[&[9, 0x10], &sps, &pps, &[0x65, 0x88, 0x84]])).unwrap();
        let shape = setup.shape;
        assert_eq!((shape.width, shape.height, shape.bits, shape.rate), (1920, 1080, 8, Some(25.0)));
        assert_eq!((shape.pixel, shape.colour), (None, None));
        let record = [
            &[1, 0x64, 0, 0x28, 0xff, 0xe1, 0, sps.len() as u8][..],
            &sps,
            &[1, 0, pps.len() as u8],
            &pps,
            &[0xfd, 0xf8, 0xf8, 0],
        ];
        assert_eq!(setup.record, record.concat());
        assert_eq!(super::setup(Coding::H264, &marked(&[&sps, &[0x65, 1]])), None);
    }

    #[test]
    fn makes_nothing_of_damage() {
        let sps = hex("67 64 00 28 ac d9 40 78 02 27 e5 c0 44 00 00 03 00 04 00 00 03 00 c8 3c 60 c6 58");
        for coding in [Coding::H264, Coding::H265, Coding::Mpeg2] {
            for seed in 0..4000u32 {
                let mut noise = seed;
                let mut unit: Vec<u8> = if seed % 2 == 0 {
                    sps.clone()
                } else {
                    vec![0x42, 1, 1, 1, 0x60, 0, 0, 3, 0, 0x90, 0, 0, 3, 0, 0, 3, 0, 0x78]
                };
                unit.resize(80, 0x5a);
                for _ in 0..1 + seed % 40 {
                    noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let at = 1 + (noise >> 8) as usize % (unit.len() - 1);
                    unit[at] = (noise >> 24) as u8;
                }
                unit.truncate((noise >> 16) as usize % 81);
                let more: [&[u8]; 3] = [&[0x40, 1, 2], &[0x44, 1, 2], &[0x68, 1]];
                let data = marked(&[&unit, more[0], more[1], more[2]]);
                let _ = (setup(coding, &data), is_key(coding, &data));
            }
        }
    }
}
