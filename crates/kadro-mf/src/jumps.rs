//! Jumps while a film is paused.
//!
//! Windows' player gets to another place only while it is asked for pictures. NSH 0.11 asks
//! a paused one when it hears that it got there. So it never got there, and the picture stayed
//! as it was. NSH 0.12 asks right away: with that one this can go.
//!
//! Until then NSH is given a [player](Asked) of ours, with the system's behind it.

use windows::{
    Win32::{
        Foundation::{RECT, S_FALSE, S_OK},
        Media::MediaFoundation::{
            IMFAttributes, IMFMediaEngine, IMFMediaEngine_Impl, IMFMediaEngineNotify,
            IMFMediaEngineSrcElements, IMFMediaError, IMFMediaTimeRange, MF_MEDIA_ENGINE_CALLBACK,
            MF_MEDIA_ENGINE_CANPLAY, MF_MEDIA_ENGINE_ERR, MF_MEDIA_ENGINE_EVENT_SEEKED,
            MF_MEDIA_ENGINE_PRELOAD, MFARGB, MFVideoNormalizedRect,
        },
    },
    core::{BOOL, BSTR, IUnknown, Interface, Ref, Result as Answer, implement},
};

/// The player that was made with these attributes, for one who asks like that.
pub fn asked(theirs: IMFMediaEngine, attributes: &IMFAttributes) -> Answer<IMFMediaEngine> {
    // SAFETY: a plain call.
    let nsh = unsafe { attributes.GetUnknown(&MF_MEDIA_ENGINE_CALLBACK)? };
    Ok(Asked { theirs, nsh }.into())
}

/// Does what the system's does. On its way elsewhere it has itself asked for pictures again
/// and again, and has none before it is there.
#[implement(IMFMediaEngine)]
struct Asked {
    theirs: IMFMediaEngine,
    /// Hears what happens to the player.
    nsh: IMFMediaEngineNotify,
}

impl Asked {
    fn ask(&self) -> Answer<()> {
        // SAFETY: a plain call.
        unsafe { self.nsh.EventNotify(MF_MEDIA_ENGINE_EVENT_SEEKED.0 as u32, 0, 0) }
    }
}

macro_rules! theirs {
    ($($name:ident($($given:ident: $kind:ty),*) -> $answer:ty;)*) => {
        $(fn $name(&self, $($given: $kind),*) -> $answer {
            // SAFETY: what the caller gives goes on as it is.
            unsafe { self.theirs.$name($($given.into()),*) }
        })*
    };
}

impl IMFMediaEngine_Impl for Asked_Impl {
    fn SetCurrentTime(&self, time: f64) -> Answer<()> {
        // SAFETY: a plain call.
        unsafe { self.theirs.SetCurrentTime(time)? };
        self.ask()
    }

    fn OnVideoStreamTick(&self) -> Answer<i64> {
        let mut time = 0;
        // SAFETY: plain calls; what they write to lives as long as they do.
        let (said, on_its_way) = unsafe {
            let said = (self.theirs.vtable().OnVideoStreamTick)(self.theirs.as_raw(), &mut time);
            (said, self.theirs.IsSeeking().as_bool())
        };
        if on_its_way {
            self.ask()?;
        }
        // Without a new picture it succeeds too, but with another number.
        match said {
            S_OK if on_its_way => Err(S_FALSE.into()),
            S_OK => Ok(time),
            _ => Err(said.into()),
        }
    }

    fn SetSourceElements(&self, elements: Ref<IMFMediaEngineSrcElements>) -> Answer<()> {
        // SAFETY: a plain call.
        unsafe { self.theirs.SetSourceElements(elements.as_ref()) }
    }

    fn TransferVideoFrame(
        &self,
        surface: Ref<IUnknown>,
        from: *const MFVideoNormalizedRect,
        to: *const RECT,
        border: *const MFARGB,
    ) -> Answer<()> {
        // SAFETY: what the caller gives goes on as it is.
        unsafe { self.theirs.TransferVideoFrame(surface.as_ref(), Some(from), to, Some(border)) }
    }

    theirs! {
        GetError() -> Answer<IMFMediaError>;
        SetErrorCode(error: MF_MEDIA_ENGINE_ERR) -> Answer<()>;
        SetSource(address: &BSTR) -> Answer<()>;
        GetCurrentSource() -> Answer<BSTR>;
        GetNetworkState() -> u16;
        GetPreload() -> MF_MEDIA_ENGINE_PRELOAD;
        SetPreload(preload: MF_MEDIA_ENGINE_PRELOAD) -> Answer<()>;
        GetBuffered() -> Answer<IMFMediaTimeRange>;
        Load() -> Answer<()>;
        CanPlayType(kind: &BSTR) -> Answer<MF_MEDIA_ENGINE_CANPLAY>;
        GetReadyState() -> u16;
        IsSeeking() -> BOOL;
        GetCurrentTime() -> f64;
        GetStartTime() -> f64;
        GetDuration() -> f64;
        IsPaused() -> BOOL;
        GetDefaultPlaybackRate() -> f64;
        SetDefaultPlaybackRate(rate: f64) -> Answer<()>;
        GetPlaybackRate() -> f64;
        SetPlaybackRate(rate: f64) -> Answer<()>;
        GetPlayed() -> Answer<IMFMediaTimeRange>;
        GetSeekable() -> Answer<IMFMediaTimeRange>;
        IsEnded() -> BOOL;
        GetAutoPlay() -> BOOL;
        SetAutoPlay(on: BOOL) -> Answer<()>;
        GetLoop() -> BOOL;
        SetLoop(on: BOOL) -> Answer<()>;
        Play() -> Answer<()>;
        Pause() -> Answer<()>;
        GetMuted() -> BOOL;
        SetMuted(on: BOOL) -> Answer<()>;
        GetVolume() -> f64;
        SetVolume(volume: f64) -> Answer<()>;
        HasVideo() -> BOOL;
        HasAudio() -> BOOL;
        GetNativeVideoSize(width: *mut u32, height: *mut u32) -> Answer<()>;
        GetVideoAspectRatio(width: *mut u32, height: *mut u32) -> Answer<()>;
        Shutdown() -> Answer<()>;
    }
}
