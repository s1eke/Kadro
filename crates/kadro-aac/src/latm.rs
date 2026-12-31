//! AAC as television in Europe has it: in LATM, whose frames are found by the marks of LOAS
//! (ISO/IEC 14496-3, 1.7).
//!
//! What the head of each packet says elsewhere is said now and then here, for all that
//! follow. And a packet may begin at any bit.

use crate::{RATES, Reader, speakers};

/// The kinds of AAC a film has: of low complexity as a rule, or one of two older ones.
const KINDS: [u32; 3] = [1, 2, 4];
/// Made of one of those with half of the samples, of which a decoder makes twice as many
/// (SBR). In the second, it makes two channels out of one as well (PS).
const DOUBLED: u32 = 5;
const PAIRED: u32 = 29;

/// The bytes a frame begins with: a mark, and its length.
pub const MARK: usize = 3;

/// What a frame says of its packets, and of those in the frames that follow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    /// What a decoder has to know beforehand (`AudioSpecificConfig`).
    pub setup: Vec<u8>,
    /// Samples a second, as many as are in the packets.
    pub rate: u32,
    /// How many channels there are. 0 when nobody knows.
    pub channels: u32,
    /// The packets of a frame, each with 1024 samples.
    pub packets: u32,
}

/// The bytes of the frame that begins here, with its mark.
pub fn len(data: &[u8]) -> Option<usize> {
    match data {
        [0x56, high, low, ..] if high >> 5 == 7 => {
            Some((usize::from(high & 31) << 8 | usize::from(*low)) + MARK)
        }
        _ => None,
    }
}

/// The first frame that is whole here, and what is behind it: another, or nothing.
pub fn first(data: &[u8]) -> Option<(&[u8], &[u8])> {
    (0..data.len()).find_map(|from| {
        let data = &data[from..];
        let (frame, behind) = data.split_at_checked(len(data)?)?;
        (behind.is_empty() || is_mark(behind)).then_some((frame, behind))
    })
}

/// Whether a frame may begin here whose other bytes are still to come.
pub fn may_begin(data: &[u8]) -> bool {
    is_mark(data) && len(data).is_none_or(|len| len > data.len())
}

/// Whether this is a mark, as far as it is there.
fn is_mark(data: &[u8]) -> bool {
    match data {
        [0x56] => true,
        [0x56, high, ..] => high >> 5 == 7,
        _ => false,
    }
}

/// What a frame says. Nothing if it leaves that to one before it, or nobody can read it.
pub fn told(frame: &[u8]) -> Option<Told> {
    let mut reader = Reader::new(frame.get(MARK..)?);
    if reader.take(1)? == 1 { None } else { config(&mut reader) }
}

/// What a frame says, and its packets: `usual` are so many, if it does not.
pub fn packets(frame: &[u8], usual: u32) -> Option<(Option<Told>, Vec<Vec<u8>>)> {
    let mut reader = Reader::new(frame.get(MARK..)?);
    let told = if reader.take(1)? == 1 { None } else { Some(config(&mut reader)?) };
    let count = told.as_ref().map_or(usual, |told| told.packets);
    let packets = (0..count).map(|_| {
        let mut len = 0;
        loop {
            let more = reader.take(8)? as usize;
            len += more;
            if more < 255 {
                return reader.bytes(len);
            }
        }
    });
    let packets = packets.collect::<Option<_>>()?;
    Some((told, packets))
}

/// How a frame is made up (`StreamMuxConfig`), if there is one sound in it.
fn config(reader: &mut Reader) -> Option<Told> {
    let newer = reader.take(1)? == 1;
    if newer {
        // Not of a kind that nobody has made yet. Then, how full a buffer is.
        (reader.take(1)? == 0).then_some(())?;
        value(reader)?;
    }
    reader.take(1)?;
    let packets = reader.take(6)? + 1;
    // One program, and one layer of it.
    (reader.take(4 + 3)? == 0).then_some(())?;
    let len = if newer { Some(value(reader)? as usize) } else { None };
    let begins = reader.at;
    let (rate, channels) = setup(reader)?;
    if let Some(len) = len {
        // It may say more than that.
        let end = begins + len;
        (reader.at..=reader.data.len() * 8).contains(&end).then(|| reader.at = end)?;
    }
    let setup = reader.since(begins).bytes;
    // Packets of any length, and how full a buffer is.
    (reader.take(3)? == 0).then_some(())?;
    reader.take(8)?;
    if reader.take(1)? == 1 {
        // How much there is behind them that is something else.
        if newer {
            value(reader)?;
        } else {
            while reader.take(1 + 8)? > 255 {}
        }
    }
    if reader.take(1)? == 1 {
        // A sum to check it by.
        reader.take(8)?;
    }
    Some(Told { setup, rate, channels, packets })
}

/// A number of one to four bytes.
fn value(reader: &mut Reader) -> Option<u32> {
    let bytes = reader.take(2)? + 1;
    reader.take(8 * bytes)
}

/// Goes through what a decoder has to know. Tells the samples in a second, and the channels.
fn setup(reader: &mut Reader) -> Option<(u32, u32)> {
    let begins = reader.at;
    let kind = reader.take(5)?;
    let rate = rate(reader)?;
    let setting = reader.take(4)?;
    let made_of = match kind {
        DOUBLED | PAIRED => {
            self::rate(reader)?;
            reader.take(5)?
        }
        _ => kind,
    };
    // Radio has some with fewer samples in a packet.
    (KINDS.contains(&made_of) && reader.take(1)? == 0).then_some(())?;
    if reader.take(1)? == 1 {
        // How long to wait for another sound that it is made with.
        reader.take(14)?;
    }
    reader.take(1)?;
    let channels = match setting {
        0 => {
            let channels = speakers(reader)?;
            // There is a remark from the next whole byte on.
            reader.at = begins + (reader.at - begins).next_multiple_of(8);
            for _ in 0..reader.take(8)? {
                reader.take(8)?;
            }
            channels
        }
        1 if kind == PAIRED => 2,
        1..=6 => setting,
        11 => 7,
        7 | 12 | 14 => 8,
        _ => 0,
    };
    Some((rate, channels))
}

/// Samples a second.
fn rate(reader: &mut Reader) -> Option<u32> {
    match reader.take(4)? {
        15 => reader.take(24),
        number => RATES.get(number as usize).copied(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bits, setting, tests::FIRST};

    /// Low complexity at 48 kHz for two, and the same with half of the samples.
    const STEREO: &[(u32, u32)] = &[(2, 5), (3, 4), (2, 4), (0, 3)];
    const HALF: &[(u32, u32)] = &[(5, 5), (6, 4), (2, 4), (3, 4), (2, 5), (0, 3)];

    /// How a frame is made up: what is in front of the setup, and what behind it.
    struct Made {
        before: &'static [(u32, u32)],
        setup: Vec<(u32, u32)>,
        after: &'static [(u32, u32)],
    }

    impl Made {
        /// As FFmpeg makes them: nothing special.
        fn usual(setup: &[(u32, u32)]) -> Self {
            let before = &[(0, 1), (1, 1), (0, 6), (0, 7)];
            Made { before, setup: setup.to_vec(), after: &[(0, 3), (0xff, 8), (0, 1), (0, 1)] }
        }

        fn setup(&self) -> Vec<u8> {
            let mut bits = Bits::default();
            self.setup.iter().for_each(|(value, count)| bits.push(*value, *count));
            bits.bytes
        }
    }

    fn frame(made: Option<&Made>, packets: &[&[u8]]) -> Vec<u8> {
        let mut bits = Bits::default();
        bits.push(u32::from(made.is_none()), 1);
        if let Some(Made { before, setup, after }) = made {
            for (value, count) in before.iter().chain(setup).chain(*after) {
                bits.push(*value, *count);
            }
        }
        for packet in packets {
            for _ in 0..packet.len() / 255 {
                bits.push(255, 8);
            }
            bits.push(packet.len() as u32 % 255, 8);
            packet.iter().for_each(|byte| bits.push((*byte).into(), 8));
        }
        let len = bits.bytes.len();
        [&[0x56, 0xe0 | (len >> 8) as u8, len as u8], &bits.bytes[..]].concat()
    }

    #[test]
    fn takes_frames_apart() {
        let long: Vec<u8> = (0..700).map(|at| at as u8).collect();
        let first = frame(Some(&Made::usual(STEREO)), &[&long]);
        assert_eq!(len(&first), Some(first.len()));
        assert_eq!([len(&first[..2]), len(&[0x56, 0xc0, 9]), len(&[0xff, 0xf1, 0x4c])], [None; 3]);
        let told = Told { setup: vec![0x11, 0x90], rate: 48_000, channels: 2, packets: 1 };
        // Its first bytes are enough for this.
        assert_eq!(super::told(&first[..20]), Some(told.clone()));
        assert_eq!(packets(&first, 3), Some((Some(told), vec![long])));
        // Another behind it says nothing: it is the same.
        let second = frame(None, &[b"some", b"sound"]);
        assert_eq!(super::told(&second), None);
        assert_eq!(packets(&second, 2), Some((None, vec![b"some".to_vec(), b"sound".to_vec()])));
        // One that is cut off.
        assert_eq!(packets(&first[..400], 1), None);
    }

    #[test]
    fn finds_frames_among_others() {
        let one = frame(Some(&Made::usual(STEREO)), &[b"one"]);
        let two = frame(None, &[b"another"]);
        // The end of a frame, and what looks like a mark and is none.
        let stream = [&b"end\x56\xe0\x01nd"[..], &one, &two].concat();
        let (found, rest) = first(&stream).unwrap();
        assert_eq!((found, rest), (&one[..], &two[..]));
        assert_eq!(first(rest), Some((&two[..], &[][..])));
        assert_eq!(first(&[]), None);
        // The next one may be cut off anywhere.
        for cut in 1..two.len() {
            let stream = [&one, &two[..cut]].concat();
            let (found, rest) = first(&stream).unwrap();
            assert_eq!((found, rest), (&one[..], &two[..cut]));
            assert!(first(rest).is_none() && may_begin(rest), "{cut} bytes");
        }
        assert!(!may_begin(&two) && !may_begin(b"\x56\xc0") && !may_begin(b"") && !may_begin(b"end"));
    }

    #[test]
    fn knows_what_the_packets_are() {
        let what = |made: &Made| {
            let told = told(&frame(Some(made), &[b"sound"])).unwrap();
            assert_eq!(told.setup, made.setup());
            (told.rate, told.channels, told.packets)
        };
        assert_eq!(what(&Made::usual(HALF)), (24_000, 2, 1));
        // Two channels made of one.
        let paired = [&[(29, 5), (6, 4), (1, 4)], &HALF[3..]].concat();
        assert_eq!(what(&Made::usual(&paired)), (24_000, 2, 1));
        // A rate that has no number, and eight channels.
        let odd = [(2, 5), (15, 4), (37_800, 24), (7, 4), (0, 3)];
        assert_eq!(what(&Made::usual(&odd)), (37_800, 8, 1));
        // A list of the speakers, as FFmpeg writes it for 5.1: 53 bits, here without what
        // they are in front of the sound, and with a remark from the next whole byte on.
        let mut listed = vec![(2, 5), (3, 4), (0, 4), (0, 3), (u32::from(FIRST[0][7]) & 31, 5)];
        listed.extend(FIRST[0][8..14].iter().map(|byte| (u32::from(*byte), 8)));
        listed.extend([(0, 3), (3, 8), (0x20_2020, 24)]);
        let made = Made::usual(&listed);
        assert_eq!(what(&made), (48_000, 6, 1));
        assert_eq!(setting(&made.setup()), Some(0));

        // The newer way, which says how long the setup is, with something at its end. There
        // is something behind the packets, and a sum.
        let newer = Made {
            before: &[(1, 1), (0, 1), (0, 2), (9, 8), (1, 1), (2, 6), (0, 7), (0, 2), (21, 8)],
            setup: [STEREO, &[(0x15, 5)]].concat(),
            after: &[(0, 3), (0xff, 8), (1, 1), (1, 2), (300, 16), (1, 1), (0x5a, 8)],
        };
        assert_eq!(what(&newer), (48_000, 2, 3));
        // The same in the older one.
        let older = Made {
            before: &[(0, 1), (1, 1), (1, 6), (0, 7)],
            setup: STEREO.to_vec(),
            after: &[(0, 3), (0xff, 8), (1, 1), (0x101, 9), (7, 9), (0, 1)],
        };
        assert_eq!(what(&older), (48_000, 2, 2));
        for (made, sounds) in [(newer, &[&b"one"[..], b"two", b"three"][..]), (older, &[b"one", b"two"])] {
            let (_, found) = packets(&frame(Some(&made), sounds), 1).unwrap();
            assert_eq!(found, sounds);
        }
    }

    #[test]
    fn leaves_what_no_film_has() {
        let read = |made: &Made| told(&frame(Some(made), &[b"sound"]));
        assert!(read(&Made::usual(STEREO)).is_some());
        // Speech, a rate that is none, and the short packets of radio.
        for setup in [
            &[(8, 5), (3, 4), (1, 4), (0, 3)][..],
            &[(2, 5), (13, 4), (2, 4), (0, 3)],
            &[(2, 5), (3, 4), (2, 4), (4, 3)],
        ] {
            assert_eq!(read(&Made::usual(setup)), None);
        }
        // Several programs, and packets that are all of a length.
        let several = &[(0, 1), (1, 1), (0, 6), (1, 4), (0, 3)];
        assert_eq!(read(&Made { before: several, ..Made::usual(STEREO) }), None);
        let alike = &[(1, 3), (0, 9), (0, 2)];
        assert_eq!(read(&Made { after: alike, ..Made::usual(STEREO) }), None);
    }

    #[test]
    fn no_noise_is_too_much() {
        let mut noise = 1u32;
        for round in 0..50_000 {
            let mut data: Vec<u8> = (0..80)
                .map(|_| {
                    noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (noise >> 24) as u8
                })
                .collect();
            if round % 2 == 0 {
                let whole = frame(Some(&Made::usual(STEREO)), &[b"sound"]);
                let len = whole.len() - round / 2 % 6;
                data[..len].copy_from_slice(&whole[..len]);
                data[3 + round % 7] ^= (noise >> 8) as u8;
            }
            let _ = (told(&data[..round % 80]), packets(&data, 4), first(&data), may_begin(&data));
        }
    }
}
