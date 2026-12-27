//! Films with little in them: a picture every second or two and no sound, as
//! cameras that watch a door record them. From a server the pipeline's buffer
//! runs empty with every picture it shows.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use gst::glib;
use kadro_origin::{Conditions, Files, Origin};

use super::*;

/// A minute of film with a picture every `seconds`.
fn make_clip(path: &Path, seconds: u32) {
    let pipeline = gst::parse::launch(&format!(
        "videotestsrc num-buffers={} ! video/x-raw,width=160,height=90,framerate=1/{seconds} \
           ! vp8enc deadline=1 keyframe-max-dist=4 ! matroskamux ! filesink location={}",
        60 / seconds,
        path.display()
    ))
    .unwrap();
    pipeline.set_state(gst::State::Playing).unwrap();
    let done = pipeline.bus().unwrap().timed_pop_filtered(
        gst::ClockTime::from_seconds(60),
        &[gst::MessageType::Eos, gst::MessageType::Error],
    );
    pipeline.set_state(gst::State::Null).unwrap();
    assert_eq!(done.expect("the clip is made in time").type_(), gst::MessageType::Eos);
}

#[test]
fn a_picture_a_second_plays_in_time() {
    gst::init().unwrap();
    let folder = std::env::temp_dir().join(format!("kadro-gst-sparse-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    for seconds in [1, 2] {
        make_clip(&folder.join(format!("{seconds}.mkv")), seconds);
    }
    let files = Files::Folder(folder.clone());
    let origin = runtime.block_on(Origin::start(files, Conditions::default()));
    for (seconds, rate) in [(1, 1.0), (2, 1.0), (1, 3.0)] {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let video = gst::ElementFactory::make("fakesink").property("sync", true);
                let video = video.build().unwrap();
                let url = origin.url(&format!("/{seconds}.mkv"));
                let engine = Engine::open(&url, &video, None, rate, |_| {}).unwrap();
                let run = |wall: f64| {
                    let start = Instant::now();
                    while start.elapsed().as_secs_f64() < wall {
                        context.iteration(false);
                        std::thread::sleep(Duration::from_millis(1));
                    }
                };
                engine.play();
                run(1.0);
                for to in [0.0, 20.0, 7.5] {
                    engine.seek(gst::ClockTime::from_seconds_f64(to));
                    run(0.5);
                    let time = || engine.position().nseconds() as f64 / 1e9;
                    let (from, start) = (time(), Instant::now());
                    run(3.0);
                    let speed = (time() - from) / start.elapsed().as_secs_f64();
                    println!("a picture in {seconds} s, from {to} s: {speed:.2}× of {rate}×");
                    assert!((speed / rate - 1.0).abs() < 0.1, "{speed} of {rate}");
                }
            })
            .unwrap();
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
