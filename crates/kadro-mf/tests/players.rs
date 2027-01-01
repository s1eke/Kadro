//! Plays films the way NSH does. One has five sounds, and four of them Windows cannot
//! play by itself, or plays badly.
#![cfg(windows)]

use std::{
    path::Path,
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

use kadro_mf::{Film, choose_sound, decode_sounds, film, on_card, watch};
use kadro_viewer::engine::{self, player};
use windows::{
    Win32::Media::MediaFoundation::{
        IMFMediaEngine, MF_MEDIA_ENGINE_EVENT, MF_MEDIA_ENGINE_EVENT_CANPLAY, MF_MEDIA_ENGINE_EVENT_ENDED,
        MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_SEEKED,
        MF_MEDIA_ENGINE_EVENT_STREAMRENDERINGERROR,
    },
    core::BSTR,
};

/// The address of a film of one of the crates.
fn address(film: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join(film);
    format!("file:///{}", path.display()).replace('\\', "/")
}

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
        engine::turn(player);
    }
}

#[test]
fn a_film_lets_its_sound_be_chosen() {
    engine::begin();
    watch().unwrap();
    watch().unwrap();
    decode_sounds().unwrap();
    let src = address("kadro-mf/tests/films/sounds.mkv");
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
    let told_of =
        [("AC-3", 6, 48_000), ("FLAC", 6, 8000), ("PCM", 2, 8000), ("Vorbis", 6, 48_000), ("AAC", 2, 8000)];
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
    engine::begin();
    watch().unwrap();
    decode_sounds().unwrap();
    let src = address("kadro-mf/tests/films/usual.mp4");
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

/// Nor does Windows' decoder know any that list their speakers, and then the film is
/// silent.
#[test]
fn films_that_list_their_speakers_play() {
    engine::begin();
    watch().unwrap();
    decode_sounds().unwrap();
    // Only Matroska says beforehand how many channels there are.
    let films = [
        ("sides.mkv", Some(6)),
        ("sides.ts", None),
        ("latm.ts", None),
        ("longer.ts", None),
        ("languages.ts", None),
    ];
    for (name, channels) in films {
        let src = address(&format!("kadro-aac/tests/films/{name}"));
        let (player, heard) = player();
        unsafe { player.SetSource(&BSTR::from(&src)).unwrap() };
        wait_for(&player, &heard, |event| event == MF_MEDIA_ENGINE_EVENT_CANPLAY);
        unsafe {
            player.SetCurrentTime(4.0).unwrap();
            player.Play().unwrap();
        }
        wait_for(&player, &heard, |event| event == MF_MEDIA_ENGINE_EVENT_ENDED);
        let sound = &film(&src).unwrap().sounds[0];
        assert_eq!((sound.codec.as_str(), sound.channels), ("AAC", channels), "{name}");
        unsafe { player.Shutdown().unwrap() };
    }
}

/// NSH asks a paused player for pictures from the jump on, and shows each that comes. The first
/// one after it got there is the last. With one from the way, NSH looks just once more when it
/// hears that it got there.
#[test]
fn a_paused_film_shows_where_it_goes() {
    engine::begin();
    watch().unwrap();
    decode_sounds().unwrap();
    let (player, heard) = player();
    unsafe { player.SetSource(&BSTR::from(address("kadro-mf/tests/films/ipcm.mp4"))).unwrap() };
    wait_for(&player, &heard, |event| event == MF_MEDIA_ENGINE_EVENT_CANPLAY);
    for place in [1.25, 1.35, 0.55, 1.75, 1.75] {
        unsafe { player.SetCurrentTime(place).unwrap() };
        let end = Instant::now() + Duration::from_secs(5);
        let (mut shown, mut on_the_way) = (None, false);
        loop {
            assert!(Instant::now() < end, "the picture stays");
            let said = heard.try_iter().any(|event| event == MF_MEDIA_ENGINE_EVENT_SEEKED);
            let picture = engine::turn(&player);
            shown = picture.or(shown);
            let there = !unsafe { player.IsSeeking() }.as_bool();
            if there && (picture.is_some() || said && on_the_way) {
                break;
            }
            on_the_way |= picture.is_some();
        }
        let shown = shown.unwrap();
        assert!((shown - place).abs() < 0.11, "it shows {shown} at {place}");
    }
    unsafe { player.Shutdown().unwrap() };
}

/// A film that does not play is one that nothing is known of.
#[test]
fn a_film_that_fails_has_nothing() {
    engine::begin();
    watch().unwrap();
    let src = address("kadro-mf/tests/films/make.sh");
    let (player, heard) = player();
    unsafe { player.SetSource(&BSTR::from(&src)).unwrap() };
    let error = heard.recv_timeout(Duration::from_secs(20));
    let mut error = error.into_iter().chain(heard.iter());
    assert!(error.any(|event| event == MF_MEDIA_ENGINE_EVENT_ERROR));
    assert_eq!(film(&src), None);
    unsafe { player.Shutdown().unwrap() };
}
