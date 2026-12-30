//! Windows' player, made and run the way NSH does it, but without a graphics card.

use std::{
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
            MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MFCreateAttributes,
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW},
    },
    core::{Interface, Result, implement},
};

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
