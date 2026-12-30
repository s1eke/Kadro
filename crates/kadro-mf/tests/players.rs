//! Plays films the way NSH does. One has five sounds, and four of them Windows cannot
//! play by itself, or plays badly.
#![cfg(windows)]

use std::{
    path::Path,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::{Duration, Instant},
};

use kadro_mf::{Film, choose_sound, decode_sounds, film, on_card, watch};
use windows::{
    Win32::{
        Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        Media::MediaFoundation::{
            CLSID_MFMediaEngineClassFactory, IMFMediaEngine, IMFMediaEngineClassFactory, IMFMediaEngineNotify,
            IMFMediaEngineNotify_Impl, MF_MEDIA_ENGINE_CALLBACK, MF_MEDIA_ENGINE_EVENT,
            MF_MEDIA_ENGINE_EVENT_CANPLAY, MF_MEDIA_ENGINE_EVENT_ENDED, MF_MEDIA_ENGINE_EVENT_ERROR,
            MF_MEDIA_ENGINE_EVENT_STREAMRENDERINGERROR,
            MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
            MF_SOURCE_READER_ALL_STREAMS, MFAudioFormat_Float, MFCreateAttributes, MFCreateMediaType,
            MFCreateSourceReaderFromURL, MFMediaType_Audio,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Ole::OleInitialize,
        },
        UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW},
    },
    core::{BSTR, HSTRING, Result, implement},
};

#[implement(IMFMediaEngineNotify)]
struct Notify(Sender<MF_MEDIA_ENGINE_EVENT>);

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _: usize, _: u32) -> Result<()> {
        let _ = self.0.send(MF_MEDIA_ENGINE_EVENT(event as i32));
        Ok(())
    }
}

fn address(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/films").join(name);
    format!("file:///{}", path.display()).replace('\\', "/")
}

fn player() -> (IMFMediaEngine, Receiver<MF_MEDIA_ENGINE_EVENT>) {
    let (events, heard) = channel();
    let mut attributes = None;
    unsafe {
        MFCreateAttributes(&mut attributes, 2).unwrap();
        let attributes = attributes.unwrap();
        let notify = IMFMediaEngineNotify::from(Notify(events));
        attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify).unwrap();
        let format = DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32;
        attributes.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, format).unwrap();
        let factory: IMFMediaEngineClassFactory =
            CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        (factory.CreateInstance(0, &attributes).unwrap(), heard)
    }
}

/// Waits for an event as the thread of an interface does. It has messages to see to, and
/// it keeps asking for pictures: until it does, the player's clock stands still.
fn wait_for(
    player: &IMFMediaEngine,
    heard: &Receiver<MF_MEDIA_ENGINE_EVENT>,
    wanted: impl Fn(MF_MEDIA_ENGINE_EVENT) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        for event in heard.try_iter() {
            assert_ne!(event, MF_MEDIA_ENGINE_EVENT_ERROR, "it does not play");
            assert_ne!(event, MF_MEDIA_ENGINE_EVENT_STREAMRENDERINGERROR, "a part of it does not play");
            if wanted(event) {
                return;
            }
        }
        assert!(Instant::now() < end, "it never came");
        let mut message = MSG::default();
        unsafe {
            let _ = player.OnVideoStreamTick();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_film_lets_its_sound_be_chosen() {
    unsafe { OleInitialize(None).unwrap() };
    watch().unwrap();
    watch().unwrap();
    decode_sounds().unwrap();
    let src = address("sounds.mkv");
    assert_eq!(film(&src), None);

    let (player, heard) = player();
    unsafe { player.SetSource(&BSTR::from(&src)).unwrap() };
    wait_for(&player, &heard, |event| event == MF_MEDIA_ENGINE_EVENT_CANPLAY);
    let Film { picture, sounds } = film(&src).unwrap();
    let picture = picture.unwrap();
    assert_eq!((picture.codec.as_str(), picture.width, picture.height), ("H.264", 96, 54));
    assert_eq!((picture.frame_rate, picture.transfer), (None, None));
    // This player was given no graphics card.
    assert!(!on_card(&src, 8));
    let told: Vec<_> = sounds.iter().map(|one| (one.codec.as_str(), one.channels, one.sample_rate)).collect();
    let told_of = [("AC-3", 6, 48_000), ("FLAC", 6, 8000), ("PCM", 2, 8000), ("Vorbis", 6, 48_000), ("AAC", 2, 8000)];
    assert_eq!(told, told_of.map(|(codec, channels, rate)| (codec, Some(channels), Some(rate))));
    let languages: Vec<_> = sounds.iter().map(|one| one.language.as_deref()).collect();
    assert_eq!(languages, [Some("en"), Some("ja"), None, Some("fr"), Some("zh")]);
    assert_eq!((sounds[0].title.as_deref(), sounds[4].title.as_deref()), (Some("Surround"), Some("旁白")));
    assert!(sounds.iter().all(|one| one.playable));
    assert_eq!(on(&src), [0]);

    unsafe { player.Play().unwrap() };
    for number in [1, 2, 3, 4, 0] {
        assert!(choose_sound(&src, number));
        assert_eq!(on(&src), [number]);
        // It goes on with that one.
        let there = unsafe { player.GetCurrentTime() } + 0.1;
        wait_for(&player, &heard, |_| unsafe { player.GetCurrentTime() } > there);
    }
    assert!(!choose_sound(&src, 5));
    wait_for(&player, &heard, |event| event == MF_MEDIA_ENGINE_EVENT_ENDED);

    unsafe { player.Shutdown().unwrap() };
    assert_eq!(film(&src), None);
    assert!(!choose_sound(&src, 0));
}

/// The numbers of the sounds that play.
fn on(src: &str) -> Vec<usize> {
    let sounds = film(src).unwrap().sounds;
    sounds.iter().enumerate().filter(|(_, sound)| sound.on).map(|(number, _)| number).collect()
}

/// What Windows' own decoder does well goes through ours.
#[test]
fn a_usual_film_still_plays() {
    unsafe { OleInitialize(None).unwrap() };
    watch().unwrap();
    decode_sounds().unwrap();
    let src = address("usual.mp4");
    let (player, heard) = player();
    unsafe {
        player.SetSource(&BSTR::from(&src)).unwrap();
        player.Play().unwrap();
    }
    wait_for(&player, &heard, |event| event == MF_MEDIA_ENGINE_EVENT_ENDED);
    let Film { picture, sounds } = film(&src).unwrap();
    assert_eq!((picture.unwrap().codec.as_str(), sounds[0].codec.as_str()), ("H.264", "AAC"));
    assert_eq!(on(&src), [0]);
    unsafe { player.Shutdown().unwrap() };
}

/// A film that does not play is one that nothing is known of.
#[test]
fn a_film_that_fails_has_nothing() {
    unsafe { OleInitialize(None).unwrap() };
    watch().unwrap();
    let src = address("make.sh");
    let (player, heard) = player();
    unsafe { player.SetSource(&BSTR::from(&src)).unwrap() };
    let error = heard.recv_timeout(Duration::from_secs(20));
    let mut error = error.into_iter().chain(heard.iter());
    assert!(error.any(|event| event == MF_MEDIA_ENGINE_EVENT_ERROR));
    assert_eq!(film(&src), None);
    unsafe { player.Shutdown().unwrap() };
}

/// What takes sounds out of films without playing them has the decoders too.
#[test]
fn every_sound_is_decoded() {
    decode_sounds().unwrap();
    let reader = unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(address("sounds.mkv")), None) }.unwrap();
    let mut decoded = 0;
    for stream in 0..6 {
        let sounds: Result<u64> = (|| unsafe {
            if reader.GetNativeMediaType(stream, 0)?.GetMajorType()? != MFMediaType_Audio {
                return Ok(0);
            }
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(stream, true)?;
            let floats = MFCreateMediaType()?;
            floats.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            floats.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
            reader.SetCurrentMediaType(stream, None, &floats)?;
            let mut sample = None;
            let mut flags = 0;
            for _ in 0..10 {
                reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
                if let Some(sample) = &sample {
                    return Ok(sample.GetTotalLength()? as u64);
                }
            }
            Ok(0)
        })();
        let length = sounds.unwrap_or_else(|error| panic!("sound {stream}: {error}"));
        decoded += u32::from(length > 0);
    }
    assert_eq!(decoded, 5);
}
