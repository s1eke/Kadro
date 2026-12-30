//! What a file is made of: pictures, sounds and subtitles, as its container
//! tells of them.
//!
//! The system's players keep what they cannot play to themselves, some as if
//! it were not there. And not every system says what it plays.

use std::time::Duration;

pub use super::texts::{Coding, Subtitle};

/// One of the tracks of a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// What to call its format, as people do: `H.264`, `DTS`.
    pub format: String,
    /// A BCP 47 tag.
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
    /// How long one of its packets plays, when that is known.
    pub packet: Option<Duration>,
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

/// The languages that ISO 639-1 has two letters for, behind the three that
/// ISO 639-2 has.
const TWO_LETTERS: &str = "\
    aaraa abkab afraf akaak albsq amham araar argan armhy asmas avaav aveae aymay azeaz \
    bakba bambm baqeu belbe benbn bisbi bodbo bosbs brebr bulbg burmy catca cescs chach \
    chece chizh chucu chvcv corkw cosco crecr cymcy czecs danda deude divdv dutnl dzodz \
    ellel engen epoeo estet euseu eweee faofo fasfa fijfj finfi frafr frefr fryfy fulff \
    geoka gerde glagd glega glggl glvgv greel grngn gujgu hatht hauha hebhe herhz hinhi \
    hmoho hrvhr hunhu hyehy iboig iceis idoio iiiii ikuiu ileie inaia indid ipkik islis \
    itait javjv jpnja kalkl kankn kasks katka kaukr kazkk khmkm kikki kinrw kirky komkv \
    konkg korko kuakj kurku laolo latla lavlv limli linln litlt ltzlb lublu luglg macmk \
    mahmh malml maomi marmr mayms mkdmk mlgmg mltmt monmn mrimi msams myamy nauna navnv \
    nblnr ndend ndong nepne nldnl nnonn nobnb norno nyany ocioc ojioj orior ormom ossos \
    panpa perfa plipi polpl porpt pusps quequ rohrm ronro rumro runrn rusru sagsg sansa \
    sinsi slksk slosk slvsl smese smosm snasn sndsd somso sotst spaes sqisq srdsc srpsr \
    sswss sunsu swasw swesv tahty tamta tattt telte tgktg tgltl thath tibbo tirti tonto \
    tsntn tsots tuktk turtr twitw uigug ukruk urdur uzbuz venve vievi volvo welcy wlnwa \
    wolwo xhoxh yidyi yoryo zhaza zhozh zulzu";

/// A language as files write it, as a BCP 47 tag: `jpn` is `ja`. Chinese is
/// told by its script: `zh-TW` is `zh-Hant`. "Undetermined" is none.
pub fn language(text: &str) -> Option<String> {
    let text = text.trim_matches(['\0', ' ']);
    if !text.is_ascii() {
        return None;
    }
    let mut parts = text.split(['-', '_']).map(str::to_ascii_lowercase);
    let first = parts.next()?;
    let rest: Vec<String> = parts.collect();
    let first = match first.as_str() {
        "" | "und" | "mis" | "mul" | "zxx" | "```" => return None,
        "chs" => return Some("zh-Hans".to_owned()),
        "cht" => return Some("zh-Hant".to_owned()),
        "chi" | "zho" | "cmn" | "zh" => {
            let marks = [
                ("yue", &["yue"][..]),
                ("zh-Hant", &["hant", "tw", "hk", "mo"]),
                ("zh-Hans", &["hans", "cn", "sg", "my"]),
            ];
            let says = |marks: &[&str]| rest.iter().any(|part| marks.contains(&part.as_str()));
            let told = marks.iter().find(|(_, marks)| says(marks));
            return Some(told.map_or("zh", |(tag, _)| tag).to_owned());
        }
        first => TWO_LETTERS
            .split(' ')
            .find_map(|codes| codes.strip_prefix(first).filter(|short| short.len() == 2))
            .unwrap_or(first),
    };
    let mut tag = first.to_owned();
    for part in &rest {
        match part.len() {
            // A script, a region.
            4 => tag.extend(["-", &part[..1].to_ascii_uppercase(), &part[1..]]),
            2 | 3 => tag.extend(["-", &part.to_ascii_uppercase()]),
            _ => {}
        }
    }
    Some(tag)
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
        b".mp2" => "MP2",
        b".mp3" | b"mp3 " => "MP3",
        b"samr" | b"sawb" => "AMR",
        b"sowt" | b"twos" | b"lpcm" | b"ipcm" | b"fpcm" | b"in24" | b"in32" | b"fl32" | b"fl64" | b"raw " => {
            "PCM"
        }
        b"tx3g" | b"text" => "Timed Text",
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

/// How long a packet of sound plays in `format`, by what its decoder is set up
/// with.
pub(super) fn packet(format: &str, sample_rate: u32, setup: &[u8]) -> Option<Duration> {
    let samples = match format {
        "AAC" | "Vorbis" => 1024,
        "MP3" if sample_rate <= 24_000 => 576,
        "MP3" | "MP2" => 1152,
        "AC-3" | "E-AC-3" => 1536,
        "DTS" | "DTS-HD" => 512,
        // `STREAMINFO`, behind the mark and a header of four bytes: the size of
        // the smallest block, and of the largest.
        "FLAC" => u32::from(u16::from_be_bytes(*setup.get(10..12)?.first_chunk()?)),
        "ALAC" => 4096,
        "Opus" => return Some(Duration::from_millis(20)),
        _ => return None,
    };
    (samples > 0 && sample_rate > 0)
        .then(|| Duration::from_secs_f64(f64::from(samples) / f64::from(sample_rate)))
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
    fn knows_how_long_a_packet_plays() {
        let ms = |format, rate, setup: &[u8]| packet(format, rate, setup).map(|time| time.as_millis());
        assert_eq!(ms("AAC", 48_000, &[]), Some(21));
        assert_eq!(ms("MP3", 44_100, &[]), Some(26));
        assert_eq!(ms("MP3", 22_050, &[]), Some(26));
        assert_eq!(ms("FLAC", 48_000, b"fLaC\0\0\0\x22\x10\0\x12\0"), Some(96));
        assert_eq!(ms("FLAC", 48_000, b"fLaC"), None);
        assert_eq!(ms("AC-3", 0, &[]), None);
        assert_eq!(ms("PCM", 48_000, &[]), None);
    }

    #[test]
    fn tells_languages_by_one_name() {
        for (written, tag) in [
            ("jpn", "ja"),
            ("ger", "de"),
            ("deu", "de"),
            ("en", "en"),
            ("ENG", "en"),
            ("en_us", "en-US"),
            ("es-419", "es-419"),
            ("srp-latn-rs", "sr-Latn-RS"),
            ("fil", "fil"),
            ("chi", "zh"),
            ("zh-Hant\0", "zh-Hant"),
            ("zh-TW", "zh-Hant"),
            ("cmn-Hans-CN", "zh-Hans"),
            ("yue", "yue"),
        ] {
            assert_eq!(language(written).as_deref(), Some(tag), "{written}");
        }
        for none in ["und", "", "\0", "zxx", "中文"] {
            assert_eq!(language(none), None, "{none}");
        }
    }
}
