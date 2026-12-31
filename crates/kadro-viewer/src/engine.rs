//! Windows' player, made and run the way NSH does it, but without a graphics card.

use std::{
    cell::Cell,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::S_OK,
        Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        Media::MediaFoundation::{
            CLSID_MFMediaEngineClassFactory, IMFMediaEngine, IMFMediaEngineClassFactory,
            IMFMediaEngineNotify, IMFMediaEngineNotify_Impl, MF_MEDIA_ENGINE_CALLBACK, MF_MEDIA_ENGINE_EVENT,
            MF_MEDIA_ENGINE_EVENT_CANPLAY, MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_SEEKED,
            MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MFCreateAttributes,
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        System::Ole::OleInitialize,
        UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW},
    },
    core::{BSTR, Interface, Result, implement},
};

use crate::Player;

/// What the thread of an interface does before anything else.
pub fn begin() {
    // SAFETY: a plain call.
    unsafe { OleInitialize(None).unwrap() };
}

#[implement(IMFMediaEngineNotify)]
struct Notify(Sender<MF_MEDIA_ENGINE_EVENT>);

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _: usize, _: u32) -> Result<()> {
        let _ = self.0.send(MF_MEDIA_ENGINE_EVENT(event as i32));
        Ok(())
    }
}

/// A player, and what it tells.
pub fn player() -> (IMFMediaEngine, Receiver<MF_MEDIA_ENGINE_EVENT>) {
    let (events, heard) = channel();
    let mut attributes = None;
    // SAFETY: plain calls on objects that are there.
    unsafe {
        MFCreateAttributes(&mut attributes, 2).unwrap();
        let attributes = attributes.unwrap();
        let notify = IMFMediaEngineNotify::from(Notify(events));
        attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify).unwrap();
        let format = DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32;
        attributes.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, format).unwrap();
        let factory: IMFMediaEngineClassFactory =
            CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        (factory.CreateInstance(0, &attributes).unwrap(), heard)
    }
}

/// What the thread of an interface does all the time. It has messages to see to, and it
/// asks for pictures: until it does, the player's clock stands still. The time of the
/// picture, in seconds, when there is a new one.
pub fn turn(player: &IMFMediaEngine) -> Option<f64> {
    let mut message = MSG::default();
    let mut time = 0;
    // SAFETY: what they write to lives as long as the calls.
    let new = unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
        // Without a new one it succeeds too, but with another number.
        (player.vtable().OnVideoStreamTick)(player.as_raw(), &mut time) == S_OK
    };
    thread::sleep(Duration::from_millis(5));
    new.then_some(time as f64 / 1e7)
}

/// A film in such a player.
pub struct Playback {
    engine: IMFMediaEngine,
    heard: Receiver<MF_MEDIA_ENGINE_EVENT>,
    ready: Cell<bool>,
    there: Cell<bool>,
    shown: Cell<f64>,
}

impl Playback {
    pub fn open(address: &str) -> Self {
        let (engine, heard) = player();
        // SAFETY: a plain call on an object that is there.
        unsafe { engine.SetSource(&BSTR::from(address)).unwrap() };
        Playback { engine, heard, ready: Cell::default(), there: Cell::default(), shown: Cell::default() }
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        // SAFETY: a plain call on an object that is there.
        let _ = unsafe { self.engine.Shutdown() };
    }
}

// SAFETY, for all of it: plain calls on an object that is there.
impl Player for Playback {
    fn turn(&self) {
        for event in self.heard.try_iter() {
            match event {
                MF_MEDIA_ENGINE_EVENT_ERROR => panic!("the film failed"),
                MF_MEDIA_ENGINE_EVENT_CANPLAY => self.ready.set(true),
                // `kadro-mf` has it said on the way as well.
                MF_MEDIA_ENGINE_EVENT_SEEKED => self.there.set(!unsafe { self.engine.IsSeeking() }.as_bool()),
                _ => {}
            }
        }
        if let Some(time) = turn(&self.engine) {
            self.shown.set(time);
        }
    }

    fn ready(&self) -> bool {
        self.ready.get()
    }

    fn play(&self) {
        unsafe { self.engine.Play().unwrap() };
    }

    fn time(&self) -> f64 {
        self.shown.get()
    }

    fn duration(&self) -> f64 {
        unsafe { self.engine.GetDuration() }
    }

    fn set_rate(&self, rate: f64) {
        unsafe { self.engine.SetPlaybackRate(rate).unwrap() };
    }

    fn seek(&self, time: f64) {
        self.there.set(false);
        unsafe { self.engine.SetCurrentTime(time).unwrap() };
    }

    fn there(&self) -> bool {
        self.there.get()
    }
}
