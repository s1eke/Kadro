//! The backend behind GTK's own API, as NSH's `Video` uses it. Needs a
//! display: `xvfb-run -a cargo test -p kadro-gst`. Without one it is skipped.
//!
//! GTK stays on the thread it was initialised on, so this is one test.

#![cfg(target_os = "linux")]

mod films;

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

/// How bright the picture of `stream` is as `window` draws it, from 0 to 255.
fn brightness(stream: &gtk::MediaFile, window: &gtk::Window) -> u8 {
    let snapshot = gtk::Snapshot::new();
    stream.snapshot(&snapshot, 32.0, 18.0);
    let drawn = snapshot.to_node().expect("there is a picture");
    let drawn = window.renderer().unwrap().render_texture(drawn, None);
    let mut points = vec![0; 4 * 32 * 18];
    drawn.download(&mut points, 4 * 32);
    // Blue, green and red of a grey are the same.
    points[4 * (9 * 32 + 16)]
}

/// A recording of a screen on which little happens: whoever goes to a moment
/// in between sees what was on the screen then.
fn a_film_that_rests_shows_what_belongs_there(folder: &Path) {
    let path = folder.join("slides.mkv");
    let slides = [(0, 40), (1, 130), (9, 220), (10, 220), (11, 220), (12, 220)];
    films::make(&path, &slides, "vp8enc deadline=1 ! matroskamux");
    let [first, second, third] = [28, 133, 237];
    let source = path.to_str().unwrap();
    kadro_gst::set_rate(source, 4.0);
    let stream = gtk::MediaFile::for_filename(source);
    let window = gtk::Window::builder().child(&gtk::Picture::for_paintable(&stream)).build();
    window.present();
    stream.play();
    stream.pause();
    let shows = |grey: u8| {
        stream.intrinsic_width() > 0 && brightness(&stream, &window).abs_diff(grey) < 12
    };
    until("the first slide", || stream.is_prepared() && shows(first));
    for time in [5_000_000, 8_000_000, 500_000, 2_000_000] {
        stream.seek(time);
        until("the seek", || !stream.is_seeking());
        assert!((stream.timestamp() - time).abs() < 50_000, "{}", stream.timestamp());
        // GTK takes a picture over a moment after it came.
        run_for(Duration::from_millis(100));
        let slide = if time < 1_000_000 { first } else { second };
        assert!(shows(slide), "at {time}: {}", brightness(&stream, &window));
    }
    stream.play();
    until("the time before the next slide", || stream.timestamp() > 8_000_000);
    assert!(shows(second), "{} is early", brightness(&stream, &window));
    until("the next slide", || shows(third));
    // GTK is told the time every now and then only, and four times as much of
    // it passes.
    assert!((8_500_000..10_000_000).contains(&stream.timestamp()), "{}", stream.timestamp());
    window.destroy();
    drop(stream);
    kadro_gst::release(source);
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

    let folder = tempfile::tempdir().unwrap();
    let clip = folder.path().join("a film ü.webm");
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

    a_film_that_rests_shows_what_belongs_there(folder.path());

    // A file that is not there is an error, not a hang.
    let missing = gtk::MediaFile::for_filename("/nowhere/at-all.mp4");
    until("the error", || missing.error().is_some());
}
