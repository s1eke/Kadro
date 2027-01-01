//! The formats of pictures and sounds: what people call them, and which this device
//! has a decoder for.

use std::{
    collections::HashSet,
    ptr, slice,
    sync::{Mutex, PoisonError},
};

use windows::{
    Win32::{Media::MediaFoundation::*, System::Com::CoTaskMemFree},
    core::GUID,
};

use crate::{
    sound::{
        AC3_BY_NUMBER, ALAC_IN_MP4, DTS_BY_NUMBER, FLAC_IN_MP4, FLOATS_IN_MP4, MP2_IN_MP4, PCM_IN_MP4, TRUEHD,
    },
    start,
};

/// What a format is called by a number AVI has for it, or by four letters.
const fn numbered(number: u32) -> GUID {
    GUID { data1: number, ..MFVideoFormat_Base }
}
const fn lettered(letters: &[u8; 4]) -> GUID {
    numbered(u32::from_le_bytes(*letters))
}

/// The names are those `kadro-stream` has for what it reads in files.
const PICTURES: &[(&str, GUID)] = &[
    ("H.264", MFVideoFormat_H264),
    ("H.264", MFVideoFormat_H264_ES),
    ("H.265", MFVideoFormat_HEVC),
    ("H.265", MFVideoFormat_HEVC_ES),
    ("H.265", MFVideoFormat_H265),
    ("AV1", MFVideoFormat_AV1),
    ("VP8", MFVideoFormat_VP80),
    ("VP9", MFVideoFormat_VP90),
    ("MPEG-1", MFVideoFormat_MPG1),
    ("MPEG-2", MFVideoFormat_MPEG2),
    ("MPEG-4", MFVideoFormat_MP4V),
    ("MPEG-4", MFVideoFormat_MP4S),
    ("MPEG-4", MFVideoFormat_M4S2),
    ("Xvid", lettered(b"XVID")),
    ("DivX", lettered(b"DIVX")),
    ("DivX", lettered(b"DX50")),
    ("DivX", MFVideoFormat_MP43),
    ("H.263", MFVideoFormat_H263),
    ("WMV", MFVideoFormat_WMV1),
    ("WMV", MFVideoFormat_WMV2),
    ("WMV", MFVideoFormat_WMV3),
    ("VC-1", MFVideoFormat_WVC1),
    ("Theora", MFVideoFormat_Theora),
    ("Motion JPEG", MFVideoFormat_MJPG),
];

const SOUNDS: &[(&str, GUID)] = &[
    ("AAC", MFAudioFormat_AAC),
    ("AAC", MFAudioFormat_ADTS),
    ("AAC", numbered(0xff)),
    ("AC-3", MFAudioFormat_Dolby_AC3),
    ("AC-3", AC3_BY_NUMBER),
    ("E-AC-3", MFAudioFormat_Dolby_DDPlus),
    ("AC-4", MFAudioFormat_Dolby_AC4),
    ("DTS", MFAudioFormat_DTS_HD),
    ("DTS", MFAudioFormat_DTS_RAW),
    ("DTS", DTS_BY_NUMBER),
    ("DTS-HD", MFAudioFormat_DTS_HD),
    ("TrueHD", TRUEHD),
    ("Opus", MFAudioFormat_Opus),
    ("Vorbis", MFAudioFormat_Vorbis),
    ("FLAC", MFAudioFormat_FLAC),
    ("FLAC", FLAC_IN_MP4),
    ("ALAC", MFAudioFormat_ALAC),
    ("ALAC", ALAC_IN_MP4),
    ("MP3", MFAudioFormat_MP3),
    ("MP2", MFAudioFormat_MPEG),
    ("MP2", MP2_IN_MP4),
    ("PCM", MFAudioFormat_PCM),
    ("PCM", MFAudioFormat_Float),
    ("PCM", MFAudioFormat_LPCM),
    ("PCM", PCM_IN_MP4),
    ("PCM", FLOATS_IN_MP4),
    ("WMA", MFAudioFormat_WMAudioV8),
    ("WMA", MFAudioFormat_WMAudioV9),
    ("WMA", MFAudioFormat_WMAudio_Lossless),
    ("AMR", MFAudioFormat_AMR_NB),
    ("AMR", MFAudioFormat_AMR_WB),
];

/// What people call a format. One nobody knows goes by its letters, or its number.
pub fn name_of(format: GUID) -> String {
    let known = PICTURES.iter().chain(SOUNDS).find(|(_, one)| *one == format);
    if let Some((name, _)) = known {
        return (*name).to_owned();
    }
    let letters = format.data1.to_le_bytes();
    if letters.iter().all(u8::is_ascii_graphic) {
        letters.map(char::from).iter().collect()
    } else {
        format!("{:x}", format.data1)
    }
}

/// Whether something here decodes a format, by its name.
pub fn decodes(name: &str) -> bool {
    if start().is_err() {
        return false;
    }
    let has = |formats: &[(&str, GUID)], kind, category| {
        formats.iter().any(|(one, format)| *one == name && has_decoder(category, kind, *format))
    };
    has(PICTURES, MFMediaType_Video, MFT_CATEGORY_VIDEO_DECODER)
        || has(SOUNDS, MFMediaType_Audio, MFT_CATEGORY_AUDIO_DECODER)
}

/// Whether something here decodes a sound.
pub fn is_heard(format: GUID) -> bool {
    has_decoder(MFT_CATEGORY_AUDIO_DECODER, MFMediaType_Audio, format)
}

/// Looking for one takes a moment. What was found is remembered; what was not may be
/// installed while Kadro runs.
fn has_decoder(category: GUID, kind: GUID, format: GUID) -> bool {
    static FOUND: Mutex<Option<HashSet<GUID>>> = Mutex::new(None);
    let found = || FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    if found().as_ref().is_some_and(|found| found.contains(&format)) {
        return true;
    }
    let all =
        MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_LOCALMFT;
    let has = !decoders(category, Some((kind, format)), all).is_empty();
    if has {
        found().get_or_insert_default().insert(format);
    }
    has
}

/// Windows' own decoders for a format, the best one first.
pub fn theirs(category: GUID, kind: GUID, format: GUID) -> Vec<IMFActivate> {
    decoders(category, Some((kind, format)), MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER)
}

/// All formats that Windows' own decoders take.
pub fn taken(category: GUID) -> HashSet<GUID> {
    let all = decoders(category, None, MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER);
    let formats = |one: &IMFActivate| {
        // SAFETY: it is an array of such types, and these can be made of any bytes.
        let types = unsafe {
            let size = one.GetBlobSize(&MFT_INPUT_TYPES_Attributes).unwrap_or(0) as usize;
            let mut types =
                vec![MFT_REGISTER_TYPE_INFO::default(); size / size_of::<MFT_REGISTER_TYPE_INFO>()];
            let bytes = slice::from_raw_parts_mut(types.as_mut_ptr().cast(), size_of_val(types.as_slice()));
            one.GetBlob(&MFT_INPUT_TYPES_Attributes, bytes, None).map(|()| types)
        };
        types.unwrap_or_default().into_iter().map(|one| one.guidSubtype)
    };
    all.iter().flat_map(formats).collect()
}

/// Those for a format of some kind, or all.
pub fn decoders(category: GUID, format: Option<(GUID, GUID)>, flags: MFT_ENUM_FLAG) -> Vec<IMFActivate> {
    let wanted =
        format.map(|(kind, format)| MFT_REGISTER_TYPE_INFO { guidMajorType: kind, guidSubtype: format });
    let wanted = wanted.as_ref().map(ptr::from_ref);
    let (mut found, mut count) = (ptr::null_mut::<Option<IMFActivate>>(), 0);
    // SAFETY: it gives an array of so many. What is in it is ours, as is the array.
    unsafe {
        let listed = MFTEnumEx(category, flags, wanted, None, &mut found, &mut count);
        if listed.is_err() || found.is_null() {
            return Vec::new();
        }
        let all = (0..count as usize).filter_map(|at| found.add(at).read()).collect();
        CoTaskMemFree(Some(found.cast()));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_have_names() {
        assert_eq!(name_of(MFVideoFormat_HEVC), "H.265");
        assert_eq!(name_of(lettered(b"XVID")), "Xvid");
        assert_eq!(name_of(MFAudioFormat_Dolby_DDPlus), "E-AC-3");
        assert_eq!(name_of(lettered(b"WVP2")), "WVP2");
        assert_eq!(name_of(numbered(0x11)), "11");
    }

    #[test]
    fn knows_what_there_is_a_decoder_for() {
        crate::decode_sounds().unwrap();
        crate::decode_at_any_speed().unwrap();
        for name in ["H.264", "MPEG-4", "AAC", "AC-3", "DTS", "DTS-HD", "TrueHD", "PCM"] {
            assert!(decodes(name), "{name}");
        }
        for name in ["ProRes", "Dolby Vision", "WavPack"] {
            assert!(!decodes(name), "{name}");
        }
    }
}
