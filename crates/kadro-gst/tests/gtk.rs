//! The backend behind GTK's own API, as NSH's `Video` uses it. Needs a
//! display: `xvfb-run -a cargo test -p kadro-gst`. Without one it is skipped.
//!
//! GTK stays on the thread it was initialised on, so this is one test.

#![cfg(target_os = "linux")]

use std::{
    cell::RefCell,
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};

use gst::prelude::*;
use gtk::{gio, glib, prelude::*};

fn until(what: &str, done: impl Fn() -> bool) {
    let context = glib::MainContext::default();
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "waiting: {what}");
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn run_for(time: Duration) {
    let end = Instant::now() + time;
    until("time to pass", || Instant::now() >= end);
}

/// A picture without sound, so the test needs no sound card.
fn make_clip(path: &Path) {
    let pipeline = gst::parse::launch(&format!(
        "videotestsrc num-buffers=250 ! video/x-raw,width=320,height=180,framerate=25/1 \
           ! vp8enc deadline=1 keyframe-max-dist=25 ! matroskamux ! filesink location=\"{}\"",
        path.display()
    ))
    .unwrap();
    pipeline.set_state(gst::State::Playing).unwrap();
    let done = pipeline.bus().unwrap().timed_pop_filtered(
        gst::ClockTime::from_seconds(60),
        &[gst::MessageType::Eos, gst::MessageType::Error],
    );
    pipeline.set_state(gst::State::Null).unwrap();
    assert_eq!(done.unwrap().type_(), gst::MessageType::Eos);
}

#[test]
fn gtk_plays_through_the_backend() {
    // As NSH has it: under NVIDIA's driver GTK's Vulkan renderer is slow, and
    // may crash for want of memory.
    if Path::new("/proc/driver/nvidia/version").exists() {
        // SAFETY: this is the only test, and nothing else runs yet.
        unsafe { std::env::set_var("GSK_RENDERER", "ngl") };
    }
    if gtk::init().is_err() {
        eprintln!("skipped: no display");
        return;
    }
    kadro_gst::install().unwrap();
    kadro_gst::install().expect("installing twice does nothing");

    let clip = std::env::temp_dir().join(format!("kadro gtk ü {}.webm", std::process::id()));
    make_clip(&clip);
    let source = clip.to_str().unwrap();

    kadro_gst::set_rate(source, 2.0);
    let stream = gtk::MediaFile::for_file(&gio::File::for_path(source));
    assert_eq!(stream.type_().name(), "KadroMediaFile");
    assert_eq!(kadro_gst::open_streams(), 1);

    // As NSH shows it, and as it learns that the video loaded.
    let picture = gtk::Picture::for_paintable(&stream);
    let window = gtk::Window::builder().child(&picture).build();
    window.present();
    let sizes = Rc::new(RefCell::new(Vec::new()));
    let seen = sizes.clone();
    stream.connect_invalidate_size(move |stream| {
        seen.borrow_mut()
            .push((stream.intrinsic_width(), stream.intrinsic_height()));
    });
    stream.set_playing(true);
    until("the first frame", || {
        stream.is_prepared() && stream.intrinsic_width() > 0
    });
    assert!(stream.has_video() && stream.is_seekable());
    assert!(!stream.has_audio());
    assert!((stream.duration() - 10_000_000).abs() < 100_000);
    assert!(sizes.borrow().contains(&(320, 180)), "{sizes:?}");

    // 2×, set before it opened.
    run_for(Duration::from_millis(300));
    let (from, start) = (stream.timestamp(), Instant::now());
    run_for(Duration::from_millis(1000));
    let speed = (stream.timestamp() - from) as f64 / start.elapsed().as_micros() as f64;
    assert!((speed - 2.0).abs() < 0.15, "played at {speed}×");

    // What it is and how it plays; and the processor takes over from the
    // graphics card, where there is one, without the picture's going.
    let facts = kadro_gst::facts(source).unwrap();
    let video = facts.video.unwrap();
    assert_eq!((video.codec.as_str(), video.width, video.height), ("VP8", 320, 180));
    assert!(video.shown > 0 && !video.fell_back, "{video:?}");
    assert_eq!(facts.audio, None);
    let before = stream.timestamp();
    kadro_gst::set_hardware_decoding(false);
    assert_eq!(stream.intrinsic_width(), 320);
    until("the processor", || {
        let video = kadro_gst::facts(source).and_then(|facts| facts.video);
        video.is_some_and(|video| !video.hardware && video.shown > 0)
    });
    assert!(stream.timestamp() >= before && stream.error().is_none());
    kadro_gst::set_hardware_decoding(true);
    until("the decoder there was", || {
        let again = kadro_gst::facts(source).and_then(|facts| facts.video);
        again.is_some_and(|again| again.decoder == video.decoder && again.shown > 0)
    });

    // A seek ends, and says so to GTK.
    stream.pause();
    stream.seek(7_000_000);
    until("the seek", || !stream.is_seeking());
    assert!((stream.timestamp() - 7_000_000).abs() < 50_000);

    // The end; then playing on starts over.
    stream.set_playing(true);
    until("the end", || stream.is_ended());
    stream.set_playing(true);
    until("the start", || {
        !stream.is_ended() && stream.timestamp() < 2_000_000
    });

    // NSH keeps the stream object of a video it closed on some systems:
    // releasing the source still frees the decoder, and keeps the picture.
    stream.set_playing(false);
    let kept = stream.clone();
    drop(stream);
    kadro_gst::release(source);
    assert_eq!(kadro_gst::open_streams(), 0);
    assert_eq!(kept.intrinsic_width(), 320);

    // A file that is not there is an error, not a hang.
    let missing = gtk::MediaFile::for_filename("/nowhere/at-all.mp4");
    until("the error", || missing.error().is_some());

    let _ = std::fs::remove_file(&clip);
}
