//! Films whose sounds do not say which speakers they are for, where every speaker has a
//! tone of its own: `kadro-aac` has them.

use std::{f64::consts::TAU, path::Path, time::Duration};

use super::tests::{Rig, with_speakers};

/// The tones on the left and on the right, of those there are in the films.
fn tones(rig: &Rig) -> [Vec<u32>; 2] {
    rig.run_for(Duration::from_millis(300));
    let sound = rig.hear(Duration::from_millis(500));
    // Of 48,000. GStreamer 1.24 lacks some at the beginning of LATM.
    assert!(sound.len() > 36_000, "{}", sound.len());
    [0, 1].map(|side| {
        let sound: Vec<_> = sound[side..].iter().step_by(2).map(|value| f64::from(*value)).collect();
        let loud = |hz: f64| {
            let turn = |at: usize| TAU * hz * at as f64 / 48_000.0;
            let part = |wave: fn(f64) -> f64| -> f64 {
                sound.iter().enumerate().map(|(at, value)| value * wave(turn(at))).sum()
            };
            2.0 * part(f64::sin).hypot(part(f64::cos)) / sound.len() as f64
        };
        [400, 500, 600, 1000, 1100].into_iter().filter(|hz| loud(f64::from(*hz)) > 0.01).collect()
    })
}

/// Plays one of the films, and goes elsewhere in it.
fn assert_heard(name: &str, left: &[u32], right: &[u32]) {
    let films = Path::new(env!("CARGO_MANIFEST_DIR")).join("../kadro-aac/tests/films");
    with_speakers(2, &films.join(name).canonicalize().unwrap(), 1.0, |rig| {
        rig.engine.play();
        assert_eq!(tones(rig), [left, right], "{name}");
        // Its first packet is far away from there.
        rig.engine.seek(gst::ClockTime::from_seconds(3));
        rig.settle();
        assert_eq!(tones(rig), [left, right], "{name}");
        let sounds: Vec<_> = rig.engine.sounds().iter().map(|sound| sound.channels).collect();
        assert_eq!(sounds.len(), 1);
        assert_eq!(rig.engine.facts().audio.unwrap().channels, if left.len() > 1 { 6 } else { 2 });
    });
}

#[test]
fn speakers_at_the_sides_are_heard() {
    gst::init().unwrap();
    for name in ["sides.mkv", "sides.ts", "latm.ts"] {
        assert_heard(name, &[400, 600, 1000], &[500, 600, 1100]);
    }
}

#[test]
fn two_languages_are_heard_one_on_each_side() {
    gst::init().unwrap();
    assert_heard("languages.ts", &[400], &[500]);
}
