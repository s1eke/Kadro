//! One playing stream: a `playbin3` that keeps the pitch at any speed.
//!
//! It runs on one thread, GTK's in the app: the bus is watched from that
//! thread's main loop, and what happens is told through [`Event`]s.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

use gst::prelude::*;

/// The slowest speed. Below it, stretched speech falls apart.
pub const MIN_RATE: f64 = 0.25;
/// The fastest speed.
pub const MAX_RATE: f64 = 4.0;

/// How much of a stream from Kadro's own server the pipeline takes in before
/// it plays, after it opened and after every seek. The server is the one that
/// reads ahead: GStreamer's usual five seconds on top of that are a wait for
/// nothing.
const LOOPBACK_BUFFER: gst::ClockTime = gst::ClockTime::from_mseconds(800);

pub(crate) fn clamp_rate(rate: f64) -> f64 {
    if rate.is_finite() {
        rate.clamp(MIN_RATE, MAX_RATE)
    } else {
        1.0
    }
}

/// What a stream reports.
#[derive(Debug)]
pub(crate) enum Event {
    /// The first frame is there; sent once.
    Prepared {
        has_audio: bool,
        has_video: bool,
        seekable: bool,
        duration: gst::ClockTime,
    },
    /// The last seek asked for is done.
    Seeked,
    /// Playback reached the end.
    Ended,
    /// Playback failed for good; sent once.
    Failed(gst::glib::Error),
}

/// A seek: where to, and at which speed from there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seek {
    to: gst::ClockTime,
    rate: f64,
}

pub(crate) struct Engine {
    playbin: gst::Element,
    listener: Box<dyn Fn(Event)>,
    /// Whether the app wants it to play.
    playing: Cell<bool>,
    /// The speed the app wants.
    rate: Cell<f64>,
    /// The speed the pipeline runs at.
    applied: Cell<f64>,
    prepared: Cell<bool>,
    failed: Cell<bool>,
    ended: Cell<bool>,
    /// The kinds of stream playing.
    streams: Cell<gst::StreamType>,
    /// The pipeline waits for its buffer to fill (network sources).
    buffering: Cell<bool>,
    /// The seek under way, and the one to do after it.
    seeking: Cell<Option<Seek>>,
    next: Cell<Option<Seek>>,
    watch: RefCell<Option<gst::bus::BusWatchGuard>>,
}

impl Engine {
    /// Opens `uri`, paused, showing on `video_sink`. `audio_sink` is the
    /// system's default when `None`.
    pub(crate) fn open(
        uri: &str,
        video_sink: &gst::Element,
        audio_sink: Option<&gst::Element>,
        rate: f64,
        listener: impl Fn(Event) + 'static,
    ) -> Result<Rc<Self>, gst::glib::BoolError> {
        let playbin = gst::ElementFactory::make("playbin3")
            .property("uri", uri)
            .property("video-sink", video_sink)
            .build()?;
        // No `text`: Kadro draws subtitles itself, over the picture.
        playbin.set_property_from_str(
            "flags",
            "video+audio+soft-volume+buffering+deinterlace+soft-colorbalance",
        );
        // `scaletempo` takes three sample formats: convert to them first.
        let filter = gst::parse::bin_from_description("audioconvert ! scaletempo", true)
            .map_err(|error| gst::glib::bool_error!("audio filter: {error}"))?;
        playbin.set_property("audio-filter", &filter);
        if let Some(sink) = audio_sink {
            playbin.set_property("audio-sink", sink);
        }
        if is_loopback(uri) {
            playbin.set_property("buffer-duration", LOOPBACK_BUFFER.nseconds() as i64);
        }
        set_up_source(&playbin);

        let engine = Rc::new(Engine {
            playbin,
            listener: Box::new(listener),
            playing: Cell::new(false),
            rate: Cell::new(rate),
            applied: Cell::new(1.0),
            prepared: Cell::new(false),
            failed: Cell::new(false),
            ended: Cell::new(false),
            streams: Cell::new(gst::StreamType::empty()),
            buffering: Cell::new(false),
            seeking: Cell::new(None),
            next: Cell::new(None),
            watch: RefCell::new(None),
        });
        let bus = engine.playbin.bus().expect("a playbin has a bus");
        let weak: Weak<Engine> = Rc::downgrade(&engine);
        let watch = bus.add_watch_local(move |_, message| match weak.upgrade() {
            Some(engine) => {
                engine.on_message(message);
                gst::glib::ControlFlow::Continue
            }
            None => gst::glib::ControlFlow::Break,
        })?;
        engine.watch.replace(Some(watch));
        // A failure is on the bus too, with its reason.
        let _ = engine.playbin.set_state(gst::State::Paused);
        Ok(engine)
    }

    pub(crate) fn play(&self) {
        self.playing.set(true);
        if self.ended.get() && self.seeking.get().is_none() {
            // Playing on from the end starts over.
            self.seek(gst::ClockTime::ZERO);
        } else if self.prepared.get() && self.applied.get() != self.rate.get() {
            // A speed chosen while paused.
            self.apply_rate();
        }
        self.sync_state();
    }

    pub(crate) fn pause(&self) {
        self.playing.set(false);
        self.sync_state();
    }

    /// Goes to `to`. While a seek is under way only the last one asked for
    /// follows it, so a dragged seek bar stays in step with the finger.
    pub(crate) fn seek(&self, to: gst::ClockTime) {
        self.ended.set(false);
        let seek = Seek {
            to,
            rate: self.rate.get(),
        };
        if !self.prepared.get() || self.seeking.get().is_some() {
            self.next.set(Some(seek));
        } else {
            self.start(seek);
        }
    }

    /// Plays at `rate` from now on.
    pub(crate) fn set_rate(&self, rate: f64) {
        if self.rate.replace(rate) == rate || !self.prepared.get() {
            return;
        }
        if let Some(mut next) = self.next.get() {
            next.rate = rate;
            self.next.set(Some(next));
        } else if self.playing.get() && !self.ended.get() {
            self.apply_rate();
        }
        // Paused, or at the end: `play` applies it.
    }

    pub(crate) fn set_audio(&self, muted: bool, volume: f64) {
        self.playbin.set_property("mute", muted);
        // Loudness follows the cube of the slider, as GTK's backend has it.
        self.playbin.set_property("volume", volume.powi(3));
    }

    /// Where playback is. During a seek, where it goes.
    pub(crate) fn position(&self) -> gst::ClockTime {
        if let Some(seek) = self.next.get().or(self.seeking.get()) {
            return seek.to;
        }
        self.playbin
            .query_position::<gst::ClockTime>()
            .unwrap_or_default()
    }

    pub(crate) fn duration(&self) -> gst::ClockTime {
        self.playbin
            .query_duration::<gst::ClockTime>()
            .unwrap_or_default()
    }

    /// The state the pipeline should be in, given what the app wants and what
    /// the buffer allows.
    fn sync_state(&self) {
        if self.failed.get() {
            return;
        }
        let state = if self.playing.get() && !self.buffering.get() && !self.ended.get() {
            gst::State::Playing
        } else {
            gst::State::Paused
        };
        let _ = self.playbin.set_state(state);
    }

    /// Goes on from here at the speed asked for.
    ///
    /// The change is a flushing seek to where playback is. GStreamer can also
    /// change speed without one (`INSTANT_RATE_CHANGE`), but `scaletempo`
    /// takes its speed from the segment, which that leaves alone: at 4× it
    /// passes four seconds of sound a second on to the sink, unstretched.
    fn apply_rate(&self) {
        let seek = Seek {
            to: self.position(),
            rate: self.rate.get(),
        };
        if self.seeking.get().is_some() {
            self.next.set(Some(seek));
        } else {
            self.start(seek);
        }
    }

    fn start(&self, seek: Seek) {
        let flags = gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE;
        let started = self.playbin.seek(
            seek.rate,
            flags,
            gst::SeekType::Set,
            seek.to,
            gst::SeekType::None,
            gst::ClockTime::NONE,
        );
        if started.is_ok() {
            self.applied.set(seek.rate);
            self.seeking.set(Some(seek));
        } else {
            // A live or unseekable stream: it plays on from where it is.
            (self.listener)(Event::Seeked);
        }
    }

    fn on_message(&self, message: &gst::Message) {
        use gst::MessageView;
        match message.view() {
            MessageView::AsyncDone(_) => self.on_async_done(),
            MessageView::StreamsSelected(selected) => {
                let kinds = selected
                    .streams()
                    .fold(gst::StreamType::empty(), |all, s| all | s.stream_type());
                self.streams.set(kinds);
            }
            MessageView::Eos(_) => {
                self.ended.set(true);
                (self.listener)(Event::Ended);
            }
            MessageView::Buffering(buffering) => {
                self.buffering.set(buffering.percent() < 100);
                self.sync_state();
            }
            MessageView::ClockLost(_) => {
                // The sink that gave the clock went: pick another.
                let _ = self.playbin.set_state(gst::State::Paused);
                self.sync_state();
            }
            MessageView::Latency(_) => {
                if let Some(bin) = self.playbin.dynamic_cast_ref::<gst::Bin>() {
                    let _ = bin.recalculate_latency();
                }
            }
            MessageView::Error(error) => {
                log::warn!(
                    "{}: {} ({})",
                    error
                        .src()
                        .map(|src| src.path_string().to_string())
                        .unwrap_or_default(),
                    error.error(),
                    error.debug().unwrap_or_default()
                );
                if !self.failed.replace(true) {
                    let _ = self.playbin.set_state(gst::State::Null);
                    (self.listener)(Event::Failed(error.error()));
                }
            }
            _ => {}
        }
    }

    /// The pipeline has a frame to show: after it opened, or after a seek.
    fn on_async_done(&self) {
        if !self.prepared.replace(true) {
            let streams = self.streams.get();
            (self.listener)(Event::Prepared {
                has_audio: streams.contains(gst::StreamType::AUDIO),
                has_video: streams.contains(gst::StreamType::VIDEO),
                seekable: self.seekable(),
                duration: self.duration(),
            });
            let rate = self.rate.get();
            match self.next.take() {
                Some(seek) => self.start(seek),
                None if rate != 1.0 => self.start(Seek {
                    to: gst::ClockTime::ZERO,
                    rate,
                }),
                None => {}
            }
            return;
        }
        if self.seeking.take().is_none() {
            return;
        }
        match self.next.take() {
            Some(seek) => self.start(seek),
            None => (self.listener)(Event::Seeked),
        }
    }

    fn seekable(&self) -> bool {
        let mut query = gst::query::Seeking::new(gst::Format::Time);
        self.playbin.query(&mut query) && query.result().0
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.watch.take();
        let _ = self.playbin.set_state(gst::State::Null);
    }
}

/// Prepares the element `playbin` reads its address with, once it has one.
pub(crate) fn set_up_source(playbin: &gst::Element) {
    playbin.connect("source-setup", false, |args| {
        if let Some(source) = args.get(1).and_then(|v| v.get::<gst::Element>().ok()) {
            bypass_proxy_on_loopback(&source);
        }
        None
    });
}

/// Kadro streams remote files from a server of its own on the loopback
/// interface. A system-wide proxy cannot reach that, and `souphttpsrc` takes
/// `http_proxy` from the environment without its exceptions.
fn bypass_proxy_on_loopback(source: &gst::Element) {
    if !source.has_property_with_type("proxy", gst::glib::Type::STRING)
        || !source.has_property_with_type("location", gst::glib::Type::STRING)
    {
        return;
    }
    let location = source.property::<Option<String>>("location");
    if location.as_deref().is_some_and(is_loopback) {
        source.set_property("proxy", "");
    }
}

fn is_loopback(uri: &str) -> bool {
    uri.starts_with("http://127.0.0.1:")
}

#[cfg(test)]
mod smooth;
#[cfg(test)]
mod tests;
