//! The [`gtk::MediaFile`] GTK makes when anything in the app opens a video.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use gst::prelude::*;
use gtk::{gdk, gio, glib, prelude::*, subclass::prelude::*};

use crate::{
    engine::{Engine, Event},
    facts::Facts,
    graphics,
    streams::Sound,
    tone::filter::{ToneFilter, offer_textures},
};

/// The backend's name on GTK's extension point (`GTK_MEDIA=kadro` picks it).
pub(crate) const EXTENSION: &str = "kadro";

/// How often the stream's position is brought up to date while it plays:
/// often enough that a subtitle appears with its line.
const TICK: Duration = Duration::from_millis(33);

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct MediaFile {
        pub(super) engine: RefCell<Option<Rc<Engine>>>,
        /// What `gtk4paintablesink` draws the current frame with.
        pub(super) frame: RefCell<Option<gdk::Paintable>>,
        /// The last picture of the decoder before, until the next has one.
        held: RefCell<Option<gdk::Paintable>>,
        frame_handlers: RefCell<Vec<glib::SignalHandlerId>>,
        tick: RefCell<Option<glib::SourceId>>,
        audio: Cell<Option<(bool, f64)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MediaFile {
        const NAME: &'static str = "KadroMediaFile";
        type Type = super::MediaFile;
        type ParentType = gtk::MediaFile;
        type Interfaces = (gdk::Paintable,);
    }

    impl ObjectImpl for MediaFile {
        fn dispose(&self) {
            self.shut_down();
        }
    }

    impl MediaFileImpl for MediaFile {
        fn open(&self) {
            self.shut_down();
            let stream = self.obj();
            let Some(uri) = stream.uri() else {
                // GTK also takes an input stream; NSH never gives one.
                stream.set_error(unsupported("Kadro plays files and URLs only"));
                return;
            };
            let wish = crate::track(&stream, &uri);
            let sink = match video_sink() {
                Ok((sink, frame)) => {
                    self.show(frame);
                    sink
                }
                Err(error) => {
                    stream.set_error(unsupported(&error.message));
                    return;
                }
            };
            let weak = stream.downgrade();
            let engine = Engine::open(&uri, &sink, None, wish.rate, move |event| {
                if let Some(stream) = weak.upgrade() {
                    stream.imp().on_event(event);
                }
            });
            match engine {
                Ok(engine) => {
                    if let Some((muted, volume)) = self.audio.get() {
                        engine.set_audio(muted, volume);
                    }
                    if let Some(sound) = wish.sound {
                        engine.choose_sound(sound);
                    }
                    self.engine.replace(Some(engine));
                }
                Err(error) => stream.set_error(unsupported(&error.message)),
            }
        }

        fn close(&self) {
            self.shut_down();
        }
    }

    impl MediaStreamImpl for MediaFile {
        fn play(&self) -> bool {
            let Some(engine) = self.engine() else {
                return false;
            };
            engine.play();
            self.start_ticking();
            true
        }

        fn pause(&self) {
            self.stop_ticking();
            if let Some(engine) = self.engine() {
                engine.pause();
            }
            self.report_position();
        }

        fn seek(&self, timestamp: i64) {
            if let Some(engine) = self.engine() {
                engine.seek(clock_time(timestamp));
            }
        }

        fn update_audio(&self, muted: bool, volume: f64) {
            self.audio.set(Some((muted, volume)));
            if let Some(engine) = self.engine() {
                engine.set_audio(muted, volume);
            }
        }

        // The sink takes GTK's GL context itself: nothing to do per surface.
        fn realize(&self, _surface: gdk::Surface) {}
        fn unrealize(&self, _surface: gdk::Surface) {}
    }

    impl PaintableImpl for MediaFile {
        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            if let Some(picture) = self.picture() {
                picture.snapshot(snapshot, width, height);
            }
        }

        fn current_image(&self) -> gdk::Paintable {
            match self.picture() {
                Some(picture) => picture.current_image(),
                None => gdk::Paintable::new_empty(0, 0),
            }
        }

        fn flags(&self) -> gdk::PaintableFlags {
            gdk::PaintableFlags::empty()
        }

        fn intrinsic_width(&self) -> i32 {
            self.picture().map_or(0, |picture| picture.intrinsic_width())
        }

        fn intrinsic_height(&self) -> i32 {
            self.picture().map_or(0, |picture| picture.intrinsic_height())
        }

        fn intrinsic_aspect_ratio(&self) -> f64 {
            self.picture().map_or(0.0, |picture| picture.intrinsic_aspect_ratio())
        }
    }

    impl MediaFile {
        /// The pipeline, without holding the cell: what it calls may close it.
        pub(super) fn engine(&self) -> Option<Rc<Engine>> {
            self.engine.borrow().clone()
        }

        /// What there is to see.
        fn picture(&self) -> Option<gdk::Paintable> {
            self.held.borrow().clone().or_else(|| self.frame.borrow().clone())
        }

        fn show(&self, frame: gdk::Paintable) {
            let stream = self.obj();
            let contents = stream.downgrade();
            let size = stream.downgrade();
            let handlers = vec![
                frame.connect_invalidate_contents(move |frame| {
                    let Some(stream) = contents.upgrade() else {
                        return;
                    };
                    let held = &stream.imp().held;
                    if held.borrow().is_some() {
                        if frame.intrinsic_width() == 0 {
                            return;
                        }
                        held.take();
                        stream.invalidate_size();
                    }
                    stream.invalidate_contents();
                }),
                frame.connect_invalidate_size(move |_| {
                    let stream = size.upgrade();
                    if let Some(stream) = stream.filter(|s| s.imp().held.borrow().is_none()) {
                        stream.invalidate_size();
                    }
                }),
            ];
            self.frame_handlers.replace(handlers);
            self.frame.replace(Some(frame));
        }

        fn on_event(&self, event: Event) {
            let stream = self.obj();
            match event {
                Event::Prepared {
                    has_audio,
                    has_video,
                    seekable,
                    duration,
                } => stream.stream_prepared(
                    has_audio,
                    has_video,
                    seekable,
                    duration.useconds() as i64,
                ),
                Event::Reopening => {
                    // One that is held already is still the last there was.
                    let picture = self.picture();
                    if let Some(picture) = picture.filter(|picture| picture.intrinsic_width() > 0) {
                        self.held.replace(Some(picture.current_image()));
                    }
                }
                Event::Seeked => {
                    self.report_position();
                    if stream.is_seeking() {
                        stream.seek_success();
                    }
                }
                Event::Ended if stream.is_loop() => {
                    if let Some(engine) = self.engine() {
                        engine.seek(gst::ClockTime::ZERO);
                        engine.play();
                    }
                }
                Event::Ended => {
                    self.stop_ticking();
                    self.report_position();
                    stream.stream_ended();
                }
                Event::Failed(error) => {
                    self.stop_ticking();
                    if stream.error().is_none() {
                        stream.set_error(error);
                    }
                }
            }
        }

        fn start_ticking(&self) {
            if self.tick.borrow().is_some() {
                return;
            }
            let weak = self.obj().downgrade();
            let source = glib::timeout_add_local(TICK, move || match weak.upgrade() {
                Some(stream) => {
                    stream.imp().report_position();
                    glib::ControlFlow::Continue
                }
                None => glib::ControlFlow::Break,
            });
            self.tick.replace(Some(source));
        }

        fn stop_ticking(&self) {
            if let Some(source) = self.tick.take() {
                source.remove();
            }
        }

        fn report_position(&self) {
            let stream = self.obj();
            if let Some(engine) = self.engine()
                && stream.is_prepared()
            {
                stream.update(engine.position().useconds() as i64);
            }
        }

        /// Frees the pipeline. The last frame stays, for what still shows it.
        pub(super) fn shut_down(&self) {
            self.stop_ticking();
            if let Some(frame) = &*self.frame.borrow() {
                for handler in self.frame_handlers.take() {
                    frame.disconnect(handler);
                }
            }
            let still = self.picture().map(|picture| picture.current_image());
            self.held.take();
            self.frame.replace(still);
            drop(self.engine.take());
        }

        /// The same when nobody will look any more. The picture goes as well:
        /// it keeps the graphics card's thread.
        pub(super) fn leave(&self) {
            self.shut_down();
            self.frame.take();
        }
    }
}

glib::wrapper! {
    pub struct MediaFile(ObjectSubclass<imp::MediaFile>)
        @extends gtk::MediaFile, gtk::MediaStream,
        @implements gdk::Paintable;
}

impl MediaFile {
    pub(crate) fn uri(&self) -> Option<String> {
        Some(self.file()?.uri().into())
    }

    pub(crate) fn set_rate(&self, rate: f64) {
        if let Some(engine) = self.imp().engine() {
            engine.set_rate(rate);
        }
    }

    pub(crate) fn choose_sound(&self, sound: usize) {
        if let Some(engine) = self.imp().engine() {
            engine.choose_sound(sound);
        }
    }

    pub(crate) fn sounds(&self) -> Option<Vec<Sound>> {
        Some(self.imp().engine()?.sounds())
    }

    pub(crate) fn shut_down(&self) {
        self.imp().shut_down();
    }

    pub(crate) fn leave(&self) {
        self.imp().leave();
    }

    pub(crate) fn choose_decoder(&self) {
        if let Some(engine) = self.imp().engine() {
            engine.choose_decoder();
        }
    }

    pub(crate) fn facts(&self) -> Option<Facts> {
        Some(self.imp().engine()?.facts())
    }

    pub(crate) fn is_live(&self) -> bool {
        self.imp().engine.borrow().is_some()
    }
}

/// The sink that hands frames to GTK, and the paintable that draws them. With
/// GL, frames stay on the GPU from the decoder to the window.
fn video_sink() -> Result<(gst::Element, gdk::Paintable), glib::BoolError> {
    let sink = gst::ElementFactory::make("gtk4paintablesink").build()?;
    let frame = sink.property::<gdk::Paintable>("paintable");
    let has_gl = frame
        .property::<Option<gdk::GLContext>>("gl-context")
        .is_some();
    let make = |name: &str| gst::ElementFactory::make(name).build();
    let chain = if has_gl && gst::ElementFactory::find("glupload").is_some() {
        graphics::match_gtk(&sink);
        let upload = make("glupload")?;
        offer_textures(&upload);
        // As `glsinkbin` has it, with HDR in between.
        vec![upload, ToneFilter::new().upcast(), make("glcolorconvert")?, sink]
    } else {
        vec![make("videoconvert")?, sink]
    };
    let bin = gst::Bin::new();
    bin.add_many(&chain)?;
    gst::Element::link_many(&chain)?;
    let pad = chain[0]
        .static_pad("sink")
        .ok_or_else(|| glib::bool_error!("the first element has no sink pad"))?;
    bin.add_pad(&gst::GhostPad::with_target(&pad)?)?;
    Ok((bin.upcast(), frame))
}

fn clock_time(microseconds: i64) -> gst::ClockTime {
    gst::ClockTime::from_useconds(microseconds.max(0) as u64)
}

fn unsupported(message: &str) -> glib::Error {
    glib::Error::new(gio::IOErrorEnum::NotSupported, message)
}
