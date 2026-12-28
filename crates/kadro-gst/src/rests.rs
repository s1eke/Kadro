//! Films that rest. In a recording of a screen no picture comes for as long as
//! nothing changes, for minutes even, and slides are a picture every now and
//! then.
//!
//! GStreamer takes that badly. It tells of the time without pictures in events
//! (GAP), and those get ahead of pictures the decoder still holds back: they
//! come when the time they were for is over, and with GStreamer before 1.28 a
//! film can stand still for good. And who goes to a moment in between sees the
//! picture from before, as the one that belongs there counts as over.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use gst::prelude::*;

use crate::decoders;

/// A picture this much after the moment a film was sent to will do for it.
const NEAR: gst::ClockTime = gst::ClockTime::from_mseconds(500);

/// How many pictures, or pieces of the sound, wait for a decoder as long as
/// none of the queues is empty. More of them make a film from the net begin
/// and jump later, as all of them have to come first.
const WAITING: u32 = 8;

/// Lets the queues before the decoders grow for as long as one of them is
/// empty.
///
/// They are limited by the time they span, which GStreamer works out from how
/// the file mixes its streams and how much the decoders hold back. When few
/// pictures come, the sound fills its queue before the decoder has enough of
/// them to give out the first, and nothing moves any more.
pub(crate) fn make_room(playbin: &gst::Element) {
    fn is(element: &gst::Element, name: &str) -> bool {
        element.factory().is_some_and(|factory| factory.name() == name)
    }
    // It is in there from the start.
    let queues = decoders::find(playbin, |element| {
        let parent = element.parent().and_downcast::<gst::Element>();
        is(element, "multiqueue") && parent.is_some_and(|parent| is(&parent, "decodebin3"))
    });
    let Some(queues) = queues else {
        log::warn!("films with few pictures may not play");
        return;
    };
    queues.set_property("use-interleave", false);
    queues.set_property("max-size-time", 0_u64);
    // The limit that gives way, and the one that does not.
    queues.set_property("max-size-buffers", WAITING);
    queues.set_property("max-size-bytes", 64_u32 << 20);
}

/// Knows which picture belongs to the moment a film was sent to, and whether
/// it came.
#[derive(Clone, Default)]
pub(crate) struct Rests(Arc<Mutex<State>>);

/// All in the time of the film.
#[derive(Default)]
struct State {
    /// Where it was sent; nowhere yet when it has just opened.
    to: Option<gst::ClockTime>,
    /// The last picture up to there, of those that went into the decoder.
    due: Option<gst::ClockTime>,
    /// The first that came out of it.
    came: Option<gst::ClockTime>,
}

impl State {
    /// Whether the first picture is one for later.
    fn is_late(&self) -> bool {
        self.to.is_some_and(|to| self.came.is_none_or(|came| came > to + NEAR))
    }
}

impl Rests {
    /// The film is about to be sent to `to`.
    pub(crate) fn send(&self, to: gst::ClockTime) {
        self.state().to = Some(to);
    }

    /// The time of the picture that belongs where the film was sent, when it
    /// got there without it.
    pub(crate) fn missing(&self) -> Option<gst::ClockTime> {
        let state = self.state();
        state.due.filter(|_| state.is_late())
    }

    /// Follows the pictures through `decoder`, on their way to `sink`.
    pub(crate) fn watch(&self, decoder: &gst::Element, sink: &gst::Element) {
        let (Some(before), Some(after)) = (decoder.static_pad("sink"), decoder.static_pad("src"))
        else {
            return;
        };
        let this = self.clone();
        let all = gst::PadProbeType::BUFFER
            | gst::PadProbeType::EVENT_DOWNSTREAM
            | gst::PadProbeType::EVENT_FLUSH;
        before.add_probe(all, move |pad, info| match &info.data {
            Some(gst::PadProbeData::Event(event)) => match event.type_() {
                // The next picture tells all there is to know. `Drop` would
                // have GStreamer 1.24 let go of it a second time.
                gst::EventType::Gap => gst::PadProbeReturn::Handled,
                gst::EventType::FlushStop => {
                    let mut state = this.state();
                    (state.due, state.came) = (None, None);
                    gst::PadProbeReturn::Ok
                }
                _ => gst::PadProbeReturn::Ok,
            },
            Some(gst::PadProbeData::Buffer(picture)) => {
                let mut state = this.state();
                if let Some(time) = film_time(pad, picture)
                    && state.to.is_some_and(|to| time <= to)
                {
                    state.due = state.due.max(Some(time));
                }
                gst::PadProbeReturn::Ok
            }
            _ => gst::PadProbeReturn::Ok,
        });
        let this = self.clone();
        // What a sink gets first after a seek it shows at once, whenever that
        // is due.
        let shows = |element: &gst::Element| element.has_property("show-preroll-frame");
        let sink = if shows(sink) { Some(sink.clone()) } else { decoders::find(sink, shows) };
        let sink = sink.map(|sink| sink.downgrade());
        after.add_probe(gst::PadProbeType::BUFFER, move |pad, info| {
            let mut state = this.state();
            if let Some(gst::PadProbeData::Buffer(picture)) = &info.data
                && state.came.is_none()
            {
                state.came = film_time(pad, picture);
                if let Some(sink) = sink.as_ref().and_then(|sink| sink.upgrade()) {
                    sink.set_property("show-preroll-frame", !state.is_late());
                }
            }
            gst::PadProbeReturn::Ok
        });
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// When `picture` is due, by the segment it comes through `pad` in.
fn film_time(pad: &gst::Pad, picture: &gst::Buffer) -> Option<gst::ClockTime> {
    let segment = pad.sticky_event::<gst::event::Segment>(0)?;
    let segment = segment.segment().downcast_ref::<gst::ClockTime>()?;
    segment.to_stream_time_full(picture.pts()?)?.positive()
}

#[cfg(test)]
mod tests {
    use std::{
        cell::Cell,
        rc::Rc,
        time::{Duration, Instant},
    };

    use gst::glib;

    use super::*;
    use crate::{
        engine::{Engine, Event},
        films,
    };

    /// When pictures were on the screen: their own time, and the film's.
    type Shown = Arc<Mutex<Vec<(f64, f64)>>>;

    /// A picture a second, but for eight seconds of rest, under a tone. The
    /// decoder holds pictures back: some build on later ones, and it works on
    /// as many at once as there are cores.
    fn film(folder: &std::path::Path, container: &str) -> String {
        let pictures: Vec<_> = (0..4).chain(12..36).map(|at| (at, 100)).collect();
        let path = folder.join(format!("rests.{container}"));
        films::make(
            &path,
            &pictures,
            &format!(
                "avenc_mpeg4 max-bframes=2 ! {container}mux name=mux \
                 audiotestsrc num-buffers=1800 samplesperbuffer=960 ! audio/x-raw,rate=48000 \
                   ! audioconvert ! opusenc ! queue ! mux. mux."
            )
            .replace("mkv", "matroska"),
        );
        glib::filename_to_uri(&path, None).unwrap().into()
    }

    /// Plays `uri` at `rate`, and has `body` look at what is on the screen.
    fn play(uri: &str, rate: f64, body: impl FnOnce(&Engine, &Shown, &dyn Fn(&dyn Fn() -> bool))) {
        let context = glib::MainContext::new();
        let run = |context: &glib::MainContext| {
            let screen = gst::ElementFactory::make("fakesink")
                .property("sync", true)
                .property("signal-handoffs", true)
                .build()
                .unwrap();
            let shown = Shown::default();
            for signal in ["handoff", "preroll-handoff"] {
                let shown = shown.clone();
                screen.connect(signal, false, move |args| {
                    let picture = args[1].get::<gst::Buffer>().unwrap();
                    let pad = args[2].get::<gst::Pad>().unwrap();
                    let screen = pad.parent_element().unwrap();
                    let now = screen.query_position::<gst::ClockTime>()?;
                    let time = film_time(&pad, &picture)?;
                    let seconds = |time: gst::ClockTime| time.nseconds() as f64 / 1e9;
                    shown.lock().unwrap().push((seconds(time), seconds(now)));
                    None
                });
            }
            let speakers = gst::ElementFactory::make("fakesink").property("sync", true);
            let speakers = speakers.build().unwrap();
            let arrived = Rc::new(Cell::new(false));
            let told = arrived.clone();
            let engine = Engine::open(uri, &screen, Some(&speakers), rate, move |event| {
                told.set(told.get() || matches!(event, Event::Seeked));
            });
            let until = |done: &dyn Fn() -> bool| {
                let start = Instant::now();
                while !done() {
                    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", shown.lock());
                    context.iteration(false);
                    std::thread::sleep(Duration::from_millis(1));
                }
            };
            body(&engine.unwrap(), &shown, &until);
        };
        context.with_thread_default(|| run(&context)).unwrap();
    }

    #[test]
    fn pictures_before_and_after_a_rest_are_in_time() {
        gst::init().unwrap();
        let folder = tempfile::tempdir().unwrap();
        for container in ["mkv", "mp4"] {
            play(&film(folder.path(), container), 4.0, |engine, shown, until| {
                engine.play();
                until(&|| engine.position() > gst::ClockTime::from_mseconds(13_900));
                let shown = shown.lock().unwrap();
                for due in (0..4).chain(12..14).map(f64::from) {
                    let came = shown.iter().find(|(time, _)| (time - due).abs() < 0.01);
                    let late = came.map(|(_, now)| now - due);
                    // A fifth of a second for who watches.
                    assert!(late.is_some_and(|late| late < 0.8), "{container}, {due}: {shown:?}");
                }
            });
        }
    }
}
