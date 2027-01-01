//! Films with several sounds: which of them is heard, and changing to another.

use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use tempfile::TempPath;

use super::{
    missing::film,
    tests::{pitch, run, with_clip},
    *,
};

const PICTURE: &str = "videotestsrc num-buffers=600 ! video/x-raw,width=160,height=90,framerate=30/1 \
     ! vp8enc deadline=1 keyframe-max-dist=60";

/// Twenty seconds of a tone, each in a format of its own.
fn tone(pitch: u32, format: &str) -> String {
    format!(
        "audiotestsrc freq={pitch} num-buffers=960 samplesperbuffer=1000 ! audio/x-raw,rate=48000 \
         ! audioconvert ! {format}"
    )
}

const PITCHES: [f64; 3] = [440.0, 660.0, 880.0];

fn film_with_tones() -> TempPath {
    let mono = tone(440, "flacenc");
    let surround = tone(660, "audio/x-raw,channels=6,channel-mask=(bitmask)0x3f ! flacenc");
    let stereo = tone(880, "audioresample ! audio/x-raw,channels=2,rate=44100 ! lamemp3enc");
    film(&[PICTURE, &mono, &surround, &stereo])
}

fn on(engine: &Engine) -> Vec<bool> {
    engine.sounds().iter().map(|sound| sound.on).collect()
}

#[test]
fn another_sound_is_heard_at_once_and_from_where_it_is() {
    let film = film_with_tones();
    with_clip(&film, 1.0, |rig| {
        let sounds = rig.engine.sounds();
        let told: Vec<_> = sounds.iter().map(|sound| (sound.codec.as_str(), sound.channels)).collect();
        assert_eq!(told, [("FLAC", Some(1)), ("FLAC", Some(6)), ("MP3", Some(2))]);
        assert!(sounds.iter().all(|sound| sound.playable));
        assert_eq!(on(&rig.engine), [true, false, false]);
        rig.engine.play();
        rig.listen().assert_at(1.0);
        for sound in [1, 2, 0] {
            let before = rig.engine.position();
            rig.engine.choose_sound(sound);
            rig.settle();
            let gone = rig.engine.position().nseconds().abs_diff(before.nseconds());
            assert!(gone < 150_000_000, "{gone}");
            let heard = rig.listen();
            assert!((heard.pitch - PITCHES[sound]).abs() < 3.0, "{sound}: {heard:?}");
            assert!((heard.speed - 1.0).abs() < 0.03, "{sound}: {heard:?}");
            assert!(on(&rig.engine)[sound]);
        }
    });
}

#[test]
fn of_sounds_chosen_in_a_row_the_last_is_heard() {
    let film = film_with_tones();
    with_clip(&film, 2.0, |rig| {
        // While it opens, while it plays, and back to the one that still plays.
        rig.engine.choose_sound(1);
        rig.engine.play();
        rig.settle();
        let heard = rig.listen();
        assert!((heard.pitch - 660.0).abs() < 3.0, "{heard:?}");
        for sound in [2, 0, 1, 2, 1] {
            rig.engine.choose_sound(sound);
            assert!(on(&rig.engine)[sound], "at once, for who looks");
        }
        rig.settle();
        let heard = rig.listen();
        assert!((heard.pitch - 660.0).abs() < 3.0, "{heard:?}");
        assert!((heard.speed - 2.0).abs() < 0.06, "{heard:?}");
        // Paused, it stays where it is, and goes on with the other.
        rig.engine.pause();
        rig.run_for(Duration::from_millis(100));
        let before = rig.engine.position();
        rig.engine.choose_sound(2);
        rig.settle();
        rig.run_for(Duration::from_millis(300));
        assert!(rig.engine.position().nseconds().abs_diff(before.nseconds()) < 150_000_000);
        rig.engine.play();
        let heard = rig.listen();
        assert!((heard.pitch - 880.0).abs() < 3.0, "{heard:?}");
    });
}

/// The app may choose one at any moment. While a film opens, GStreamer goes
/// through its streams again with each part that it puts in.
#[test]
fn a_sound_chosen_while_the_film_opens_is_heard() {
    let film = film_with_tones();
    let open = |chosen_with: usize| {
        let parts = Arc::new(AtomicUsize::new(0));
        let choose = |engine: &Engine| {
            let (choice, parts) = (engine.choice.clone(), parts.clone());
            let playbin: &gst::Bin = engine.playbin.downcast_ref().unwrap();
            playbin.connect_deep_element_added(move |_, whole, _| {
                let asks = whole.factory().is_some_and(|factory| factory.name() == "decodebin3");
                if asks && parts.fetch_add(1, Ordering::Relaxed) == chosen_with {
                    choice.set(1);
                }
            });
        };
        let (mut put_in, mut heard) = (0, 0.0);
        run(1, &film, 1.0, choose, |rig| {
            put_in = parts.load(Ordering::Relaxed);
            rig.engine.play();
            rig.settle();
            rig.run_for(Duration::from_millis(200));
            heard = pitch(&rig.hear(Duration::from_millis(400)));
        });
        (put_in, heard)
    };
    let (parts, heard) = open(usize::MAX);
    assert!(parts > 0 && (heard - 440.0).abs() < 5.0, "{parts} parts, {heard} Hz");
    for part in 0..parts {
        let (_, heard) = open(part);
        assert!((heard - 660.0).abs() < 5.0, "chosen with part {part} of {parts}: {heard} Hz");
    }
}

#[test]
fn a_sound_chosen_stays_when_the_decoder_changes() {
    let film = film_with_tones();
    with_clip(&film, 1.0, |rig| {
        rig.engine.choose_sound(2);
        // One there is not changes nothing.
        rig.engine.choose_sound(7);
        rig.engine.choose_sound(1);
        rig.engine.play();
        rig.settle();
        rig.engine.choose_decoder();
        rig.until("it opens again", || rig.engine.prepared.get());
        rig.settle();
        assert_eq!(on(&rig.engine), [false, true, false]);
        let heard = rig.listen();
        assert!((heard.pitch - 660.0).abs() < 3.0, "{heard:?}");
    });
}
