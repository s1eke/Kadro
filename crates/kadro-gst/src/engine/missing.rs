//! Films of which nothing here decodes the picture, the sound, or either.

use std::{
    path::PathBuf,
    sync::Once,
    time::{Duration, Instant},
};

use gst::glib;

use super::{tests::with_clip, *};

const PICTURE: &str = "videotestsrc num-buffers=150 ! video/x-raw,width=160,height=90 ! vp8enc deadline=1";
const SOUND: &str = "audiotestsrc num-buffers=250 ! audioconvert ! flacenc";
/// In formats that no other test has: here nothing knows them.
const LOST_PICTURE: &str = "videotestsrc num-buffers=150 ! video/x-raw,width=160,height=90 ! theoraenc";
const LOST_SOUND: &str = "audiotestsrc num-buffers=250 ! audioconvert ! vorbisenc";

/// A few seconds of a film with these streams.
pub(super) fn film(name: &str, streams: &[&str]) -> PathBuf {
    gst::init().unwrap();
    static FORGET: Once = Once::new();
    let path = std::env::temp_dir().join(format!("kadro-gst-{name}-{}.mkv", std::process::id()));
    let streams = streams.iter().map(|stream| format!("{stream} ! queue ! mux. "));
    let pipeline = gst::parse::launch(&format!(
        "matroskamux name=mux ! filesink location={} {}",
        path.display(),
        streams.collect::<String>()
    ))
    .unwrap();
    pipeline.set_state(gst::State::Playing).unwrap();
    let done = pipeline.bus().unwrap().timed_pop_filtered(
        gst::ClockTime::from_seconds(60),
        &[gst::MessageType::Eos, gst::MessageType::Error],
    );
    pipeline.set_state(gst::State::Null).unwrap();
    assert_eq!(done.expect("the film is made in time").type_(), gst::MessageType::Eos);
    FORGET.call_once(|| {
        let decoders = gst::ElementFactory::factories_with_type(
            gst::ElementFactoryType::DECODER,
            gst::Rank::MARGINAL,
        );
        for format in ["video/x-theora", "audio/x-vorbis"] {
            let format = gst::Caps::new_empty_simple(format);
            for decoder in decoders.iter().filter(|decoder| decoder.can_sink_any_caps(&format)) {
                decoder.set_rank(gst::Rank::NONE);
            }
        }
    });
    path
}

#[test]
fn a_film_without_its_picture_is_heard() {
    let film = film("unseen", &[LOST_PICTURE, SOUND]);
    with_clip(&film, 1.0, |rig| {
        let prepared = rig.events.borrow()[0].clone();
        assert!(prepared.contains("has_audio: true, has_video: false"), "{prepared}");
        rig.engine.play();
        rig.run_for(Duration::from_millis(600));
        assert!(rig.engine.position() > gst::ClockTime::from_mseconds(300));
        let facts = rig.engine.facts();
        assert_eq!((facts.unseen.as_deref(), facts.unheard), (Some("Theora"), None));
        assert_eq!((facts.video, facts.audio.unwrap().codec), (None, "FLAC".to_owned()));
    });
    std::fs::remove_file(film).unwrap();
}

#[test]
fn a_film_without_its_sound_is_seen() {
    let film = film("unheard", &[PICTURE, LOST_SOUND]);
    with_clip(&film, 1.0, |rig| {
        let facts = rig.engine.facts();
        assert_eq!((facts.unseen, facts.unheard.as_deref()), (None, Some("Vorbis")));
        assert_eq!((facts.video.unwrap().codec, facts.audio), ("VP8".to_owned(), None));
    });
    std::fs::remove_file(film).unwrap();
}

#[test]
fn the_first_sound_that_can_be_heard_is() {
    let film = film("sounds", &[PICTURE, LOST_SOUND, LOST_SOUND, SOUND, SOUND]);
    with_clip(&film, 1.0, |rig| {
        let facts = rig.engine.facts();
        assert_eq!((facts.unseen, facts.unheard), (None, None));
        assert_eq!(facts.audio.unwrap().codec, "FLAC");
        assert_eq!(rig.engine.streams.borrow().len(), 2);
        rig.engine.play();
        rig.run_for(Duration::from_millis(300));
        rig.engine.seek(gst::ClockTime::from_seconds(2));
        rig.settle();
        assert_eq!(rig.engine.facts().audio.unwrap().codec, "FLAC");
    });
    std::fs::remove_file(film).unwrap();
}

#[test]
fn a_film_with_neither_fails_and_says_why() {
    let film = film("neither", &[LOST_PICTURE, LOST_SOUND]);
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            let uri = glib::filename_to_uri(&film, None).unwrap();
            let failed = Rc::new(Cell::new(0));
            let counted = failed.clone();
            let sink = || gst::ElementFactory::make("fakesink").build().unwrap();
            let engine = Engine::open(&uri, &sink(), Some(&sink()), 1.0, move |event| {
                if matches!(event, Event::Failed(_)) {
                    counted.set(counted.get() + 1);
                }
            })
            .unwrap();
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(10) && failed.get() == 0 {
                context.iteration(false);
            }
            while context.iteration(false) {}
            assert_eq!(failed.get(), 1);
            let facts = engine.facts();
            assert_eq!(facts.unseen.as_deref(), Some("Theora"));
            assert_eq!(facts.unheard.as_deref(), Some("Vorbis"));
        })
        .unwrap();
    std::fs::remove_file(film).unwrap();
}
