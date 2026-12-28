//! The packets a transport stream is made of, and what comes in them.

/// What a packet begins with.
const MARK: u8 = 0x47;
/// How long one is.
const PACKET: usize = 188;
/// So many of them in a row are no accident.
const IN_A_ROW: usize = 8;

/// How the packets lie in a file: one behind the other, on Blu-rays with a time
/// in front of each, elsewhere with the bytes behind it that mend mistakes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// From the beginning of one to that of the next.
    pub stride: usize,
    /// Where the first one begins.
    first: u64,
}

impl Layout {
    /// The bytes of a file's beginning it takes to tell.
    pub const HEAD: u64 = 2048;

    pub fn of(head: &[u8]) -> Option<Self> {
        let fits = |stride: usize, first: usize| {
            let mut marks = head.iter().skip(first).step_by(stride).take(IN_A_ROW);
            marks.len() == IN_A_ROW && marks.all(|byte| *byte == MARK)
        };
        [PACKET, 192, 204].into_iter().find_map(|stride| {
            let first = (0..stride).find(|first| fits(stride, *first))?;
            Some(Layout {
                stride,
                first: first as u64,
            })
        })
    }

    /// Where the first packet at `pos` or behind it begins.
    pub fn align(&self, pos: u64) -> u64 {
        self.first + pos.saturating_sub(self.first).next_multiple_of(self.stride as u64)
    }
}

#[derive(Debug, PartialEq)]
pub struct Packet<'a> {
    /// Where it is in the file.
    pub pos: u64,
    /// The stream it belongs to.
    pub stream: u16,
    /// A picture, some sound or a table begins with it.
    pub begins: bool,
    /// Nobody without a key can read it.
    pub locked: bool,
    pub data: &'a [u8],
}

impl<'a> Packet<'a> {
    fn read(pos: u64, packet: &'a [u8]) -> Option<Self> {
        let &[MARK, high, low, flags, ref rest @ ..] = packet else {
            return None;
        };
        if high & 0x80 != 0 {
            // Damaged before it was written down.
            return None;
        }
        let data = match flags >> 4 & 3 {
            1 => rest,
            // Something else comes first, as long as it says.
            3 => rest.get(1 + usize::from(*rest.first()?)..)?,
            _ => &[],
        };
        Some(Packet {
            pos,
            stream: u16::from_be_bytes([high & 0x1f, low]),
            begins: high & 0x40 != 0,
            locked: flags & 0xc0 != 0,
            data,
        })
    }
}

/// Takes a stretch of a file apart into its packets, as its bytes come.
pub struct Packets {
    layout: Layout,
    /// What came and was not gone through yet, and where in the file that is.
    data: Vec<u8>,
    pos: u64,
    /// How much of it is done with.
    done: usize,
}

impl Packets {
    /// From the packet at `pos` on.
    pub fn new(layout: Layout, pos: u64) -> Self {
        Packets {
            layout,
            data: Vec::new(),
            pos,
            done: 0,
        }
    }

    /// Takes in the bytes that follow. Go through the packets then.
    pub fn feed(&mut self, bytes: &[u8]) {
        let done = self.done.min(self.data.len());
        self.data.drain(..done);
        self.pos += done as u64;
        self.done -= done;
        self.data.extend_from_slice(bytes);
    }

    /// The next one, if all of it is here.
    pub fn next(&mut self) -> Option<Packet<'_>> {
        loop {
            let left = self.data.get(self.done..)?;
            if left.first()? != &MARK {
                // Something is missing here. Where two marks are a packet apart
                // it goes on.
                let stride = self.layout.stride;
                let marks = |at: &usize| left[*at] == MARK && left[*at + stride] == MARK;
                let last = left.len().checked_sub(stride)?;
                self.done += (0..last).find(marks).unwrap_or(last);
                if self.data[self.done..].len() <= stride {
                    return None;
                }
                continue;
            }
            if left.len() < PACKET {
                return None;
            }
            let at = self.done;
            self.done += self.layout.stride;
            if Packet::read(0, &self.data[at..at + PACKET]).is_some() {
                return Packet::read(self.pos + at as u64, &self.data[at..at + PACKET]);
            }
        }
    }
}

/// A picture, or some sound, as it comes in: what ISO/IEC 13818-1 calls a PES
/// packet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unit {
    /// Where the packet it begins with is in the file.
    pub pos: u64,
    raw: Vec<u8>,
}

impl Unit {
    /// The one that begins with `packet`, if one does.
    pub fn new(packet: &Packet<'_>) -> Option<Self> {
        let begins = packet.data.starts_with(&[0, 0, 1]) && !packet.locked;
        begins.then(|| Unit {
            pos: packet.pos,
            raw: packet.data.to_vec(),
        })
    }

    pub fn take(&mut self, packet: &Packet<'_>) {
        self.raw.extend_from_slice(packet.data);
    }

    /// When its turn is, in ticks of 90 kHz. They begin anywhere, and begin anew
    /// after 26 hours.
    pub fn time(&self) -> Option<u64> {
        let time = self.raw.get(9..14).filter(|_| self.raw[7] & 0x80 != 0)?;
        let high = u64::from(time[0] >> 1 & 7) << 30;
        let middle = u64::from(u16::from_be_bytes([time[1], time[2]]) >> 1) << 15;
        let low = u64::from(u16::from_be_bytes([time[3], time[4]]) >> 1);
        Some(high | middle | low)
    }

    /// What came of it so far.
    pub fn data(&self) -> &[u8] {
        let header = self.raw.get(8).map_or(usize::MAX, |more| 9 + usize::from(*more));
        self.raw.get(header..self.len().unwrap_or(self.raw.len())).unwrap_or_default()
    }

    /// How long it is, with its header. Pictures need not say so.
    fn len(&self) -> Option<usize> {
        let len = self.raw.get(4..6)?;
        let len = usize::from(u16::from_be_bytes([len[0], len[1]]));
        (len > 0 && self.raw.len() >= 6 + len).then_some(6 + len)
    }

    /// Whether it says how long it is, and all of that came.
    pub fn is_whole(&self) -> bool {
        self.len().is_some()
    }
}

/// From one time of a stream to another, in ticks. Which of them is the earlier
/// one tells the shorter way.
pub fn ticks(from: u64, to: u64) -> i64 {
    const ROUND: i64 = 1 << 33;
    let way = (to as i64 - from as i64).rem_euclid(ROUND);
    if way >= ROUND / 2 { way - ROUND } else { way }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Packets that carry `data` in the stream `stream`.
    pub fn packets(stream: u16, data: &[u8]) -> Vec<u8> {
        let mut made = Vec::new();
        for (i, data) in data.chunks(PACKET - 4).enumerate() {
            let begins = if i == 0 { 0x40 } else { 0 };
            made.extend([MARK, begins | (stream >> 8) as u8, stream as u8]);
            let missing = PACKET - 4 - data.len();
            if missing == 0 {
                made.push(0x10);
            } else {
                // Filled up in front.
                made.extend([0x30, missing as u8 - 1]);
                made.extend((1..missing).map(|i| if i == 1 { 0 } else { 0xff }));
            }
            made.extend(data);
        }
        made
    }

    /// Something with a time, as it stands in packets.
    pub fn unit(stream: u8, time: u64, data: &[u8]) -> Vec<u8> {
        let time = time % (1 << 33);
        let len = match stream {
            0xe0 => 0,
            _ => data.len() as u16 + 8,
        };
        let mut made = vec![0, 0, 1, stream];
        made.extend(len.to_be_bytes());
        made.extend([0x80, 0x80, 5, 0x21 | (time >> 29 & 0x0e) as u8]);
        made.extend(((time >> 14 & 0xfffe) as u16 | 1).to_be_bytes());
        made.extend(((time << 1 & 0xfffe) as u16 | 1).to_be_bytes());
        made.extend(data);
        made
    }

    #[test]
    fn finds_packets_however_they_lie() {
        let packet = [&[MARK, 0x40, 0x11, 0x10][..], &[7; 184]].concat();
        for (stride, before, behind) in [(188, 0, 0), (192, 4, 0), (204, 0, 16)] {
            let one = [vec![1; before], packet.clone(), vec![2; behind]].concat();
            for cut in [0, 5, 100] {
                let file = one.repeat(12)[cut..].to_vec();
                let layout = Layout::of(&file).unwrap();
                assert_eq!(layout.stride, stride);
                let first = layout.align(0);
                assert_eq!(first, ((before + stride - cut) % stride) as u64, "{stride} {cut}");
                assert_eq!(layout.align(first + 1), first + stride as u64);
                let mut packets = Packets::new(layout, first);
                let mut found = Vec::new();
                for piece in file[first as usize..].chunks(77) {
                    packets.feed(piece);
                    while let Some(packet) = packets.next() {
                        assert_eq!((packet.stream, packet.begins, packet.data), (0x11, true, &[7; 184][..]));
                        found.push(packet.pos);
                    }
                }
                let all: Vec<_> = (0..found.len() as u64).map(|i| first + i * stride as u64).collect();
                assert_eq!(found, all);
                assert!(found.len() >= 11);
            }
        }
        assert_eq!(Layout::of(&packet), None, "one alone says nothing");
        assert_eq!(Layout::of(&[0; 4096]), None);
    }

    #[test]
    fn goes_on_where_bytes_are_missing() {
        let file: Vec<u8> = (0..20).flat_map(|i| packets(100 + i, &[i as u8; 184])).collect();
        let layout = Layout::of(&file).unwrap();
        // Half a packet is gone, and there is a mark in what is left of it.
        let mut damaged = file.clone();
        damaged[188 * 5 + 30] = MARK;
        damaged.drain(188 * 5 + 60..188 * 6 + 10);
        for size in [1, 50, 188, 5000] {
            let mut packets = Packets::new(layout, 0);
            let mut found = Vec::new();
            for piece in damaged.chunks(size) {
                packets.feed(piece);
                while let Some(packet) = packets.next() {
                    found.push(packet.stream);
                }
            }
            assert!(found.len() >= 17, "{found:?}");
            assert_eq!(found[..5], [100, 101, 102, 103, 104]);
            assert_eq!(found[found.len() - 12..], (108..120).collect::<Vec<_>>());
        }
    }

    #[test]
    fn puts_together_what_comes_in_packets() {
        let data: Vec<u8> = (0..1000).map(|i| i as u8).collect();
        for time in [0, 1, 90_000, (1 << 33) - 1] {
            let mut stream = packets(0x101, &unit(0xc0, time, &data));
            stream.extend(packets(0x100, &unit(0xe0, time, &data)));
            let layout = Layout {
                stride: PACKET,
                first: 0,
            };
            let mut packets = Packets::new(layout, 0);
            packets.feed(&stream);
            let mut units: Vec<Unit> = Vec::new();
            while let Some(packet) = packets.next() {
                match units.last_mut().filter(|_| !packet.begins) {
                    Some(unit) => unit.take(&packet),
                    None => units.push(Unit::new(&packet).unwrap()),
                }
            }
            let [sound, picture] = &units[..] else { panic!() };
            assert_eq!((sound.time(), sound.data(), sound.is_whole()), (Some(time), &data[..], true));
            assert_eq!((picture.time(), picture.data(), picture.is_whole()), (Some(time), &data[..], false));
            assert_eq!(picture.pos, 188 * 6);
        }
        assert_eq!(Unit::default().time(), None);
        assert_eq!(Unit::default().data(), &[][..]);
    }

    #[test]
    fn counts_time_around_the_corner() {
        assert_eq!(ticks(100, 190), 90);
        assert_eq!(ticks(190, 100), -90);
        assert_eq!(ticks((1 << 33) - 10, 80), 90);
        assert_eq!(ticks(80, (1 << 33) - 10), -90);
    }
}
