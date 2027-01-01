//! Runs real pipelines on media GStreamer makes for the test: what comes out
//! of the speakers is captured and measured.

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use gst::glib;

use super::*;

const SAMPLE_RATE: usize = 48_000;
/// Concert pitch, as the test clip plays it.
const TONE: f64 = 440.0;

/// A 20 s clip of a 440 Hz tone over a test picture.
fn clip() -> &'static Path {
    clip_of(160)
}

/// The clip with a picture this wide. It is made once, and kept for later runs.
pub(super) fn clip_of(width: u32) -> &'static Path {
    gst::init().unwrap();
    static CLIPS: Mutex<BTreeMap<u32, &'static Path>> = Mutex::new(BTreeMap::new());
    let mut clips = CLIPS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    clips.entry(width).or_insert_with(|| {
        let folder = std::env::temp_dir().join("kadro-gst-clips");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(format!("tone-{width}.mkv"));
        if !path.exists() {
            // Whole or not at all: another run may look for it meanwhile.
            let unfinished = folder.join(format!("{width}-{}.part", std::process::id()));
            make_clip(&unfinished, width);
            std::fs::rename(&unfinished, &path).unwrap();
        }
        Box::leak(path.into_boxed_path())
    })
}

fn make_clip(path: &Path, width: u32) {
    let pipeline = gst::parse::launch(&format!(
        "matroskamux name=mux ! filesink location={} \
         videotestsrc num-buffers=500 ! video/x-raw,width={width},height=90,framerate=25/1 \
           ! vp8enc deadline=1 keyframe-max-dist=50 ! queue ! mux. \
         audiotestsrc freq={TONE} num-buffers=960 samplesperbuffer=1000 \
           ! audio/x-raw,rate={SAMPLE_RATE} ! audioconvert ! flacenc ! queue ! mux.",
        path.display()
    ))
    .unwrap();
    pipeline.set_state(gst::State::Playing).unwrap();
    let done = pipeline.bus().unwrap().timed_pop_filtered(
        gst::ClockTime::from_seconds(60),
        &[gst::MessageType::Eos, gst::MessageType::Error],
    );
    pipeline.set_state(gst::State::Null).unwrap();
    let done = done.expect("the clip is made in time");
    assert_eq!(done.type_(), gst::MessageType::Eos, "{done:?}");
}

/// A stream under test: its engine, what it reported and what it played.
pub(super) struct Rig {
    pub(super) engine: Rc<Engine>,
    pub(super) events: Rc<RefCell<Vec<String>>>,
    sound: Arc<Mutex<Vec<f32>>>,
    context: glib::MainContext,
}

/// Runs `body` with a stream of the clip, on a main loop of its own.
fn with_rig(rate: f64, body: impl FnOnce(&Rig)) {
    with_clip(clip(), rate, body);
}

/// The same with another clip.
pub(super) fn with_clip(clip: &Path, rate: f64, body: impl FnOnce(&Rig)) {
    with_speakers(1, clip, rate, body);
}

/// The same, heard by so many speakers.
pub(super) fn with_speakers(count: i32, clip: &Path, rate: f64, body: impl FnOnce(&Rig)) {
    run(count, clip, rate, |_| {}, body);
}

/// The same with a pipeline that `before` had in hand while it was still down.
pub(super) fn with_pipeline(clip: &Path, before: impl FnOnce(&gst::Bin), body: impl FnOnce(&Rig)) {
    run(1, clip, 1.0, |engine| before(engine.playbin.downcast_ref().unwrap()), body);
}

pub(super) fn run(count: i32, clip: &Path, rate: f64, before: impl FnOnce(&Engine), body: impl FnOnce(&Rig)) {
    let context = glib::MainContext::new();
    let inner = context.clone();
    context
        .with_thread_default(|| {
            let uri = glib::filename_to_uri(clip, None).unwrap();
            let sound = Arc::new(Mutex::new(Vec::new()));
            let events = Rc::new(RefCell::new(Vec::new()));
            let video = gst::ElementFactory::make("fakesink").property("sync", true).build().unwrap();
            let audio = recorder(sound.clone(), count);
            let heard = events.clone();
            let engine = Engine::build(&uri, &video, Some(audio.upcast_ref()), rate, move |event| {
                heard.borrow_mut().push(format!("{event:?}"));
            })
            .unwrap();
            before(&engine);
            engine.playbin.set_state(gst::State::Paused).unwrap();
            let rig = Rig { engine, events, sound, context: inner };
            rig.until("prepared", || rig.engine.prepared.get());
            body(&rig);
        })
        .unwrap();
}

/// A sink that plays in real time, as a sound card does, and keeps the sound.
fn recorder(sound: Arc<Mutex<Vec<f32>>>, channels: i32) -> gst_app::AppSink {
    let caps = gst::Caps::builder("audio/x-raw")
        .field("format", "F32LE")
        .field("channels", channels)
        .field("rate", SAMPLE_RATE as i32)
        .build();
    let sink = gst_app::AppSink::builder().caps(&caps).sync(true).build();
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |sink| {
                let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                let buffer = sample.buffer().ok_or(gst::FlowError::Error)?;
                let data = buffer.map_readable().map_err(|_| gst::FlowError::Error)?;
                let (samples, _) = data.as_chunks();
                let samples = samples.iter().map(|b| f32::from_le_bytes(*b));
                sound.lock().unwrap().extend(samples);
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );
    sink
}

impl Rig {
    /// Runs the main loop until `done`.
    pub(super) fn until(&self, what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(20), "waiting: {what}");
            self.context.iteration(false);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub(super) fn run_for(&self, time: Duration) {
        let end = Instant::now() + time;
        self.until("time to pass", || Instant::now() >= end);
    }

    pub(super) fn settle(&self) {
        self.until("the seek", || self.engine.seeking.get().is_none());
    }

    /// What comes out of the speakers from now on, for a while.
    pub(super) fn hear(&self, time: Duration) -> Vec<f32> {
        self.sound.lock().unwrap().clear();
        self.run_for(time);
        self.sound.lock().unwrap().clone()
    }

    /// Plays on for a while: the speed playback had, the pitch heard, and how
    /// much sound came out per second.
    pub(super) fn listen(&self) -> Heard {
        self.run_for(Duration::from_millis(300));
        let (from, start) = (self.engine.position(), Instant::now());
        let sound = self.hear(Duration::from_millis(1500));
        let (to, wall) = (self.engine.position(), start.elapsed().as_secs_f64());
        Heard {
            speed: (to.nseconds() as f64 - from.nseconds() as f64) / 1e9 / wall,
            pitch: pitch(&sound),
            sound_per_second: sound.len() as f64 / SAMPLE_RATE as f64 / wall,
        }
    }
}

#[derive(Debug)]
pub(super) struct Heard {
    pub(super) speed: f64,
    pub(super) pitch: f64,
    sound_per_second: f64,
}

impl Heard {
    /// It played at `rate`, and sounded as it does at any speed.
    pub(super) fn assert_at(&self, rate: f64) {
        assert!(near(self.speed, rate, 0.03), "{rate}×: {self:?}");
        assert!(near(self.pitch, TONE, 0.01), "{rate}×: {self:?}");
        // As much sound as time: stretched, neither dropped nor piled up. It
        // comes in blocks, up to 0.2 s long at 0.5×, and the last one may fall
        // outside the time measured.
        assert!(near(self.sound_per_second, 1.0, 0.15), "{rate}×: {self:?}");
    }
}

/// The frequency of a tone, from where it crosses zero upwards.
pub(super) fn pitch(sound: &[f32]) -> f64 {
    let crossings: Vec<f64> = sound
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] <= 0.0 && w[1] > 0.0)
        .map(|(i, w)| i as f64 + f64::from(-w[0] / (w[1] - w[0])))
        .collect();
    match (crossings.first(), crossings.last()) {
        (Some(first), Some(last)) if last > first => {
            (crossings.len() - 1) as f64 * SAMPLE_RATE as f64 / (last - first)
        }
        _ => 0.0,
    }
}

fn near(value: f64, wanted: f64, tolerance: f64) -> bool {
    (value - wanted).abs() <= wanted * tolerance
}

#[test]
fn every_speed_keeps_the_pitch() {
    with_rig(1.0, |rig| {
        rig.engine.play();
        for rate in [0.5, 1.25, 2.0, 3.0] {
            rig.engine.seek(gst::ClockTime::from_seconds(2));
            rig.engine.set_rate(rate);
            rig.settle();
            rig.listen().assert_at(rate);
        }
    });
}

#[test]
fn a_speed_chosen_before_opening_holds_from_the_start() {
    with_rig(2.0, |rig| {
        rig.engine.play();
        rig.settle();
        rig.listen().assert_at(2.0);
    });
}

#[test]
fn a_speed_change_goes_on_from_where_it_is() {
    with_rig(1.0, |rig| {
        rig.engine.seek(gst::ClockTime::from_seconds(8));
        rig.settle();
        rig.engine.play();
        rig.run_for(Duration::from_millis(400));
        let before = rig.engine.position();
        rig.engine.set_rate(1.5);
        rig.settle();
        let after = rig.engine.position();
        let moved = after.nseconds().abs_diff(before.nseconds());
        assert!(moved < 150_000_000, "from {before} to {after}");
    });
}

#[test]
fn a_speed_chosen_while_paused_waits_for_play() {
    with_rig(1.0, |rig| {
        rig.engine.set_rate(2.0);
        assert!(rig.engine.seeking.get().is_none());
        rig.engine.play();
        rig.settle();
        rig.listen().assert_at(2.0);
    });
}

#[test]
fn one_sent_somewhere_as_it_opens_starts_there_at_its_speed() {
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            let uri = glib::filename_to_uri(clip(), None).unwrap();
            let sink = || gst::ElementFactory::make("fakesink").property("sync", true).build();
            let opened: Rc<RefCell<Weak<Engine>>> = Rc::default();
            let sent = opened.clone();
            let (video, audio) = (sink().unwrap(), sink().unwrap());
            let engine = Engine::open(&uri, &video, Some(&audio), 2.0, move |event| {
                // As an app does that goes on where it was left.
                if let (Event::Prepared { .. }, Some(engine)) = (event, sent.borrow().upgrade()) {
                    engine.seek(gst::ClockTime::from_seconds(8));
                }
            })
            .unwrap();
            opened.replace(Rc::downgrade(&engine));
            engine.play();
            let start = Instant::now();
            while !engine.prepared.get() || engine.seeking.get().is_some() {
                assert!(start.elapsed() < Duration::from_secs(20));
                context.iteration(false);
            }
            assert!(engine.position() >= gst::ClockTime::from_seconds(8));
            assert_eq!(engine.applied.get(), 2.0);
        })
        .unwrap();
}

#[test]
fn seeks_asked_for_meanwhile_leave_only_the_last() {
    with_rig(1.0, |rig| {
        for second in 1..=15 {
            rig.engine.seek(gst::ClockTime::from_seconds(second));
            // The position is the target at once: the seek bar never jumps back.
            assert_eq!(rig.engine.position(), gst::ClockTime::from_seconds(second), "at once");
        }
        rig.settle();
        assert_eq!(rig.engine.position(), gst::ClockTime::from_seconds(15));
        // One for the first and the last together.
        let seeked = |e: &&String| e.as_str() == "Seeked";
        assert_eq!(rig.events.borrow().iter().filter(seeked).count(), 1);
    });
}

#[test]
fn a_buffer_that_runs_empty_as_a_seek_ends_does_not_carry_the_film_on() {
    with_rig(1.0, |rig| {
        let bus = rig.engine.playbin.bus().unwrap();
        // As a queue that has let go of the first frame says it, at the worst
        // moment: the pipeline has what it waited for, and nobody was told.
        bus.set_sync_handler(|bus, message| {
            if let gst::MessageView::AsyncDone(_) = message.view() {
                bus.post(gst::message::Buffering::new(0)).unwrap();
                std::thread::sleep(Duration::from_millis(20));
            }
            gst::BusSyncReply::Pass
        });
        rig.engine.play();
        for second in [4, 12, 6] {
            // What it has played until now is not to be added.
            rig.run_for(Duration::from_millis(1500));
            rig.engine.seek(gst::ClockTime::from_seconds(second));
            rig.settle();
            rig.run_for(Duration::from_millis(100));
            bus.post(gst::message::Buffering::new(100)).unwrap();
            rig.run_for(Duration::from_millis(500));
            let gone = rig.engine.position().nseconds() as f64 / 1e9 - second as f64;
            assert!((0.3..0.6).contains(&gone), "{gone:.2} s past {second} s");
        }
        rig.listen().assert_at(1.0);
    });
}

#[test]
fn the_end_is_reported_and_play_starts_over() {
    with_rig(1.0, |rig| {
        rig.engine.seek(gst::ClockTime::from_mseconds(19_500));
        rig.settle();
        rig.engine.play();
        rig.until("the end", || rig.engine.ended.get());
        assert!(rig.events.borrow().contains(&"Ended".to_owned()));
        rig.engine.play();
        rig.settle();
        rig.run_for(Duration::from_millis(300));
        assert!(rig.engine.position() < gst::ClockTime::from_seconds(2));
    });
}

#[test]
fn what_cannot_be_opened_fails_once() {
    gst::init().unwrap();
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            let failures = Rc::new(Cell::new(0));
            let counted = failures.clone();
            let video = gst::ElementFactory::make("fakesink").build().unwrap();
            let audio = gst::ElementFactory::make("fakesink").build().unwrap();
            let uri = "file:///nowhere/at-all.mkv";
            let engine = Engine::open(uri, &video, Some(&audio), 1.0, move |event| {
                if matches!(event, Event::Failed(_)) {
                    counted.set(counted.get() + 1);
                }
            })
            .unwrap();
            let start = Instant::now();
            while failures.get() == 0 && start.elapsed() < Duration::from_secs(10) {
                context.iteration(false);
            }
            engine.play();
            for _ in 0..50 {
                context.iteration(false);
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(failures.get(), 1);
        })
        .unwrap();
}

#[test]
fn rates_are_kept_in_range() {
    assert_eq!(clamp_rate(1.75), 1.75);
    assert_eq!(clamp_rate(0.0), MIN_RATE);
    assert_eq!(clamp_rate(-1.0), MIN_RATE);
    assert_eq!(clamp_rate(99.0), MAX_RATE);
    assert_eq!(clamp_rate(f64::NAN), 1.0);
}
