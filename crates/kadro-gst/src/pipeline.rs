//! The pipeline of a stream. It is taken down beside the interface, and a
//! little later.
//!
//! A graphics card's driver takes its time to free a decoder: NVIDIA's needed
//! 80 to 130 ms. On GTK's thread that is how long everything stood still, just
//! as the picture of a film flies back to its place in the library. On another
//! thread it still holds up what is drawn meanwhile. So it waits for that.

use std::{
    mem,
    ops::Deref,
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle},
    time::Duration,
};

use gst::prelude::*;

/// How long something may move that began when a film was closed.
const MOTION: Duration = Duration::from_millis(600);

#[derive(Default)]
struct Ending {
    threads: Vec<JoinHandle<()>>,
    /// The program ends: nothing waits any more.
    leaving: bool,
}

static ENDING: Mutex<Ending> = Mutex::new(Ending { threads: Vec::new(), leaving: false });
static LEAVING: Condvar = Condvar::new();

fn ending() -> MutexGuard<'static, Ending> {
    ENDING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A pipeline that nobody else keeps: what goes with it is freed on another thread.
pub(crate) struct Pipeline(Option<gst::Element>);

impl Pipeline {
    pub(crate) fn new(pipeline: gst::Element) -> Self {
        Self(Some(pipeline))
    }
}

impl Deref for Pipeline {
    type Target = gst::Element;

    fn deref(&self) -> &gst::Element {
        self.0.as_ref().expect("it is there until it is dropped")
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        let Some(pipeline) = self.0.take() else { return };
        // Nothing of it is to be heard from now on.
        let _ = pipeline.set_state(gst::State::Paused);
        let mut ending = ending();
        ending.threads.retain(|thread| !thread.is_finished());
        ending.threads.push(thread::spawn(move || {
            drop(LEAVING.wait_timeout_while(self::ending(), MOTION, |ending| !ending.leaving));
            let _ = pipeline.set_state(gst::State::Null);
        }));
    }
}

/// Takes down at once those that still wait, as the program ends.
pub(crate) fn leave() {
    let threads = {
        let mut ending = ending();
        ending.leaving = true;
        LEAVING.notify_all();
        mem::take(&mut ending.threads)
    };
    for thread in threads {
        let _ = thread.join();
    }
}
