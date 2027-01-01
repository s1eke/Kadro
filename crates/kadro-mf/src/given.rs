//! Films that Kadro itself gives to Windows' players, at addresses that begin with [`SCHEME`].
//!
//! Windows reads a film from the network as well. But it keeps all of it once more, in a file
//! of its own, and is slow to begin and to go elsewhere. It goes nowhere in a Matroska without
//! an index: a recording that was cut short, or one that a browser made. In a transport stream
//! it lands beside the place, and some sounds in MP4 it does not see. And when it runs dry, its
//! clock and the sound go on, and only the picture stands still.
//!
//! So a player gets a [source](film) of the program's own. It takes such films [packet by
//! packet](Packets) from Kadro, and every other one as a [file](File) which Windows reads. It
//! knows what is left to be played, and can have the player wait. Where a sound has a gap, it
//! is [silent](silence), so that the clock goes on evenly.

mod bytes;
mod film;
mod ours;
mod silence;
mod source;
#[cfg(test)]
mod tests;
mod theirs;

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, OnceLock},
    thread,
};

use windows::{
    Win32::{
        Media::{
            Audio::{IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia, eRender},
            MediaFoundation::{
                IMFAsyncCallback, IMFAsyncResult, IMFByteStream, IMFMediaEngineExtension,
                IMFMediaEngineExtension_Impl, IMFMediaSource, MF_E_UNSUPPORTED_SCHEME,
                MF_MEDIA_ENGINE_CANPLAY, MF_MEDIA_ENGINE_CANPLAY_NOT_SUPPORTED, MF_OBJECT_MEDIASOURCE,
                MF_OBJECT_TYPE,
            },
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    },
    core::{BOOL, BSTR, IUnknown, Interface, OutRef, Ref, Result as Answer, implement},
};

use crate::start;
use bytes::{Who, lock, told};
pub use film::HUSH;

/// What the addresses of such films begin with.
pub const SCHEME: &str = "kadro://";

/// A film as a file. What it says may be a while off.
pub trait File: Send + Sync {
    /// How many bytes it has. Nothing if that will never be known.
    fn size(&self) -> Option<u64>;
    /// Fills a buffer with those from a place on. Tells how many: fewer only at the end.
    /// Nothing if they will never be here.
    fn read(&self, pos: u64, into: &mut [u8]) -> Option<usize>;
    /// Has those who wait for it give up, for good.
    fn stop(&self);
}

/// The packets of a film, from the last keyframe before a moment on.
pub trait Packets: Send + Sync {
    /// A Matroska that says of itself and of its tracks what there is to say of the film, and
    /// has nothing else in it.
    fn about(&self) -> Vec<u8>;
    /// The next one of these tracks. None at the end. It may be a while off.
    fn next(&self, tracks: &[u32]) -> Result<Option<Packet>, Gone>;
    /// Has those who wait for one give up, for good.
    fn stop(&self);
}

/// It will never be here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gone;

/// A picture, or a packet of a sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    /// The number that its track has in the film.
    pub track: u32,
    /// When it is shown or heard, and how long if the film says so, in parts of 100 ns.
    pub time: i64,
    pub lasts: Option<i64>,
    /// Whether one can begin with it.
    pub key: bool,
    /// It consists of units, each of which has its length in front of it, in so many bytes.
    pub units: Option<usize>,
    /// What its decoder has to know, if that is not what the film says of its track. That is
    /// only for AAC (`AudioSpecificConfig`).
    pub setup: Option<Vec<u8>>,
    pub data: Vec<u8>,
}

/// How the film at an address is given.
pub enum Given {
    /// As a file with this name. Windows finds every place in it.
    Whole(Arc<dyn File>, String),
    /// From the moment on that was asked for.
    Packets(Arc<dyn Packets>),
}

/// Finds the film at an address, for who wants to begin at a moment. That is in seconds. It
/// does not wait for anything.
pub type Give = fn(&str, f64) -> Option<Given>;

static GIVE: OnceLock<Give> = OnceLock::new();

/// Who knows the films. To be told once, before the first is opened.
pub fn give(give: Give) {
    let _ = GIVE.set(give);
}

/// The film at an address from a moment on, if it is one of these.
fn given(address: &str, time: f64) -> Option<Given> {
    GIVE.get().filter(|_| address.starts_with(SCHEME))?(address, time)
}

/// How much of a film is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reads {
    /// Some seconds more than what was asked for, so that it goes on by itself.
    Ahead,
    /// No more than that.
    AsAsked,
}

/// The film at an address, for who reads it so. Nothing if it is none of these.
pub fn source(address: &str, reads: Reads) -> Option<Answer<IMFMediaSource>> {
    Some(film::open(address, given(address, 0.0)?, reads))
}

/// Whether the film at an address begins at a keyframe wherever its reader is sent. Windows' own
/// sources do not always find one.
pub fn begins_at_keyframes(address: &str) -> bool {
    film::of(address).is_some_and(|film| film.is_ours())
}

/// For how many more seconds of it the player of the film at an address has all it needs, if
/// no more of it comes. Nothing if it stands still.
pub fn left(address: &str) -> Option<f64> {
    film::of(address)?.left()
}

/// How many seconds of the film at an address its player has to have in hand to show anything.
/// Nothing as long as that is not known.
pub fn needs(address: &str) -> Option<f64> {
    film::of(address)?.needs()
}

/// Why a player is to wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// It runs dry where it is.
    Here,
    /// It is being sent elsewhere, and not all is here that it needs there.
    There,
}

/// The films whose players are to wait.
static HELD: Mutex<BTreeMap<String, Wait>> = Mutex::new(BTreeMap::new());

/// Whether there is anything to hear a film with. The clock of a player goes by that, and it
/// waits for no more than what is heard. Without it the player that is to [wait](hold) has to be
/// paused as well.
pub fn can_be_heard() -> bool {
    let device = || {
        start()?;
        // SAFETY: plain calls.
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
            all.GetDefaultAudioEndpoint(eRender, eMultimedia)
        }
    };
    let device: Answer<IMMDevice> = device();
    device.is_ok()
}

/// Has the player of the film at an address wait, or go on. It may be told before it has
/// opened the film.
pub fn hold(address: &str, wait: Option<Wait>) {
    let mut all = lock(&HELD);
    match wait {
        Some(wait) => drop(all.insert(address.to_owned(), wait)),
        None => drop(all.remove(address)),
    }
    if let Some(film) = film::of(address) {
        film.hold(wait);
    }
}

/// What a player asks for the films at addresses it does not know.
#[implement(IMFMediaEngineExtension)]
pub struct Extension;

impl IMFMediaEngineExtension_Impl for Extension_Impl {
    fn CanPlayType(&self, _: BOOL, _: &BSTR) -> Answer<MF_MEDIA_ENGINE_CANPLAY> {
        Ok(MF_MEDIA_ENGINE_CANPLAY_NOT_SUPPORTED)
    }

    fn BeginCreateObject(
        &self,
        address: &BSTR,
        _: Ref<IMFByteStream>,
        kind: MF_OBJECT_TYPE,
        cookie: OutRef<IUnknown>,
        callback: Ref<IMFAsyncCallback>,
        state: Ref<IUnknown>,
    ) -> Answer<()> {
        let address = address.display().to_string();
        // It asks for a file first.
        if kind != MF_OBJECT_MEDIASOURCE || !address.starts_with(SCHEME) {
            return Err(MF_E_UNSUPPORTED_SCHEME.into());
        }
        // There is none, and nobody has to have a place for it.
        let _ = cookie.write(None);
        let who = Who::new(callback, state);
        // The beginning of the film is read for that, which may be a while off.
        thread::spawn(move || {
            let made = source(&address, Reads::Ahead).unwrap_or(Err(MF_E_UNSUPPORTED_SCHEME.into()));
            if let Err(error) = &made {
                log::debug!("{address} could not be opened: {error}");
            }
            who.tell(made.and_then(|source| source.cast()));
        });
        Ok(())
    }

    fn CancelObjectCreation(&self, _: Ref<IUnknown>) -> Answer<()> {
        Ok(())
    }

    fn EndCreateObject(&self, result: Ref<IMFAsyncResult>) -> Answer<IUnknown> {
        told(result)
    }
}
