//! How a remote film plays over a bad connection (`kadro-viewer`).
#![cfg(windows)]

mod engine;

use std::{cell::Cell, sync::mpsc::Receiver};

use kadro_mf::{decode_sounds, watch as watch_players};
use kadro_viewer::{Core, Player, Run, compare, watch};
use windows::{
    Win32::{
        Media::MediaFoundation::{
            IMFMediaEngine, MF_MEDIA_ENGINE_EVENT, MF_MEDIA_ENGINE_EVENT_CANPLAY,
            MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_SEEKED,
        },
        System::Ole::OleInitialize,
    },
    core::BSTR,
};

struct Playback {
    engine: IMFMediaEngine,
    heard: Receiver<MF_MEDIA_ENGINE_EVENT>,
    ready: Cell<bool>,
    there: Cell<bool>,
    shown: Cell<f64>,
}

impl Player for Playback {
    fn turn(&self) {
        for event in self.heard.try_iter() {
            match event {
                MF_MEDIA_ENGINE_EVENT_ERROR => panic!("the film failed"),
                MF_MEDIA_ENGINE_EVENT_CANPLAY => self.ready.set(true),
                MF_MEDIA_ENGINE_EVENT_SEEKED => self.there.set(true),
                _ => {}
            }
        }
        if let Some(time) = engine::turn(&self.engine) {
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

fn play(url: &str, core: Core) -> Run {
    let (engine, heard) = engine::player();
    unsafe { engine.SetSource(&BSTR::from(url)).unwrap() };
    let player =
        Playback { engine, heard, ready: Cell::default(), there: Cell::default(), shown: Cell::default() };
    let run = watch(&player, core);
    unsafe { player.engine.Shutdown().unwrap() };
    run
}

#[test]
#[ignore = "takes minutes and a film"]
fn smooth() {
    unsafe { OleInitialize(None).unwrap() };
    watch_players().unwrap();
    decode_sounds().unwrap();
    compare(play);
}
