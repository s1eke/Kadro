//! What a video is and how it is being played, as far as the system tells.

use nsh_core::prelude::*;

/// What a video is, and how it is being played.
#[derive(Clone, Debug, Default, PartialEq, JsObject)]
pub struct Facts {
    /// In bytes.
    #[prop(nullable)]
    pub size: Option<f64>,
    /// Pictures a second, where the video says.
    #[prop(nullable)]
    pub frame_rate: Option<f64>,
    /// Its picture, once the player has it.
    #[prop(nullable)]
    pub picture: Option<PictureFacts>,
    /// Its sound, once the player has it.
    #[prop(nullable)]
    pub sound: Option<SoundFacts>,
}

/// How bright a video's picture reaches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PropEnum)]
pub enum Range {
    /// What screens have always shown.
    #[default]
    Standard,
    /// HDR as films have it: HDR10, HDR10+ and Dolby Vision.
    Pq,
    /// HDR as television has it.
    Hlg,
}

/// What a video's picture is, and what decodes it.
#[derive(Clone, Debug, Default, PartialEq, JsObject)]
pub struct PictureFacts {
    /// The name of its format: `H.264 (High Profile)`.
    pub codec: String,
    pub width: u32,
    pub height: u32,
    /// The bits of each colour value.
    pub bits: u32,
    pub range: Range,
    /// The system's name of what decodes it: `nvh264dec`.
    #[prop(nullable)]
    pub decoder: Option<String>,
    /// The graphics card decodes it, or the like, and not the processor.
    #[prop(nullable)]
    pub hardware: Option<bool>,
    /// The graphics card was to decode it, and could not.
    pub fell_back: bool,
    /// How many pictures were shown since it opened.
    #[prop(nullable)]
    pub shown: Option<f64>,
    /// How many came too late to be shown.
    #[prop(nullable)]
    pub lost: Option<f64>,
}

/// What a video's sound is.
#[derive(Clone, Debug, Default, PartialEq, JsObject)]
pub struct SoundFacts {
    /// The name of its format: `MPEG-4 AAC`.
    pub codec: String,
    pub channels: u32,
    /// Samples a second.
    pub sample_rate: u32,
}

/// The facts about what a `Video` plays from `src`.
#[cfg(target_os = "linux")]
pub async fn of(src: String) -> Facts {
    let told = run_on_main_thread(move || kadro_gst::facts(&src)).await;
    let told = told.ok().flatten().unwrap_or_default();
    Facts {
        size: None,
        frame_rate: told.video.as_ref().and_then(|video| video.frame_rate),
        picture: told.video.map(|video| PictureFacts {
            codec: video.codec,
            width: video.width,
            height: video.height,
            bits: video.bits,
            range: match video.range {
                kadro_gst::Range::Standard => Range::Standard,
                kadro_gst::Range::Pq => Range::Pq,
                kadro_gst::Range::Hlg => Range::Hlg,
            },
            hardware: (!video.decoder.is_empty()).then_some(video.hardware),
            decoder: Some(video.decoder).filter(|name| !name.is_empty()),
            fell_back: video.fell_back,
            shown: Some(video.shown as f64),
            lost: Some(video.lost as f64),
        }),
        sound: told.audio.map(|audio| SoundFacts {
            codec: audio.codec,
            channels: audio.channels,
            sample_rate: audio.sample_rate,
        }),
    }
}

/// What Android says of a film (`Facts.java`), in that order. What it does
/// not know is `None`.
#[cfg(any(target_os = "android", test))]
pub struct Told {
    /// The picture's MIME type, profile, width, height, pictures a second and
    /// transfer function.
    pub picture: [Option<String>; 6],
    /// The sound's MIME type, channels and samples a second.
    pub sound: [Option<String>; 3],
    /// The decoder's name, whether it is hardware, pictures shown and lost.
    pub player: [Option<String>; 4],
}

#[cfg(any(target_os = "android", test))]
impl From<Told> for Facts {
    fn from(told: Told) -> Self {
        fn number(text: &Option<String>) -> Option<f64> {
            text.as_ref()?.parse().ok()
        }
        let whole = |text: &Option<String>| number(text).unwrap_or_default() as u32;
        let [mime, profile, width, height, frame_rate, transfer] = told.picture;
        let [decoder, hardware, shown, lost] = told.player;
        let picture = mime.map(|mime| {
            let range = match transfer.as_deref() {
                // `MediaFormat.COLOR_TRANSFER_ST2084`, `COLOR_TRANSFER_HLG`.
                Some("6") => Range::Pq,
                Some("7") => Range::Hlg,
                _ if mime == "video/dolby-vision" => Range::Pq,
                _ => Range::Standard,
            };
            PictureFacts {
                bits: if range == Range::Standard { bits_of(&mime, whole(&profile)) } else { 10 },
                codec: name_of(&mime),
                width: whole(&width),
                height: whole(&height),
                range,
                decoder,
                hardware: hardware.map(|hardware| hardware == "true"),
                fell_back: false,
                shown: number(&shown),
                lost: number(&lost),
            }
        });
        let [mime, channels, sample_rate] = told.sound;
        let sound = mime.map(|mime| SoundFacts {
            codec: name_of(&mime),
            channels: whole(&channels),
            sample_rate: whole(&sample_rate),
        });
        Facts {
            size: None,
            frame_rate: number(&frame_rate).filter(|rate| *rate > 0.0),
            picture,
            sound,
        }
    }
}

/// The bits of a format's colour values, by the profile `MediaCodecInfo`
/// knows. One it does not know has eight.
#[cfg(any(target_os = "android", test))]
fn bits_of(mime: &str, profile: u32) -> u32 {
    let ten: &[u32] = match mime {
        // High 10, with and without pictures that need others, 4:2:2, 4:4:4.
        "video/avc" => &[0x10, 0x20, 0x40],
        // Main 10, alone and with HDR10 and HDR10+.
        "video/hevc" => &[0x2, 0x1000, 0x2000],
        "video/x-vnd.on2.vp9" => &[0x4, 0x8, 0x1000, 0x2000, 0x4000, 0x8000],
        "video/av01" => &[0x2, 0x1000, 0x2000],
        _ => &[],
    };
    if ten.contains(&profile) { 10 } else { 8 }
}

/// What people call a MIME type.
#[cfg(any(target_os = "android", test))]
fn name_of(mime: &str) -> String {
    let name = match mime {
        "video/avc" => "H.264",
        "video/hevc" => "H.265",
        "video/av01" => "AV1",
        "video/x-vnd.on2.vp9" => "VP9",
        "video/x-vnd.on2.vp8" => "VP8",
        "video/dolby-vision" => "Dolby Vision",
        "video/mp4v-es" => "MPEG-4",
        "video/mpeg2" => "MPEG-2",
        "video/3gpp" => "H.263",
        "audio/mp4a-latm" => "AAC",
        "audio/ac3" => "AC-3",
        "audio/eac3" | "audio/eac3-joc" => "E-AC-3",
        "audio/ac4" => "AC-4",
        "audio/mpeg" => "MP3",
        "audio/opus" => "Opus",
        "audio/vorbis" => "Vorbis",
        "audio/flac" => "FLAC",
        "audio/alac" => "ALAC",
        "audio/raw" => "PCM",
        "audio/vnd.dts" => "DTS",
        "audio/vnd.dts.hd" => "DTS-HD",
        "audio/true-hd" => "TrueHD",
        _ => mime.split_once('/').map_or(mime, |(_, name)| name),
    };
    name.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told<const N: usize>(texts: [&str; N]) -> [Option<String>; N] {
        texts.map(|text| (!text.is_empty()).then(|| text.to_owned()))
    }

    #[test]
    fn reads_what_android_says_of_a_film() {
        let facts = Facts::from(Told {
            picture: told(["video/hevc", "4096", "3840", "2160", "24", "6"]),
            sound: told(["audio/eac3", "6", "48000"]),
            player: told(["c2.qti.hevc.decoder", "true", "1200", "3"]),
        });
        let picture = facts.picture.unwrap();
        assert_eq!((picture.codec.as_str(), picture.bits), ("H.265", 10));
        assert_eq!((picture.width, picture.height), (3840, 2160));
        assert_eq!((facts.frame_rate, picture.range), (Some(24.0), Range::Pq));
        assert_eq!((picture.hardware, picture.lost), (Some(true), Some(3.0)));
        let sound = facts.sound.unwrap();
        assert_eq!((sound.codec.as_str(), sound.channels), ("E-AC-3", 6));
    }

    #[test]
    fn knows_little_of_a_film_that_says_little() {
        let facts = Facts::from(Told {
            picture: told(["video/x-ms-wmv", "", "640", "480", "", ""]),
            sound: told(["", "", ""]),
            player: told(["", "", "", ""]),
        });
        let picture = facts.picture.unwrap();
        assert_eq!((picture.codec.as_str(), picture.bits), ("x-ms-wmv", 8));
        assert_eq!((facts.frame_rate, picture.hardware), (None, None));
        assert_eq!(facts.sound, None);
    }
}
