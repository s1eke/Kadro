//! One playing stream: a `playbin3` that keeps the pitch at any speed.
//!
//! It runs on one thread, GTK's in the app: the bus is watched from that
//! thread's main loop, and what happens is told through [`Event`]s.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    sync::Arc,
    time::{Duration, Instant},
};

use gst::{glib, prelude::*};

use crate::{
    decoders::{self, Software},
    ends,
    facts::{self, Facts},
    rests::{self, Rests},
    speakers,
    streams::{self, Choice, Lacking, Sound},
};

/// The slowest speed. Below it, stretched speech falls apart.
pub const MIN_RATE: f64 = 0.25;
/// The fastest speed.
pub const MAX_RATE: f64 = 4.0;

/// How much of a stream from Kadro's own server the pipeline takes in before
/// it plays, after it opened and after every seek. The server is the one that
/// reads ahead: GStreamer's usual five seconds on top of that are a wait for
/// nothing.
const LOOPBACK_BUFFER: gst::ClockTime = gst::ClockTime::from_mseconds(800);

/// How long a seek in a stream from the network has the pipeline to itself. One
/// that takes longer waits for its data, and the next one does not wait for it.
const OVERTAKEN: Duration = Duration::from_millis(300);

pub(crate) fn clamp_rate(rate: f64) -> f64 {
    if rate.is_finite() { rate.clamp(MIN_RATE, MAX_RATE) } else { 1.0 }
}

/// What a stream reports.
#[derive(Debug)]
pub(crate) enum Event {
    /// The first frame is there; sent once.
    Prepared { has_audio: bool, has_video: bool, seekable: bool, duration: gst::ClockTime },
    /// It is about to open anew, to go on with another decoder. The sink
    /// loses its picture until that one has a first.
    Reopening,
    /// The last seek asked for is done.
    Seeked,
    /// Playback reached the end.
    Ended,
    /// Playback failed for good; sent once.
    Failed(glib::Error),
}

/// A seek: where to, and at which speed from there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seek {
    to: gst::ClockTime,
    rate: f64,
    /// The picture that belongs there is on the screen already.
    pictured: bool,
}

pub(crate) struct Engine {
    this: Weak<Engine>,
    playbin: gst::Element,
    /// The stream comes over a network.
    remote: bool,
    listener: Box<dyn Fn(Event)>,
    /// Whether the app wants it to play.
    playing: Cell<bool>,
    /// The speed the app wants.
    rate: Cell<f64>,
    /// The speed the pipeline runs at.
    applied: Cell<f64>,
    /// The pipeline is open: it can seek.
    prepared: Cell<bool>,
    /// The app knows that it is ([`Event::Prepared`]).
    told: Cell<bool>,
    failed: Cell<bool>,
    ended: Cell<bool>,
    /// The streams playing, and all there are.
    streams: RefCell<Vec<gst::Stream>>,
    collection: RefCell<Option<gst::StreamCollection>>,
    /// The sound the user wants to hear, and the one asked for since the
    /// stream opened.
    choice: Choice,
    asked: Cell<Option<usize>>,
    /// Those that should, and that nothing here decodes.
    lacking: RefCell<Lacking>,
    /// The pipeline waits for its buffer to fill (network sources).
    buffering: Cell<bool>,
    /// The seek under way, and the one to do after it.
    seeking: Cell<Option<Seek>>,
    next: Cell<Option<Seek>>,
    /// When the last seek began.
    began: Cell<Instant>,
    /// Where playback was when last asked.
    last: Cell<gst::ClockTime>,
    /// The video decoder in use, from the moment it is made.
    decoder: Arc<glib::WeakRef<gst::Element>>,
    /// Which picture is the one to show where few come.
    rests: Rests,
    /// The graphics card's decoder failed on this stream.
    fell_back: Cell<bool>,
    /// Keeps the graphics card out while the stream opens again after that.
    software: RefCell<Option<Software>>,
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
    ) -> Result<Rc<Self>, glib::BoolError> {
        let engine = Self::build(uri, video_sink, audio_sink, rate, listener)?;
        // A failure is on the bus too, with its reason.
        let _ = engine.playbin.set_state(gst::State::Paused);
        Ok(engine)
    }

    fn build(
        uri: &str,
        video_sink: &gst::Element,
        audio_sink: Option<&gst::Element>,
        rate: f64,
        listener: impl Fn(Event) + 'static,
    ) -> Result<Rc<Self>, glib::BoolError> {
        let playbin = gst::ElementFactory::make("playbin3")
            .property("uri", uri)
            .property("video-sink", video_sink)
            .build()?;
        // No `text`: Kadro draws subtitles itself, over the picture.
        playbin.set_property_from_str("flags", "video+audio+soft-volume+buffering+deinterlace");
        // `scaletempo` takes three sample formats: convert to them first.
        let filter = gst::parse::bin_from_description("audioconvert ! scaletempo", true)
            .map_err(|error| glib::bool_error!("audio filter: {error}"))?;
        playbin.set_property("audio-filter", &filter);
        if let Some(sink) = audio_sink {
            playbin.set_property("audio-sink", sink);
        }
        if is_loopback(uri) {
            playbin.set_property("buffer-duration", LOOPBACK_BUFFER.nseconds() as i64);
        }
        set_up_source(&playbin);
        let choice = Choice::default();
        streams::pick(&playbin, Some(&choice));
        speakers::find(&playbin);
        ends::hold_back(&playbin);
        rests::make_room(&playbin);
        let decoder = Arc::new(glib::WeakRef::new());
        let rests = Rests::default();
        decoders::watch(&playbin, {
            let (decoder, rests, sink) = (decoder.clone(), rests.clone(), video_sink.downgrade());
            move |element| {
                decoder.set(Some(element));
                if let Some(sink) = sink.upgrade() {
                    rests.watch(element, &sink);
                }
            }
        });
        keep_fields_in_memory(video_sink, &decoder);

        let engine = Rc::new_cyclic(|this| Engine {
            this: this.clone(),
            playbin,
            remote: uri.starts_with("http"),
            listener: Box::new(listener),
            playing: Cell::new(false),
            rate: Cell::new(rate),
            applied: Cell::new(1.0),
            prepared: Cell::new(false),
            told: Cell::new(false),
            failed: Cell::new(false),
            ended: Cell::new(false),
            streams: RefCell::default(),
            collection: RefCell::default(),
            choice,
            asked: Cell::new(None),
            lacking: RefCell::default(),
            buffering: Cell::new(false),
            seeking: Cell::new(None),
            next: Cell::new(None),
            began: Cell::new(Instant::now()),
            last: Cell::new(gst::ClockTime::ZERO),
            decoder,
            rests,
            fell_back: Cell::new(false),
            software: RefCell::new(None),
            watch: RefCell::new(None),
        });
        let bus = engine.playbin.bus().expect("a playbin has a bus");
        let weak = engine.this.clone();
        let watch = bus.add_watch_local(move |_, message| match weak.upgrade() {
            Some(engine) => {
                engine.on_message(message);
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        })?;
        engine.watch.replace(Some(watch));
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
        let seek = self.to(to);
        if !self.prepared.get() {
            self.next.set(Some(seek));
        } else if self.seeking.get().is_some() {
            self.next.set(Some(seek));
            self.overtake();
        } else {
            self.start(seek);
        }
    }

    /// Has the next seek take the place of the one under way, if that one waits
    /// for its data.
    fn overtake(&self) {
        if !self.remote {
            return;
        }
        let this = self.this.clone();
        let left = OVERTAKEN.saturating_sub(self.began.get().elapsed());
        glib::MainContext::ref_thread_default().spawn_local(async move {
            glib::timeout_future(left).await;
            let Some(this) = this.upgrade() else { return };
            if this.seeking.get().is_some()
                && this.began.get().elapsed() >= OVERTAKEN
                && let Some(next) = this.next.take()
            {
                this.start(next);
            }
        });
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
        // A pipeline that opens or failed does not know.
        if let Some(position) = self.playbin.query_position::<gst::ClockTime>() {
            self.last.set(position);
        }
        self.last.get()
    }

    pub(crate) fn duration(&self) -> gst::ClockTime {
        self.playbin.query_duration::<gst::ClockTime>().unwrap_or_default()
    }

    /// What there is to hear in the film.
    pub(crate) fn sounds(&self) -> Vec<Sound> {
        let playing = self.streams.borrow();
        let chosen = self.chosen().map(|(_, sound)| sound);
        // The user's choice, though the other may still be playing out.
        streams::sounds(&self.all_streams(), chosen.as_ref().map_or(&playing, std::slice::from_ref))
    }

    /// Plays the sound with this number, now and whenever the stream opens
    /// anew.
    pub(crate) fn choose_sound(&self, sound: usize) {
        self.choice.set(sound);
        // On its way somewhere it changes when it is there: GStreamer may lock
        // up for good when streams are exchanged that have only just begun.
        if self.prepared.get() && self.seeking.get().is_none() && self.take_choice() {
            // What is on its way to the speakers is still the other one.
            self.seek(self.position());
        }
    }

    /// Asks for the sound of the user's choice, unless it plays already.
    fn take_choice(&self) -> bool {
        let Some((number, sound)) = self.chosen() else {
            return false;
        };
        let plays = match self.asked.get() {
            Some(asked) => asked == number,
            None => self.streams.borrow().contains(&sound),
        };
        if plays {
            return false;
        }
        let is_sound = |stream: &&gst::Stream| stream.stream_type().contains(gst::StreamType::AUDIO);
        let playing = self.streams.borrow();
        let wanted = playing.iter().filter(|stream| !is_sound(stream)).chain([&sound]);
        let ids: Vec<glib::GString> = wanted.filter_map(|stream| stream.stream_id()).collect();
        let ids = ids.iter().map(|id| id.as_str());
        self.asked.set(Some(number));
        self.playbin.send_event(gst::event::SelectStreams::new(ids))
    }

    /// The sound of the user's choice, and its number, where there is one that
    /// can be heard.
    fn chosen(&self) -> Option<(usize, gst::Stream)> {
        let number = self.choice.get()?;
        let sound = streams::in_file_order(&self.all_streams()).into_iter().nth(number)?;
        streams::can_decode(&sound).then_some((number, sound))
    }

    fn all_streams(&self) -> Vec<gst::Stream> {
        let collection = self.collection.borrow();
        collection.as_ref().map(|all| all.iter().collect()).unwrap_or_default()
    }

    /// Goes on from here with the decoder that is first choice now.
    pub(crate) fn choose_decoder(&self) {
        // At the end there is nothing to go on with.
        if !self.failed.get() && !self.ended.get() {
            self.fell_back.set(false);
            self.reopen();
        }
    }

    /// Opens the stream anew, to go on where it is.
    fn reopen(&self) {
        self.next.set(Some(self.to(self.position())));
        self.seeking.set(None);
        self.prepared.set(false);
        self.buffering.set(false);
        self.applied.set(1.0);
        self.streams.take();
        self.collection.take();
        self.asked.set(None);
        self.lacking.take();
        (self.listener)(Event::Reopening);
        self.shut();
        let _ = self.playbin.set_state(gst::State::Paused);
        self.sync_state();
    }

    /// Takes the pipeline down, to be opened again.
    ///
    /// It gives up its outputs on the way back from `Paused`. One that failed
    /// before it had a first frame never got there, and would leave that out:
    /// GStreamer 1.24 then finds them in place when it opens the next time, and
    /// aborts the program. So it is told that it got there.
    fn shut(&self) {
        let (last, _, pending) = self.playbin.state(gst::ClockTime::ZERO);
        if last.is_err() && pending != gst::State::VoidPending {
            let _ = self.playbin.continue_state(gst::StateChangeSuccess::Success);
        }
        let _ = self.playbin.set_state(gst::State::Null);
    }

    pub(crate) fn facts(&self) -> Facts {
        let (streams, lacking) = (self.streams.borrow(), self.lacking.borrow());
        facts::of(&self.playbin, &streams, &lacking, self.fell_back.get())
    }

    /// Brings the pipeline to the state it should be in, given what the app
    /// wants and what the buffer allows.
    ///
    /// It is never left to go on to `Playing` by itself once it has a frame.
    /// When `Paused` is asked for in that moment, GStreamer takes it for the
    /// end of what played before, and a film just sent somewhere goes on as
    /// much further as it had played until then. So it is paused for a seek,
    /// and told to play when it waits for nothing any more.
    fn sync_state(&self) {
        if self.failed.get() {
            return;
        }
        let runs =
            self.playing.get() && !self.buffering.get() && !self.ended.get() && self.seeking.get().is_none();
        if !runs {
            let _ = self.playbin.set_state(gst::State::Paused);
        } else if !self.awaits_frame() {
            let _ = self.playbin.set_state(gst::State::Playing);
        }
        // Else the frame calls `on_async_done`, which comes back here.
    }

    /// Whether the pipeline has yet to get the frame it is to show: since it
    /// opened, since a seek, or since it was paused with none in hand.
    fn awaits_frame(&self) -> bool {
        let (_, _, pending) = self.playbin.state(gst::ClockTime::ZERO);
        pending == gst::State::Paused
    }

    /// Goes on from here at the speed asked for.
    ///
    /// The change is a flushing seek to where playback is. GStreamer can also
    /// change speed without one (`INSTANT_RATE_CHANGE`), but `scaletempo`
    /// takes its speed from the segment, which that leaves alone: at 4× it
    /// passes four seconds of sound a second on to the sink, unstretched.
    fn apply_rate(&self) {
        let seek = self.to(self.position());
        if self.seeking.get().is_some() {
            self.next.set(Some(seek));
        } else {
            self.start(seek);
        }
    }

    /// The seek to `to`, at the speed the app wants.
    fn to(&self, to: gst::ClockTime) -> Seek {
        Seek { to, rate: self.rate.get(), pictured: false }
    }

    fn start(&self, seek: Seek) {
        let _ = self.playbin.set_state(gst::State::Paused);
        self.rests.send(seek.to);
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
            self.began.set(Instant::now());
        } else {
            // A live or unseekable stream: it plays on from where it is.
            (self.listener)(Event::Seeked);
            self.sync_state();
        }
    }

    fn on_message(&self, message: &gst::Message) {
        use gst::MessageView;
        match message.view() {
            MessageView::AsyncDone(_) => self.on_async_done(),
            MessageView::StreamCollection(told) => {
                self.collection.replace(Some(told.stream_collection()));
                self.lacking.borrow_mut().look_through(&self.all_streams(), &self.choice);
            }
            MessageView::StreamsSelected(selected) => {
                self.streams.replace(selected.streams().collect());
            }
            MessageView::Element(_) => self.lacking.borrow_mut().hear(message),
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
                    error.src().map(|src| src.path_string().to_string()).unwrap_or_default(),
                    error.error(),
                    error.debug().unwrap_or_default()
                );
                if self.failed.get() {
                    return;
                }
                if self.card_failed(error) {
                    log::warn!("the graphics card cannot decode this: the processor goes on");
                    self.fell_back.set(true);
                    self.software.replace(Some(Software::hold()));
                    self.reopen();
                    return;
                }
                self.failed.set(true);
                self.software.take();
                let _ = self.playbin.set_state(gst::State::Null);
                (self.listener)(Event::Failed(error.error()));
            }
            _ => {}
        }
    }

    /// Whether the graphics card's decoder may be to blame for `error`, and the
    /// processor can still take its place.
    ///
    /// Its own errors say so. It can also just refuse what it is given, and
    /// then an element before it complains. What fails to be read fails
    /// whatever decodes it.
    fn card_failed(&self, error: &gst::message::Error) -> bool {
        if self.fell_back.get() {
            return false;
        }
        let decoder = self.decoder.upgrade().filter(decoders::is_hardware);
        let Some(decoder) = decoder else {
            return false;
        };
        let its_own = error.src().is_some_and(|src| src == &decoder || src.has_as_ancestor(&decoder));
        its_own || !error.error().is::<gst::ResourceError>()
    }

    /// The pipeline has a frame to show: after it opened, after a seek, or
    /// after a pause.
    fn on_async_done(&self) {
        if self.awaits_frame() {
            // That was the one before the seek under way.
            return;
        }
        if !self.prepared.replace(true) {
            self.on_open();
        } else if let Some(done) = self.seeking.take() {
            self.last.set(done.to);
            // One chosen on the way waited for this.
            let other_sound = self.take_choice();
            match self.next.take().or_else(|| self.for_its_picture(done)) {
                Some(seek) => self.start(seek),
                None if other_sound => self.start(self.to(done.to)),
                None => (self.listener)(Event::Seeked),
            }
        }
        self.sync_state();
    }

    /// The seek that puts the right picture on the screen, when `done` got
    /// there without it: to the moment that one came up. The way back from
    /// there follows, and leaves it where it is.
    fn for_its_picture(&self, done: Seek) -> Option<Seek> {
        let to = self.rests.missing().filter(|_| !done.pictured)?;
        self.next.set(Some(Seek { pictured: true, ..done }));
        Some(Seek { to, ..done })
    }

    /// The decoders are chosen, and it can seek.
    fn on_open(&self) {
        self.software.take();
        if !self.told.replace(true) {
            let has = |kind| {
                let streams = self.streams.borrow();
                streams.iter().any(|stream| stream.stream_type().contains(kind))
            };
            (self.listener)(Event::Prepared {
                has_audio: has(gst::StreamType::AUDIO),
                has_video: has(gst::StreamType::VIDEO),
                seekable: self.seekable(),
                duration: self.duration(),
            });
        }
        // One chosen while it opened may have come too late for that.
        let other_sound = self.take_choice();
        let rate = self.rate.get();
        match self.next.take() {
            Some(seek) => self.start(seek),
            // Unless it was sent somewhere just now, on being prepared.
            None if (rate != 1.0 || other_sound) && self.seeking.get().is_none() => {
                self.start(self.to(gst::ClockTime::ZERO));
            }
            None => {}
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

/// Has the decoder leave pictures made of two fields in the processor's
/// memory. `deinterlace` works there; on the graphics card it would let them
/// pass as they are, torn into lines wherever something moves.
fn keep_fields_in_memory(sink: &gst::Element, decoder: &Arc<glib::WeakRef<gst::Element>>) {
    let Some(pad) = sink.static_pad("sink") else {
        return;
    };
    let decoder = decoder.clone();
    // After the sink said what it takes.
    let answered = gst::PadProbeType::QUERY_DOWNSTREAM | gst::PadProbeType::PULL;
    pad.add_probe(answered, move |_, info| {
        let Some(gst::PadProbeData::Query(query)) = &mut info.data else {
            return gst::PadProbeReturn::Ok;
        };
        if let gst::QueryViewMut::Caps(query) = query.view_mut()
            && decoder.upgrade().is_some_and(|decoder| takes_fields(&decoder))
            && let Some(caps) = query.result_owned()
        {
            query.set_result(&without_card_memory(&caps));
        }
        gst::PadProbeReturn::Ok
    });
}

/// Whether what comes to `decoder` may be made of fields. For H.264 its parser
/// tells how pictures are coded, for older formats what they show.
fn takes_fields(decoder: &gst::Element) -> bool {
    // Its own pad has what comes to it only once it agreed.
    let before = decoder.static_pad("sink").and_then(|pad| pad.peer());
    let Some(caps) = before.and_then(|pad| pad.current_caps()) else {
        return false;
    };
    has_fields(&caps)
}

fn has_fields(caps: &gst::Caps) -> bool {
    caps.structure(0).is_some_and(|stream| {
        stream.get::<&str>("coded-picture-structure") == Ok("field")
            || stream.get::<&str>("interlace-mode").is_ok_and(|mode| mode != "progressive")
    })
}

fn without_card_memory(caps: &gst::Caps) -> gst::Caps {
    caps.iter_with_features()
        .filter(|(_, features)| facts::in_memory(features))
        .map(|(format, features)| (format.to_owned(), features.to_owned()))
        .collect()
}

/// Prepares the element `playbin` reads its address with, once it has one.
pub(crate) fn set_up_source(playbin: &gst::Element) {
    playbin.connect("source-setup", false, |args| {
        if let Some(source) = args.get(1).and_then(|v| v.get::<gst::Element>().ok()) {
            get_along_with_kadro(&source);
        }
        None
    });
}

/// Kadro streams remote files from a server of its own on the loopback
/// interface. A system-wide proxy cannot reach that, and `souphttpsrc` takes
/// `http_proxy` from the environment without its exceptions. And it gives up after
/// some seconds without an answer, though Kadro knows better how long to wait.
fn get_along_with_kadro(source: &gst::Element) {
    if !source.has_property_with_type("proxy", glib::Type::STRING)
        || !source.has_property_with_type("location", glib::Type::STRING)
    {
        return;
    }
    let location = source.property::<Option<String>>("location");
    if location.as_deref().is_some_and(is_loopback) {
        source.set_property("proxy", "");
        if source.has_property_with_type("timeout", glib::Type::U32) {
            source.set_property("timeout", 0u32);
        }
    }
}

fn is_loopback(uri: &str) -> bool {
    uri.starts_with("http://127.0.0.1:")
}

#[cfg(test)]
mod cards;
#[cfg(test)]
mod listed;
#[cfg(test)]
mod missing;
#[cfg(test)]
mod places;
#[cfg(test)]
mod short;
#[cfg(test)]
mod smooth;
#[cfg(test)]
mod sounds;
#[cfg(test)]
mod sparse;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod texts;
