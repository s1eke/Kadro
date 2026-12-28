//! Films with subtitles inside. Kadro reads and draws those itself: the
//! pipeline is to leave them alone, and not to wait for the first of them.

use std::path::PathBuf;

use super::{tests::with_clip, *};
use crate::Stills;

/// Half a minute of a film whose first text is said after twelve seconds.
/// Until then it has an empty one, as `ffmpeg` writes them.
fn film(name: &str) -> PathBuf {
    gst::init().unwrap();
    let path = std::env::temp_dir().join(format!("kadro-gst-{name}-{}.mp4", std::process::id()));
    let sound = "audio/x-raw,rate=48000 ! audioconvert ! opusenc ! queue ! mux.";
    let pipeline = gst::parse::launch(&format!(
        "mp4mux name=mux ! filesink location={} \
         videotestsrc num-buffers=720 \
           ! video/x-raw,format=I420,width=160,height=90,framerate=24/1 \
           ! vp9enc deadline=1 cpu-used=8 keyframe-max-dist=48 ! vp9parse ! queue ! mux. \
         audiotestsrc num-buffers=1440 samplesperbuffer=1000 ! {sound} \
         audiotestsrc num-buffers=1440 samplesperbuffer=1000 freq=660 ! {sound} \
         appsrc name=texts format=time caps=text/x-raw,format=utf8 ! queue ! mux.subtitle_0",
        path.display(),
    ))
    .unwrap()
    .downcast::<gst::Pipeline>()
    .unwrap();
    let texts = pipeline.by_name("texts").and_downcast::<gst_app::AppSrc>().unwrap();
    for (text, from, to) in [("", 0, 12), ("Said late", 12, 24)] {
        let mut buffer = gst::Buffer::from_slice(text);
        let told = buffer.get_mut().unwrap();
        told.set_pts(gst::ClockTime::from_seconds(from));
        told.set_duration(gst::ClockTime::from_seconds(to - from));
        texts.push_buffer(buffer).unwrap();
    }
    texts.end_of_stream().unwrap();
    pipeline.set_state(gst::State::Playing).unwrap();
    let done = pipeline.bus().unwrap().timed_pop_filtered(
        gst::ClockTime::from_seconds(60),
        &[gst::MessageType::Eos, gst::MessageType::Error],
    );
    pipeline.set_state(gst::State::Null).unwrap();
    let done = done.expect("the film is made in time");
    assert_eq!(done.type_(), gst::MessageType::Eos, "{done:?}");
    path
}

#[test]
fn a_film_does_not_wait_for_its_texts() {
    let film = film("texts");
    // Whether GStreamer would is a matter of which of its threads is first.
    for _ in 0..12 {
        with_clip(&film, 1.0, |rig| {
            let all = rig.engine.all_streams();
            assert_eq!(all.len(), 4, "a picture, two sounds and a text");
            let playing = rig.engine.streams.borrow();
            let texts = playing.iter().filter(|stream| stream.stream_type() == gst::StreamType::TEXT);
            assert_eq!((playing.len(), texts.count()), (2, 0));
        });
    }
    std::fs::remove_file(film).unwrap();
}

#[test]
fn a_still_takes_nothing_but_the_picture() {
    let film = film("still-texts");
    let uri = glib::filename_to_uri(&film, None).unwrap();
    for _ in 0..12 {
        let stills = Stills::open(&uri, Some(160)).unwrap();
        assert!(stills.at(20.0, false).unwrap().len() > 500);
    }
    std::fs::remove_file(film).unwrap();
}
