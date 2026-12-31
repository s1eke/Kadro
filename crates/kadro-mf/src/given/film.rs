//! A film that the program gives, as one source for a player.
//!
//! Where a player is sent may be a while off, and it may be sent elsewhere before that is here.
//! So it is answered at once, and gets what it is to play there as soon as that is here. For
//! every jump somebody else brings it: Kadro ([`ours`]), or a source of Windows' own ([`theirs`]).
//!
//! They bring more than the player asks for. The rest is kept here until it does, and so it is
//! known for how long it can go on if nothing more comes.

use std::{
    collections::VecDeque,
    mem,
    ops::Range,
    sync::{
        self, Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{E_FAIL, S_OK},
        Media::MediaFoundation::{
            IMFMediaEventQueue, IMFMediaSource, IMFMediaStream, IMFPresentationClock,
            IMFPresentationDescriptor, IMFSample, IMFStreamDescriptor, MEBufferingStarted,
            MEBufferingStopped, MEEndOfPresentation, MEEndOfStream, MEError, MEMediaSample, MENewStream,
            MESourcePaused, MESourceSeeked, MESourceStarted, MESourceStopped, MEStreamPaused, MEStreamSeeked,
            MEStreamStarted, MEStreamStopped, MEUpdatedStream, MF_E_INVALID_STATE_TRANSITION, MF_E_NET_READ,
            MF_E_SHUTDOWN, MF_EVENT_TYPE, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
            MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
            MF_MT_MAJOR_TYPE, MF_MT_MPEG_SEQUENCE_HEADER, MF_MT_SUBTYPE, MFAudioFormat_PCM,
            MFCLOCK_STATE_RUNNING, MFCreateEventQueue, MFCreateMediaType, MFCreatePresentationDescriptor,
            MFCreateStreamDescriptor, MFMediaType_Audio, MFSampleExtension_Token,
        },
        System::Com::StructuredStorage::PROPVARIANT,
    },
    core::{BOOL, Error, GUID, HRESULT, IUnknown, Interface, Result as Answer, Weak},
};

use super::{
    Given, HELD, Packets, Reads, Wait,
    bytes::lock,
    ours,
    silence::Silence,
    source::{Source, Voice},
    theirs::{self, Theirs},
};

/// Media Foundation counts in parts of 100 ns.
pub const SECOND: f64 = 10_000_000.0;
/// So much of each track is kept in hand, at the usual speed.
const AHEAD: f64 = 3.0 * SECOND;
/// No more is kept than so many bytes, whatever there is of each track.
const MOST: usize = 64 * 1024 * 1024;

/// Where a sound has nothing for so long, there is [`Silence`] for it. The times that recordings
/// tell may be off by less than that, one way and the other.
const GAP: i64 = 1_200_000;
/// So much of that is given at a time, and no less.
const PIECE: i64 = 1_000_000;
const LEAST: i64 = 10_000;
/// No packet of a sound lasts longer. One of ALAC has 4096 values, of which there may be 8000 in
/// a second.
const LONGEST: i64 = 6_000_000;
/// A track of which nothing comes while another one goes so much further has nothing there. The
/// packets of a moment are not always close together. But if no more is to be kept, this has to do.
const APART: i64 = 100_000_000;
const APART_IF_FULL: i64 = 5_000_000;

/// What only the sound has that is given to a film without one: see [`hushed`].
pub const HUSH: GUID = GUID::from_u128(0x0b7d1c52_6e0f_4c3a_9b1e_5a86d2f4937c);

/// A player that did not ask for so long has all it wants.
const RESTS: Duration = Duration::from_millis(5);
/// So many pictures are on their way through a player: the last one it got is shown after all
/// of them. It was seen with every decoder of Windows' own, and is only to begin with.
static DEPTH: AtomicU32 = AtomicU32::new(33);

/// Those that are open, for who only has the address of one.
static OPEN: Mutex<Vec<sync::Weak<Film>>> = Mutex::new(Vec::new());

/// The film that was opened last at an address, if it still is.
pub fn of(address: &str) -> Option<Arc<Film>> {
    lock(&OPEN).iter().rev().filter_map(sync::Weak::upgrade).find(|film| film.address == address)
}

/// A film, for all who have a hand in it.
pub struct Film {
    address: String,
    reads: Reads,
    ours: bool,
    /// What it tells its player.
    pub events: IMFMediaEventQueue,
    pub about: IMFPresentationDescriptor,
    /// All that the player sees, and how many of them are in the film.
    pub tracks: Vec<Track>,
    own: usize,
    /// What the player has.
    source: OnceLock<Weak<IMFMediaSource>>,
    state: Mutex<State>,
    /// Who brings it may have to go on, or to leave.
    turned: Condvar,
}

// SAFETY: what Media Foundation hands out may be used from any thread.
unsafe impl Send for Film {}
unsafe impl Sync for Film {}

/// One of its pictures or sounds.
pub struct Track {
    pub id: u32,
    is_sound: bool,
    silence: Option<Silence>,
    /// What decoders of some pictures have to know before a keyframe.
    pub setup: Vec<u8>,
    pub about: IMFStreamDescriptor,
    pub events: IMFMediaEventQueue,
}

pub struct State {
    /// How often the player was sent somewhere. Who brings something for a turn before this
    /// one brings it for nobody.
    turn: u64,
    supply: Option<Supply>,
    /// By track.
    pub streams: Vec<Stream>,
    plays: Plays,
    /// Whether pictures are left out, and how fast it plays.
    pub rate: (BOOL, f32),
    /// Where it was sent last, and what came last from there.
    sent: i64,
    time: i64,
    /// By which its player shows it.
    pub clock: Option<IMFPresentationClock>,
    /// It is to wait.
    held: Option<Wait>,
    /// It was told so while it played. Its clock stands.
    still: bool,
    /// It was sent somewhere, and does not begin there before it has what is kept back.
    waits: bool,
    /// The player has been told that this was all.
    over: bool,
    closed: bool,
}

/// Who brings what is played.
#[derive(Clone)]
enum Supply {
    Ours(Arc<dyn Packets>),
    Theirs(Arc<Theirs>),
}

#[derive(Default)]
pub struct Stream {
    /// What the player has, from the first time on that it wanted this track.
    voice: Option<IMFMediaStream>,
    chosen: bool,
    /// What came, and what the player asked for: one of them is empty, unless it has to wait.
    came: VecDeque<Told>,
    asked: VecDeque<Option<IUnknown>>,
    /// How many bytes those that came have.
    bytes: usize,
    /// Up to when it is here, and up to when the player has it.
    here: Option<i64>,
    given: Option<i64>,
    /// When the first sample was, and how many there were since. Gaps of a sound are left out.
    begun: i64,
    count: i64,
    /// The last one that the player got did not tell how long it lasts.
    vague: bool,
    /// The player got silence last.
    rests: bool,
    /// All of it is here, and the player knows.
    over: bool,
    done: bool,
    /// When the player got something last.
    served: Option<Instant>,
    /// How much of it has to be there before a moment is shown, once that was seen.
    needs: Option<i64>,
}

/// What there is to tell of a track.
pub enum Told {
    /// A sample, and when it is. Nothing if it goes on with the one before.
    Sample(IMFSample, Option<Range<i64>>),
    /// This was all of it.
    End,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Plays {
    No,
    Yes,
    Paused,
}

/// Opens the film at an address.
pub fn open(address: &str, given: Given, reads: Reads) -> Answer<IMFMediaSource> {
    let supply = Supply::of(given);
    let ours = matches!(supply, Supply::Ours(_));
    let mut about = match &supply {
        Supply::Ours(packets) => theirs::about(packets.about())?,
        // SAFETY: a plain call.
        Supply::Theirs(theirs) => unsafe { theirs.source()?.CreatePresentationDescriptor()? },
    };
    // SAFETY: plain calls on objects that are there.
    let film = unsafe {
        let of = |about: &IMFPresentationDescriptor| -> Answer<Vec<_>> {
            (0..about.GetStreamDescriptorCount()?).map(|at| Track::new(track(about, at)?.0)).collect()
        };
        let mut tracks = of(&about)?;
        let own = tracks.len();
        if reads == Reads::Ahead && !tracks.iter().any(|track| track.is_sound) {
            about = hushed(&about)?;
            tracks = of(&about)?;
        }
        let state = State {
            turn: 0,
            supply: Some(supply),
            streams: tracks.iter().map(|_| Stream::default()).collect(),
            plays: Plays::No,
            rate: (false.into(), 1.0),
            sent: 0,
            time: 0,
            clock: None,
            held: None,
            still: false,
            waits: false,
            over: false,
            closed: false,
        };
        Film {
            address: address.to_owned(),
            reads,
            ours,
            events: MFCreateEventQueue()?,
            about,
            tracks,
            own,
            source: OnceLock::new(),
            state: Mutex::new(state),
            turned: Condvar::new(),
        }
    };
    let film = Arc::new(film);
    let held = lock(&HELD);
    let mut all = lock(&OPEN);
    all.retain(|film| film.strong_count() > 0);
    all.push(Arc::downgrade(&film));
    drop(all);
    film.hold(held.get(address).copied());
    drop(held);
    let source: IMFMediaSource = Source(film.clone()).into();
    let _ = film.source.set(source.downgrade()?);
    Ok(source)
}

/// What is told of the track with this number, and whether that is to be played.
pub fn track(about: &IMFPresentationDescriptor, at: u32) -> Answer<(IMFStreamDescriptor, bool)> {
    let (mut chosen, mut track) = (BOOL::default(), None);
    // SAFETY: what it is given lives as long as the call.
    unsafe { about.GetStreamDescriptorByIndex(at, &mut chosen, &mut track)? };
    Ok((track.ok_or(Error::from(E_FAIL))?, chosen.into()))
}

/// Without a sound a player goes on by itself, whether there is something to show or not, and
/// leaves out what is late then. For a sound it waits. So a film without one is given one that
/// is silent for as long as there are pictures.
fn hushed(about: &IMFPresentationDescriptor) -> Answer<IMFPresentationDescriptor> {
    // SAFETY: plain calls on objects that are there.
    unsafe {
        let tracks: Answer<Vec<_>> =
            (0..about.GetStreamDescriptorCount()?).map(|at| track(about, at)).collect();
        let tracks = tracks?;
        let ids: Answer<Vec<_>> = tracks.iter().map(|(track, _)| track.GetStreamIdentifier()).collect();
        let ids = ids?;

        let form = MFCreateMediaType()?;
        form.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        form.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        form.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        form.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000)?;
        form.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        form.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
        form.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 192_000)?;
        let id = (1..).find(|id| !ids.contains(id)).ok_or(E_FAIL)?;
        let hush = MFCreateStreamDescriptor(id, &[Some(form.clone())])?;
        hush.GetMediaTypeHandler()?.SetCurrentMediaType(&form)?;
        hush.SetUINT32(&HUSH, 1)?;

        let chosen = tracks.iter().map(|(_, chosen)| *chosen).chain([true]);
        let all: Vec<_> = tracks.iter().map(|(track, _)| track.clone()).chain([hush]).map(Some).collect();
        let hushed = MFCreatePresentationDescriptor(Some(&all))?;
        about.CopyAllItems(&hushed)?;
        for (at, chosen) in (0..).zip(chosen) {
            if chosen { hushed.SelectStream(at)? } else { hushed.DeselectStream(at)? }
        }
        Ok(hushed)
    }
}

pub fn tell(events: &IMFMediaEventQueue, what: MF_EVENT_TYPE, status: HRESULT, value: &PROPVARIANT) {
    // SAFETY: what it is given lives as long as the call.
    let told = unsafe { events.QueueEventParamVar(what.0 as u32, &GUID::zeroed(), status, value) };
    if let Err(error) = told {
        log::debug!("the player was not told: {error}");
    }
}

impl Track {
    fn new(about: IMFStreamDescriptor) -> Answer<Self> {
        // SAFETY: plain calls on objects that are there. The setup is as long as they say.
        unsafe {
            let types = about.GetMediaTypeHandler()?;
            let is_sound = types.GetMajorType()? == MFMediaType_Audio;
            let form = types.GetCurrentMediaType();
            let silence = form.as_ref().ok().filter(|_| is_sound).and_then(Silence::of);
            let setup = form.and_then(|form| {
                let mut setup = vec![0; form.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER)? as usize];
                form.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut setup, None)?;
                Ok(setup)
            });
            Ok(Track {
                id: about.GetStreamIdentifier()?,
                is_sound,
                silence,
                setup: setup.unwrap_or_default(),
                about,
                events: MFCreateEventQueue()?,
            })
        }
    }
}

impl Supply {
    fn of(given: Given) -> Self {
        match given {
            Given::Packets(packets) => Supply::Ours(packets),
            Given::Whole(file, name) => Supply::Theirs(Arc::new(Theirs::new(file, name))),
        }
    }

    /// Ends it. That may have to wait for others.
    fn end(&self) {
        match self {
            Supply::Ours(packets) => packets.stop(),
            Supply::Theirs(theirs) => theirs.end(),
        }
    }
}

impl Stream {
    /// Its player goes elsewhere.
    fn leaves(&mut self) {
        let Stream { voice, chosen, needs, .. } = mem::take(self);
        *self = Stream { voice, chosen, needs, ..Stream::default() };
    }

    /// Whether more of it is to come.
    pub fn is_open(&self) -> bool {
        self.chosen && !self.over
    }

    /// Up to when it is here.
    pub fn here(&self) -> Option<i64> {
        self.here
    }

    /// How much of it is here that the player has not got yet.
    pub fn in_hand(&self) -> i64 {
        self.here.map_or(0, |here| here - self.given.unwrap_or(self.begun))
    }

    /// How many samples the player asked for that are not here.
    pub fn lacks(&self) -> usize {
        self.asked.len().saturating_sub(self.came.len())
    }

    /// How long one of its samples lasts, once that is known.
    pub fn each(&self) -> Option<i64> {
        self.here.filter(|_| self.count > 0).map(|here| ((here - self.begun) / self.count).max(1))
    }

    /// How much of it the player has to have in hand to show a moment, if that is known.
    fn needs(&self, track: &Track) -> Option<i64> {
        if track.is_sound {
            // What is heard is there as soon as it comes.
            return Some(0);
        }
        self.needs.or_else(|| Some(i64::from(DEPTH.load(Ordering::Relaxed)) * self.each()?))
    }

    /// Takes in what is told of it. What is not a sound may be told in another order than it is
    /// shown in.
    fn take(&mut self, told: Told, is_sound: bool) {
        match &told {
            Told::Sample(sample, when) => {
                self.bytes += size(sample);
                if let Some(when) = when {
                    let here = *self.here.get_or_insert_with(|| {
                        self.begun = when.start;
                        when.start
                    });
                    // Where one does not tell how long it lasts, the next one does.
                    let each = self.each();
                    let gap = when.start - here - if when.is_empty() { each.unwrap_or(0) } else { 0 };
                    if is_sound && gap > each.map_or(LONGEST, |_| GAP) {
                        self.begun += gap;
                    }
                    self.count += i64::from(here != when.end);
                    self.here = Some(here.max(when.end));
                }
            }
            Told::End => self.over = true,
        }
        self.came.push_back(told);
    }
}

/// How many bytes a sample has.
fn size(sample: &IMFSample) -> usize {
    // SAFETY: a plain call on an object that is there.
    unsafe { sample.GetTotalLength() }.unwrap_or(0) as usize
}

impl State {
    /// Whether no more is to be kept.
    fn is_full(&self) -> bool {
        self.streams.iter().map(|stream| stream.bytes).sum::<usize>() >= MOST
    }

    /// Up to when the player has a track.
    fn has(&self, stream: &Stream) -> i64 {
        stream.given.map_or(self.sent, |given| given.max(self.sent))
    }
}

impl Film {
    pub fn lock(&self) -> Answer<MutexGuard<'_, State>> {
        let state = lock(&self.state);
        if state.closed { Err(MF_E_SHUTDOWN.into()) } else { Ok(state) }
    }

    pub fn is_open(&self) -> Answer<()> {
        self.lock().map(drop)
    }

    /// The same for who came for a turn, if that is still the one.
    pub fn lock_for(&self, turn: u64) -> Option<MutexGuard<'_, State>> {
        self.lock().ok().filter(|state| state.turn == turn)
    }

    /// What the player has.
    pub fn source(&self) -> Option<IMFMediaSource> {
        self.source.get().and_then(Weak::upgrade)
    }

    /// Whether Kadro brings it packet by packet.
    pub fn is_ours(&self) -> bool {
        self.ours
    }

    // --- What its player wants ------------------------------------------------

    /// Plays the tracks that are `chosen`, from `time` on, or from where it is.
    pub fn start(self: &Arc<Self>, chosen: &[bool], time: Option<i64>) -> Answer<()> {
        let mut state = self.lock()?;
        let same = state.streams.iter().map(|stream| stream.chosen).eq(chosen.iter().copied());
        let goes_on = time.is_none() && same && state.plays != Plays::No;
        let from = time.unwrap_or(if state.plays == Plays::No { 0 } else { state.time });
        let sent = !goes_on && state.plays != Plays::No;
        let first = state.turn == 0;
        if !goes_on {
            self.forget(&mut state);
            state.turn += 1;
            (state.sent, state.time) = (from, from);
        }
        state.plays = Plays::Yes;

        for (at, (track, chosen)) in self.tracks.iter().zip(chosen).enumerate() {
            let stream = &mut state.streams[at];
            stream.chosen = *chosen;
            if !goes_on {
                stream.leaves();
            }
            if !chosen {
                continue;
            }
            let known = stream.voice.is_some();
            let voice = stream.voice.get_or_insert_with(|| Voice { film: self.clone(), at }.into());
            let what = if known { MEUpdatedStream } else { MENewStream };
            let voice: &IUnknown = (&*voice).into();
            // SAFETY: what it is given lives as long as the call.
            unsafe { self.events.QueueEventParamUnk(what.0 as u32, &GUID::zeroed(), S_OK, voice)? };
            log::trace!("track {} is played", track.id);
        }
        let value = if goes_on { PROPVARIANT::default() } else { PROPVARIANT::from(from) };
        self.answer(&state, if sent { MESourceSeeked } else { MESourceStarted }, &value);
        if goes_on {
            if state.held == Some(Wait::Here) && !state.waits {
                self.stand(&mut state, true);
            }
            // What it has been told before a pause is not the end of it any more.
            state.over = false;
            state.streams.iter_mut().for_each(|stream| stream.done = false);
            self.serve_all(&mut state)?;
            return self.fetch(state);
        }
        state.waits = state.held.is_some();

        let (turn, before) = (state.turn, state.supply.take());
        // What was opened for the beginning is good for that. Windows' own goes anywhere, once.
        let (same, before) = match before {
            Some(supply @ Supply::Theirs(_)) if first => (Some(supply), None),
            Some(supply) if first && from == 0 => (Some(supply), None),
            before => (None, before),
        };
        state.supply = same.clone();
        drop(state);
        self.turned.notify_all();
        let film = self.clone();
        let brings = move || {
            if let Some(before) = before {
                before.end();
            }
            if let Err(error) = film.bring(turn, same, from)
                && film.lock_for(turn).is_some()
            {
                tell(&film.events, MEError, error.code(), &PROPVARIANT::default());
            }
        };
        let begun = thread::Builder::new().name("kadro-film".into()).spawn(brings);
        begun.map(drop).map_err(|_| E_FAIL.into())
    }

    /// Ends playing. It may begin again.
    pub fn stop(&self) -> Answer<()> {
        let mut state = self.lock()?;
        self.forget(&mut state);
        state.turn += 1;
        state.plays = Plays::No;
        let supply = state.supply.take();
        state.streams.iter_mut().for_each(Stream::leaves);
        self.answer(&state, MESourceStopped, &PROPVARIANT::default());
        drop(state);
        self.leave(supply);
        Ok(())
    }

    /// Gives nothing more for a while. What there is goes on coming in.
    pub fn pause(&self) -> Answer<()> {
        let mut state = self.lock()?;
        if state.plays != Plays::Yes {
            return Err(MF_E_INVALID_STATE_TRANSITION.into());
        }
        state.plays = Plays::Paused;
        self.answer(&state, MESourcePaused, &PROPVARIANT::default());
        Ok(())
    }

    /// Gives the next sample of a track, once it is there.
    pub fn ask(&self, at: usize, token: Option<IUnknown>) -> Answer<()> {
        let mut state = self.lock()?;
        let plays = state.plays;
        let stream = &mut state.streams[at];
        // It may ask before it hears that it was stopped. An error would be the end of it.
        if plays == Plays::No || !stream.chosen || stream.done {
            return Ok(());
        }
        stream.asked.push_back(token);
        self.serve_all(&mut state)?;
        self.fetch(state)
    }

    /// Tells the player what became of the film, and the same of each of the tracks it plays.
    fn answer(&self, state: &State, what: MF_EVENT_TYPE, value: &PROPVARIANT) {
        #[expect(non_upper_case_globals, reason = "they are Media Foundation's names")]
        let same = match what {
            MESourceStarted => MEStreamStarted,
            MESourceSeeked => MEStreamSeeked,
            MESourcePaused => MEStreamPaused,
            _ => MEStreamStopped,
        };
        tell(&self.events, what, S_OK, value);
        for (track, stream) in self.tracks.iter().zip(&state.streams) {
            if stream.chosen {
                tell(&track.events, same, S_OK, value);
            }
        }
    }

    // --- What it gets ---------------------------------------------------------

    /// Up to when it is known what the track with this number has.
    fn known(&self, state: &State, at: usize) -> Option<i64> {
        let others = state.streams.iter().enumerate().filter(|(other, stream)| *other != at && stream.chosen);
        let far = match state.is_full() {
            // What is not in the film has nothing for sure.
            _ if at >= self.own => 0,
            true => APART_IF_FULL,
            false => APART,
        };
        let nothing = others.filter_map(|(_, stream)| stream.here).max().map(|here| here - far);
        state.streams[at].here.max(nothing)
    }

    /// The pictures that are played.
    fn pictures<'a>(&'a self, state: &'a State) -> impl Iterator<Item = &'a Stream> {
        let tracks = self.tracks.iter().zip(&state.streams);
        tracks.filter(|(track, stream)| !track.is_sound && stream.chosen).map(|(_, stream)| stream)
    }

    /// For when the player is to get silence of a sound next: from where it has it on up to where
    /// that goes on, and behind its end for as long as there are pictures.
    fn silent(&self, state: &State, at: usize) -> Option<Range<i64>> {
        let stream = &state.streams[at];
        let (next, least) = match stream.came.front() {
            Some(Told::Sample(_, None)) => return None,
            Some(Told::Sample(_, Some(when))) => (when.start, if stream.rests { LEAST } else { GAP }),
            Some(Told::End) => (self.pictures(state).filter_map(Stream::here).max()?, GAP),
            None => (self.known(state, at)?, PIECE),
        };
        let from = state.has(stream) + if stream.vague { stream.each().unwrap_or(0) } else { 0 };
        let until = if next - from < 2 * PIECE { next } else { from + PIECE };
        (next - from >= least).then_some(from..until)
    }

    /// Has somebody bring the film from `time` on, unless the player was sent elsewhere
    /// meanwhile.
    fn bring(self: &Arc<Self>, turn: u64, supply: Option<Supply>, time: i64) -> Answer<()> {
        let supply = match supply {
            Some(supply) => supply,
            None => {
                let given = super::given(&self.address, time as f64 / SECOND).ok_or(MF_E_NET_READ)?;
                let supply = Supply::of(given);
                match self.lock_for(turn) {
                    Some(mut state) => state.supply = Some(supply.clone()),
                    None => return Ok(()),
                }
                supply
            }
        };
        match supply {
            Supply::Ours(packets) => ours::bring(self, turn, &*packets),
            Supply::Theirs(theirs) => theirs.bring(self, turn, time),
        }
    }

    /// Whether a track of the film is played in a turn. Nothing if that is not the one any more.
    pub fn chosen(&self, turn: u64) -> Option<Vec<bool>> {
        let state = self.lock_for(turn)?;
        Some(state.streams[..self.own].iter().map(|stream| stream.chosen).collect())
    }

    /// Waits until more is wanted of what is played in a turn. Nothing if that is not the one
    /// any more.
    pub fn wants(&self, turn: u64) -> Option<()> {
        let state = self.lock_for(turn)?;
        let rests = |state: &mut State| {
            if state.turn != turn || state.closed {
                return false;
            }
            let ahead = self.ahead(state);
            // That a sound has a gap may be told far ahead of the pictures.
            let chosen = state.streams.iter().filter(|stream| stream.chosen);
            let from = chosen.map(|stream| state.has(stream)).min().unwrap_or(state.sent);
            let lacks = |(at, track): (usize, &Track)| {
                let stream = &state.streams[at];
                stream.is_open()
                    && match track.is_sound {
                        true => self.known(state, at).is_none_or(|known| known < from + ahead),
                        // It may take a while until the next picture of what hardly moves, and
                        // decoders hold back some until others come.
                        false => stream.in_hand() < ahead || stream.lacks() > 0,
                    }
            };
            state.is_full() || !self.tracks.iter().enumerate().any(lacks)
        };
        let state = self.turned.wait_while(state, rests).unwrap_or_else(PoisonError::into_inner);
        (state.turn == turn && !state.closed).then_some(())
    }

    /// Takes in what is told of a track in a turn.
    pub fn take(&self, turn: u64, at: usize, told: Told) -> Answer<()> {
        let Some(mut state) = self.lock_for(turn) else {
            return Ok(());
        };
        state.streams[at].take(told, self.tracks[at].is_sound);
        let (own, more) = state.streams.split_at_mut(self.own);
        if !own.iter().any(Stream::is_open) {
            more.iter_mut().filter(|stream| stream.is_open()).for_each(|stream| stream.take(Told::End, true));
        }
        // It may show that there is nothing of another one.
        self.serve_all(&mut state)
    }

    /// Gives the player what it asked for of a track, as far as that is here.
    fn serve(&self, state: &mut State, at: usize) -> Answer<()> {
        let track = &self.tracks[at];
        // Without its sound the player does not begin. The picture it may show before.
        if state.plays != Plays::Yes || (state.waits && track.is_sound) {
            return Ok(());
        }
        while !state.streams[at].done {
            let silent = track.silence.and_then(|silence| Some((silence, self.silent(state, at)?)));
            let goes_on = track.silence.is_some() && self.pictures(state).any(Stream::is_open);
            let stream = &mut state.streams[at];
            let asked = !stream.asked.is_empty();
            let (sample, when) = match (silent, stream.came.front()) {
                (Some((silence, when)), _) if asked => {
                    if at < self.own && !mem::replace(&mut stream.rests, true) {
                        log::trace!(
                            "track {} has nothing from {:.3} s on",
                            track.id,
                            when.start as f64 / SECOND
                        );
                    }
                    (silence.sample(&when)?, Some(when))
                }
                (None, Some(Told::Sample(..))) if asked => {
                    let Some(Told::Sample(sample, when)) = stream.came.pop_front() else { break };
                    stream.rests = false;
                    stream.bytes = stream.bytes.saturating_sub(size(&sample));
                    (sample, when)
                }
                (None, Some(Told::End)) if !goes_on => {
                    stream.done = true;
                    tell(&track.events, MEEndOfStream, S_OK, &PROPVARIANT::default());
                    break;
                }
                _ => break,
            };
            // SAFETY: plain calls on objects that are there.
            unsafe {
                if let Some(token) = stream.asked.pop_front().flatten() {
                    sample.SetUnknown(&MFSampleExtension_Token, &token)?;
                }
                let what = MEMediaSample.0 as u32;
                track.events.QueueEventParamUnk(what, &GUID::zeroed(), S_OK, &sample)?;
            }
            stream.served = Some(Instant::now());
            if let Some(when) = when {
                (stream.given, stream.vague) = (Some(when.end), when.is_empty());
                state.time = state.time.max(when.end);
            }
        }
        let mut chosen = state.streams.iter().filter(|stream| stream.chosen);
        if chosen.all(|stream| stream.done) && !mem::replace(&mut state.over, true) {
            tell(&self.events, MEEndOfPresentation, S_OK, &PROPVARIANT::default());
        }
        Ok(())
    }

    fn serve_all(&self, state: &mut State) -> Answer<()> {
        (0..self.tracks.len()).try_for_each(|at| self.serve(state, at))
    }

    /// So much of each track is to be in hand.
    pub fn ahead(&self, state: &State) -> i64 {
        match self.reads {
            Reads::Ahead => (AHEAD * f64::from(state.rate.1).max(1.0)) as i64,
            Reads::AsAsked => 0,
        }
    }

    /// Has more brought, as far as it is wanted.
    pub fn fetch(&self, state: MutexGuard<'_, State>) -> Answer<()> {
        self.turned.notify_all();
        let Some(Supply::Theirs(theirs)) = state.supply.clone() else {
            return Ok(());
        };
        let wanted = theirs.wants(&state.streams[..self.own], self.ahead(&state));
        let turn = state.turn;
        // It may be about to read. Who brings that looks at the state of the film.
        drop(state);
        match theirs.ask(wanted) {
            Err(error) if self.lock_for(turn).is_some() => Err(error),
            _ => Ok(()),
        }
    }

    // --- Waiting --------------------------------------------------------------

    /// Has the clock of the player stand, or go on.
    fn stand(&self, state: &mut State, still: bool) {
        if mem::replace(&mut state.still, still) != still {
            let what = if still { MEBufferingStarted } else { MEBufferingStopped };
            tell(&self.events, what, S_OK, &PROPVARIANT::default());
        }
    }

    /// The player goes elsewhere, or nowhere.
    fn forget(&self, state: &mut State) {
        self.stand(state, false);
        state.waits = false;
        state.over = false;
    }

    /// The time on the clock of the player, if that runs. A player that asks for something may
    /// have its clock wait for that: this is for others.
    fn now(&self) -> Option<i64> {
        let clock = self.lock().ok()?.clock.clone()?;
        // SAFETY: plain calls on an object that is there.
        unsafe {
            let runs = clock.GetState(0).ok()? == MFCLOCK_STATE_RUNNING;
            runs.then(|| clock.GetTime().ok()).flatten()
        }
    }

    /// What is seen `now`, and how much of the film the player has got by then, tells how much
    /// that takes, as long as it gets all it asks for.
    fn learn(&self, state: &mut State, now: i64) {
        if state.still || now <= state.sent {
            return;
        }
        for (track, stream) in self.tracks.iter().zip(&mut state.streams) {
            let rests = stream.served.is_some_and(|served| served.elapsed() >= RESTS);
            if !track.is_sound && stream.chosen && !stream.done && stream.asked.is_empty() && rests {
                let needs = (stream.given.unwrap_or(now) - now).max(0);
                stream.needs = Some(needs);
                if let Some(each) = stream.each() {
                    DEPTH.store((needs / each) as u32, Ordering::Relaxed);
                }
            }
        }
    }

    /// See [`super::left`].
    pub fn left(&self) -> Option<f64> {
        let now = self.now()?;
        let mut state = self.lock().ok()?;
        if now <= state.sent {
            // It has not begun to use anything up.
            return None;
        }
        self.learn(&mut state, now);
        let open = self.tracks.iter().enumerate().filter(|(at, _)| state.streams[*at].is_open());
        let left =
            open.map(|(at, track)| Some(self.known(&state, at)? - state.streams[at].needs(track)? - now));
        Some(left.min()?? as f64 / SECOND)
    }

    /// See [`super::needs`].
    pub fn needs(&self) -> Option<f64> {
        let now = self.now();
        let mut state = self.lock().ok()?;
        if let Some(now) = now {
            self.learn(&mut state, now);
        }
        let chosen = self.tracks.iter().zip(&state.streams).filter(|(_, stream)| stream.chosen);
        let needs = chosen
            .map(|(track, stream)| stream.needs(track))
            .try_fold(0, |most, needs| Some(most.max(needs?)))?;
        Some(needs as f64 / SECOND)
    }

    /// See [`super::hold`].
    pub fn hold(&self, wait: Option<Wait>) {
        let now = self.now();
        let Ok(mut state) = self.lock() else {
            return;
        };
        state.held = wait;
        if wait.is_none() {
            state.waits = false;
            let served = self.serve_all(&mut state);
            self.stand(&mut state, false);
            if let Err(error) = served.and_then(|()| self.fetch(state)) {
                log::debug!("the player did not get what was kept back: {error}");
            }
        } else if state.plays == Plays::Yes && !state.waits {
            if now.is_none_or(|now| now <= state.sent) {
                // It is about to begin, and waits by itself for what is kept back.
                state.waits = true;
            } else if wait == Some(Wait::Here) {
                self.stand(&mut state, true);
            }
        }
    }

    /// Ends it for good.
    pub fn close(&self) {
        let Ok(mut state) = self.lock() else {
            return;
        };
        state.closed = true;
        let supply = state.supply.take();
        // They have the film, which has them.
        let gone = (mem::take(&mut state.streams), state.clock.take());
        drop(state);
        drop(gone);
        for events in self.tracks.iter().map(|track| &track.events).chain([&self.events]) {
            // SAFETY: a plain call.
            let _ = unsafe { events.Shutdown() };
        }
        self.leave(supply);
    }

    /// Ends who brought it, elsewhere: the player is not to wait for that.
    fn leave(&self, supply: Option<Supply>) {
        self.turned.notify_all();
        if let Some(supply) = supply {
            thread::spawn(move || supply.end());
        }
    }
}
