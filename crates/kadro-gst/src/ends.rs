//! The ends of a film's streams.
//!
//! When a stream begins after others have ended, `decodebin3` takes those for what is
//! left of another film, and lets go of them. That can happen among the streams of one
//! film. Each of them gets there on a thread of its own, and where there are only a few
//! pictures and sounds, those are through before the last stream has begun, a text for
//! one. What came of them still plays, but nobody knows any more how long the film is,
//! and it cannot be sent anywhere.
//!
//! So here no stream ends before all of them have begun.

use std::{
    collections::BTreeSet,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use gst::{glib, prelude::*};

use crate::decoders;

/// How long an end is held back at the most: some streams never come.
const PATIENCE: Duration = Duration::from_secs(1);

/// How soon one that is held back notices that nobody waits for it any more.
const NOTICE: Duration = Duration::from_millis(5);

#[derive(Default)]
struct Streams {
    /// Those that `decodebin3` lets through, and those that ended.
    begun: BTreeSet<glib::GString>,
    /// Others did not come in time.
    late: bool,
}

#[derive(Default)]
struct Ends {
    streams: Mutex<Streams>,
    came: Condvar,
}

impl Ends {
    fn streams(&self) -> MutexGuard<'_, Streams> {
        self.streams.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begins(&self, pad: &gst::Pad) {
        self.streams().begun.extend(pad.stream_id());
        self.came.notify_all();
    }

    /// Waits at the end of the stream of `pad` until the others have begun.
    fn hold_back(&self, pad: &gst::Pad) {
        self.begins(pad);
        let told = pad.sticky_event::<gst::event::StreamCollection>(0);
        let all = told.map_or(0, |told| told.stream_collection().len());
        let start = Instant::now();
        let mut streams = self.streams();
        while streams.begun.len() < all && !streams.late {
            if pad.pad_flags().contains(gst::PadFlags::FLUSHING) {
                return;
            }
            streams.late = start.elapsed() > PATIENCE;
            let waited = self.came.wait_timeout(streams, NOTICE);
            streams = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

/// Sees to the ends of what `playbin` is going to play.
pub(crate) fn hold_back(playbin: &gst::Element) {
    let named = |within: &gst::Element, name: &str| {
        decoders::find(within, |element| element.factory().is_some_and(|factory| factory.name() == name))
    };
    // Both are in there from the start.
    let Some(decoder) = named(playbin, "decodebin3") else {
        return;
    };
    let Some(queue) = named(&decoder, "multiqueue") else {
        return;
    };
    let ends = Arc::new(Ends::default());

    // Each time it opens.
    let anew = ends.clone();
    playbin.connect("source-setup", false, move |_| {
        *anew.streams() = Streams::default();
        None
    });

    // What gets to the queue was let through.
    let through = ends.clone();
    queue.connect_pad_added(move |_, pad| {
        if pad.direction() != gst::PadDirection::Sink {
            return;
        }
        let through = through.clone();
        let data = gst::PadProbeType::BUFFER | gst::PadProbeType::BUFFER_LIST;
        pad.add_probe(data | gst::PadProbeType::EVENT_DOWNSTREAM, move |pad, info| {
            if info.event().is_some_and(|event| event.type_() != gst::EventType::Gap) {
                return gst::PadProbeReturn::Ok;
            }
            through.begins(pad);
            gst::PadProbeReturn::Remove
        });
    });

    let watch = move |pad: &gst::Pad| {
        if pad.direction() != gst::PadDirection::Sink {
            return;
        }
        let ends = ends.clone();
        pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |pad, info| {
            if info.event().is_some_and(|event| event.type_() == gst::EventType::Eos) {
                ends.hold_back(pad);
            }
            gst::PadProbeReturn::Ok
        });
    };
    decoder.sink_pads().iter().for_each(&watch);
    decoder.connect_pad_added(move |_, pad| watch(pad));
}
