//! What takes the sounds out of films without playing them has Kadro's decoders too.
#![cfg(windows)]

use std::{f64::consts::TAU, path::Path, ptr, slice};

use kadro_mf::decode_sounds;
use windows::{
    Win32::{
        Media::MediaFoundation::{
            IMFSourceReader, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READER_ALL_STREAMS,
            MF_SOURCE_READERF_ENDOFSTREAM, MFAudioFormat_Float, MFCreateMediaType,
            MFCreateSourceReaderFromURL, MFMediaType_Audio,
        },
        System::Com::StructuredStorage::PROPVARIANT,
    },
    core::{GUID, HSTRING, Result},
};

/// Opens a film of one of the crates.
fn open(film: &str) -> IMFSourceReader {
    decode_sounds().unwrap();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join(film);
    let address = format!("file:///{}", path.display()).replace('\\', "/");
    unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(address), None) }.unwrap()
}

/// Has a stream of it decoded, and no other. False if it has no sound.
fn choose(reader: &IMFSourceReader, stream: u32) -> Result<bool> {
    unsafe {
        if reader.GetNativeMediaType(stream, 0)?.GetMajorType()? != MFMediaType_Audio {
            return Ok(false);
        }
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(stream, true)?;
        let floats = MFCreateMediaType()?;
        floats.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        floats.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        reader.SetCurrentMediaType(stream, None, &floats)?;
    }
    Ok(true)
}

/// So many of its next samples or a few more, if there are as many.
fn samples(reader: &IMFSourceReader, stream: u32, count: usize) -> Result<Vec<f32>> {
    let mut samples = Vec::new();
    let mut flags = 0;
    while samples.len() < count && flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 == 0 {
        let mut sample = None;
        unsafe {
            reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if let Some(sample) = sample {
                let buffer = sample.ConvertToContiguousBuffer()?;
                let (mut bytes, mut length) = (ptr::null_mut(), 0);
                buffer.Lock(&mut bytes, None, Some(&mut length))?;
                samples.extend_from_slice(slice::from_raw_parts(bytes.cast::<f32>(), length as usize / 4));
                buffer.Unlock()?;
            }
        }
    }
    Ok(samples)
}

#[test]
fn every_sound_is_decoded() {
    let reader = open("kadro-mf/tests/films/sounds.mkv");
    let mut decoded = 0;
    for stream in 0..6 {
        let samples = choose(&reader, stream)
            .and_then(|sound| if sound { samples(&reader, stream, 100) } else { Ok(Vec::new()) });
        let samples = samples.unwrap_or_else(|error| panic!("sound {stream}: {error}"));
        decoded += u32::from(!samples.is_empty());
    }
    assert_eq!(decoded, 5);
}

/// Plays a film from each of these seconds on. Every channel has to have its tone, a tenth
/// as loud as can be, and no other.
fn channels_have_their_tones(film: &str, rate: usize, tones: &[u32], times: [f64; 2]) {
    let reader = open(film);
    let stream = (0..2).find(|stream| choose(&reader, *stream).unwrap()).unwrap();
    for time in times {
        let there = PROPVARIANT::from((time * 1e7) as i64);
        unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &there) }.unwrap();
        let wanted = rate * tones.len() * 2 / 3;
        let samples = samples(&reader, stream, wanted).unwrap();
        assert!(samples.len() >= wanted, "{film} has {} samples", samples.len());
        for (channel, own) in tones.iter().enumerate() {
            // The first tenth of a second may be silent.
            let sound = samples[channel..].iter().step_by(tones.len()).skip(rate / 10).take(rate / 2);
            let sound: Vec<_> = sound.map(|value| f64::from(*value)).collect();
            let loud = |hz: u32| {
                let turn = |at: usize| TAU * f64::from(hz) * at as f64 / rate as f64;
                let part = |wave: fn(f64) -> f64| -> f64 {
                    sound.iter().enumerate().map(|(at, value)| value * wave(turn(at))).sum()
                };
                2.0 * part(f64::sin).hypot(part(f64::cos)) / sound.len() as f64
            };
            for tone in tones {
                let (loud, wanted) = (loud(*tone), if tone == own { 0.1 } else { 0.0 });
                assert!((loud - wanted).abs() < 0.01, "{film} from {time}, {channel}, {tone} Hz: {loud}");
            }
        }
    }
}

/// AAC may list its speakers where other AAC has a number for them. Nothing comes of it
/// by Windows' own decoder.
#[test]
fn speakers_from_a_list_have_their_tones() {
    let sides = &[400, 500, 600, 60, 1000, 1100];
    // From the beginning, and from where the list is far away.
    let times = [0.0, 3.0];
    for name in ["sides.mkv", "sides.ts", "latm.ts", "longer.ts"] {
        channels_have_their_tones(&format!("kadro-aac/tests/films/{name}"), 48_000, sides, times);
    }
    channels_have_their_tones("kadro-aac/tests/films/languages.ts", 48_000, &[400, 500], times);
}

/// Windows has the speakers of ALAC in the wrong places, and no decoder for these others
/// where an MP4 has them.
#[test]
fn what_windows_does_not_know_has_its_tones() {
    let six = &[400, 500, 600, 60, 700, 800];
    channels_have_their_tones("kadro-mf/tests/films/alac.mkv", 8000, six, [0.0, 1.0]);
    channels_have_their_tones("kadro-mf/tests/films/mp2.mp4", 48_000, &[400, 500], [0.0, 1.0]);
    channels_have_their_tones("kadro-mf/tests/films/ipcm.mp4", 8000, &[400, 500], [0.0, 1.0]);
}
