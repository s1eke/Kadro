//! What a player sees of a [`Film`]: a source, and a stream for each of its tracks.

use std::{ffi::c_void, sync::Arc};

use windows::{
    Win32::Media::MediaFoundation::{
        IMFAsyncCallback, IMFAsyncResult, IMFClockConsumer, IMFClockConsumer_Impl, IMFGetService,
        IMFGetService_Impl, IMFMediaEvent, IMFMediaEventGenerator_Impl, IMFMediaSource, IMFMediaSource_Impl,
        IMFMediaStream, IMFMediaStream_Impl, IMFPresentationClock, IMFPresentationDescriptor, IMFRateControl,
        IMFRateControl_Impl, IMFRateSupport, IMFRateSupport_Impl, IMFStreamDescriptor,
        MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS, MESourceRateChanged, MF_E_NO_CLOCK, MF_E_REVERSE_UNSUPPORTED,
        MF_E_SHUTDOWN, MF_E_THINNING_UNSUPPORTED, MF_E_UNSUPPORTED_RATE, MF_E_UNSUPPORTED_SERVICE,
        MF_E_UNSUPPORTED_TIME_FORMAT, MF_RATE_CONTROL_SERVICE, MFMEDIASOURCE_CAN_PAUSE,
        MFMEDIASOURCE_CAN_SEEK, MFRATE_DIRECTION, MFRATE_REVERSE,
    },
    Win32::{Foundation::S_OK, System::Com::StructuredStorage::PROPVARIANT},
    core::{BOOL, GUID, HRESULT, IUnknown, IUnknownImpl, Ref, Result as Answer, implement},
};

use super::film::{Film, tell, track};

/// The film, for its player. The interfaces' own words are at
/// <https://learn.microsoft.com/windows/win32/medfound/writing-a-custom-media-source>.
#[implement(IMFMediaSource, IMFGetService, IMFRateSupport, IMFRateControl, IMFClockConsumer)]
pub struct Source(pub Arc<Film>);

impl Drop for Source {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl IMFMediaSource_Impl for Source_Impl {
    fn GetCharacteristics(&self) -> Answer<u32> {
        self.0.is_open()?;
        Ok((MFMEDIASOURCE_CAN_SEEK.0 | MFMEDIASOURCE_CAN_PAUSE.0) as u32)
    }

    fn CreatePresentationDescriptor(&self) -> Answer<IMFPresentationDescriptor> {
        self.0.is_open()?;
        // SAFETY: a plain call.
        unsafe { IMFPresentationDescriptor::Clone(&self.0.about) }
    }

    fn Start(
        &self,
        about: Ref<IMFPresentationDescriptor>,
        format: *const GUID,
        position: *const PROPVARIANT,
    ) -> Answer<()> {
        // SAFETY: the caller's, if there are any.
        let (format, position) = unsafe { (format.as_ref(), position.as_ref()) };
        if format.is_some_and(|format| *format != GUID::zeroed()) {
            return Err(MF_E_UNSUPPORTED_TIME_FORMAT.into());
        }
        let time = match position.filter(|position| !position.is_empty()) {
            Some(position) => Some(i64::try_from(position).map_err(|_| MF_E_UNSUPPORTED_TIME_FORMAT)?),
            None => None,
        };
        let about = about.ok()?;
        let chosen: Answer<Vec<bool>> =
            (0..self.0.tracks.len() as u32).map(|at| Ok(track(about, at)?.1)).collect();
        self.0.start(&chosen?, time)
    }

    fn Stop(&self) -> Answer<()> {
        self.0.stop()
    }

    fn Pause(&self) -> Answer<()> {
        self.0.pause()
    }

    fn Shutdown(&self) -> Answer<()> {
        self.0.close();
        Ok(())
    }
}

impl IMFGetService_Impl for Source_Impl {
    fn GetService(&self, service: *const GUID, what: *const GUID, object: *mut *mut c_void) -> Answer<()> {
        // SAFETY: the caller's.
        if unsafe { *service } == MF_RATE_CONTROL_SERVICE {
            // SAFETY: the same.
            return unsafe { self.QueryInterface(what, object) }.ok();
        }
        Err(MF_E_UNSUPPORTED_SERVICE.into())
    }
}

impl IMFClockConsumer_Impl for Source_Impl {
    fn SetPresentationClock(&self, clock: Ref<IMFPresentationClock>) -> Answer<()> {
        self.0.lock()?.clock = clock.cloned();
        Ok(())
    }

    fn GetPresentationClock(&self) -> Answer<IMFPresentationClock> {
        self.0.lock()?.clock.clone().ok_or(MF_E_NO_CLOCK.into())
    }
}

/// The fastest that Windows' own sources play.
const FASTEST: f32 = 128.0;

/// Whether a film is played so: only forwards, and with all of its pictures.
fn plays(backwards: bool, thins: BOOL) -> Answer<()> {
    match (backwards, thins.as_bool()) {
        (true, _) => Err(MF_E_REVERSE_UNSUPPORTED.into()),
        (_, true) => Err(MF_E_THINNING_UNSUPPORTED.into()),
        _ => Ok(()),
    }
}

impl IMFRateSupport_Impl for Source_Impl {
    fn GetSlowestRate(&self, direction: MFRATE_DIRECTION, thins: BOOL) -> Answer<f32> {
        plays(direction == MFRATE_REVERSE, thins).map(|()| 0.0)
    }

    fn GetFastestRate(&self, direction: MFRATE_DIRECTION, thins: BOOL) -> Answer<f32> {
        plays(direction == MFRATE_REVERSE, thins).map(|()| FASTEST)
    }

    fn IsRateSupported(&self, thins: BOOL, rate: f32, nearest: *mut f32) -> Answer<()> {
        plays(rate < 0.0, thins)?;
        // SAFETY: the place for the nearest is the caller's.
        if let Some(nearest) = unsafe { nearest.as_mut() } {
            *nearest = rate.min(FASTEST);
        }
        if rate > FASTEST { Err(MF_E_UNSUPPORTED_RATE.into()) } else { Ok(()) }
    }
}

/// It is played anew for every other speed, from where it is.
impl IMFRateControl_Impl for Source_Impl {
    fn SetRate(&self, thins: BOOL, rate: f32) -> Answer<()> {
        self.0.lock()?.rate = (thins, rate);
        tell(&self.0.events, MESourceRateChanged, S_OK, &PROPVARIANT::default());
        Ok(())
    }

    fn GetRate(&self, thins: *mut BOOL, rate: *mut f32) -> Answer<()> {
        let state = self.0.lock()?;
        // SAFETY: the caller's, if there are any.
        unsafe {
            if let Some(thins) = thins.as_mut() {
                *thins = state.rate.0;
            }
            if let Some(rate) = rate.as_mut() {
                *rate = state.rate.1;
            }
        }
        Ok(())
    }
}

/// One of its tracks.
#[implement(IMFMediaStream)]
pub struct Voice {
    pub film: Arc<Film>,
    pub at: usize,
}

impl IMFMediaStream_Impl for Voice_Impl {
    fn GetMediaSource(&self) -> Answer<IMFMediaSource> {
        self.film.is_open()?;
        self.film.source().ok_or(MF_E_SHUTDOWN.into())
    }

    fn GetStreamDescriptor(&self) -> Answer<IMFStreamDescriptor> {
        self.film.is_open()?;
        Ok(self.film.tracks[self.at].about.clone())
    }

    fn RequestSample(&self, token: Ref<IUnknown>) -> Answer<()> {
        self.film.ask(self.at, token.cloned())
    }
}

/// Both tell their player by a queue of their own.
macro_rules! tells {
    ($what:ident, $self:ident => $events:expr) => {
        impl IMFMediaEventGenerator_Impl for $what {
            fn GetEvent(&$self, flags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS) -> Answer<IMFMediaEvent> {
                // SAFETY: a plain call.
                unsafe { $events.GetEvent(flags.0) }
            }

            fn BeginGetEvent(&$self, callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> Answer<()> {
                // SAFETY: a plain call.
                unsafe { $events.BeginGetEvent(callback.as_ref(), state.as_ref()) }
            }

            fn EndGetEvent(&$self, result: Ref<IMFAsyncResult>) -> Answer<IMFMediaEvent> {
                // SAFETY: a plain call.
                unsafe { $events.EndGetEvent(result.as_ref()) }
            }

            fn QueueEvent(
                &$self,
                what: u32,
                more: *const GUID,
                status: HRESULT,
                value: *const PROPVARIANT,
            ) -> Answer<()> {
                // SAFETY: the caller's.
                unsafe { $events.QueueEventParamVar(what, more, status, value) }
            }
        }
    };
}

tells!(Source_Impl, self => self.0.events);
tells!(Voice_Impl, self => self.film.tracks[self.at].events);
