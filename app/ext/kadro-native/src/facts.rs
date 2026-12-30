//! What a video is and how it is being played, as far as the system and the
//! video itself tell.

use kadro_stream::{Contents, index::tracks};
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

impl Range {
    /// By how values become light, a number of ITU-T H.273.
    fn of(transfer: Option<u32>) -> Self {
        match transfer {
            Some(16) => Range::Pq,
            Some(18) => Range::Hlg,
            _ => Range::Standard,
        }
    }
}

/// What a video's picture is, and what decodes it.
#[derive(Clone, Debug, Default, PartialEq, JsObject)]
pub struct PictureFacts {
    /// The name of its format: `H.264 (High Profile)`.
    pub codec: String,
    pub width: u32,
    pub height: u32,
    /// The bits of each colour value.
    #[prop(nullable)]
    pub bits: Option<u32>,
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

/// The formats in a video that this device cannot play.
#[derive(Clone, Debug, Default, PartialEq, JsObject)]
pub struct Lacks {
    /// That of its picture: there is nothing to see.
    #[prop(nullable)]
    pub picture: Option<String>,
    /// That of its sound: there is nothing to hear.
    #[prop(nullable)]
    pub sound: Option<String>,
}

impl Facts {
    /// Adds what the video says of itself, where the system says less.
    pub fn complete(&mut self, contents: &Contents) {
        self.frame_rate = self.frame_rate.or(contents.frame_rate);
        if let Some((track, picture)) = tracks::picture(&contents.tracks) {
            let known = self.picture.get_or_insert_with(|| PictureFacts {
                codec: track.format.clone(),
                width: picture.width,
                height: picture.height,
                range: Range::of(picture.transfer),
                ..PictureFacts::default()
            });
            // Android goes by the profile, which does not say it for all.
            known.bits = picture.bits.or(known.bits);
        }
        if let Some((track, sound)) = tracks::sound(&contents.tracks) {
            self.sound.get_or_insert_with(|| SoundFacts {
                codec: track.format.clone(),
                channels: sound.channels,
                sample_rate: sound.sample_rate,
            });
        }
    }
}

/// What the backend says of what a `Video` plays from `src`.
#[cfg(target_os = "linux")]
async fn told(src: String) -> kadro_gst::Facts {
    let told = run_on_main_thread(move || kadro_gst::facts(&src)).await;
    told.ok().flatten().unwrap_or_default()
}

/// What of it cannot be played.
#[cfg(target_os = "linux")]
pub async fn lacks(src: String) -> Lacks {
    let told = told(src).await;
    Lacks {
        picture: told.unseen,
        sound: told.unheard,
    }
}

/// The facts about what a `Video` plays from `src`.
#[cfg(target_os = "linux")]
pub async fn of(src: String) -> Facts {
    let told = told(src).await;
    Facts {
        size: None,
        frame_rate: told.video.as_ref().and_then(|video| video.frame_rate),
        picture: told.video.map(|video| PictureFacts {
            codec: video.codec,
            width: video.width,
            height: video.height,
            bits: Some(video.bits),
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

/// The facts about what a `Video` plays from `src`. Its picture has so many `bits` for
/// each colour, when that is known.
#[cfg(windows)]
pub async fn of(src: String, bits: Option<u32>) -> Facts {
    let told = run_on_main_thread(move || {
        let film = kadro_mf::film(&src)?;
        Some((film, kadro_mf::on_card(&src, bits.unwrap_or(8))))
    });
    let Some((film, on_card)) = told.await.ok().flatten() else {
        return Facts::default();
    };
    let heard = film.sounds.into_iter().find(|sound| sound.on);
    Facts {
        size: None,
        frame_rate: film.picture.as_ref().and_then(|picture| picture.frame_rate),
        picture: film.picture.map(|picture| PictureFacts {
            codec: picture.codec,
            width: picture.width,
            height: picture.height,
            bits,
            range: Range::of(picture.transfer),
            decoder: None,
            hardware: Some(on_card),
            fell_back: false,
            shown: Some(picture.shown as f64),
            lost: Some(picture.lost as f64),
        }),
        sound: heard.map(|sound| SoundFacts {
            codec: sound.codec,
            channels: sound.channels.unwrap_or_default(),
            sample_rate: sound.sample_rate.unwrap_or_default(),
        }),
    }
}

/// What Android says of a film (`Facts.java`): its picture's MIME type,
/// profile, width, height, pictures a second and transfer function; its
/// sound's MIME type, channels and samples a second; the decoder there is for
/// such a picture, whether that is hardware, and the one for such a sound.
/// What it does not know is `None`.
#[cfg(any(target_os = "android", test))]
pub type Film = [Option<String>; 12];

/// What the player says of its work: the picture's decoder, whether that is
/// hardware, pictures shown and lost, and the sound's decoder.
#[cfg(any(target_os = "android", test))]
pub type Work = [Option<String>; 5];

#[cfg(any(target_os = "android", test))]
fn number(text: &Option<String>) -> Option<f64> {
    text.as_ref()?.parse().ok()
}

#[cfg(any(target_os = "android", test))]
impl Facts {
    pub fn on_android(film: Film, work: Option<Work>) -> Self {
        let whole = |text: &Option<String>| number(text).unwrap_or_default() as u32;
        let [mime, profile, width, height, frame_rate, transfer, sound, channels, samples, taken, hard, _] =
            film;
        let [decoder, hardware, shown, lost, _] = work.unwrap_or_default();
        // What it would take, until the player says what it took.
        let (decoder, hardware) = match decoder {
            Some(decoder) => (Some(decoder), hardware),
            None => (taken, hard),
        };
        let picture = mime.map(|mime| {
            let range = match transfer.as_deref() {
                // `MediaFormat.COLOR_TRANSFER_ST2084`, `COLOR_TRANSFER_HLG`.
                Some("6") => Range::Pq,
                Some("7") => Range::Hlg,
                _ if mime == "video/dolby-vision" => Range::Pq,
                _ => Range::Standard,
            };
            let bits = if range == Range::Standard { bits_of(&mime, whole(&profile)) } else { 10 };
            PictureFacts {
                codec: name_of(&mime),
                width: whole(&width),
                height: whole(&height),
                bits: Some(bits),
                range,
                decoder,
                hardware: hardware.map(|hardware| hardware == "true"),
                fell_back: false,
                shown: number(&shown),
                lost: number(&lost),
            }
        });
        let sound = sound.map(|mime| SoundFacts {
            codec: name_of(&mime),
            channels: whole(&channels),
            sample_rate: whole(&samples),
        });
        Facts {
            size: None,
            frame_rate: number(&frame_rate).filter(|rate| *rate > 0.0),
            picture,
            sound,
        }
    }
}

/// Whether there is something to see and something to hear, by what Android's
/// player says of its work after some seconds.
#[cfg(any(target_os = "android", test))]
pub fn plays(work: &Work) -> (bool, bool) {
    let [decoder, _, shown, lost, sound] = work;
    // Some take a film they cannot do, and never give a picture.
    let pictures = number(shown).unwrap_or_default() + number(lost).unwrap_or_default();
    (decoder.is_some() && pictures > 0.0, sound.is_some())
}

#[cfg(any(target_os = "android", test))]
impl Lacks {
    /// What Android leaves out of a film. Without `work` its player failed.
    pub fn on_android(film: &Film, work: Option<&Work>, contents: &Contents) -> Self {
        let (seen, heard) = work.map_or((false, false), plays);
        let own = tracks::picture(&contents.tracks);
        let deep = own.and_then(|(_, picture)| picture.bits).filter(|bits| *bits > 8);
        // Many a device knows a format, but not with this many bits.
        let name = |name: String| match deep {
            Some(bits) => format!("{name} {bits} bit"),
            None => name,
        };
        let picture = match &film[0] {
            _ if seen => None,
            Some(mime) => (work.is_some() || film[9].is_none()).then(|| name(name_of(mime))),
            // What the system has no name for, it does not mention.
            None => own.map(|(track, _)| name(track.format.clone())),
        };
        let sound = match &film[6] {
            _ if heard => None,
            // One it can decode may go to the speaker without a decoder.
            Some(mime) => film[11].is_none().then(|| name_of(mime)),
            None => tracks::sound(&contents.tracks).map(|(track, _)| track.format.clone()),
        };
        Lacks { picture, sound }
    }
}

#[cfg(any(windows, test))]
impl Lacks {
    /// What Windows leaves out of a film. `plays` has whether its player got a picture
    /// and a sound out of it, and is `None` when that failed: then it is for the format
    /// this device does not decode.
    pub fn on_windows(contents: &Contents, plays: Option<(bool, bool)>, decodes: impl Fn(&str) -> bool) -> Self {
        let (seen, heard) = plays.unzip();
        let picture = tracks::picture(&contents.tracks).and_then(|(track, picture)| {
            // Windows' decoder knows eight bits only.
            let deep = picture.bits.filter(|bits| *bits > 8 && track.format == "H.264");
            let lacks = seen.map_or_else(|| deep.is_some() || !decodes(&track.format), |seen| !seen);
            lacks.then(|| match deep {
                Some(bits) => format!("{} {bits} bit", track.format),
                None => track.format.clone(),
            })
        });
        let sound = tracks::sound(&contents.tracks).and_then(|(track, _)| {
            let lacks = heard.map_or_else(|| !decodes(&track.format), |heard| !heard);
            lacks.then(|| track.format.clone())
        });
        Lacks { picture, sound }
    }
}

/// What a `Video` leaves out of the film with these `contents`, which it has from `src`.
#[cfg(windows)]
pub async fn lacks(src: String, contents: Contents) -> Lacks {
    let film = run_on_main_thread(move || kadro_mf::film(&src)).await.ok().flatten();
    let plays = film.map(|film| (film.picture.is_some(), film.sounds.iter().any(|sound| sound.on)));
    if plays == Some((true, true)) {
        return Lacks::default();
    }
    let lacks = blocking(move || Lacks::on_windows(&contents, plays, kadro_mf::decodes));
    lacks.await.unwrap_or_default()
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
pub fn name_of(mime: &str) -> String {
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
        "audio/mpeg-l2" | "audio/mpeg-L2" => "MP2",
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

    const HEVC: [&str; 12] = [
        "video/hevc", "4096", "3840", "2160", "24", "6", "audio/eac3", "6", "48000", "c2.qti.hevc.decoder",
        "true", "c2.dolby.eac3.decoder",
    ];

    fn contents(picture: Option<(&str, u32)>, sound: Option<&str>) -> Contents {
        let track = |format: &str, kind| tracks::Track {
            format: format.to_owned(),
            language: None,
            title: None,
            kind,
        };
        let picture = picture.map(|(format, bits)| {
            let picture = tracks::Picture {
                width: 1920,
                height: 1080,
                bits: Some(bits),
                transfer: Some(16),
            };
            track(format, tracks::Kind::Picture(picture))
        });
        let sound = sound.map(|format| {
            let sound = tracks::Sound {
                channels: 6,
                sample_rate: 48_000,
                packet: None,
            };
            track(format, tracks::Kind::Sound(sound))
        });
        let mut contents = Contents::default();
        contents.frame_rate = Some(24.0);
        contents.tracks = picture.into_iter().chain(sound).collect();
        contents
    }

    #[test]
    fn reads_what_android_says_of_a_film() {
        let work = told(["c2.qti.hevc.decoder", "true", "1200", "3", "c2.dolby.eac3.decoder"]);
        let facts = Facts::on_android(told(HEVC), Some(work));
        let picture = facts.picture.unwrap();
        assert_eq!((picture.codec.as_str(), picture.bits), ("H.265", Some(10)));
        assert_eq!((picture.width, picture.height), (3840, 2160));
        assert_eq!((facts.frame_rate, picture.range), (Some(24.0), Range::Pq));
        assert_eq!((picture.hardware, picture.lost), (Some(true), Some(3.0)));
        let sound = facts.sound.unwrap();
        assert_eq!((sound.codec.as_str(), sound.channels), ("E-AC-3", 6));
    }

    #[test]
    fn knows_little_of_a_film_that_says_little() {
        let film = ["video/x-ms-wmv", "", "640", "480", "", "", "", "", "", "", "", ""];
        let facts = Facts::on_android(told(film), None);
        let picture = facts.picture.unwrap();
        assert_eq!((picture.codec.as_str(), picture.bits), ("x-ms-wmv", Some(8)));
        assert_eq!((facts.frame_rate, picture.hardware), (None, None));
        assert_eq!(facts.sound, None);
    }

    #[test]
    fn the_film_adds_what_the_system_leaves_out() {
        let mut facts = Facts::default();
        facts.complete(&contents(Some(("H.265", 10)), Some("DTS")));
        let picture = facts.picture.clone().unwrap();
        assert_eq!((picture.codec.as_str(), picture.bits), ("H.265", Some(10)));
        assert_eq!((picture.range, picture.decoder), (Range::Pq, None));
        assert_eq!(facts.sound.unwrap().codec, "DTS");
        assert_eq!(facts.frame_rate, Some(24.0));

        let mut facts = Facts::on_android(told(HEVC), None);
        facts.complete(&contents(Some(("H.264", 8)), Some("DTS")));
        assert_eq!(facts.picture.unwrap().codec, "H.265");
        assert_eq!(facts.sound.unwrap().codec, "E-AC-3");
    }

    #[test]
    fn tells_what_windows_cannot_play() {
        let lacks = |film: &Contents, plays| {
            let decodes = |format: &str| matches!(format, "H.264" | "H.265" | "AAC");
            let lacks = Lacks::on_windows(film, plays, decodes);
            (lacks.picture, lacks.sound)
        };
        let name = |name: &str| Some(name.to_owned());
        // Its player says nothing of a sound it cannot do.
        let silent = contents(Some(("H.265", 10)), Some("ALAC"));
        assert_eq!(lacks(&silent, Some((true, false))), (None, name("ALAC")));
        assert_eq!(lacks(&contents(Some(("H.265", 10)), None), Some((true, false))), (None, None));
        assert_eq!(lacks(&contents(Some(("AV1", 8)), Some("AAC")), Some((false, true))), (name("AV1"), None));
        // One that failed is not to blame on what there is a decoder for.
        assert_eq!(lacks(&contents(Some(("AV1", 8)), Some("AAC")), None), (name("AV1"), None));
        assert_eq!(lacks(&contents(Some(("H.264", 10)), Some("AAC")), None), (name("H.264 10 bit"), None));
        assert_eq!(lacks(&contents(Some(("H.265", 10)), Some("AAC")), None), (None, None));
        assert_eq!(lacks(&Contents::default(), None), (None, None));
    }

    #[test]
    fn tells_what_android_cannot_play() {
        let lacks = |film: [&str; 12], work: Option<[&str; 5]>, contents: &Contents| {
            let work = work.map(told);
            let lacks = Lacks::on_android(&told(film), work.as_ref(), contents);
            (lacks.picture, lacks.sound)
        };
        let name = |name: &str| Some(name.to_owned());
        let nothing = Contents::default();
        let film = |picture: &'static str, able: &'static str, sound: &'static str, hears: &'static str| {
            [picture, "", "", "", "", "", sound, "2", "48000", able, "", hears]
        };
        let avc = film("video/avc", "c2.avc", "audio/mp4a-latm", "c2.aac");
        let full = ["c2.avc", "true", "80", "0", "c2.aac"];
        assert_eq!(lacks(avc, Some(full), &nothing), (None, None));

        // AC-3, with nothing for it.
        let ac3 = film("video/avc", "c2.avc", "audio/ac3", "");
        let mute = ["c2.avc", "true", "80", "0", ""];
        assert_eq!(lacks(ac3, Some(mute), &nothing), (None, name("AC-3")));
        // AAC that goes to the speaker without a decoder.
        assert_eq!(lacks(avc, Some(mute), &nothing), (None, None));
        // DTS in Matroska, which the system passes over, and a film with none.
        let silent = film("video/avc", "c2.avc", "", "");
        let dts = contents(Some(("H.264", 8)), Some("DTS"));
        assert_eq!(lacks(silent, Some(mute), &dts), (None, name("DTS")));
        assert_eq!(lacks(silent, Some(mute), &contents(Some(("H.264", 8)), None)), (None, None));

        // MPEG-2 without a decoder, and H.264 with one that gives nothing.
        let mpeg2 = film("video/mpeg2", "", "audio/mp4a-latm", "c2.aac");
        let blind = ["", "", "", "", "c2.aac"];
        assert_eq!(lacks(mpeg2, Some(blind), &nothing), (name("MPEG-2"), None));
        let empty = ["c2.avc", "true", "0", "0", "c2.aac"];
        let deep = contents(Some(("H.264", 10)), Some("AAC"));
        assert_eq!(lacks(avc, Some(empty), &deep), (name("H.264 10 bit"), None));

        // It failed: of what it can decode something else is wrong.
        assert_eq!(lacks(avc, None, &nothing), (None, None));
        let neither = film("", "", "", "");
        let theora = contents(Some(("Theora", 8)), Some("DTS"));
        assert_eq!(lacks(neither, None, &theora), (name("Theora"), name("DTS")));
    }
}
