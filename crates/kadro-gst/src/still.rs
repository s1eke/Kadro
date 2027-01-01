//! Still pictures out of a video: for lists, and for the seek bar.

use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

use gst::prelude::*;

use crate::{
    decoders::{self, Software},
    ends, engine,
    rests::Rests,
    speakers, streams,
    tone::Tone,
};

/// How long a video may take to open, or to get to another place. A picture
/// is not worth a longer wait.
const PATIENCE: gst::ClockTime = gst::ClockTime::from_seconds(12);

/// The videos open for pictures.
static OPEN: Mutex<Open> = Mutex::new(Open { playbins: Vec::new(), left: false });

struct Open {
    playbins: Vec<gst::Element>,
    /// The program ends: none starts any more.
    left: bool,
}

fn open() -> MutexGuard<'static, Open> {
    OPEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Stops them all for good, whoever waits for them: the program ends.
pub(crate) fn leave() {
    let playbins = {
        let mut open = open();
        open.left = true;
        std::mem::take(&mut open.playbins)
    };
    for playbin in playbins {
        let _ = playbin.set_state(gst::State::Null);
    }
}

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
    /// Nobody waits for it any more: see [`Stopper`].
    Stopped,
    /// The program ends.
    Leaving,
}

impl std::fmt::Display for StillError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StillError::Pipeline(error) => write!(f, "{error}"),
            StillError::Failed(error) => write!(f, "{error}"),
            StillError::Timeout => write!(f, "it took too long"),
            StillError::NoPicture => write!(f, "there is no picture in it"),
            StillError::Stopped => write!(f, "nobody waits for it any more"),
            StillError::Leaving => write!(f, "the program ends"),
        }
    }
}

impl std::error::Error for StillError {}

/// Has a [`Stills`] give up what it waits for, from another thread. It may be of
/// no more use then.
#[derive(Clone)]
pub struct Stopper(gst::Bus);

impl Stopper {
    pub fn stop(&self) {
        let nothing = gst::Structure::new_empty("kadro-stop");
        // It is refused once the pipeline is down.
        let _ = self.0.post(gst::message::Application::new(nothing));
    }
}

/// A video opened to take pictures out of it.
///
/// Its methods wait for the decoder: call them off the UI thread, one at a
/// time. [`prepare`](crate::prepare) must have run.
pub struct Stills {
    playbin: gst::Element,
    sink: gst_app::AppSink,
    bus: gst::Bus,
    rests: Rests,
}

impl Stills {
    /// Opens the video at `uri`. Its pictures are as large as the video, but at
    /// most `width` wide.
    pub fn open(uri: &str, width: Option<u32>) -> Result<Self, StillError> {
        let stills = Self::build(uri, width)?;
        let Err(error) = stills.start() else {
            return Ok(stills);
        };
        // Where the graphics card fails, the processor may not.
        let decoder = decoders::of(&stills.playbin);
        if !matches!(error, StillError::Failed(_)) || !decoder.as_ref().is_some_and(decoders::is_hardware) {
            return Err(error);
        }
        drop(stills);
        let _software = Software::hold();
        let stills = Self::build(uri, width)?;
        stills.start()?;
        Ok(stills)
    }

    fn build(uri: &str, width: Option<u32>) -> Result<Self, StillError> {
        let (bin, sink) = taker(width)?;
        let playbin = gst::ElementFactory::make("playbin3")
            .property("uri", uri)
            .property("video-sink", &bin)
            .build()
            .map_err(StillError::Pipeline)?;
        playbin.set_property_from_str("flags", "video+deinterlace");
        engine::set_up_source(&playbin);
        streams::pick(&playbin, None);
        speakers::find(&playbin);
        ends::hold_back(&playbin);
        let rests = Rests::default();
        let watching = rests.clone();
        decoders::watch(&playbin, move |decoder| watching.watch(decoder, bin.upcast_ref()));
        let bus = playbin.bus().expect("a playbin has a bus");
        Ok(Stills { playbin, sink, bus, rests })
    }

    fn start(&self) -> Result<(), StillError> {
        let started = {
            let mut open = open();
            if open.left {
                return Err(StillError::Leaving);
            }
            open.playbins.push(self.playbin.clone());
            self.playbin.set_state(gst::State::Paused)
        };
        if started.is_err() {
            // The bus knows more.
            self.settle()?;
            return Err(StillError::NoPicture);
        }
        self.settle()
    }

    /// What stops [`at`](Self::at).
    pub fn stopper(&self) -> Stopper {
        Stopper(self.bus.clone())
    }

    /// The video's length in seconds.
    pub fn duration(&self) -> Option<f64> {
        let duration = self.playbin.query_duration::<gst::ClockTime>()?;
        Some(duration.seconds_f64()).filter(|duration| *duration > 0.0)
    }

    /// The picture at `time`, as a JPEG: that of the keyframe before it, or
    /// the very one when `exact`, which takes longer.
    pub fn at(&self, time: f64, exact: bool) -> Result<Vec<u8>, StillError> {
        let to = gst::ClockTime::from_seconds_f64(time.max(0.0));
        if !exact {
            self.go(to, gst::SeekFlags::KEY_UNIT | gst::SeekFlags::SNAP_BEFORE)?;
            return self.picture();
        }
        self.rests.send(to);
        self.go(to, gst::SeekFlags::ACCURATE)?;
        if let Some(due) = self.rests.missing() {
            self.go(due, gst::SeekFlags::ACCURATE)?;
        }
        self.picture()
    }

    /// Goes to `to`. A video that cannot do that still has the picture it
    /// opened with.
    fn go(&self, to: gst::ClockTime, how: gst::SeekFlags) -> Result<(), StillError> {
        match self.playbin.seek_simple(gst::SeekFlags::FLUSH | how, to) {
            Ok(()) => self.settle(),
            Err(_) => Ok(()),
        }
    }

    /// A picture that says something about the video: not the black or the
    /// logos most begin with, which `is_empty` knows.
    pub fn telling(&self, is_empty: impl Fn(&[u8]) -> bool) -> Result<Vec<u8>, StillError> {
        let Some(duration) = self.duration() else {
            return self.picture();
        };
        let mut best = Vec::new();
        for part in [0.12, 0.3, 0.55] {
            match self.at(duration * part, false) {
                Ok(picture) if !is_empty(&picture) => return Ok(picture),
                Ok(picture) if picture.len() > best.len() => best = picture,
                Ok(_) => {}
                Err(error) if best.is_empty() => return Err(error),
                Err(_) => break,
            }
        }
        Ok(best)
    }

    fn picture(&self) -> Result<Vec<u8>, StillError> {
        let sample =
            self.sink.try_pull_preroll(gst::ClockTime::from_seconds(2)).ok_or(StillError::NoPicture)?;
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
                    gst::MessageType::Application,
                ],
            );
            match message.as_ref().map(|message| message.view()) {
                Some(gst::MessageView::AsyncDone(_)) => return Ok(()),
                Some(gst::MessageView::Eos(_)) => return Ok(()),
                Some(gst::MessageView::Error(error)) => {
                    return Err(StillError::Failed(error.error()));
                }
                Some(gst::MessageView::Application(_)) => return Err(StillError::Stopped),
                Some(_) => {}
                None => return Err(StillError::Timeout),
            }
        }
    }
}

impl Drop for Stills {
    fn drop(&mut self) {
        let _ = self.playbin.set_state(gst::State::Null);
        let mut open = open();
        open.playbins.retain(|playbin| *playbin != self.playbin);
        if open.playbins.is_empty() {
            give_back();
        }
    }
}

/// Where the video goes: a JPEG of the frame it stands at.
fn taker(width: Option<u32>) -> Result<(gst::Bin, gst_app::AppSink), StillError> {
    // The height follows from the picture's shape.
    let mut size =
        gst::Caps::builder("video/x-raw").field("pixel-aspect-ratio", gst::Fraction::new(1, 1)).build();
    if let Some(width) = width {
        size.make_mut().set("width", gst::IntRange::new(1, width.max(16) as i32));
    }
    let quality = if width.is_some() { 82 } else { 95 };
    // The first element takes all kinds of pictures. Without it what comes
    // before the bin would make them fit, and HDR would not be told as such.
    // A JPEG's values go from 0 to 255, and its colours are those of standard
    // definition: the encoder does not see to that.
    let description = format!(
        "videoconvert name=film ! videoflip method=automatic \
         ! videoconvertscale ! capsfilter name=size \
         ! videoconvert ! video/x-raw,format=I420,colorimetry=1:4:0:0 \
         ! jpegenc quality={quality} ! appsink name=stills sync=false max-buffers=1"
    );
    let bin = gst::parse::bin_from_description(&description, true).map_err(StillError::Failed)?;
    // In eight bits every step of the way rounds down: nothing to see in a
    // small picture, but a saved frame is to look as it did on the screen.
    let mut fine = size.clone();
    fine.make_mut().set("format", "RGBA64_LE");
    // From YUV to YUV GStreamer only copies the values if the film has the
    // colours of standard definition too: black would be 16, and white 235.
    size.make_mut().set("format", "BGRx");
    show_as_usual(&bin, if width.is_some() { size } else { fine.clone() }, fine);
    let sink = bin.by_name("stills").and_downcast::<gst_app::AppSink>().expect("the bin has an appsink");
    Ok((bin, sink))
}

/// Gives pictures their `size`, and those of HDR films the light and the
/// colours of a usual screen. That takes values as fine as `fine` has them.
fn show_as_usual(bin: &gst::Bin, size: gst::Caps, fine: gst::Caps) {
    let element = |name| bin.by_name(name).expect("the bin has these elements");
    let pad = |name, pad| element(name).static_pad(pad).expect("a filter has two pads");
    let filter = element("size");
    filter.set_property("caps", &size);

    let tone = Arc::new(Mutex::new(None));
    let film = tone.clone();
    pad("film", "sink").add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
        if let Some(gst::EventView::Caps(event)) = info.event().map(|event| event.view()) {
            let mut film = film.lock().unwrap();
            let tone = Tone::of(event.caps());
            if tone.is_some() != film.is_some() {
                filter.set_property("caps", if tone.is_some() { &fine } else { &size });
            }
            *film = tone;
        }
        gst::PadProbeReturn::Ok
    });
    pad("size", "src").add_probe(gst::PadProbeType::BUFFER, move |_, info| {
        if let Some(tone) = *tone.lock().unwrap()
            && let Some(picture) = info.buffer_mut()
            && let Ok(mut picture) = picture.make_mut().map_writable()
        {
            tone.convert(&mut picture);
        }
        gst::PadProbeReturn::Ok
    });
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
    use std::{path::Path, time::Duration};

    use kadro_origin::{Conditions, Files, Origin};

    use super::*;
    use crate::films;

    /// Ten seconds of a test picture, black for the first `black` of them, and
    /// where they are.
    fn film(black: u32) -> (tempfile::TempPath, String) {
        gst::init().unwrap();
        let path = tempfile::NamedTempFile::with_suffix(".mkv").unwrap().into_temp_path();
        let picture = |pattern: &str, frames: u32| {
            format!(
                "videotestsrc pattern={pattern} num-buffers={frames} \
                 ! video/x-raw,width=640,height=360,framerate=10/1 ! joined. "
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
        let uri = gst::glib::filename_to_uri(&path, None).unwrap().into();
        (path, uri)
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
        let (_film, uri) = film(0);
        let stills = Stills::open(&uri, Some(320)).unwrap();
        assert!((stills.duration().unwrap() - 10.0).abs() < 0.2);
        let first = stills.at(1.0, false).unwrap();
        let second = stills.at(8.0, true).unwrap();
        assert_eq!(size_of(&first), (320, 180));
        assert_ne!(first, second);
        // And never larger than the film.
        for width in [None, Some(1280)] {
            let whole = Stills::open(&uri, width).unwrap();
            assert_eq!(size_of(&whole.at(2.0, true).unwrap()), (640, 360));
        }
    }

    /// GStreamer would find nothing in these films: it gives up on their sounds.
    #[test]
    fn speakers_nobody_knows_are_in_nobodys_way() {
        gst::init().unwrap();
        let films = Path::new(env!("CARGO_MANIFEST_DIR")).join("../kadro-aac/tests/films");
        for name in ["sides.ts", "languages.ts", "latm.ts"] {
            let film = films.join(name).canonicalize().unwrap();
            let uri = gst::glib::filename_to_uri(film, None).unwrap();
            let stills = Stills::open(&uri, Some(80)).unwrap();
            assert_eq!(size_of(&stills.at(3.0, true).unwrap()), (80, 45), "{name}");
        }
    }

    #[test]
    fn takes_what_is_on_the_screen_while_a_film_rests() {
        gst::init().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("slides.mkv");
        let slides = [(0, 40), (1, 130), (9, 220), (10, 220)];
        films::make(&path, &slides, "vp8enc deadline=1 ! matroskamux");
        let uri = gst::glib::filename_to_uri(&path, None).unwrap();
        let stills = Stills::open(&uri, None).unwrap();
        let first = stills.at(0.5, true).unwrap();
        let second = stills.at(1.5, true).unwrap();
        assert_ne!(first, second);
        assert!(stills.at(5.0, true).unwrap() == second);
        assert!(stills.at(9.5, true).unwrap() != second);
    }

    /// On a slow line a picture takes a while, and nobody may care for it any
    /// more.
    #[test]
    fn gives_up_when_it_is_told_to() {
        let (film, _) = film(0);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let slow = Conditions { per_connection: Some(100_000), ..Conditions::default() };
        let files = Files::Folder(film.parent().unwrap().to_owned());
        let origin = runtime.block_on(Origin::start(files, slow));
        let name = film.file_name().unwrap().to_str().unwrap();
        let stills = Stills::open(&origin.url(&format!("/{name}")), Some(160)).unwrap();
        let stopper = stills.stopper();
        let stopped = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            stopper.stop();
            Instant::now()
        });
        assert!(matches!(stills.at(8.0, false), Err(StillError::Stopped)));
        let gone = Instant::now();
        drop(stills);
        assert!(gone - stopped.join().unwrap() < Duration::from_millis(50));
        assert!(gone.elapsed() < Duration::from_millis(500), "{:?}", gone.elapsed());
    }

    #[test]
    fn skips_the_black_a_film_begins_with() {
        let (_film, uri) = film(2);
        let stills = Stills::open(&uri, Some(320)).unwrap();
        let black = stills.at(0.5, false).unwrap();
        let telling = stills.telling(|picture| picture.len() <= black.len()).unwrap();
        assert!(telling.len() > 4 * black.len(), "{} and {} bytes", telling.len(), black.len());
    }

    /// What a still shows of a film that is grey all over, `value` of 255.
    fn grey(format: &str, colorimetry: &str, value: u32) -> u8 {
        gst::init().unwrap();
        let (bin, sink) = taker(Some(64)).unwrap();
        let colour = 0xFF00_0000 | value << 16 | value << 8 | value;
        let film = format!(
            "videotestsrc num-buffers=1 pattern=solid-color foreground-color={colour} \
             ! capsfilter caps=\"video/x-raw,format={format},width=128,height=64,\
             framerate=1/1,colorimetry={colorimetry}\""
        );
        let film = gst::parse::bin_from_description(&film, true).unwrap();
        let pipeline = gst::Pipeline::new();
        pipeline.add_many([&film, &bin]).unwrap();
        film.link(&bin).unwrap();
        pipeline.set_state(gst::State::Playing).unwrap();
        let sample = sink.try_pull_sample(gst::ClockTime::from_seconds(10)).unwrap();
        pipeline.set_state(gst::State::Null).unwrap();

        let pixels = gst::parse::launch(
            "appsrc name=jpeg ! jpegdec ! videoconvert ! video/x-raw,format=GRAY8 \
             ! appsink name=pixels sync=false",
        )
        .unwrap()
        .downcast::<gst::Pipeline>()
        .unwrap();
        let source = pixels.by_name("jpeg").and_downcast::<gst_app::AppSrc>().unwrap();
        source.set_caps(sample.caps_owned().as_ref());
        source.push_buffer(sample.buffer_owned().unwrap()).unwrap();
        source.end_of_stream().unwrap();
        let sink = pixels.by_name("pixels").and_downcast::<gst_app::AppSink>().unwrap();
        pixels.set_state(gst::State::Playing).unwrap();
        let sample = sink.try_pull_sample(gst::ClockTime::from_seconds(10)).unwrap();
        pixels.set_state(gst::State::Null).unwrap();
        sample.buffer().unwrap().map_readable().unwrap()[64 * 16 + 32]
    }

    #[test]
    fn shows_hdr_as_a_usual_screen_does() {
        // The white of a page is 58 % of PQ's scale.
        let page = grey("I420_10LE", "bt2100-pq", 148);
        assert!((215..=245).contains(&page), "{page}");
        // What is as dark as in a usual film stays so: 20 of 203 cd/m².
        let dark = grey("I420_10LE", "bt2100-pq", 90);
        assert!((83..=91).contains(&dark), "{dark}");
        // And a usual film is left alone.
        let usual = grey("I420_10LE", "bt709", 90);
        assert!((88..=92).contains(&usual), "{usual}");
    }

    #[test]
    fn keeps_black_black_and_white_white() {
        // The colours of films up to 576 lines high, and of higher ones.
        for colorimetry in ["bt601", "bt709"] {
            let [black, white] = [0, 255].map(|value| grey("I420", colorimetry, value));
            assert!(black <= 2 && white >= 250, "{colorimetry}: {black} to {white}");
        }
    }

    #[test]
    fn says_when_there_is_no_picture() {
        gst::init().unwrap();
        assert!(matches!(Stills::open("file:///nowhere/film.mkv", Some(320)), Err(StillError::Failed(_))));
    }
}
