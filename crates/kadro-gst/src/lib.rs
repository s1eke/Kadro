//! Kadro's GTK media backend.
//!
//! On Linux, NSH's `Video` plays through [`gtk::MediaFile`]. The GStreamer
//! implementation GTK ships has no playback speed, so `Video`'s `rate` does
//! nothing there. GTK looks its implementation up on a GIO extension point,
//! which is public API: this crate puts one of its own there, ahead of GTK's.
//! `Video` stays the component that plays; what decodes behind it is ours.
//!
//! What it adds to GTK's:
//!
//! - speed from 0.25× to 4× with the pitch kept (`scaletempo`);
//! - seeks that replace each other while one is under way, so dragging the
//!   seek bar never queues up work;
//! - loopback streams that never go through a system HTTP proxy;
//! - frames that stay on the graphics card from its decoder to the window, a
//!   switch for that decoder ([`set_hardware_decoding`]), and the processor
//!   going on in its place when it fails;
//! - HDR films in the light and the colours of a usual screen;
//! - what a stream is and how it is played ([`facts`](fn@facts));
//! - [`release`], which frees a decoder NSH keeps alive on purpose (it leaks
//!   the stream object on Wayland with GTK before 4.24.2).
//!
//! [`Stills`] takes pictures out of a video, for lists and the seek bar.
//!
//! The crate is empty on other systems.

#![cfg(target_os = "linux")]

mod decoders;
mod engine;
mod facts;
mod graphics;
mod media_file;
mod still;
mod streams;
mod tone;

use std::{cell::RefCell, collections::HashMap};

use gtk::{gio, glib, prelude::*};

pub use engine::{MAX_RATE, MIN_RATE};
pub use facts::{Audio, Facts, Range, Video};
use media_file::MediaFile;
pub use still::{StillError, Stills};

/// GTK's name for the extension point its media files come from
/// (`GTK_MEDIA_FILE_EXTENSION_POINT_NAME`).
const EXTENSION_POINT: &str = "gtk-media-file";

/// Above the priority of GTK's GStreamer implementation (10).
const PRIORITY: i32 = 100;

/// Why the backend could not be put in place. `Video` still plays without it,
/// at 1×, when GTK's own implementation is installed.
#[derive(Debug)]
pub enum InstallError {
    /// GStreamer itself did not start.
    GStreamer(glib::Error),
    /// An element the backend is made of is missing.
    MissingElement(&'static str),
    /// GTK is not initialised yet, or has no media extension point.
    NoExtensionPoint,
}

impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InstallError::GStreamer(error) => write!(f, "GStreamer did not start: {error}"),
            InstallError::MissingElement(name) => write!(
                f,
                "the GStreamer element `{name}` is missing \
                 (install gst-plugins-base and gst-plugins-good)"
            ),
            InstallError::NoExtensionPoint => {
                write!(f, "GTK has no media extension point (is GTK initialised?)")
            }
        }
    }
}

impl std::error::Error for InstallError {}

thread_local! {
    /// The streams open now. GTK runs on one thread, so do they.
    static STREAMS: RefCell<Vec<glib::WeakRef<MediaFile>>> = const { RefCell::new(Vec::new()) };
    /// The speed asked for by source, kept for a stream that opens later.
    static RATES: RefCell<HashMap<String, f64>> = RefCell::new(HashMap::new());
}

/// Starts GStreamer and checks that what the backend is made of is there.
///
/// It may run on any thread. The first run on a machine reads every plug-in,
/// which can take seconds: call it off the UI thread, then [`install`].
pub fn prepare() -> Result<(), InstallError> {
    gst::init().map_err(InstallError::GStreamer)?;
    // Ours, also where the system has one: which formats it takes and how it
    // draws them differs with its version. Only one that this process already
    // loaded cannot be replaced.
    if glib::Type::from_name("GstGtk4PaintableSink").is_none() {
        gstgtk4::plugin_register_static()
            .map_err(|_| InstallError::MissingElement("gtk4paintablesink"))?;
    }
    // The system's own where it has one. No other decoder of the processor
    // plays AV1 in 4K.
    if gst::ElementFactory::find("dav1ddec").is_none()
        && let Err(error) = gstdav1d::plugin_register_static()
    {
        log::warn!("AV1 is left to the system's decoders: {error}");
    }
    for name in ["playbin3", "scaletempo", "audioconvert", "videoconvert"] {
        if gst::ElementFactory::find(name).is_none() {
            return Err(InstallError::MissingElement(name));
        }
    }
    decoders::apply();
    Ok(())
}

/// Puts the backend in place for every [`gtk::MediaFile`] made from now on.
///
/// Call it on GTK's thread, after GTK is initialised and before the first
/// video. Calling it again does nothing.
pub fn install() -> Result<(), InstallError> {
    let point = gio::IOExtensionPoint::lookup(EXTENSION_POINT);
    let point = point.ok_or(InstallError::NoExtensionPoint)?;
    if point.extension_by_name(media_file::EXTENSION).is_some() {
        return Ok(());
    }
    prepare()?;
    gio::IOExtensionPoint::implement(
        EXTENSION_POINT,
        MediaFile::static_type(),
        media_file::EXTENSION,
        PRIORITY,
    );
    log::info!("kadro media backend: {}", gst::version_string());
    Ok(())
}

/// Plays `source` at `rate` (clamped to [`MIN_RATE`]..=[`MAX_RATE`]), now and
/// whenever it opens again until [`release`].
///
/// `source` is what `Video`'s `src` was given: a path or a URI.
pub fn set_rate(source: &str, rate: f64) {
    let rate = engine::clamp_rate(rate);
    let uri = uri_of(source);
    RATES.with_borrow_mut(|rates| rates.insert(uri.clone(), rate));
    for stream in streams_of(&uri) {
        stream.set_rate(rate);
    }
}

/// Stops the streams playing `source` and frees their decoders.
///
/// Call it when the `Video` showing `source` goes. Where NSH also closes the
/// stream itself, this does nothing more.
pub fn release(source: &str) {
    let uri = uri_of(source);
    RATES.with_borrow_mut(|rates| rates.remove(&uri));
    for stream in streams_of(&uri) {
        stream.shut_down();
    }
}

/// The number of streams with a live pipeline, for tests and diagnostics.
pub fn open_streams() -> usize {
    STREAMS.with_borrow(|streams| {
        streams
            .iter()
            .filter_map(glib::WeakRef::upgrade)
            .filter(MediaFile::is_live)
            .count()
    })
}

/// Lets the graphics card decode video (it does, unless told otherwise), or
/// leaves it all to the processor. Streams that are open go on where they are
/// with the other decoder.
///
/// Call it on GTK's thread. It may come before [`prepare`].
pub fn set_hardware_decoding(on: bool) {
    if !decoders::set(on) {
        return;
    }
    let open = STREAMS.with_borrow(|streams| {
        streams.iter().filter_map(glib::WeakRef::upgrade).collect::<Vec<_>>()
    });
    for stream in open {
        stream.choose_decoder();
    }
}

/// What the stream playing `source` is and how it is played, if one does.
pub fn facts(source: &str) -> Option<Facts> {
    streams_of(&uri_of(source)).iter().find_map(MediaFile::facts)
}

/// The URI GTK gives the stream of `source`: NSH takes what has a scheme as a
/// URI and the rest as a path.
fn uri_of(source: &str) -> String {
    let file = if source.contains("://") {
        gio::File::for_uri(source)
    } else {
        gio::File::for_path(source)
    };
    file.uri().into()
}

fn streams_of(uri: &str) -> Vec<MediaFile> {
    STREAMS.with_borrow_mut(|streams| {
        streams.retain(|stream| stream.upgrade().is_some());
        streams
            .iter()
            .filter_map(glib::WeakRef::upgrade)
            .filter(|stream| stream.uri().as_deref() == Some(uri))
            .collect()
    })
}

/// Remembers a stream that opened, and says which speed it starts at.
fn track(stream: &MediaFile, uri: &str) -> f64 {
    STREAMS.with_borrow_mut(|streams| {
        streams.retain(|known| known.upgrade().is_some_and(|known| &known != stream));
        streams.push(stream.downgrade());
    });
    RATES.with_borrow(|rates| rates.get(uri).copied().unwrap_or(1.0))
}

#[cfg(test)]
mod tests {
    use gst::prelude::*;

    #[test]
    fn plays_av1_with_the_fastest_decoder_of_the_processor() {
        super::prepare().unwrap();
        let rank = |name: &str| gst::ElementFactory::find(name).map(|decoder| decoder.rank());
        let ours = rank("dav1ddec").unwrap();
        assert!(rank("av1dec").is_none_or(|slow| slow < ours));
        // The graphics card still comes first.
        for card in ["nvav1dec", "vaav1dec"] {
            assert!(rank(card).is_none_or(|card| card > ours), "{card}");
        }
    }
}
