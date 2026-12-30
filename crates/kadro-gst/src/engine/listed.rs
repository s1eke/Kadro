//! Films without an index, or with one that is the last to come. A pipeline that reads over
//! a network jumps by nothing else, and another speed is a jump as well: Kadro's server puts
//! an index in front of them.

use std::{path::Path, sync::Mutex};

use gst::glib;
use kadro_origin::{Conditions, Files, Origin};
use kadro_stream::{Access, Config, Http, HttpFile, Streams};
use tokio::runtime::Runtime;

use super::*;
use crate::Stills;

const SECONDS: u32 = 30;

/// A film with a keyframe every two seconds. Each picture is another one. Its sound makes it
/// large enough not to be here in a moment. A `recording` says nothing of how long it is, nor
/// how long its parts are, as with browsers.
fn make_clip(path: &Path, recording: bool) {
    let pipeline = gst::parse::launch(&format!(
        "matroskamux name=mux streamable={recording} ! filesink location={} \
         videotestsrc pattern=ball num-buffers={} ! video/x-raw,width=320,height=180,framerate=25/1 \
           ! vp8enc deadline=1 keyframe-max-dist=50 ! queue ! mux. \
         audiotestsrc num-buffers={} samplesperbuffer=1000 \
           ! audio/x-raw,format=S16LE,rate=48000,channels=2 ! queue ! mux.",
        path.display(),
        SECONDS * 25,
        SECONDS * 48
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

/// The times of the pictures that come to a sink, in seconds of the film.
fn shown_by(sink: &gst::Element) -> Arc<Mutex<Vec<f64>>> {
    let shown = Arc::<Mutex<Vec<f64>>>::default();
    let (into, segment) = (shown.clone(), Mutex::new(None));
    let kinds = gst::PadProbeType::BUFFER | gst::PadProbeType::EVENT_DOWNSTREAM;
    sink.static_pad("sink").unwrap().add_probe(kinds, move |_, info| {
        if let Some(event) = info.event()
            && let gst::EventView::Segment(new) = event.view()
        {
            *segment.lock().unwrap() = new.segment().downcast_ref::<gst::ClockTime>().cloned();
        }
        if let Some(buffer) = info.buffer()
            && let Some(segment) = &*segment.lock().unwrap()
            && let Some(time) = segment.to_stream_time(buffer.pts())
        {
            into.lock().unwrap().push(time.nseconds() as f64 / 1e9);
        }
        gst::PadProbeReturn::Ok
    });
    shown
}

/// A pipeline that plays, and the times of the pictures it shows.
struct Playing<'a> {
    engine: Rc<Engine>,
    shown: Arc<Mutex<Vec<f64>>>,
    context: &'a glib::MainContext,
    name: &'a str,
}

impl Playing<'_> {
    fn until(&self, what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(10), "{}: never {what}", self.name);
            self.context.iteration(false);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn passes(&self, time: Duration) {
        let start = Instant::now();
        self.until("over", || start.elapsed() > time);
    }

    /// Plays for a second and a half, and tells how fast.
    fn speed(&self) -> f64 {
        let (from, start) = (self.engine.position(), Instant::now());
        self.passes(Duration::from_millis(1500));
        let gone = (self.engine.position().nseconds() - from.nseconds()) as f64 / 1e9;
        gone / start.elapsed().as_secs_f64()
    }

    fn seek(&self, to: f64) {
        self.shown.lock().unwrap().clear();
        self.engine.seek(gst::ClockTime::from_seconds_f64(to));
    }

    /// The time of the first picture where it was sent.
    fn lands(&self) -> f64 {
        self.until("there", || self.engine.seeking.get().is_none() && !self.shown.lock().unwrap().is_empty());
        self.shown.lock().unwrap()[0]
    }
}

/// Has the film played with an index in front, and `then` done with it. It is given the
/// address for pictures out of it, too.
fn with_an_index(runtime: &Runtime, origin: &Origin, name: &str, then: impl FnOnce(&Playing, &str)) {
    let streams = runtime.block_on(Streams::start(None, 0)).unwrap();
    let file = HttpFile::new(Http::new().unwrap(), origin.url(name).parse().unwrap(), Access::default());
    let ready = runtime.block_on(streams.open(file.unwrap(), None, Config::default())).unwrap();
    assert!(runtime.block_on(streams.list(ready.id)));
    let look = streams.look(ready.id).unwrap();
    let context = glib::MainContext::new();
    let run = || {
        let sink = || gst::ElementFactory::make("fakesink").property("sync", true).build().unwrap();
        let (video, audio) = (sink(), sink());
        let shown = shown_by(&video);
        let engine = Engine::open(&ready.url, &video, Some(&audio), 1.0, |_| {}).unwrap();
        engine.play();
        let playing = Playing { engine, shown, context: &context, name };
        playing.until("open", || playing.engine.prepared.get());
        then(&playing, &look);
    };
    context.with_thread_default(run).unwrap();
    streams.close(ready.id);
}

fn plays(runtime: &Runtime, origin: &Origin, name: &str, original: &Path) {
    with_an_index(runtime, origin, name, |playing, look| {
        let engine = &playing.engine;
        let length = engine.duration().nseconds() as f64 / 1e9;
        assert!((length - f64::from(SECONDS)).abs() < 0.05, "{name}: {length} s");
        let ran = playing.speed();
        assert!((ran - 1.0).abs() < 0.15, "{name}: {ran}");
        for (to, rate) in [(20.13, 1.0), (7.5, 1.0), (3.99, 2.0), (25.0, 2.0), (12.3, 1.0)] {
            playing.seek(to);
            // It is a jump as well, to where the player is on its way.
            engine.set_rate(rate);
            let first = playing.lands();
            assert!((first - to).abs() < 0.05, "{name}: {first} instead of {to}");
            let ran = playing.speed();
            assert!((ran / rate - 1.0).abs() < 0.15, "{name}: {ran} from {to}");
        }
        playing.seek(f64::from(SECONDS) - 0.5);
        playing.until("over", || engine.ended.get());
        let last = *playing.shown.lock().unwrap().last().unwrap();
        assert!(last > f64::from(SECONDS) - 0.1, "{name}: it ends with {last}");
        // Back from the end.
        playing.seek(5.0);
        assert_eq!(playing.lands(), 5.0);

        // Pictures are the same as those taken out of the film where it is.
        let whole = glib::filename_to_uri(original, None).unwrap();
        let (these, those) = (Stills::open(look, None).unwrap(), Stills::open(&whole, None).unwrap());
        for time in [11.3, 28.77, 0.0, 16.5] {
            assert!(these.at(time, true).unwrap() == those.at(time, true).unwrap(), "{name}: at {time}");
        }
    });
}

#[test]
fn jumps_in_films_without_an_index_at_hand() {
    gst::init().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (path, recording) = (folder.path().join("whole.mkv"), folder.path().join("recording.mkv"));
    make_clip(&path, false);
    make_clip(&recording, true);
    let whole = std::fs::read(&path).unwrap();
    // It ends with its index.
    let index = whole.windows(4).rposition(|bytes| bytes == [0x1c, 0x53, 0xbb, 0x6b]).unwrap();
    assert!(whole.len() - index < 2000);
    std::fs::write(folder.path().join("short.mkv"), &whole[..index]).unwrap();
    let runtime = Runtime::new().unwrap();
    let files = || Files::Folder(folder.path().to_owned());
    let origin = runtime.block_on(Origin::start(files(), Conditions::default()));
    plays(&runtime, &origin, "/short.mkv", &path);
    plays(&runtime, &origin, "/recording.mkv", &path);
    // From its beginning only, in four seconds.
    let line = Conditions { no_ranges: true, total: Some(whole.len() as u64 / 4), ..Conditions::default() };
    let origin = runtime.block_on(Origin::start(files(), line));
    plays(&runtime, &origin, "/whole.mkv", &path);
}

/// Where the data are a long time coming, who goes elsewhere does not wait for them.
#[test]
fn leaves_a_place_that_does_not_come() {
    gst::init().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("whole.mkv");
    make_clip(&path, false);
    let size = std::fs::metadata(&path).unwrap().len();
    let runtime = Runtime::new().unwrap();
    // The last second of it comes after fifteen.
    let line = Conditions { no_ranges: true, total: Some(size / 15), ..Conditions::default() };
    let origin = runtime.block_on(Origin::start(Files::Folder(folder.path().to_owned()), line));
    with_an_index(&runtime, &origin, "/whole.mkv", |playing, _| {
        playing.passes(Duration::from_millis(1500));
        for waited in [Duration::from_millis(50), Duration::from_millis(700)] {
            playing.seek(28.0);
            playing.passes(waited);
            let start = Instant::now();
            playing.seek(1.3);
            let first = playing.lands();
            assert!((first - 1.3).abs() < 0.05, "{first}");
            assert!(start.elapsed() < Duration::from_millis(1000), "after {:?}", start.elapsed());
            let ran = playing.speed();
            assert!((ran - 1.0).abs() < 0.15, "{ran}");
        }
    });
}
