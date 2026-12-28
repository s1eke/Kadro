//! What a stream is, and how it is being played: for the panel that tells.

use gst::prelude::*;

use crate::{decoders, streams::Lacking};

/// The facts about a stream that plays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// The picture, once it is there.
    pub video: Option<Video>,
    /// The sound, once it is there.
    pub audio: Option<Audio>,
    /// The name of its picture's format, when nothing here decodes that: it
    /// plays without one, or not at all.
    pub unseen: Option<String>,
    /// The name of its sound's format, when nothing here decodes that.
    pub unheard: Option<String>,
}

/// The facts about a stream's picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Video {
    /// The name of its format: `H.264 (High Profile)`.
    pub codec: String,
    /// How wide the picture is, in pixels.
    pub width: u32,
    /// How high the picture is, in pixels.
    pub height: u32,
    /// How many pictures a second there are, where the file says.
    pub frame_rate: Option<f64>,
    /// The bits each colour value has.
    pub bits: u32,
    /// How bright its values reach.
    pub range: Range,
    /// GStreamer's name of what decodes it: `nvh264dec`.
    pub decoder: String,
    /// The graphics card decodes it, not the processor.
    pub hardware: bool,
    /// The graphics card was to decode it, and failed.
    pub fell_back: bool,
    /// Decoded pictures stay on the graphics card until they are seen.
    pub on_card: bool,
    /// How many pictures were shown since it opened.
    pub shown: u64,
    /// How many came too late to be shown.
    pub lost: u64,
}

/// How bright a picture's values reach.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Range {
    /// What screens have always shown.
    #[default]
    Standard,
    /// HDR as films have it (SMPTE ST 2084, "PQ").
    Pq,
    /// HDR as television has it (ARIB STD-B67, "HLG").
    Hlg,
}

/// The facts about a stream's sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Audio {
    /// The name of its format: `MPEG-4 AAC`.
    pub codec: String,
    /// How many channels it has.
    pub channels: u32,
    /// How many samples a second there are.
    pub sample_rate: u32,
}

pub(crate) fn of(
    pipeline: &gst::Element,
    streams: &[gst::Stream],
    lacking: &Lacking,
    fell_back: bool,
) -> Facts {
    let of_kind = |kind| {
        let stream = streams.iter().find(|stream| stream.stream_type().contains(kind))?;
        stream.caps()
    };
    let (picture, sound) = (of_kind(gst::StreamType::VIDEO), of_kind(gst::StreamType::AUDIO));
    // One that plays leaves nothing to say of another that does not.
    let without = |stream: &Option<gst::Caps>, kinds: &[&str]| match stream {
        Some(_) => None,
        None => lacking.name(kinds),
    };
    Facts {
        unseen: without(&picture, &["video/", "image/"]),
        unheard: without(&sound, &["audio/"]),
        video: video(pipeline, picture, fell_back),
        audio: audio(pipeline, sound),
    }
}

fn video(pipeline: &gst::Element, stream: Option<gst::Caps>, fell_back: bool) -> Option<Video> {
    let decoder = decoders::of(pipeline);
    let coming = decoder.as_ref().and_then(|decoder| caps_at(decoder, "sink"));
    let sink = decoders::find(pipeline, |element| {
        element.has_property("paintable") && element.has_property("stats")
    });
    // What the decoder gives, or without one what is shown.
    let picture = decoder.as_ref().and_then(|decoder| caps_at(decoder, "src"));
    let picture = picture.or_else(|| caps_at(sink.as_ref()?, "sink"))?;
    let info = info_of(&picture)?;
    let count = |field: &str| {
        let stats = sink.as_ref()?.property::<Option<gst::Structure>>("stats")?;
        stats.get::<u64>(field).ok()
    };
    let frame_rate = info.fps();
    Some(Video {
        codec: name_of(&coming.or(stream)?),
        width: info.width(),
        height: info.height(),
        frame_rate: (frame_rate.numer() > 0)
            .then(|| f64::from(frame_rate.numer()) / f64::from(frame_rate.denom())),
        bits: info.format_info().depth().first().copied().unwrap_or(8),
        range: match info.colorimetry().transfer() {
            gst_video::VideoTransferFunction::Smpte2084 => Range::Pq,
            gst_video::VideoTransferFunction::AribStdB67 => Range::Hlg,
            _ => Range::Standard,
        },
        hardware: decoder.as_ref().is_some_and(decoders::is_hardware),
        fell_back,
        on_card: picture.features(0).is_some_and(|features| !in_memory(features)),
        decoder: decoder
            .and_then(|decoder| decoder.factory())
            .map(|factory| factory.name().to_string())
            .unwrap_or_default(),
        shown: count("rendered").unwrap_or_default(),
        lost: count("dropped").unwrap_or_default(),
    })
}

fn audio(pipeline: &gst::Element, stream: Option<gst::Caps>) -> Option<Audio> {
    let decoder = decoders::find(pipeline, |element| {
        element.factory().is_some_and(|factory| {
            factory.has_type(
                gst::ElementFactoryType::DECODER | gst::ElementFactoryType::MEDIA_AUDIO,
            )
        })
    });
    let coming = decoder.as_ref().and_then(|decoder| caps_at(decoder, "sink")).or(stream)?;
    let sound = decoder.as_ref().and_then(|decoder| caps_at(decoder, "src"));
    let sound = sound.unwrap_or_else(|| coming.clone());
    let sound = sound.structure(0)?;
    let count = |field: &str| sound.get::<i32>(field).ok().and_then(|n| u32::try_from(n).ok());
    Some(Audio {
        codec: name_of(&coming),
        channels: count("channels")?,
        sample_rate: count("rate")?,
    })
}

/// Whether frames with these features are in the processor's memory.
pub(crate) fn in_memory(features: &gst::CapsFeaturesRef) -> bool {
    features.is_any()
        || features.contains(gst::CAPS_FEATURE_MEMORY_SYSTEM_MEMORY)
        || !features.iter().any(|feature| feature.starts_with("memory:"))
}

fn caps_at(element: &gst::Element, pad: &str) -> Option<gst::Caps> {
    element.static_pad(pad)?.current_caps()
}

fn info_of(caps: &gst::Caps) -> Option<gst_video::VideoInfo> {
    if gst_video::is_dma_drm_caps(caps) {
        return gst_video::VideoInfoDmaDrm::from_caps(caps).ok()?.to_video_info().ok();
    }
    gst_video::VideoInfo::from_caps(caps).ok()
}

/// A format by the name people know: GStreamer has longer ones for some.
pub(crate) fn name_of(caps: &gst::Caps) -> String {
    let name = gst_pbutils::pb_utils_get_codec_description(caps);
    match name.as_str() {
        "MPEG-1 Layer 2 (MP2)" => "MP2",
        "MPEG-1 Layer 3 (MP3)" => "MP3",
        "MPEG-2 AAC" | "MPEG-4 AAC" => "AAC",
        "AC-3 (ATSC A/52)" => "AC-3",
        "E-AC-3 (ATSC A/52B)" => "E-AC-3",
        "Dolby TrueHD" => "TrueHD",
        "Free Lossless Audio Codec (FLAC)" => "FLAC",
        "Apple Lossless Audio (ALAC)" => "ALAC",
        "Apple ProRes" => "ProRes",
        "ITU H.26n" => "H.263",
        // With the kind of samples in between.
        name if name.starts_with("Raw ") && name.ends_with(" audio") => "PCM",
        name if name.starts_with("MPEG-") => return name.replace(" Video", ""),
        name => match name.split_once('/') {
            // It has none: that is the caps' own.
            Some(("audio" | "video", name)) => return name.trim_start_matches("x-").to_uppercase(),
            // "ITU H.264" for some files, "H.264" for others.
            _ => name.strip_prefix("ITU ").unwrap_or(name),
        },
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_where_frames_are() {
        gst::init().unwrap();
        let on_card = |features: &[&str]| {
            !in_memory(&gst::CapsFeatures::new(features.iter().copied()))
        };
        assert!(!on_card(&["memory:SystemMemory"]));
        assert!(!on_card(&["meta:GstVideoOverlayComposition"]));
        assert!(on_card(&["memory:GLMemory"]));
        assert!(on_card(&["memory:DMABuf", "meta:GstVideoOverlayComposition"]));
        assert!(in_memory(&gst::CapsFeatures::new_any()));
    }

    #[test]
    fn names_formats_the_way_people_do() {
        gst::init().unwrap();
        let name = |caps: &str| name_of(&caps.parse().unwrap());
        assert_eq!(
            name("video/x-h264, stream-format=avc, alignment=au, profile=high"),
            "H.264 (High Profile)"
        );
        assert_eq!(name("video/x-av1"), "AV1");
        assert_eq!(name("audio/mpeg, mpegversion=4, stream-format=raw"), "AAC");
        assert_eq!(name("audio/mpeg, mpegversion=1, layer=3"), "MP3");
        assert_eq!(name("audio/x-flac"), "FLAC");
        assert_eq!(name("audio/x-dts"), "DTS");
        assert_eq!(name("audio/x-ac3"), "AC-3");
        assert_eq!(name("audio/x-raw, format=S16LE"), "PCM");
        assert_eq!(name("audio/x-mlp"), "MLP");
        assert_eq!(
            name("video/mpeg, mpegversion=2, systemstream=false, profile=main"),
            "MPEG-2 (Main Profile)"
        );
    }
}
