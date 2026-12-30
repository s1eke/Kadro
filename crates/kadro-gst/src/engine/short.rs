//! Films so short that they are read to their end at once, see [`ends`].

use std::{io::Write, thread::sleep, time::Duration};

use tempfile::TempPath;

use super::{tests::with_pipeline, *};
use crate::still::Stills;

/// Three seconds of a picture and a sound that take a few packets, and a text.
fn film() -> TempPath {
    gst::init().unwrap();
    let mut text = tempfile::NamedTempFile::with_suffix(".srt").unwrap();
    text.write_all(b"1\n00:00:00,100 --> 00:00:01,000\nAhoj\n\n").unwrap();
    let path = tempfile::NamedTempFile::with_suffix(".mkv").unwrap().into_temp_path();
    let pipeline = gst::parse::launch(&format!(
        "matroskamux name=mux ! filesink location={} \
         videotestsrc num-buffers=6 ! video/x-raw,width=160,height=90,framerate=2/1 \
           ! vp8enc deadline=1 keyframe-max-dist=2 ! queue ! mux. \
         audiotestsrc num-buffers=144 samplesperbuffer=1000 ! audio/x-raw,rate=48000 ! audioconvert \
           ! flacenc streamable-subset=false blocksize=48000 ! queue ! mux. \
         filesrc location={} ! subparse ! queue ! mux.",
        path.display(),
        text.path().display()
    ))
    .unwrap();
    pipeline.set_state(gst::State::Playing).unwrap();
    let done = pipeline.bus().unwrap().timed_pop_filtered(
        gst::ClockTime::from_seconds(60),
        &[gst::MessageType::Eos, gst::MessageType::Error],
    );
    pipeline.set_state(gst::State::Null).unwrap();
    assert_eq!(done.expect("the film is made in time").type_(), gst::MessageType::Eos);
    path
}

/// Has the text of the film get there so much later than the rest, and spend some more
/// time where `decodebin3` lets it in.
fn hold_the_text_up(playbin: &gst::Bin, before: Duration, within: Duration) {
    let all = |name| playbin.iterate_all_by_element_factory_name(name).into_iter().flatten();
    for decoder in all("decodebin3") {
        decoder.connect_pad_added(move |_, pad| {
            pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
                if let Some(gst::EventView::StreamStart(event)) = info.event().map(|event| event.view())
                    && event.stream().is_some_and(|stream| stream.stream_type() == gst::StreamType::TEXT)
                {
                    sleep(before);
                }
                gst::PadProbeReturn::Ok
            });
        });
    }
    for queue in all("multiqueue") {
        queue.connect_pad_added(move |_, pad| {
            if pad.name() == "sink_2" {
                sleep(within);
            }
        });
    }
}

#[test]
fn a_short_film_has_its_length_and_goes_where_it_is_sent() {
    let film = film();
    let length = gst::ClockTime::from_seconds(3);
    for (before, within) in [(0, 0), (100, 0), (100, 300)] {
        let [before, within] = [before, within].map(Duration::from_millis);
        with_pipeline(
            &film,
            |playbin| hold_the_text_up(playbin, before, within),
            |rig| {
                let told = rig.events.borrow().join(", ");
                assert!(
                    told.contains("seekable: true, duration: 0:00:03.0"),
                    "{before:?}, {within:?}: {told}"
                );
                for to in [1, 2].map(gst::ClockTime::from_seconds) {
                    rig.engine.seek(to);
                    rig.settle();
                    assert_eq!((rig.engine.position(), rig.engine.duration()), (to, length));
                    // And so when it opens again.
                    rig.engine.choose_decoder();
                    rig.until("it to be open again", || rig.engine.prepared.get());
                    rig.settle();
                    assert_eq!((rig.engine.position(), rig.engine.duration()), (to, length));
                }
            },
        );
    }
}

#[test]
fn a_short_film_plays_to_its_end_more_than_once() {
    with_pipeline(
        &film(),
        |playbin| hold_the_text_up(playbin, Duration::from_millis(100), Duration::ZERO),
        |rig| {
            for _ in 0..2 {
                rig.engine.seek(gst::ClockTime::from_seconds(2));
                rig.engine.play();
                rig.settle();
                let at = rig.engine.position().seconds_f64();
                assert!((2.0..2.5).contains(&at), "at {at} s");
                rig.until("the end", || rig.engine.ended.get());
            }
        },
    );
}

#[test]
fn there_are_pictures_of_all_of_a_short_film() {
    let film = film();
    let uri = glib::filename_to_uri(&film, None).unwrap();
    for _ in 0..10 {
        let stills = Stills::open(&uri, Some(160)).unwrap();
        assert_eq!(stills.duration(), Some(3.0));
        assert_ne!(stills.at(0.0, true).unwrap(), stills.at(2.5, true).unwrap());
    }
}
