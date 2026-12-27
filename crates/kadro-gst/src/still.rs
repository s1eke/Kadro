//! Still pictures out of a video: for lists, and for the seek bar.

use std::{
    sync::atomic::{AtomicU32, Ordering},
    time::Instant,
};

use gst::prelude::*;

use crate::{
    decoders::{self, Software},
    engine,
};

/// How long a video may take to open, or to get to another place. A picture
/// is not worth a longer wait.
const PATIENCE: gst::ClockTime = gst::ClockTime::from_seconds(12);

/// Below this many bytes for each 1000 pixels a JPEG shows next to nothing:
/// a black or white frame.
const EMPTY: usize = 40;

/// How many videos are open for pictures.
static OPEN: AtomicU32 = AtomicU32::new(0);

/// Why there is no picture.
#[derive(Debug)]
pub enum StillError {
    /// An element of the pipeline is missing.
    Pipeline(gst::glib::BoolError),
    /// The video could not be opened or decoded.
    Failed(gst::glib::Error),
    /// It took too long.
    Timeout,
    /// The file has no picture (music).
    NoPicture,
}

impl std::fmt::Display for StillError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StillError::Pipeline(error) => write!(f, "{error}"),
            StillError::Failed(error) => write!(f, "{error}"),
            StillError::Timeout => write!(f, "it took too long"),
            StillError::NoPicture => write!(f, "there is no picture in it"),
        }
    }
}

impl std::error::Error for StillError {}

/// A video opened to take pictures out of it.
///
/// Its methods wait for the decoder: call them off the UI thread, one at a
/// time. [`prepare`](crate::prepare) must have run.
pub struct Stills {
    playbin: gst::Element,
    sink: gst_app::AppSink,
    bus: gst::Bus,
}

impl Stills {
    /// Opens the video at `uri`. Its pictures are `width` wide, or as large
    /// as the video when `None`.
    pub fn open(uri: &str, width: Option<u32>) -> Result<Self, StillError> {
        let stills = Self::build(uri, width)?;
        let Err(error) = stills.start() else {
            return Ok(stills);
        };
        // Where the graphics card fails, the processor may not.
        let decoder = decoders::of(&stills.playbin);
        if !matches!(error, StillError::Failed(_))
            || !decoder.as_ref().is_some_and(decoders::is_hardware)
        {
            return Err(error);
        }
        drop(stills);
        let _software = Software::hold();
        let stills = Self::build(uri, width)?;
        stills.start()?;
        Ok(stills)
    }

    fn build(uri: &str, width: Option<u32>) -> Result<Self, StillError> {
        let size = match width {
            // The height follows from the picture's shape.
            Some(width) => format!(
                "videoconvertscale ! video/x-raw,width={},pixel-aspect-ratio=1/1",
                width.max(16)
            ),
            None => "videoconvertscale ! video/x-raw,pixel-aspect-ratio=1/1".to_owned(),
        };
        let quality = if width.is_some() { 82 } else { 95 };
        let description = format!(
            "videoflip method=automatic ! {size} ! jpegenc quality={quality} \
             ! appsink name=stills sync=false max-buffers=1"
        );
        let bin = gst::parse::bin_from_description(&description, true)
            .map_err(StillError::Failed)?;
        let sink = bin
            .by_name("stills")
            .and_downcast::<gst_app::AppSink>()
            .expect("the bin has an appsink");
        let playbin = gst::ElementFactory::make("playbin3")
            .property("uri", uri)
            .property("video-sink", &bin)
            .build()
            .map_err(StillError::Pipeline)?;
        playbin.set_property_from_str("flags", "video+deinterlace");
        engine::set_up_source(&playbin);
        let bus = playbin.bus().expect("a playbin has a bus");
        OPEN.fetch_add(1, Ordering::Relaxed);
        Ok(Stills { playbin, sink, bus })
    }

    fn start(&self) -> Result<(), StillError> {
        if self.playbin.set_state(gst::State::Paused).is_err() {
            // The bus knows more.
            self.settle()?;
            return Err(StillError::NoPicture);
        }
        self.settle()
    }

    /// The video's length in seconds.
    pub fn duration(&self) -> Option<f64> {
        let duration = self.playbin.query_duration::<gst::ClockTime>()?;
        Some(duration.seconds_f64()).filter(|duration| *duration > 0.0)
    }

    /// The picture at `time`, as a JPEG: that of the keyframe before it, or
    /// the very one when `exact`, which takes longer.
    pub fn at(&self, time: f64, exact: bool) -> Result<Vec<u8>, StillError> {
        let how = if exact {
            gst::SeekFlags::ACCURATE
        } else {
            gst::SeekFlags::KEY_UNIT | gst::SeekFlags::SNAP_BEFORE
        };
        let to = gst::ClockTime::from_seconds_f64(time.max(0.0));
        // One that cannot seek still has the picture it opened with.
        if self.playbin.seek_simple(gst::SeekFlags::FLUSH | how, to).is_ok() {
            self.settle()?;
        }
        self.picture()
    }

    /// A picture that says something about the video: not the black or the
    /// logos most begin with.
    pub fn telling(&self) -> Result<Vec<u8>, StillError> {
        let Some(duration) = self.duration() else {
            return self.picture();
        };
        let mut best = Vec::new();
        for part in [0.12, 0.3, 0.55] {
            match self.at(duration * part, false) {
                Ok(picture) if !self.is_empty(&picture) => return Ok(picture),
                Ok(picture) if picture.len() > best.len() => best = picture,
                Ok(_) => {}
                Err(error) if best.is_empty() => return Err(error),
                Err(_) => break,
            }
        }
        Ok(best)
    }

    fn is_empty(&self, picture: &[u8]) -> bool {
        let caps = self.sink.static_pad("sink").and_then(|pad| pad.current_caps());
        let pixels = caps.and_then(|caps| {
            let picture = caps.structure(0)?;
            let width: i32 = picture.get("width").ok()?;
            let height: i32 = picture.get("height").ok()?;
            Some((width * height) as usize)
        });
        pixels.is_some_and(|pixels| picture.len() < pixels * EMPTY / 1000)
    }

    fn picture(&self) -> Result<Vec<u8>, StillError> {
        let sample = self
            .sink
            .try_pull_preroll(gst::ClockTime::from_seconds(2))
            .ok_or(StillError::NoPicture)?;
        let buffer = sample.buffer().ok_or(StillError::NoPicture)?;
        let map = buffer.map_readable().map_err(StillError::Pipeline)?;
        Ok(map.as_slice().to_vec())
    }

    /// Waits until the pipeline stands still with a picture.
    fn settle(&self) -> Result<(), StillError> {
        let deadline = Instant::now() + PATIENCE.into();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let left = gst::ClockTime::try_from(left).unwrap_or(gst::ClockTime::ZERO);
            let message = self.bus.timed_pop_filtered(
                left,
                &[
                    gst::MessageType::AsyncDone,
                    gst::MessageType::Error,
                    gst::MessageType::Eos,
                ],
            );
            match message.as_ref().map(|message| message.view()) {
                Some(gst::MessageView::AsyncDone(_)) => return Ok(()),
                Some(gst::MessageView::Eos(_)) => return Ok(()),
                Some(gst::MessageView::Error(error)) => {
                    return Err(StillError::Failed(error.error()));
                }
                Some(_) => {}
                None => return Err(StillError::Timeout),
            }
        }
    }
}

impl Drop for Stills {
    fn drop(&mut self) {
        let _ = self.playbin.set_state(gst::State::Null);
        if OPEN.fetch_sub(1, Ordering::Relaxed) == 1 {
            give_back();
        }
    }
}

/// Hands the memory decoders are done with back to the system. The C library
/// would keep it for the next ones: hundreds of megabytes, after a folder of
/// films.
fn give_back() {
    #[cfg(target_env = "gnu")]
    // SAFETY: it takes its own locks, and may be called at any time.
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ten seconds of a test picture, black for the first `black` of them.
    fn film(name: &str, size: (u32, u32), black: u32) -> String {
        gst::init().unwrap();
        let folder = std::env::temp_dir().join(format!("kadro-still-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        let (width, height) = size;
        let picture = |pattern: &str, frames: u32| {
            format!(
                "videotestsrc pattern={pattern} num-buffers={frames} \
                 ! video/x-raw,width={width},height={height},framerate=10/1 ! joined. "
            )
        };
        let mut description = format!(
            "concat name=joined ! videoconvert ! jpegenc ! matroskamux ! filesink location={} ",
            path.display()
        );
        if black > 0 {
            description += &picture("black", black * 10);
        }
        description += &picture("snow", (10 - black) * 10);
        let pipeline = gst::parse::launch(&description).unwrap();
        pipeline.set_state(gst::State::Playing).unwrap();
        let bus = pipeline.bus().unwrap();
        let end = bus.timed_pop_filtered(
            gst::ClockTime::from_seconds(30),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        );
        assert!(matches!(end.unwrap().view(), gst::MessageView::Eos(_)));
        pipeline.set_state(gst::State::Null).unwrap();
        gst::glib::filename_to_uri(&path, None).unwrap().into()
    }

    /// The size in a JPEG's frame header.
    fn size_of(jpeg: &[u8]) -> (u16, u16) {
        assert_eq!(&jpeg[..2], [0xFF, 0xD8], "a JPEG");
        let mut at = 2;
        loop {
            let (kind, len) = (jpeg[at + 1], u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
            if matches!(kind, 0xC0..=0xC2) {
                let read = |i| u16::from_be_bytes([jpeg[at + i], jpeg[at + i + 1]]);
                return (read(7), read(5));
            }
            at += 2 + len as usize;
        }
    }

    #[test]
    fn takes_pictures_of_the_size_asked_for() {
        let film = film("size.mkv", (640, 360), 0);
        let stills = Stills::open(&film, Some(320)).unwrap();
        assert!((stills.duration().unwrap() - 10.0).abs() < 0.2);
        let first = stills.at(1.0, false).unwrap();
        let second = stills.at(8.0, true).unwrap();
        assert_eq!(size_of(&first), (320, 180));
        assert_ne!(first, second);
        let whole = Stills::open(&film, None).unwrap();
        assert_eq!(size_of(&whole.at(2.0, true).unwrap()), (640, 360));
    }

    #[test]
    fn skips_the_black_a_film_begins_with() {
        let film = film("black.mkv", (640, 360), 2);
        let stills = Stills::open(&film, Some(320)).unwrap();
        let black = stills.at(0.5, false).unwrap();
        assert!(stills.is_empty(&black), "{} bytes", black.len());
        let telling = stills.telling().unwrap();
        assert!(!stills.is_empty(&telling), "{} bytes", telling.len());
    }

    #[test]
    fn says_when_there_is_no_picture() {
        gst::init().unwrap();
        assert!(matches!(
            Stills::open("file:///nowhere/film.mkv", Some(320)),
            Err(StillError::Failed(_))
        ));
    }
}
