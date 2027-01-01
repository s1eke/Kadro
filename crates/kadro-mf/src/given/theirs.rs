//! What Windows' own sources bring of a film that is given as a file.
//!
//! They give what they have when they are asked, but one sample of each track in turn: when
//! one of them is not here yet, they wait for that with all the others in hand. So they are
//! asked for more than they read by themselves, and not for more of one track than there is of
//! the others.

#![expect(non_upper_case_globals, reason = "they are Media Foundation's names")]

use std::sync::{Arc, Mutex, OnceLock};

use windows::{
    Win32::{
        Foundation::{E_FAIL, E_NOTIMPL},
        Media::MediaFoundation::{
            IMFAsyncCallback, IMFAsyncCallback_Impl, IMFAsyncResult, IMFMediaEvent, IMFMediaEventGenerator,
            IMFMediaSource, IMFMediaStream, IMFPresentationDescriptor, IMFSample, MEEndOfStream, MEError,
            MEMediaSample, MENewStream, MEStreamSeeked, MEStreamStarted, MF_E_END_OF_STREAM, MF_EVENT_TYPE,
            MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_OBJECT_INVALID,
            MF_RESOLUTION_CONTENT_DOES_NOT_HAVE_TO_MATCH_EXTENSION_OR_MIME_TYPE, MF_RESOLUTION_MEDIASOURCE,
            MFCreateSourceResolver,
        },
        System::Com::StructuredStorage::PROPVARIANT,
    },
    core::{Error, GUID, HSTRING, IUnknown, IUnknownImpl, Interface, Ref, Result as Answer, implement},
};

use super::{
    File,
    bytes::{self, Gate, lock},
    film::{Film, Stream, Told, tell, track},
};

/// They read some seconds more than they are asked for, and give that when they are asked
/// again. So they are asked for more than that.
const REACH: i64 = 60_000_000;
/// The samples of a track they are asked for at a time, at the most, and until it is known how
/// long one lasts.
const MOST: i64 = 8192;
const FIRST: usize = 8;

/// One of them, once it is open.
pub struct Theirs {
    file: Arc<Gate>,
    name: String,
    source: OnceLock<IMFMediaSource>,
    /// By track.
    asked: Mutex<Vec<Asked>>,
}

// SAFETY: what Media Foundation hands out may be used from any thread.
unsafe impl Send for Theirs {}
unsafe impl Sync for Theirs {}

/// A track of it, once it can be asked, and how many samples it was asked for that have not
/// come yet.
#[derive(Clone, Default)]
struct Asked {
    stream: Option<IMFMediaStream>,
    awaited: usize,
}

/// So much a second takes of a sound, where Windows does not know.
const UNKNOWN: u32 = 8000;

/// What Windows says of a Matroska with nothing in it.
pub fn about(film: Vec<u8>) -> Answer<IMFPresentationDescriptor> {
    let theirs = Theirs::new(Arc::new(Here(film)), "film.mkv".to_owned());
    // SAFETY: plain calls on objects that are there.
    let about = unsafe {
        let about = theirs.source()?.CreatePresentationDescriptor()?;
        for at in 0..about.GetStreamDescriptorCount()? {
            // It goes by the first packets for that. These are empty.
            let form = track(&about, at)?.0.GetMediaTypeHandler()?.GetCurrentMediaType()?;
            if form.GetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND).is_ok_and(|told| told < UNKNOWN) {
                form.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, UNKNOWN)?;
            }
        }
        about
    };
    theirs.end();
    Ok(about)
}

/// All of a file.
struct Here(Vec<u8>);

impl File for Here {
    fn size(&self) -> Option<u64> {
        Some(self.0.len() as u64)
    }

    fn read(&self, pos: u64, into: &mut [u8]) -> Option<usize> {
        let rest = &self.0[self.0.len().min(pos as usize)..];
        let len = rest.len().min(into.len());
        into[..len].copy_from_slice(&rest[..len]);
        Some(len)
    }

    fn stop(&self) {}
}

/// Windows' own source of a file with such a name.
fn open(file: &Arc<Gate>, name: &str) -> Answer<IMFMediaSource> {
    let bytes = bytes::open(file.clone())?;
    let (mut kind, mut source) = (MF_OBJECT_INVALID, None);
    // SAFETY: what it is given lives as long as the call.
    unsafe {
        let resolver = MFCreateSourceResolver()?;
        let (kind, source) = (&mut kind, &mut source);
        // The name may say nothing of what it is, or something wrong.
        let what =
            MF_RESOLUTION_MEDIASOURCE | MF_RESOLUTION_CONTENT_DOES_NOT_HAVE_TO_MATCH_EXTENSION_OR_MIME_TYPE;
        let name = HSTRING::from(name);
        resolver.CreateObjectFromByteStream(&bytes, &name, what.0 as u32, None, kind, source)?;
    }
    source.ok_or(Error::from(E_FAIL))?.cast()
}

impl Theirs {
    pub fn new(file: Arc<dyn File>, name: String) -> Self {
        Theirs { file: Arc::new(Gate::new(file)), name, source: OnceLock::new(), asked: Mutex::default() }
    }

    /// The source itself. It is opened when somebody wants it for the first time, and that may
    /// take a while.
    pub fn source(&self) -> Answer<IMFMediaSource> {
        if let Some(source) = self.source.get() {
            return Ok(source.clone());
        }
        let source = open(&self.file, &self.name)?;
        let source = self.source.get_or_init(|| source).clone();
        if self.file.is_left() {
            // Who left it may not have seen that it is there.
            // SAFETY: a plain call.
            unsafe { source.Shutdown()? };
        }
        Ok(source)
    }

    /// Ends it. That may have to wait for others.
    pub fn end(&self) {
        self.file.stop();
        if let Some(source) = self.source.get() {
            // SAFETY: a plain call. It may have ended by itself.
            let _ = unsafe { source.Shutdown() };
        }
        lock(&self.asked).clear();
    }

    /// Has it play what is wanted of a film in a turn, from `time` on. It is told of no speed:
    /// it gives a sample whenever it is asked.
    pub fn bring(self: &Arc<Self>, film: &Arc<Film>, turn: u64, time: i64) -> Answer<()> {
        let source = self.source()?;
        let Some(chosen) = film.chosen(turn) else {
            return Ok(());
        };
        lock(&self.asked).resize(chosen.len(), Asked::default());
        let about = self.chosen(film, &source, &chosen)?;
        // SAFETY: plain calls on objects that are there.
        unsafe {
            Ear::open(film, self, turn, Of::Source(source.clone()))?;
            source.Start(&about, &GUID::zeroed(), &PROPVARIANT::from(time))
        }
    }

    /// What to tell it of the tracks that are `chosen`.
    fn chosen(
        &self,
        film: &Film,
        source: &IMFMediaSource,
        chosen: &[bool],
    ) -> Answer<IMFPresentationDescriptor> {
        // SAFETY: plain calls on objects that are there.
        unsafe {
            let about = source.CreatePresentationDescriptor()?;
            for at in 0..about.GetStreamDescriptorCount()? {
                let track = track(&about, at)?.0;
                let id = track.GetStreamIdentifier()?;
                let mut wanted = film.tracks.iter().zip(chosen).filter(|(_, chosen)| **chosen);
                let Some((theirs, _)) = wanted.find(|(track, _)| track.id == id) else {
                    about.DeselectStream(at)?;
                    continue;
                };
                about.SelectStream(at)?;
                // It may be had in several forms.
                if let Ok(form) = theirs.about.GetMediaTypeHandler()?.GetCurrentMediaType() {
                    let _ = track.GetMediaTypeHandler()?.SetCurrentMediaType(&form);
                }
            }
            Ok(about)
        }
    }

    /// What it is to be asked for of what is played, until `ahead` of each track is in hand. Then
    /// its file is not read any further.
    pub fn wants(&self, streams: &[Stream], ahead: i64) -> Vec<(IMFMediaStream, usize)> {
        let mut asked = lock(&self.asked);
        let mut all = Vec::new();
        if asked.is_empty() {
            // It is not open yet.
            return all;
        }
        let open = || streams.iter().enumerate().filter(|(_, stream)| stream.is_open());
        // The one whose samples are the shortest goes ahead.
        let all_begun = open().all(|(_, stream)| stream.each().is_some());
        let leads = open().min_by_key(|(_, stream)| stream.each()).filter(|_| all_begun);
        let mut full = open().next().is_some();
        for (at, stream) in open() {
            let asked = &mut asked[at];
            let until = leads.and_then(|(first, leads)| {
                let here = leads.here()?;
                Some(if first == at { here + REACH } else { here })
            });
            let enough = stream.in_hand() >= ahead;
            let wanted = match until.zip(stream.here()).zip(stream.each()) {
                _ if enough => 0,
                Some(((until, here), each)) => ((until - here) / each).clamp(0, MOST) as usize,
                None => FIRST,
            };
            let wanted = wanted.max(stream.lacks());
            full &= enough && wanted == 0;
            if let Some(stream) = &asked.stream
                && asked.awaited < wanted
            {
                all.push((stream.clone(), wanted - asked.awaited));
                asked.awaited = wanted;
            }
        }
        // What it reads for nobody now it had better read later.
        self.file.shut(full);
        all
    }

    /// Asks it for so many samples of some of its tracks.
    pub fn ask(&self, wanted: Vec<(IMFMediaStream, usize)>) -> Answer<()> {
        for (stream, count) in wanted {
            for _ in 0..count {
                // SAFETY: a plain call on an object that is there.
                match unsafe { stream.RequestSample(None) } {
                    Ok(()) => {}
                    // That is about to be told.
                    Err(error) if error.code() == MF_E_END_OF_STREAM => break,
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(())
    }

    /// Hears what it tells.
    fn tells(self: &Arc<Self>, film: &Arc<Film>, turn: u64, event: &IMFMediaEvent) -> Answer<()> {
        // SAFETY: plain calls on objects that are there.
        unsafe {
            let status = event.GetStatus()?;
            if MF_EVENT_TYPE(event.GetType()? as i32) == MENewStream {
                let stream: IMFMediaStream = IUnknown::try_from(&event.GetValue()?)?.cast()?;
                let id = stream.GetStreamDescriptor()?.GetStreamIdentifier()?;
                if let Some(at) = film.tracks.iter().position(|track| track.id == id) {
                    return Ear::open(film, self, turn, Of::Stream(at, stream));
                }
            }
            status.ok()
        }
    }

    /// The same for one of its streams.
    fn stream_tells(
        &self,
        film: &Arc<Film>,
        turn: u64,
        at: usize,
        stream: &IMFMediaStream,
        event: &IMFMediaEvent,
    ) -> Answer<()> {
        // SAFETY: plain calls on objects that are there.
        let (what, value) = unsafe { (MF_EVENT_TYPE(event.GetType()? as i32), event.GetValue()?) };
        let told = match what {
            MEStreamStarted | MEStreamSeeked => {
                if let Some(asked) = lock(&self.asked).get_mut(at) {
                    asked.stream = Some(stream.clone());
                }
                None
            }
            MEMediaSample => {
                let sample: IMFSample = IUnknown::try_from(&value)?.cast()?;
                // SAFETY: the same.
                let (begins, lasts) = unsafe { (sample.GetSampleTime(), sample.GetSampleDuration()) };
                // A picture of a transport stream comes in pieces: only the first says when it is.
                // It says 1 for how long, as sounds do there: it does not know.
                let lasts = lasts.ok().filter(|lasts| *lasts > 1).unwrap_or(0);
                let when = begins.ok().map(|begins| begins..begins + lasts);
                Some(Told::Sample(sample, when))
            }
            MEEndOfStream => Some(Told::End),
            // Whatever else there is, the player was told already.
            _ => None,
        };
        if what == MEMediaSample
            && let Some(asked) = lock(&self.asked).get_mut(at)
        {
            asked.awaited = asked.awaited.saturating_sub(1);
        }
        if let Some(told) = told {
            film.take(turn, at, told)?;
        }
        film.lock_for(turn).map_or(Ok(()), |state| film.fetch(state))
    }
}

/// Hears what one of Windows' sources tells, or a stream of one.
#[implement(IMFAsyncCallback)]
struct Ear {
    film: Arc<Film>,
    theirs: Arc<Theirs>,
    turn: u64,
    of: Of,
}

enum Of {
    Source(IMFMediaSource),
    /// That of the track with this number.
    Stream(usize, IMFMediaStream),
}

// SAFETY: see `Theirs`.
unsafe impl Send for Of {}
unsafe impl Sync for Of {}

impl Ear {
    fn open(film: &Arc<Film>, theirs: &Arc<Theirs>, turn: u64, of: Of) -> Answer<()> {
        let teller: IMFMediaEventGenerator = match &of {
            Of::Source(source) => source.cast()?,
            Of::Stream(_, stream) => stream.cast()?,
        };
        let ear = Ear { film: film.clone(), theirs: theirs.clone(), turn, of };
        // SAFETY: a plain call.
        unsafe { teller.BeginGetEvent(&IMFAsyncCallback::from(ear), None) }
    }
}

impl IMFAsyncCallback_Impl for Ear_Impl {
    fn GetParameters(&self, _: *mut u32, _: *mut u32) -> Answer<()> {
        Err(E_NOTIMPL.into())
    }

    fn Invoke(&self, result: Ref<IMFAsyncResult>) -> Answer<()> {
        let teller: &IMFMediaEventGenerator = match &self.of {
            Of::Source(source) => source,
            Of::Stream(_, stream) => stream,
        };
        // SAFETY: plain calls on objects that are there.
        let Ok(event) = (unsafe { teller.EndGetEvent(result.as_ref()) }) else {
            // It was shut down.
            return Ok(());
        };
        let heard = match &self.of {
            Of::Source(_) => self.theirs.tells(&self.film, self.turn, &event),
            Of::Stream(at, stream) => self.theirs.stream_tells(&self.film, self.turn, *at, stream, &event),
        };
        if let Err(error) = heard
            && self.film.lock_for(self.turn).is_some()
        {
            tell(&self.film.events, MEError, error.code(), &PROPVARIANT::default());
        }
        // SAFETY: a plain call.
        let _ = unsafe { teller.BeginGetEvent(&self.to_interface::<IMFAsyncCallback>(), None) };
        Ok(())
    }
}
