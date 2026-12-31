//! How a remote film plays over a bad connection (`kadro-viewer`).

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use gst::glib;
use kadro_stream::Streams;
use kadro_viewer::{Core, Player, Run, compare, watch};
use tokio::runtime::Runtime;

use super::*;

struct Playback<'a> {
    engine: Rc<Engine>,
    seeked: Rc<Cell<bool>>,
    prepared: Rc<Cell<bool>>,
    /// The time of the last picture, in nanoseconds.
    shown: Arc<AtomicU64>,
    context: &'a glib::MainContext,
}

impl Player for Playback<'_> {
    fn turn(&self) {
        assert!(!self.engine.failed.get(), "the stream failed");
        self.context.iteration(false);
        std::thread::sleep(Duration::from_millis(2));
    }

    fn ready(&self) -> bool {
        self.prepared.get()
    }

    fn play(&self) {
        self.engine.play();
    }

    fn time(&self) -> f64 {
        self.shown.load(Ordering::Relaxed) as f64 / 1e9
    }

    fn duration(&self) -> f64 {
        self.engine.duration().nseconds() as f64 / 1e9
    }

    fn set_rate(&self, rate: f64) {
        self.engine.set_rate(rate);
    }

    fn seek(&self, time: f64) {
        self.seeked.set(false);
        self.engine.seek(gst::ClockTime::from_seconds_f64(time));
    }

    fn there(&self) -> bool {
        self.seeked.get()
    }
}

fn play(url: &str, core: Core) -> Run {
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            let sink = || {
                gst::ElementFactory::make("fakesink")
                    .property("sync", true)
                    .property("signal-handoffs", true)
                    .build()
                    .unwrap()
            };
            let (video, audio) = (sink(), sink());
            let shown = Arc::new(AtomicU64::new(0));
            let show = shown.clone();
            video.connect("handoff", false, move |told| {
                let (buffer, pad): (gst::Buffer, gst::Pad) = (told[1].get().unwrap(), told[2].get().unwrap());
                let segment = pad.sticky_event::<gst::event::Segment>(0)?;
                let segment = segment.segment().downcast_ref::<gst::ClockTime>()?;
                let time = segment.to_stream_time(buffer.pts()?)?;
                show.store(time.nseconds(), Ordering::Relaxed);
                None
            });
            let prepared = Rc::new(Cell::new(false));
            let seeked = Rc::new(Cell::new(false));
            let (tell_prepared, tell_seeked) = (prepared.clone(), seeked.clone());
            let engine = Engine::open(url, &video, Some(&audio), 1.0, move |event| match event {
                Event::Prepared { .. } => tell_prepared.set(true),
                Event::Seeked => tell_seeked.set(true),
                other => panic!("{other:?}"),
            })
            .unwrap();
            watch(&Playback { engine, seeked, prepared, shown, context: &context }, core)
        })
        .unwrap()
}

#[test]
#[ignore = "takes minutes and a film"]
fn smooth() {
    gst::init().unwrap();
    let runtime = Runtime::new().unwrap();
    let streams = runtime.block_on(Streams::start(None, 0)).unwrap();
    compare(&streams, play);
}
