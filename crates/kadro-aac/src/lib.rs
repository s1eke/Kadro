//! The packets of AAC as television has them (ADTS, ISO/IEC 14496-3), and the
//! speakers of those that do not say which they are for.
//!
//! The head of a packet has a number for its speakers: 2 for a pair, 6 for 5.1.
//! Where it is 0, a list of them follows inside (`program_config_element`). FFmpeg
//! writes one for every 5.1 with speakers at the sides, which is what AC-3 has, and
//! writes it into the first packet only: from anywhere else on, nobody knows.
//! Television in Japan has films in two languages, and no list at all. Players and
//! their decoders take such packets for damaged ones, or wait for a list that never
//! comes. So each packet is given one ([`Speakers::complete`]).
//!
//! In Europe it comes in another wrapping: [`latm`].

pub mod latm;

/// Samples a second, by the numbers AAC has for them.
pub const RATES: [u32; 13] =
    [96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8000, 7350];

/// What a block may begin with: a single channel, a pair of them, or a list of its
/// speakers. Each is followed by a number, to tell those that are alike apart.
const SINGLE: u32 = 0;
const PAIR: u32 = 1;
const LIST: u32 = 5;

/// The head of a packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    /// The bytes of the packet, with its head.
    pub len: usize,
    /// Those of the head.
    pub own: usize,
    /// Which AAC it is: 2 is the usual one, of low complexity.
    pub kind: u8,
    /// Samples a second, by their number.
    pub rate: u8,
    /// The number for its speakers. 0 when there is none.
    pub setting: u8,
    /// How often there are 1024 samples in it.
    pub blocks: u32,
}

impl Head {
    /// So many bytes are enough to read one.
    pub const ENOUGH: usize = 7;

    pub fn read(data: &[u8]) -> Option<Head> {
        let data: &[u8; Head::ENOUGH] = data.first_chunk()?;
        if data[0] != 0xff || data[1] & 0xf6 != 0xf0 {
            return None;
        }
        let head = Head {
            len: usize::from(data[3] & 3) << 11 | usize::from(data[4]) << 3 | usize::from(data[5] >> 5),
            own: if data[1] & 1 == 1 { 7 } else { 9 },
            kind: (data[2] >> 6) + 1,
            rate: data[2] >> 2 & 15,
            setting: (data[2] & 1) << 2 | data[3] >> 6,
            blocks: u32::from(data[6] & 3) + 1,
        };
        (usize::from(head.rate) < RATES.len() && head.len > head.own).then_some(head)
    }

    /// Whether these may be the first bytes of a packet, as far as they go.
    pub fn may_begin(data: &[u8]) -> bool {
        match data {
            [] => false,
            [0xff] => true,
            [0xff, second, rest @ ..] if rest.len() + 2 < Head::ENOUGH => second & 0xf6 == 0xf0,
            _ => Head::read(data).is_some(),
        }
    }

    /// Samples a second.
    pub fn rate(&self) -> u32 {
        RATES[usize::from(self.rate)]
    }

    /// The channels it has a number for, or 0.
    pub fn channels(&self) -> u32 {
        if self.setting == 7 { 8 } else { u32::from(self.setting) }
    }
}

/// The packets some bytes begin with, as far as they are whole.
pub fn packets(data: &[u8]) -> impl Iterator<Item = (Head, &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let head = Head::read(rest)?;
        let (packet, others) = rest.split_at_checked(head.len)?;
        rest = others;
        Some((head, packet))
    })
}

/// Where the first packet begins in a piece of a stream: at its beginning, or else where
/// another is right behind it. Something in the middle of a sound may look like a head.
pub fn find(data: &[u8]) -> Option<usize> {
    let after = |at: usize| Head::read(data.get(at..)?).map(|head| at + head.len);
    (0..data.len()).find(|at| after(*at).is_some_and(|end| *at == 0 || after(end).is_some()))
}

/// The number for the speakers in what a decoder knows beforehand
/// (`AudioSpecificConfig`): 0 when a list of them follows it.
pub fn setting(setup: &[u8]) -> Option<u8> {
    // 5 bits for the kind of AAC, 4 for the rate, then 4 for this. Longer ones are for
    // kinds and rates no film has.
    let [first, second, ..] = setup else {
        return None;
    };
    let (kind, rate) = (first >> 3, (first & 7) << 1 | second >> 7);
    (kind < 31 && rate < 15).then_some(second >> 3 & 15)
}

/// The speakers of a sound whose packets have no number for them.
#[derive(Clone, Debug, Default)]
pub struct Speakers(Option<List>);

impl Speakers {
    /// How many channels a packet has: by its number, by the list in it or the one
    /// that came before, or else by what is usual. 0 where nobody knows.
    pub fn channels(&mut self, head: &Head, packet: &[u8]) -> u32 {
        match head.setting {
            0 => self.list(head, packet).map_or(0, |list| list.channels),
            _ => head.channels(),
        }
    }

    /// The same packets, with a list in each that has neither that nor a number.
    /// `None` if there are none.
    pub fn complete(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        if packets(data).all(|(head, _)| head.setting != 0) {
            return None;
        }
        let mut made = Vec::with_capacity(data.len() + 64);
        let mut taken = 0;
        for (head, packet) in packets(data) {
            taken += packet.len();
            let block = &packet[head.own..];
            let list = self.list(&head, packet).filter(|_| List::read(block).is_none());
            match list.and_then(|list| with(&list.inside(), packet, &head)) {
                Some(whole) => made.extend(whole),
                None => made.extend(packet),
            }
        }
        made.extend(&data[taken..]);
        (made != data).then_some(made)
    }

    /// What a decoder has to know where packets come without their heads
    /// (`AudioSpecificConfig`), by one of them.
    pub fn setup(&mut self, head: &Head, packet: &[u8]) -> Vec<u8> {
        let mut setup = Bits::default();
        for (value, count) in [(u32::from(head.kind), 5), (head.rate.into(), 4), (head.setting.into(), 4)] {
            setup.push(value, count);
        }
        // 1024 samples, and nothing to build on.
        setup.push(0, 3);
        if head.setting == 0
            && let Some(list) = self.list(head, packet)
        {
            list.put(&mut setup);
        }
        setup.bytes
    }

    /// The speakers of a packet without a number.
    fn list(&mut self, head: &Head, packet: &[u8]) -> Option<List> {
        // Where it has several blocks, their places come first.
        let block = packet.get(head.own..).filter(|_| head.blocks == 1)?;
        if let Some(list) = List::read(block) {
            self.0 = Some(list);
        }
        self.0.clone().or_else(|| List::usual(head, block))
    }
}

/// A packet with `list` in front of its sound. `None` if there is no room for it.
fn with(list: &[u8], packet: &[u8], head: &Head) -> Option<Vec<u8>> {
    let block = &packet[head.own..];
    let len = Head::ENOUGH + list.len() + block.len();
    if len >= 1 << 13 {
        return None;
    }
    let mut made = packet[..Head::ENOUGH].to_vec();
    // There may be a sum behind the head to check it by, which is wrong now.
    made[1] |= 1;
    made[3] = made[3] & 0xfc | (len >> 11) as u8;
    made[4] = (len >> 3) as u8;
    made[5] = made[5] & 0x1f | (len << 5) as u8;
    made.extend(list);
    made.extend(block);
    Some(made)
}

/// A list of speakers.
#[derive(Clone, Debug, PartialEq, Eq)]
struct List {
    /// All that is in it, but for a remark at its end.
    fields: Bits,
    channels: u32,
}

impl List {
    /// The one a block begins with.
    fn read(block: &[u8]) -> Option<List> {
        let mut reader = Reader::new(block);
        if reader.take(3)? != LIST {
            return None;
        }
        let from = reader.at;
        let channels = speakers(&mut reader)?;
        Some(List { fields: reader.since(from), channels })
    }

    /// What those mean who leave it out. Two channels, each by itself, are a film in
    /// two languages. A pair in front is 5.1 as FFmpeg writes it, with the low channel
    /// as if it were one more at the side.
    fn usual(head: &Head, block: &[u8]) -> Option<List> {
        type Parts = &'static [(u32, u32)];
        let (front, side, back, channels): (Parts, Parts, Parts, u32) = match u32::from(block.first()? >> 5) {
            SINGLE => (&[(SINGLE, 0), (SINGLE, 1)], &[], &[], 2),
            PAIR => (&[(PAIR, 0), (SINGLE, 0)], &[(SINGLE, 1)], &[(PAIR, 1)], 6),
            _ => return None,
        };
        let mut fields = Bits::default();
        fields.push(0, 4);
        fields.push(u32::from(head.kind) - 1, 2);
        fields.push(head.rate.into(), 4);
        for parts in [front, side, back] {
            fields.push(parts.len() as u32, 4);
        }
        // No low channel, no data, nothing coupled, nothing about mixing.
        fields.push(0, 2 + 3 + 4 + 3);
        for (what, number) in [front, side, back].into_iter().flatten() {
            fields.push(*what, 1);
            fields.push(*number, 4);
        }
        Some(List { fields, channels })
    }

    /// As it stands in a packet, where it takes up whole bytes.
    fn inside(&self) -> Vec<u8> {
        let mut made = Bits::default();
        made.push(LIST, 3);
        self.put(&mut made);
        made.bytes
    }

    fn put(&self, into: &mut Bits) {
        for at in 0..self.fields.len {
            into.push(self.fields.get(at), 1);
        }
        into.fill();
        // The length of the remark.
        into.push(0, 8);
    }
}

/// Goes through a list of speakers, up to the remark at its end. Tells how many channels
/// they have.
fn speakers(reader: &mut Reader) -> Option<u32> {
    // Its number, the kind of AAC, and the rate.
    reader.take(4 + 2 + 4)?;
    let around = reader.take(4)? + reader.take(4)? + reader.take(4)?;
    let (low, data, coupled) = (reader.take(2)?, reader.take(3)?, reader.take(4)?);
    // How to mix it for fewer speakers, in three ways.
    for says in [4, 4, 3] {
        if reader.take(1)? == 1 {
            reader.take(says)?;
        }
    }
    let mut channels = low;
    for _ in 0..around {
        channels += 1 + reader.take(1)?;
        reader.take(4)?;
    }
    for _ in 0..low + data {
        reader.take(4)?;
    }
    for _ in 0..coupled {
        reader.take(1 + 4)?;
    }
    Some(channels)
}

/// Reads bits, the first one from the highest place of the first byte.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Reader { data, at: 0 }
    }

    /// The next ones as a number, up to 32 of them.
    fn take(&mut self, count: u32) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            value = value << 1 | u32::from(self.data.get(self.at / 8)? >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(value)
    }

    /// So many whole bytes, which may begin anywhere.
    fn bytes(&mut self, len: usize) -> Option<Vec<u8>> {
        let (first, shift) = (self.at / 8, self.at % 8);
        let end = first.checked_add(len)?.checked_add(usize::from(shift > 0))?;
        let data = self.data.get(first..end)?;
        self.at += len * 8;
        Some(match shift {
            0 => data.to_vec(),
            _ => data.windows(2).map(|pair| pair[0] << shift | pair[1] >> (8 - shift)).collect(),
        })
    }

    /// Those from `begins` up to here.
    fn since(&self, begins: usize) -> Bits {
        let mut reader = Reader { data: self.data, at: begins };
        let mut bits = Bits::default();
        while let Some(bit) = reader.take(1).filter(|_| reader.at <= self.at) {
            bits.push(bit, 1);
        }
        bits
    }
}

/// Some bits in a row, the first one in the highest place of the first byte.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Bits {
    bytes: Vec<u8>,
    len: usize,
}

impl Bits {
    /// Adds the lowest `count` bits of a value.
    fn push(&mut self, value: u32, count: u32) {
        for at in (0..count).rev() {
            if self.len.is_multiple_of(8) {
                self.bytes.push(0);
            }
            self.bytes[self.len / 8] |= ((value >> at & 1) as u8) << (7 - self.len % 8);
            self.len += 1;
        }
    }

    /// Goes on with the next whole byte.
    fn fill(&mut self) {
        self.len = self.bytes.len() * 8;
    }

    fn get(&self, at: usize) -> u32 {
        u32::from(self.bytes[at / 8] >> (7 - at % 8) & 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How FFmpeg begins a film with 5.1, and one with 7.1: the head, the list with its
    /// name as a remark, and some of the sound.
    pub const FIRST: [&[u8]; 2] = [
        b"\xff\xf1\x4c\x00\x04\xff\xfc\xa0\x99\x08\x80\x04\x00\x18\x80\x0dLavc62.11.100\xde\x02\x00Lavc62.",
        b"\xff\xf1\x4c\x00\x04\xff\xfc\xa0\x99\x09\x00\x04\x00\x18\xc8\x0dLavc62.11.100\xde\x02\x00Lavc62.",
    ];

    /// A packet of the usual kind at 48 kHz, with a number for its speakers.
    fn packet(setting: u8, block: &[u8]) -> Vec<u8> {
        let len = block.len() + 7;
        let (high, low) = (setting >> 2, setting << 6);
        let head = [0x4c | high, low | (len >> 11) as u8, (len >> 3) as u8, (len << 5) as u8 | 0x1f, 0xfc];
        [&[0xff, 0xf1], &head[..], block].concat()
    }

    fn channels(speakers: &mut Speakers, packet: &[u8]) -> u32 {
        speakers.channels(&Head::read(packet).unwrap(), packet)
    }

    #[test]
    fn reads_the_head_of_a_packet() {
        let made = packet(2, &[1; 100]);
        let head = Head::read(&made).unwrap();
        assert_eq!((head.len, head.own, head.kind, head.setting, head.blocks), (107, 7, 2, 2, 1));
        assert_eq!((head.rate(), head.channels()), (48_000, 2));
        assert_eq!(Head::read(&packet(7, &[1; 9])).unwrap().channels(), 8);
        // Too short, one of MP3, and a length that leaves nothing.
        assert_eq!(Head::read(&made[..6]), None);
        assert_eq!(Head::read(&[0xff, 0xfb, 0x4c, 0x80, 0x0d, 0x7f, 0xfc]), None);
        assert_eq!(Head::read(&packet(2, &[])), None);
        let several = [made.clone(), made.clone(), made[..50].to_vec()].concat();
        assert_eq!(packets(&several).count(), 2);
        for (from, begins) in [(0, true), (107, true), (108, false), (214, true), (264, false)] {
            for len in [1, 3, 7, 40] {
                let part = &several[from..several.len().min(from + len)];
                assert_eq!(Head::may_begin(part), begins, "{len} bytes from {from}");
            }
        }
    }

    #[test]
    fn finds_the_first_packet_of_a_piece() {
        let one = packet(2, &[1; 100]);
        let two = one.repeat(2);
        assert_eq!(find(&one), Some(0));
        assert_eq!(find(&one[..20]), Some(0));
        // The rest of one that began before, with two behind it or a single one.
        assert_eq!(find(&[&[1; 30], &two[..]].concat()), Some(30));
        assert_eq!(find(&[&[1; 30], &one[..]].concat()), None);
        assert_eq!(find(&[1; 30]), None);
        assert_eq!(find(&[]), None);
    }

    #[test]
    fn a_list_goes_for_the_packets_behind_it() {
        for (first, count) in FIRST.into_iter().zip([6, 8]) {
            let (one, other) = (packet(0, b"\x21the sound"), packet(0, b"\x22more"));
            let mut speakers = Speakers::default();
            assert_eq!(channels(&mut speakers, first), count);
            assert_eq!(channels(&mut speakers, &one), count);
            // It has its own.
            assert_eq!(speakers.complete(first), None);
            let made = speakers.complete(&[&one[..], &other, first, &one[..5]].concat()).unwrap();
            let found: Vec<_> = packets(&made).collect();
            assert_eq!(found.len(), 3);
            for ((head, packet), sound) in found.iter().zip([&b"\x21the sound"[..], b"\x22more"]) {
                // Without the remark.
                let list = [&first[7..15], &[0]].concat();
                assert_eq!(packet[head.own..], [&list[..], sound].concat());
                assert_eq!(channels(&mut Speakers::default(), packet), count);
            }
            assert_eq!(found[2].1, first);
            // What is cut off stays as it is.
            assert!(made.ends_with(&one[..5]));
        }
    }

    #[test]
    fn without_a_list_it_is_what_is_usual() {
        let mut speakers = Speakers::default();
        // Two languages, and 5.1 from somewhere in the middle.
        assert_eq!(channels(&mut speakers, &packet(0, b"\x01sound")), 2);
        assert_eq!(channels(&mut speakers, &packet(0, b"\x21sound")), 6);
        let made = speakers.complete(&packet(0, b"\x21sound")).unwrap();
        // The very list FFmpeg has for it.
        assert_eq!(made[7..15], FIRST[0][7..15]);
        // Nobody knows what this is.
        assert_eq!(channels(&mut speakers, &packet(0, b"\xc1sound")), 0);
        assert_eq!(speakers.complete(&packet(0, b"\xc1sound")), None);
        // These have a number.
        assert_eq!(speakers.complete(&packet(6, b"\x01sound").repeat(3)), None);
        assert_eq!(speakers.complete(b"no packet"), None);
    }

    #[test]
    fn a_sum_to_check_by_is_left_out() {
        let mut checked = packet(0, b"\xab\xcd\x01sound");
        checked[1] &= !1;
        let made = Speakers::default().complete(&checked).unwrap();
        let head = Head::read(&made).unwrap();
        assert_eq!((head.own, head.len), (7, made.len()));
        assert!(made.ends_with(b"\0\x01sound"));
        // Several blocks have their places there, and one as long as can be no room.
        let mut several = packet(0, b"\x01sound");
        several[6] |= 1;
        assert_eq!(Speakers::default().complete(&several), None);
        assert_eq!(Speakers::default().complete(&packet(0, &[1; 8180])), None);
    }

    #[test]
    fn says_beforehand_what_the_packets_do_not() {
        let setup = |packet: &[u8]| {
            let mut speakers = Speakers::default();
            speakers.setup(&Head::read(packet).unwrap(), packet)
        };
        assert_eq!(setup(&packet(2, b"\x21sound")), [0x11, 0x90]);
        assert_eq!(setup(&packet(7, b"\x01sound")), [0x11, 0xb8]);
        // As FFmpeg has it in a film, but for the remark.
        assert_eq!(setup(FIRST[0]), [0x11, 0x80, 0x04, 0xc8, 0x44, 0x00, 0x20, 0x00, 0xc4, 0x00]);
        assert_eq!(setup(FIRST[1]), [0x11, 0x80, 0x04, 0xc8, 0x48, 0x00, 0x20, 0x00, 0xc6, 0x40, 0x00]);
        assert_eq!(setup(&packet(0, b"\xc1sound")), [0x11, 0x80]);
        for (setup, number) in [(&[0x11, 0x90][..], Some(2)), (&[0x11, 0x80, 0x04], Some(0)), (&[0x11], None)]
        {
            assert_eq!(setting(setup), number);
        }
        // The kind it says is one with a longer number.
        assert_eq!(setting(&[0xf9, 0x80]), None);
    }

    #[test]
    fn no_noise_is_too_much() {
        let mut noise = 1u32;
        for round in 0..20_000 {
            let mut data: Vec<u8> = (0..200)
                .map(|_| {
                    noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (noise >> 24) as u8
                })
                .collect();
            data[..4].copy_from_slice(&[0xff, 0xf1, 0x4c, 0]);
            data[7] = data[7] & 0x1f | (LIST << 5) as u8;
            let mut speakers = Speakers::default();
            let _ = speakers.complete(&data[..round % 200]);
            let _ = speakers.complete(&data);
            let _ = speakers.complete(&packet(0, &data[..20]));
        }
    }
}
