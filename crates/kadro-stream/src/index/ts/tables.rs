//! The tables of a transport stream, which tell what is in it.

/// The stream the first table comes in, which names the others.
pub const PROGRAMS: u16 = 0;
/// A table is not longer than this.
const LONGEST: usize = 3 + 1021;

/// How what a stream carries is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coding {
    Mpeg1,
    Mpeg2,
    Mpeg4,
    H264,
    H265,
    H266,
    Vc1,
    Avs,
    Avs2,
    Avs3,
    /// MPEG audio, whichever layer.
    Mpeg,
    Aac,
    /// The same in a wrapping of its own, as European television has it.
    AacLatm,
    Ac3,
    Eac3,
    Ac4,
    Dts,
    DtsHd,
    TrueHd,
    Pcm,
    Opus,
    Pgs,
    Dvb,
    Teletext,
}

/// What a stream is to the viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Picture,
    Sound,
    Subtitle,
}

impl Coding {
    pub fn sort(self) -> Sort {
        use Coding::*;
        match self {
            Mpeg1 | Mpeg2 | Mpeg4 | H264 | H265 | H266 | Vc1 | Avs | Avs2 | Avs3 => Sort::Picture,
            Pgs | Dvb | Teletext => Sort::Subtitle,
            _ => Sort::Sound,
        }
    }

    /// What people call it.
    pub fn name(self) -> &'static str {
        match self {
            Coding::Mpeg1 => "MPEG-1",
            Coding::Mpeg2 => "MPEG-2",
            Coding::Mpeg4 => "MPEG-4",
            Coding::H264 => "H.264",
            Coding::H265 => "H.265",
            Coding::H266 => "H.266",
            Coding::Vc1 => "VC-1",
            Coding::Avs => "AVS",
            Coding::Avs2 => "AVS2",
            Coding::Avs3 => "AVS3",
            Coding::Mpeg => "MP2",
            Coding::Aac | Coding::AacLatm => "AAC",
            Coding::Ac3 => "AC-3",
            Coding::Eac3 => "E-AC-3",
            Coding::Ac4 => "AC-4",
            Coding::Dts => "DTS",
            Coding::DtsHd => "DTS-HD",
            Coding::TrueHd => "TrueHD",
            Coding::Pcm => "PCM",
            Coding::Opus => "Opus",
            Coding::Pgs => "PGS",
            Coding::Dvb => "DVB",
            Coding::Teletext => "Teletext",
        }
    }
}

/// A stream, as the table of its program lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub stream: u16,
    pub coding: Coding,
    /// By the three letters of ISO 639-2.
    pub language: Option<String>,
}

/// Puts a table together from the packets it comes in.
#[derive(Default)]
pub struct Table(Vec<u8>);

impl Table {
    /// Takes in what a packet brings, and gives the tables that are complete
    /// with it.
    pub fn take(&mut self, begins: bool, data: &[u8]) -> Vec<Vec<u8>> {
        let mut whole = Vec::new();
        if !begins {
            if !self.0.is_empty() {
                self.0.extend_from_slice(data);
                whole.extend(self.whole());
            }
            return whole;
        }
        // It says how much there still is of the one before.
        let Some((rest, data)) =
            data.split_first().and_then(|(rest, data)| data.split_at_checked(usize::from(*rest)))
        else {
            self.0.clear();
            return whole;
        };
        if !self.0.is_empty() {
            self.0.extend_from_slice(rest);
            whole.extend(self.whole());
        }
        self.0 = data.to_vec();
        while let Some(table) = self.whole() {
            whole.push(table);
        }
        whole
    }

    fn whole(&mut self) -> Option<Vec<u8>> {
        let len = 3 + usize::from(u16::from_be_bytes([self.0.get(1)? & 0x0f, *self.0.get(2)?]));
        if len > LONGEST || self.0[0] == 0xff {
            // Filled up behind the last one.
            self.0.clear();
            return None;
        }
        if self.0.len() < len {
            return None;
        }
        let rest = self.0.split_off(len);
        let table = std::mem::replace(&mut self.0, rest);
        // Damaged ones come again.
        (len > 12 && checksum(&table) == 0).then_some(table)
    }
}

/// The checksum at the end of a table: over all of it, it is zero.
fn checksum(table: &[u8]) -> u32 {
    table.iter().fold(!0, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte) << 24, |sum, _| {
            if sum >> 31 == 1 { sum << 1 ^ 0x04c1_1db7 } else { sum << 1 }
        })
    })
}

/// The streams that have the tables of the programs in it.
pub fn programs(table: &[u8]) -> Vec<u16> {
    if table.first() != Some(&0) {
        return Vec::new();
    }
    let (entries, _) = table.get(8..table.len() - 4).unwrap_or_default().as_chunks::<4>();
    entries
        .iter()
        // Number 0 is about the network.
        .filter(|entry| entry[..2] != [0, 0])
        .map(|[_, _, high, low]| u16::from_be_bytes([high & 0x1f, *low]))
        .collect()
}

/// What a program is made of. `None` for another table.
pub fn program(table: &[u8]) -> Option<Vec<Listed>> {
    if table.first() != Some(&2) {
        return None;
    }
    let sized = |data: &[u8], at: usize| {
        let len = data.get(at..at + 2)?;
        Some(usize::from(u16::from_be_bytes([len[0] & 0x0f, len[1]])))
    };
    let body = table.get(..table.len().checked_sub(4)?)?;
    let about = body.get(12..12 + sized(body, 10)?)?;
    let bluray = notes(about).any(|(kind, note)| kind == REGISTERED && note.starts_with(b"HDMV"));
    let mut entries = &body[12 + about.len()..];
    let mut listed = Vec::new();
    while entries.len() >= 5 {
        let end = 5 + sized(entries, 3)?;
        let about = entries.get(5..end)?;
        if let Some(coding) = coding(entries[0], about, bluray) {
            let language = notes(about).find(|(kind, _)| *kind == LANGUAGE);
            let language = language.and_then(|(_, note)| str::from_utf8(note.get(..3)?).ok());
            listed.push(Listed {
                stream: u16::from_be_bytes([entries[1] & 0x1f, entries[2]]),
                coding,
                language: language.map(str::to_owned),
            });
        }
        entries = &entries[end..];
    }
    Some(listed)
}

/// Notes on a program or a stream: whose format it is, and in which language.
const REGISTERED: u8 = 0x05;
const LANGUAGE: u8 = 0x0a;

fn notes(data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut data = data;
    std::iter::from_fn(move || {
        let (&[kind, len], rest) = data.split_first_chunk()?;
        let (note, rest) = rest.split_at_checked(usize::from(len))?;
        data = rest;
        Some((kind, note))
    })
}

fn coding(kind: u8, about: &[u8], bluray: bool) -> Option<Coding> {
    use Coding::*;
    Some(match kind {
        0x01 => Mpeg1,
        0x02 => Mpeg2,
        0x03 | 0x04 => Mpeg,
        0x0f => Aac,
        0x10 => Mpeg4,
        0x11 => AacLatm,
        0x1b => H264,
        0x24 => H265,
        0x33 => H266,
        0x42 => Avs,
        0xd2 => Avs2,
        0xd4 => Avs3,
        0xea => Vc1,
        0x80 if bluray => Pcm,
        // Of cable television in North America.
        0x80 => Mpeg2,
        0x81 => Ac3,
        // Where it is no Blu-ray, the first of them may be something else: see `tracks`.
        0x82 | 0x8a => Dts,
        0x83 if bluray => TrueHd,
        0x84 | 0xa1 if bluray => Eac3,
        0x85 | 0x86 | 0xa2 if bluray => DtsHd,
        0x87 => Eac3,
        0x90 if bluray => Pgs,
        // Anything: the notes tell.
        0x06 => notes(about).find_map(|(kind, note)| {
            Some(match kind {
                0x56 => Teletext,
                0x59 => Dvb,
                0x6a => Ac3,
                0x7a => Eac3,
                0x7b => Dts,
                0x7c => Aac,
                REGISTERED => match note.get(..4)? {
                    b"AC-3" => Ac3,
                    b"EAC3" => Eac3,
                    b"AC-4" => Ac4,
                    b"HEVC" => H265,
                    b"VVC " => H266,
                    b"AVSV" => Avs,
                    b"AVS2" => Avs2,
                    b"AVS3" => Avs3,
                    b"Opus" => Opus,
                    b"DTS1" | b"DTS2" | b"DTS3" => Dts,
                    _ => return None,
                },
                _ => return None,
            })
        })?,
        _ => return None,
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn table(kind: u8, body: &[u8]) -> Vec<u8> {
        let len = body.len() as u16 + 9;
        let mut made = vec![kind, 0xb0 | (len >> 8) as u8, len as u8, 0, 1, 0xc1, 0, 0];
        made.extend(body);
        let sum = checksum(&made);
        made.extend(sum.to_be_bytes());
        made
    }

    /// The table that names those of the programs, as it stands in packets.
    pub fn of_programs(programs: &[u16]) -> Vec<u8> {
        let entries = programs
            .iter()
            .zip(1u16..)
            .flat_map(|(stream, number)| [number.to_be_bytes(), (0xe000 | stream).to_be_bytes()].concat());
        [vec![0], table(0, &entries.collect::<Vec<_>>())].concat()
    }

    /// The table of a program: the kind of each stream, its number and notes.
    pub fn of_streams(about: &[u8], streams: &[(u8, u16, &[u8])]) -> Vec<u8> {
        let sized = |data: &[u8]| [&(0xf000 | data.len() as u16).to_be_bytes(), data].concat();
        let mut body = vec![0xe1, 0x00];
        body.extend(sized(about));
        for (kind, stream, about) in streams {
            body.push(*kind);
            body.extend((0xe000 | stream).to_be_bytes());
            body.extend(sized(about));
        }
        [vec![0], table(2, &body)].concat()
    }

    #[test]
    fn reads_what_is_in_a_stream() {
        let mut tables = Table::default();
        let found = tables.take(true, &of_programs(&[0x1000, 0x1010]));
        assert_eq!(programs(&found[0]), [0x1000, 0x1010]);
        assert_eq!(program(&found[0]), None);

        let streams = of_streams(
            b"",
            &[
                (0x1b, 0x100, b""),
                (0x0f, 0x101, b"\x0a\x04chi\0"),
                (0x81, 0x102, b"\x0a\x04eng\0"),
                (0x06, 0x103, b"\x05\x04EAC3"),
                (0x06, 0x104, b"\x59\x08deu\x10\0\x01\0\x01"),
                (0x80, 0x105, b""),
                // Known to nobody.
                (0x06, 0x106, b"\x05\x04WHAT"),
                (0x90, 0x107, b""),
            ],
        );
        let found = tables.take(true, &streams);
        assert!(programs(&found[0]).is_empty());
        let listed = program(&found[0]).unwrap();
        let short: Vec<_> =
            listed.iter().map(|one| (one.stream, one.coding.name(), one.language.as_deref())).collect();
        assert_eq!(
            short,
            [
                (0x100, "H.264", None),
                (0x101, "AAC", Some("chi")),
                (0x102, "AC-3", Some("eng")),
                (0x103, "E-AC-3", None),
                (0x104, "DVB", None),
                (0x105, "MPEG-2", None),
            ]
        );
        // The same number means something else on a Blu-ray.
        let found =
            tables.take(true, &of_streams(b"\x05\x04HDMV", &[(0x80, 0x1100, b""), (0x90, 0x1200, b"")]));
        let listed = program(&found[0]).unwrap();
        assert_eq!(listed.iter().map(|one| one.coding).collect::<Vec<_>>(), [Coding::Pcm, Coding::Pgs]);
    }

    #[test]
    fn puts_long_tables_together() {
        let about: Vec<_> = (0..40).map(|_| (0x0f, 0x101, &b"\x0a\x04chi\0"[..])).collect();
        let long = of_streams(b"", &about);
        let mut tables = Table::default();
        let mut found = Vec::new();
        for (i, piece) in long.chunks(184).enumerate() {
            found.extend(tables.take(i == 0, piece));
        }
        assert_eq!(program(&found[0]).unwrap().len(), 40);
        // The end of one may stand in front of the next.
        let (first, rest) = long.split_at(150);
        assert!(tables.take(true, first).is_empty());
        let next = of_programs(&[7]);
        let both = [&[rest.len() as u8][..], rest, &next[1..], &[0xff; 20]].concat();
        // As one that is short enough for a byte to say.
        if rest.len() < 256 {
            assert_eq!(tables.take(true, &both).len(), 2);
        }
        // A damaged one does not count.
        let mut damaged = of_programs(&[0x1000]);
        damaged[10] ^= 1;
        assert!(tables.take(true, &damaged).is_empty());
        assert!(tables.take(true, &[]).is_empty());
        assert!(tables.take(true, &[200, 1, 2]).is_empty());
        assert!(tables.take(false, &[1, 2]).is_empty());
    }
}
