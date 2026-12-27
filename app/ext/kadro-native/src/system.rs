//! Starting up, settings, the cache, and what NSH's `Video` leaves to the
//! platform.

use std::collections::BTreeMap;

use nsh_core::prelude::*;

use crate::{
    core::{self, core},
    values::Failure,
};

/// What there is once Kadro has started.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Started {
    /// What the user set, as JSON by name.
    pub settings: BTreeMap<String, String>,
    /// Videos play at any speed. When not, the system lacks what that needs.
    pub speeds: bool,
    /// Whether the graphics card decodes is up to Kadro (`setHardware`).
    /// Elsewhere the system's player sees to it.
    pub hardware: bool,
    /// Pictures can be taken out of videos here.
    pub stills: bool,
    /// There is no place to keep anything: what is played is forgotten.
    pub forgetful: bool,
}

/// How much of what was played from the network is on the disk.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct CacheUse {
    /// In bytes.
    pub used: f64,
    /// The most it may be, in bytes.
    pub budget: f64,
}

/// How loud the system plays films and how light its screen is, 0 to 1 as
/// people hear and see it. `null` where an app has no say in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, JsObject)]
pub struct Levels {
    pub volume: Option<f64>,
    pub light: Option<f64>,
}

/// Starting up, settings, the cache, and what `Video` leaves to the platform.
#[module]
pub struct System;

#[module]
impl System {
    /// Opens the library and puts the media backend in place. Nothing else
    /// here works before it resolved, and a `Video` mounted earlier plays
    /// without the backend.
    pub async fn start() -> Result<Started, JsError> {
        // Other threads do not know them.
        let (data, cache) = (nsh_core::data_dir(), nsh_core::cache_dir());
        let opened = blocking(move || {
            let core = core::start(data, cache)?;
            let settings = core.library.settings()?.into_iter().collect();
            Ok::<_, Failure>((settings, core.forgetful))
        });
        let speeds = async {
            match install_backend().await {
                Ok(()) => true,
                Err(error) => {
                    log::warn!("videos play at 1× only: {error}");
                    false
                }
            }
        };
        let (settings, forgetful) = joined(opened.await)?;
        let speeds = speeds.await;
        Ok(Started {
            settings,
            speeds,
            hardware: cfg!(target_os = "linux") && speeds,
            stills: cfg!(target_os = "android") || cfg!(target_os = "linux") && speeds,
            forgetful,
        })
    }

    /// Keeps a setting. `value` is JSON.
    pub async fn set_setting(name: String, value: String) -> Result<(), JsError> {
        let saved = blocking(move || Ok(core()?.library.set_setting(&name, &value)?));
        Ok(joined(saved.await)?)
    }

    /// Makes the addresses of open streams good again. For a phone app that
    /// comes back: the system may have closed the socket behind them.
    pub async fn revive() -> Result<(), JsError> {
        let core = core()?;
        let revived = core.runtime.spawn({
            let core = core.clone();
            async move { core.streams.revive().await }
        });
        let revived = revived.await.map_err(|error| Failure::new("closed", error))?;
        Ok(revived.map_err(Failure::from)?)
    }

    /// How much of what was played from the network is on the disk.
    pub fn cache() -> Result<CacheUse, JsError> {
        let core = core()?;
        let disk = core.streams.disk();
        Ok(CacheUse {
            used: disk.map_or(0.0, |disk| disk.used() as f64),
            budget: disk.map_or(0.0, |disk| disk.budget() as f64),
        })
    }

    /// Keeps at most this many bytes of what was played from the network.
    pub async fn set_cache_budget(bytes: f64) -> Result<(), JsError> {
        let set = blocking(move || {
            let core = core()?;
            core.library.set_setting("cacheBudget", &bytes.to_string())?;
            if let Some(disk) = core.streams.disk() {
                disk.set_budget(bytes as u64);
            }
            Ok(())
        });
        Ok(joined(set.await)?)
    }

    /// Deletes what was kept of videos played from the network.
    pub async fn clear_cache() -> Result<(), JsError> {
        let cleared = blocking(|| {
            if let Some(disk) = core()?.streams.disk() {
                disk.clear();
            }
            Ok(())
        });
        Ok(joined(cleared.await)?)
    }

    /// Keeps the screen on and the system awake while a video plays, on the
    /// systems whose player does not see to it.
    pub fn keep_awake(on: bool, cx: &mut ModuleCx) {
        drop(cx.run_on_main_thread(move || awake::keep(on)));
    }

    /// Phones: how loud and how light it is, for a finger to change.
    pub fn levels() -> Levels {
        #[cfg(target_os = "android")]
        return crate::android::levels();
        #[cfg(not(target_os = "android"))]
        Levels::default()
    }

    /// Phones: sets the system's volume for media.
    pub fn set_volume(volume: f64) {
        #[cfg(target_os = "android")]
        crate::android::set_volume(volume);
        #[cfg(not(target_os = "android"))]
        let _ = volume;
    }

    /// Phones: sets how light the screen is while Kadro shows. `null` leaves
    /// that to the system again.
    pub fn set_light(light: Option<f64>, cx: &mut ModuleCx) {
        #[cfg(target_os = "android")]
        drop(cx.run_on_main_thread(move || crate::android::set_light(light)));
        #[cfg(not(target_os = "android"))]
        let _ = (light, cx);
    }
}

/// The result of work that ran on another thread.
pub fn joined<T, E: std::fmt::Display>(
    result: Result<Result<T, Failure>, E>,
) -> Result<T, Failure> {
    // It panicked, which the log has.
    result.map_err(|error| Failure::new("closed", error))?
}

/// Reading GStreamer's plug-ins is slow the first time: that part runs off
/// the interface's thread.
#[cfg(target_os = "linux")]
async fn install_backend() -> Result<(), String> {
    let prepared = blocking(kadro_gst::prepare).await;
    prepared
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    let installed = run_on_main_thread(kadro_gst::install).await;
    installed
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

#[cfg(not(target_os = "linux"))]
async fn install_backend() -> Result<(), String> {
    Ok(())
}

/// Linux: GTK asks the desktop, which shows who keeps it awake and why.
#[cfg(target_os = "linux")]
mod awake {
    use std::cell::Cell;

    use gtk::{gio, prelude::*};

    thread_local! {
        static HELD: Cell<Option<u32>> = const { Cell::new(None) };
    }

    pub fn keep(on: bool) {
        let app = gio::Application::default().and_downcast::<gtk::Application>();
        let Some(app) = app else {
            return;
        };
        match (on, HELD.get()) {
            (true, None) => {
                let what = gtk::ApplicationInhibitFlags::IDLE
                    | gtk::ApplicationInhibitFlags::SUSPEND;
                let held = app.inhibit(app.active_window().as_ref(), what, Some("Kadro"));
                HELD.set(Some(held).filter(|held| *held != 0));
            }
            (false, Some(held)) => {
                app.uninhibit(held);
                HELD.set(None);
            }
            _ => {}
        }
    }
}

/// Android's and Apple's players keep the screen on by themselves.
#[cfg(not(target_os = "linux"))]
mod awake {
    pub fn keep(_on: bool) {}
}
