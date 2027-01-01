//! Still pictures out of a video: for lists, and for the seek bar.

use std::{
    fmt,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
            IWICImagingFactory, WICBitmapEncoderNoCache,
        },
        Media::MediaFoundation::{
            IMFMediaEvent, IMFMediaType, IMFSample, IMFSourceReader, IMFSourceReaderCallback,
            IMFSourceReaderCallback_Impl, IMFSourceReaderEx, MF_LOW_LATENCY, MF_MT_DEFAULT_STRIDE,
            MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_PIXEL_ASPECT_RATIO,
            MF_MT_SUBTYPE, MF_MT_VIDEO_ROTATION, MF_PD_DURATION, MF_SOURCE_READER_ALL_STREAMS,
            MF_SOURCE_READER_ASYNC_CALLBACK, MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING,
            MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE, MF_SOURCE_READERF_ENDOFSTREAM,
            MF_XVP_DISABLE_FRC, MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromMediaSource,
            MFCreateSourceReaderFromURL, MFMediaType_Video, MFT_CATEGORY_VIDEO_DECODER,
            MFT_CATEGORY_VIDEO_PROCESSOR, MFVideoFormat_MPEG2, MFVideoFormat_MPG1, MFVideoFormat_RGB32,
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CoCreateInstance, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
                StructuredStorage::{PROPBAG2, PROPVARIANT},
            },
            Variant::VARIANT,
        },
        UI::Shell::SHCreateMemStream,
    },
    core::{Error, GUID, HRESULT, HSTRING, Interface, PWSTR, Ref, Result as Answer, implement},
};

use crate::{
    given::{self, Reads},
    start,
};

/// How long a film may take to get to another place. A picture is not worth a
/// longer wait.
const PATIENCE: Duration = Duration::from_secs(12);

/// The first track of a film with a picture, and all of its tracks.
const PICTURE: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const ALL: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;

/// Media Foundation counts in parts of 100 ns.
const SECOND: i64 = 10_000_000;

/// How much a picture's time may be off, by all the rounding on its way here.
const NOTHING: i64 = SECOND / 1000;

/// How long before a picture the decoder begins where it takes any for the first:
/// what it gives until the next keyframe is mostly black.
const RUN_UP: i64 = SECOND * 3 / 2;

/// Why there is no picture.
#[derive(Debug)]
pub enum StillError {
    /// The system cannot open or decode the film.
    Refused(Error),
    /// There is none at that place, or in the whole file.
    Nothing,
    /// It took too long.
    Timeout,
    /// Nobody waits for it any more: see [`Stopper`].
    Stopped,
}

impl fmt::Display for StillError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StillError::Refused(error) => write!(f, "{error}"),
            StillError::Nothing => write!(f, "there is no picture in it"),
            StillError::Timeout => write!(f, "it took too long"),
            StillError::Stopped => write!(f, "nobody waits for it any more"),
        }
    }
}

impl From<Error> for StillError {
    fn from(error: Error) -> Self {
        StillError::Refused(error)
    }
}

/// What a film's reader answers, on a thread of its own.
enum Told {
    Read(HRESULT, Read),
    Stop,
}

struct Read {
    /// There is nothing after it.
    last: bool,
    time: i64,
    picture: Option<IMFSample>,
}

// SAFETY: what Media Foundation hands out may be used from any thread.
unsafe impl Send for Told {}

#[implement(IMFSourceReaderCallback)]
struct Listener(Sender<Told>);

impl IMFSourceReaderCallback_Impl for Listener_Impl {
    fn OnReadSample(
        &self,
        status: HRESULT,
        _track: u32,
        flags: u32,
        time: i64,
        picture: Ref<IMFSample>,
    ) -> Answer<()> {
        let last = flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0;
        let read = Read { last, time, picture: picture.cloned() };
        // Nobody may wait for it any more.
        let _ = self.0.send(Told::Read(status, read));
        Ok(())
    }

    fn OnFlush(&self, _track: u32) -> Answer<()> {
        Ok(())
    }

    fn OnEvent(&self, _track: u32, _event: Ref<IMFMediaEvent>) -> Answer<()> {
        Ok(())
    }
}

/// Has a [`Stills`] give up what it waits for, from another thread. It is of no
/// more use then.
#[derive(Clone)]
pub struct Stopper(Sender<Told>);

impl Stopper {
    pub fn stop(&self) {
        let _ = self.0.send(Told::Stop);
    }
}

/// A film opened to take pictures out of it. Its methods wait for the decoder.
pub struct Stills {
    reader: IMFSourceReader,
    told: Receiver<Told>,
    stopper: Stopper,
    /// Of its pictures.
    size: (u32, u32),
    /// Its decoder needs a run-up.
    slow: bool,
    quality: f32,
}

// SAFETY: a source reader may be used from any thread, by one at a time.
unsafe impl Send for Stills {}

impl Stills {
    /// Opens the film at `address`, or at a path. Its pictures are as large as the
    /// film, but at most `width` wide.
    pub fn open(address: &str, width: Option<u32>) -> Result<Self, StillError> {
        start()?;
        let (tell, told) = mpsc::channel();
        let listener: IMFSourceReaderCallback = Listener(tell.clone()).into();
        // SAFETY: these are objects of its own, and what it is given lives as
        // long as the calls.
        let (reader, size, slow) = unsafe {
            let mut settings = None;
            MFCreateAttributes(&mut settings, 2)?;
            let settings = settings.ok_or(StillError::Nothing)?;
            settings.SetUnknown(&MF_SOURCE_READER_ASYNC_CALLBACK, &listener)?;
            settings.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            let reader = match given::source(address, Reads::AsAsked) {
                Some(film) => MFCreateSourceReaderFromMediaSource(&film?, &settings)?,
                None => MFCreateSourceReaderFromURL(&HSTRING::from(address), &settings)?,
            };
            reader.SetStreamSelection(ALL, false)?;
            // Music has none.
            reader.SetStreamSelection(PICTURE, true).map_err(|_| StillError::Nothing)?;
            let film = reader.GetNativeMediaType(PICTURE, 0)?;
            let slow = [MFVideoFormat_MPEG2, MFVideoFormat_MPG1].contains(&film.GetGUID(&MF_MT_SUBTYPE)?)
                && !given::begins_at_keyframes(address);
            let wanted = MFCreateMediaType()?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(PICTURE, None, &wanted)?;
            let given = apart(reader.GetCurrentMediaType(PICTURE)?.GetUINT64(&MF_MT_FRAME_SIZE)?);
            let size = size_of(&film, given, width)?;
            wanted.SetUINT64(&MF_MT_FRAME_SIZE, both(size))?;
            wanted.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, both((1, 1)))?;
            reader.SetCurrentMediaType(PICTURE, None, &wanted)?;
            // The rate a film gives may be half of what it has: every other picture
            // would be left out, and the rest would come at other times.
            set_up(&reader, MFT_CATEGORY_VIDEO_PROCESSOR, &MF_XVP_DISABLE_FRC, true)?;
            (reader, size, slow)
        };
        let quality = if width.is_some() { 0.82 } else { 0.95 };
        Ok(Stills { reader, told, stopper: Stopper(tell), size, slow, quality })
    }

    /// What has it give up the picture it takes.
    pub fn stopper(&self) -> Stopper {
        self.stopper.clone()
    }

    /// The film's length in seconds.
    fn duration(&self) -> Option<f64> {
        // SAFETY: the reader is alive.
        let length = unsafe {
            self.reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
        };
        let length = u64::try_from(&length.ok()?).ok()? as f64 / SECOND as f64;
        Some(length).filter(|length| *length > 0.0)
    }

    /// The picture at `time`, as a JPEG: that of the keyframe before it, or the
    /// very one when `exact`, which takes longer.
    pub fn at(&self, time: f64, exact: bool) -> Result<Vec<u8>, StillError> {
        let to = (time.max(0.0) * SECOND as f64) as i64;
        let deadline = Instant::now() + PATIENCE;
        self.hurry(!exact && !self.slow)?;
        if !exact && !self.slow {
            self.go(to);
            return self.jpeg(&self.next(deadline)?.picture.ok_or(StillError::Nothing)?);
        }
        let mut from = if self.slow { to - RUN_UP } else { to };
        loop {
            self.go(from);
            if let Some(picture) = self.last_until(to, from <= 0, deadline)? {
                return self.jpeg(&picture);
            }
            // In MPEG-TS it finds its way by guessing, and came out too late.
            from -= (to - from).max(2 * SECOND);
        }
    }

    /// Has the decoder give a picture at once, or take in some more first to work
    /// on many at a time. The latter is faster where many are to be decoded, but
    /// at every jump it may wait a second for what it has begun.
    fn hurry(&self, on: bool) -> Answer<()> {
        set_up(&self.reader, MFT_CATEGORY_VIDEO_DECODER, &MF_LOW_LATENCY, on)
    }

    /// Goes to the keyframe before a time.
    fn go(&self, to: i64) {
        let to = PROPVARIANT::from(to.max(0));
        // A film in which it cannot go anywhere has the picture it is at.
        // SAFETY: the reader is alive, and nothing else reads from it now.
        let _ = unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &to) };
    }

    /// Reads on up to the picture that is shown at a time: the last that is not
    /// later. When all are, there is none, or the first one if `any` will do.
    fn last_until(&self, to: i64, any: bool, deadline: Instant) -> Result<Option<IMFSample>, StillError> {
        let mut last = None;
        loop {
            let read = self.next(deadline)?;
            if let Some(picture) = read.picture {
                if read.time > to + NOTHING {
                    return Ok(last.or(any.then_some(picture)));
                }
                last = Some(picture);
            }
            if read.last {
                return last.ok_or(StillError::Nothing).map(Some);
            }
        }
    }

    /// The next that the decoder gives.
    fn next(&self, deadline: Instant) -> Result<Read, StillError> {
        // SAFETY: the reader is alive. It answers later, so it takes no place
        // to put anything in.
        unsafe { self.reader.ReadSample(PICTURE, 0, None, None, None, None)? };
        match self.told.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Told::Read(status, read)) => {
                status.ok()?;
                Ok(read)
            }
            Ok(Told::Stop) | Err(RecvTimeoutError::Disconnected) => Err(StillError::Stopped),
            Err(RecvTimeoutError::Timeout) => Err(StillError::Timeout),
        }
    }

    /// A picture that says something about the film: not the black or the logos
    /// most begin with, which `is_empty` knows.
    pub fn telling(&self, is_empty: impl Fn(&[u8]) -> bool) -> Result<Vec<u8>, StillError> {
        let Some(duration) = self.duration() else {
            return self.at(0.0, false);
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

    fn jpeg(&self, picture: &IMFSample) -> Result<Vec<u8>, StillError> {
        // SAFETY: the buffer stays locked as long as its bytes are read.
        let pixels = unsafe {
            let stride = self.reader.GetCurrentMediaType(PICTURE)?.GetUINT32(&MF_MT_DEFAULT_STRIDE);
            let stride = stride.map_or(self.size.0 as i32 * 4, |stride| stride as i32);
            let buffer = picture.ConvertToContiguousBuffer()?;
            let (mut start, mut length) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut start, None, Some(&mut length))?;
            let pixels = colours(std::slice::from_raw_parts(start, length as usize), self.size, stride);
            buffer.Unlock()?;
            pixels.ok_or(StillError::Nothing)?
        };
        Ok(encoded(&pixels, self.size, self.quality)?)
    }
}

impl Drop for Stills {
    fn drop(&mut self) {
        // SAFETY: the reader is alive. What it still reads is of no use.
        let _ = unsafe { self.reader.Flush(ALL) };
    }
}

/// Switches something of the part of a reader that is of a `kind`.
fn set_up(reader: &IMFSourceReader, kind: GUID, what: &GUID, on: bool) -> Answer<()> {
    // SAFETY: the reader and what it has are alive.
    unsafe {
        let reader = reader.cast::<IMFSourceReaderEx>()?;
        let mut number = 0;
        loop {
            let (mut is, mut part) = (GUID::zeroed(), None);
            reader.GetTransformForStream(PICTURE, number, Some(&mut is), &mut part)?;
            match part {
                Some(part) if is == kind => return part.GetAttributes()?.SetUINT32(what, on.into()),
                _ => number += 1,
            }
        }
    }
}

/// Two numbers as Media Foundation packs them: a size, or a ratio.
fn both((one, other): (u32, u32)) -> u64 {
    u64::from(one) << 32 | u64::from(other)
}

fn apart(both: u64) -> (u32, u32) {
    ((both >> 32) as u32, both as u32)
}

/// The size to ask for the pictures of a `film` in, which come in the size
/// `given` if nobody asks.
fn size_of(film: &IMFMediaType, given: (u32, u32), wanted: Option<u32>) -> Result<(u32, u32), StillError> {
    // SAFETY: the film's type is alive, and the place for the part as large as told.
    let (coded, seen, turned) = unsafe {
        // An `MFVideoArea`: where it begins, and its width and height.
        let mut part = [0; 16];
        let found = film.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut part, None);
        let side = |at: usize| u32::from_le_bytes([part[at], part[at + 1], part[at + 2], part[at + 3]]);
        let seen = found.is_ok().then(|| (side(8), side(12)));
        (apart(film.GetUINT64(&MF_MT_FRAME_SIZE)?), seen, film.GetUINT32(&MF_MT_VIDEO_ROTATION))
    };
    fitting(coded, seen, turned.unwrap_or(0), given, wanted).ok_or(StillError::Nothing)
}

/// The reader turns pictures by as many degrees as the camera was `turned`, and
/// makes their pixels as wide as they are high. It cuts off what a format made of
/// blocks has beyond what is to be `seen` of the `coded` size, but would show
/// black there: `given` is the size with that.
fn fitting(
    coded: (u32, u32),
    seen: Option<(u32, u32)>,
    turned: u32,
    given: (u32, u32),
    wanted: Option<u32>,
) -> Option<(u32, u32)> {
    let share = |seen: u32, coded: u32| match f64::from(seen) / f64::from(coded) {
        share if share > 0.0 && share <= 1.0 => share,
        _ => 1.0,
    };
    let seen = seen.unwrap_or(coded);
    let (mut across, mut down) = (share(seen.0, coded.0), share(seen.1, coded.1));
    if turned % 180 == 90 {
        (across, down) = (down, across);
    }
    let (width, height) = (f64::from(given.0) * across, f64::from(given.1) * down);
    let by = wanted.map_or(1.0, |wanted| (f64::from(wanted) / width).min(1.0));
    let size = ((width * by).round() as u32, (height * by).round() as u32);
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// The colours of a picture, three bytes a pixel, row by row from the top. They
/// come with four, and `stride` bytes from one row to the one below it.
fn colours(picture: &[u8], (width, height): (u32, u32), stride: i32) -> Option<Vec<u8>> {
    let (row, rows) = (width as usize * 4, height as usize);
    let step = stride.unsigned_abs() as usize;
    if step < row || picture.len() < step * (rows - 1) + row {
        return None;
    }
    let mut pixels = Vec::with_capacity(row * rows);
    for y in 0..rows {
        // The lowest comes first where it is negative.
        let from = step * if stride < 0 { rows - 1 - y } else { y };
        for [blue, green, red, _] in picture[from..from + row].as_chunks().0 {
            pixels.extend([blue, green, red]);
        }
    }
    Some(pixels)
}

/// A JPEG of `pixels`: blue, green, red, row by row from the top.
fn encoded(pixels: &[u8], (width, height): (u32, u32), quality: f32) -> Answer<Vec<u8>> {
    // SAFETY: these are objects of its own, and what they are given lives as
    // long as the calls.
    unsafe {
        let maker: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let file = SHCreateMemStream(None).ok_or_else(Error::from_thread)?;
        let encoder = maker.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        encoder.Initialize(&file, WICBitmapEncoderNoCache)?;
        let (mut frame, mut options) = (None, None);
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let (Some(frame), Some(options)) = (frame, options) else {
            return Err(Error::empty());
        };
        let name = HSTRING::from("ImageQuality");
        let option = PROPBAG2 { pstrName: PWSTR(name.as_ptr().cast_mut()), ..PROPBAG2::default() };
        options.Write(1, &option, &VARIANT::from(quality))?;
        frame.Initialize(&options)?;
        frame.SetSize(width, height)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        frame.WritePixels(height, width * 3, pixels)?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut size = STATSTG::default();
        file.Stat(&mut size, STATFLAG_NONAME)?;
        let mut jpeg = vec![0; size.cbSize as usize];
        file.Seek(0, STREAM_SEEK_SET, None)?;
        let mut read = 0;
        file.Read(jpeg.as_mut_ptr().cast(), jpeg.len() as u32, Some(&mut read)).ok()?;
        jpeg.truncate(read as usize);
        Ok(jpeg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One of the films the app is tested with.
    fn film(name: &str) -> String {
        format!("{}/../../app/tests/films/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    /// The width and height a JPEG gives in its frame header.
    fn size(jpeg: &[u8]) -> (u32, u32) {
        let at = jpeg.windows(5).position(|part| part == [0xff, 0xc0, 0, 17, 8]).expect("a baseline JPEG");
        let side = |at: usize| u32::from(u16::from_be_bytes([jpeg[at], jpeg[at + 1]]));
        (side(at + 7), side(at + 5))
    }

    #[test]
    fn takes_pictures_out_of_films() {
        crate::decode_at_any_speed().unwrap();
        for (name, length) in [("Harbour (2019).mp4", 5400.0), ("Lighthouse/Lighthouse E01.mkv", 1440.0)] {
            let stills = Stills::open(&film(name), Some(96)).unwrap();
            assert!((stills.duration().unwrap() - length).abs() < 1.0);
            for exact in [false, true] {
                let picture = stills.at(length / 2.0, exact).unwrap();
                assert_eq!(size(&picture), (96, 54));
            }
            let whole = Stills::open(&film(name), Some(1280)).unwrap().telling(<[u8]>::is_empty).unwrap();
            assert_eq!(size(&whole), (192, 108));
            // The end is as good a place as any.
            assert!(stills.at(length + 10.0, true).is_ok());
        }
    }

    #[test]
    fn gives_up_when_nobody_waits_for_it() {
        assert!(Stills::open(&film("Lighthouse/notes.txt"), None).is_err());
        assert!(Stills::open(&film("gone.mp4"), None).is_err());
        let stills = Stills::open(&film("Harbour (2019).mp4"), None).unwrap();
        stills.stopper().stop();
        assert!(matches!(stills.at(60.0, true), Err(StillError::Stopped)));
    }

    #[test]
    fn pictures_get_the_size_the_film_has() {
        assert_eq!(fitting((1920, 1080), None, 0, (1920, 1080), None), Some((1920, 1080)));
        assert_eq!(fitting((3840, 1600), None, 0, (3840, 1600), Some(640)), Some((640, 267)));
        // A DVD for a wide screen, and what a phone took that was held upright.
        assert_eq!(fitting((720, 576), None, 0, (1024, 576), Some(640)), Some((640, 360)));
        assert_eq!(fitting((1920, 1080), None, 90, (1080, 1920), Some(640)), Some((640, 1138)));
        // Nothing is made larger than it is.
        assert_eq!(fitting((854, 480), None, 0, (854, 480), Some(1280)), Some((854, 480)));
        // Blocks that reach over an edge, wherever that comes to lie.
        let hd = |turned, given| fitting((1920, 1088), Some((1920, 1080)), turned, given, None);
        assert_eq!(hd(0, (1920, 1088)), Some((1920, 1080)));
        assert_eq!(hd(180, (1920, 1088)), Some((1920, 1080)));
        assert_eq!(hd(270, (1088, 1920)), Some((1080, 1920)));
        // What makes no sense is as good as not said.
        assert_eq!(fitting((1920, 1080), Some((3840, 0)), 0, (1920, 1080), None), Some((1920, 1080)));
        assert_eq!(fitting((0, 0), None, 0, (0, 0), Some(640)), None);
    }

    #[test]
    fn pictures_are_read_from_the_top() {
        // Two rows of two, with room for one more in each.
        let of = |rows: [[u8; 3]; 2]| {
            rows.iter().flatten().flat_map(|value| [*value, *value, *value, 0]).collect::<Vec<u8>>()
        };
        let read = |picture: &[u8], stride| {
            let pixels = colours(picture, (2, 2), stride)?;
            Some(pixels.chunks(3).map(|pixel| pixel[0]).collect::<Vec<u8>>())
        };
        let picture = of([[1, 2, 9], [3, 4, 9]]);
        assert_eq!(read(&picture, 12), Some(vec![1, 2, 3, 4]));
        assert_eq!(read(&picture, -12), Some(vec![3, 4, 1, 2]));
        // The last row may end where the picture does.
        assert_eq!(read(&picture[..20], 12), Some(vec![1, 2, 3, 4]));
        assert_eq!(read(&picture[..19], 12), None);
        assert_eq!(read(&picture, 4), None);
    }
}
