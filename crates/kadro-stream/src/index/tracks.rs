//! What a file is made of: pictures, sounds and subtitles, as its container
//! tells of them.
//!
//! The system's players keep what they cannot play to themselves, some as if
//! it were not there. And not every system says what it plays.

pub use super::texts::{Coding, Subtitle};

/// One of the tracks of a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// What to call its format, as people do: `H.264`, `DTS`.
    pub format: String,
    /// As the file has it: `jpn`, `zh-Hant`.
    pub language: Option<String>,
    /// What its maker called it.
    pub title: Option<String>,
    pub kind: Kind,
}

/// What there is in a track.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Picture(Picture),
    Sound(Sound),
    Subtitle(Subtitle),
}

/// A track to be seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// The bits of each colour value.
    pub bits: Option<u32>,
    /// How values become light, by the number of ITU-T H.273: 16 is PQ, 18 is
    /// HLG.
    pub transfer: Option<u32>,
}

/// A track to be heard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sound {
    pub channels: u32,
    /// Samples a second.
    pub sample_rate: u32,
}

/// The first track with a picture, and what is in it.
pub fn picture(tracks: &[Track]) -> Option<(&Track, Picture)> {
    tracks.iter().find_map(|track| match track.kind {
        Kind::Picture(picture) => Some((track, picture)),
        _ => None,
    })
}

/// The first track with sound, and what is in it.
pub fn sound(tracks: &[Track]) -> Option<(&Track, Sound)> {
    tracks.iter().find_map(|track| match track.kind {
        Kind::Sound(sound) => Some((track, sound)),
        _ => None,
    })
}

/// A language as files write it. "Undetermined" is none.
pub(super) fn language(text: &str) -> Option<String> {
    let text = text.trim_matches(['\0', ' ']);
    let none = ["", "und", "mis", "mul", "zxx", "```"].contains(&text);
    (!none && text.is_ascii()).then(|| text.to_owned())
}

/// What people call the format that has this code of four letters in MP4,
/// QuickTime and AVI. One nobody knows goes by its code.
pub(super) fn of_code(code: &[u8]) -> String {
    let name = match code.to_ascii_lowercase().as_slice() {
        b"avc1" | b"avc2" | b"avc3" | b"avc4" | b"h264" | b"x264" => "H.264",
        b"hvc1" | b"hev1" | b"hevc" | b"h265" => "H.265",
        b"vvc1" | b"vvi1" => "H.266",
        b"dvh1" | b"dvhe" | b"dva1" | b"dvav" | b"dav1" => "Dolby Vision",
        b"av01" => "AV1",
        b"vp08" | b"vp80" => "VP8",
        b"vp09" | b"vp90" => "VP9",
        b"mp4v" | b"fmp4" | b"mp4s" => "MPEG-4",
        b"xvid" => "Xvid",
        b"divx" | b"dx50" | b"div3" | b"div4" => "DivX",
        b"mpg1" | b"mpeg" => "MPEG-1",
        b"mpg2" | b"hdv1" | b"hdv2" | b"hdv3" => "MPEG-2",
        b"s263" | b"h263" => "H.263",
        b"wmv1" | b"wmv2" | b"wmv3" => "WMV",
        b"wvc1" | b"vc-1" => "VC-1",
        b"apcn" | b"apch" | b"apcs" | b"apco" | b"ap4h" | b"ap4x" => "ProRes",
        b"avdn" | b"avdh" => "DNxHD",
        b"jpeg" | b"mjpa" | b"mjpb" | b"mjpg" => "Motion JPEG",
        b"mp4a" => "AAC",
        b"ac-3" | b"sac3" => "AC-3",
        b"ec-3" => "E-AC-3",
        b"ac-4" => "AC-4",
        b"dtsc" | b"dtse" => "DTS",
        b"dtsh" | b"dtsl" | b"dtsx" => "DTS-HD",
        b"mlpa" => "TrueHD",
        b"opus" => "Opus",
        b"flac" => "FLAC",
        b"alac" => "ALAC",
        b".mp3" | b"mp3 " => "MP3",
        b"samr" | b"sawb" => "AMR",
        b"sowt" | b"twos" | b"lpcm" | b"ipcm" | b"fpcm" | b"in24" | b"in32" | b"fl32"
        | b"fl64" | b"raw " => "PCM",
        b"tx3g" | b"text" => "Text",
        b"wvtt" => "WebVTT",
        b"stpp" => "TTML",
        _ => {
            let code = String::from_utf8_lossy(code);
            return code.trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_owned();
        }
    };
    name.to_owned()
}

/// The bits a colour value has, by what decoders of `format` are set up with.
pub(super) fn bits(format: &str, setup: &[u8]) -> Option<u32> {
    match format {
        // `AVCDecoderConfigurationRecord`: behind the parameter sets.
        "H.264" => {
            let profile = *setup.get(1)?;
            if !matches!(profile, 100 | 110 | 122 | 144 | 244) {
                return Some(8);
            }
            let mut at = 5;
            for mask in [0x1f, 0xff] {
                let sets = setup.get(at)? & mask;
                at += 1;
                for _ in 0..sets {
                    let len = setup.get(at..at + 2)?;
                    at += 2 + usize::from(u16::from_be_bytes([len[0], len[1]]));
                }
            }
            // One that says nothing more has eight.
            Some(setup.get(at + 1).map_or(8, |bits| u32::from(bits & 7) + 8))
        }
        // `HEVCDecoderConfigurationRecord`.
        "H.265" | "Dolby Vision" => Some(u32::from(setup.get(17)? & 7) + 8),
        // `AV1CodecConfigurationRecord`.
        "AV1" => Some(match setup.get(2)? >> 5 & 3 {
            2 => 10,
            3 => 12,
            _ => 8,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_formats_by_their_codes() {
        assert_eq!(of_code(b"hev1"), "H.265");
        assert_eq!(of_code(b"XVID"), "Xvid");
        assert_eq!(of_code(b"Opus"), "Opus");
        assert_eq!(of_code(b"DTSC"), "DTS");
        assert_eq!(of_code(b"cvid"), "cvid");
        assert_eq!(of_code(b"rle "), "rle");
    }

    #[test]
    fn reads_the_bits_of_colours() {
        // A record with one set of each kind, two bytes long.
        let avc = |profile: u8, more: &[u8]| {
            [&[1, profile, 0, 40, 0xff, 0xe1, 0, 2, 7, 7, 1, 0, 2, 8, 8][..], more].concat()
        };
        assert_eq!(bits("H.264", &avc(77, &[])), Some(8));
        assert_eq!(bits("H.264", &avc(100, &[])), Some(8));
        assert_eq!(bits("H.264", &avc(110, &[0xfd, 0xfa, 0xfa, 0])), Some(10));
        assert_eq!(bits("H.264", &avc(244, &[0xff, 0xf8, 0xf8, 0])), Some(8));
        assert_eq!(bits("H.264", &[1, 100, 0, 40, 0xff, 0xff, 0xff]), None);
        let mut hevc = [0; 23];
        hevc[17] = 0xfa;
        assert_eq!(bits("H.265", &hevc), Some(10));
        assert_eq!(bits("AV1", &[0x81, 0x08, 0x0c]), Some(8));
        assert_eq!(bits("AV1", &[0x81, 0x08, 0x4c]), Some(10));
        assert_eq!(bits("VP9", &[]), None);
    }

    #[test]
    fn takes_no_language_for_none() {
        assert_eq!(language("jpn"), Some("jpn".to_owned()));
        assert_eq!(language("zh-Hant\0"), Some("zh-Hant".to_owned()));
        assert_eq!(language("und"), None);
        assert_eq!(language(""), None);
    }
}
