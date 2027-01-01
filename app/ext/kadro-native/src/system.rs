//! Starting up, settings, what is kept on the disk, and what NSH's `Video`
//! leaves to the platform.

use std::collections::BTreeMap;

use nsh_core::prelude::*;

use crate::{
    core::{self, core},
    stills,
    values::Failure,
};

/// What there is once Kadro has started.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Started {
    /// What the user set, as JSON by name.
    pub settings: BTreeMap<String, String>,
    /// The part of GStreamer that is not there, on Linux: without it videos
    /// play at 1× only, if at all.
    #[prop(nullable)]
    pub missing: Option<String>,
    /// Whether the graphics card decodes is up to Kadro (`setHardware`).
    /// Elsewhere the system's player sees to it.
    pub hardware: bool,
    /// Pictures can be taken out of videos here.
    pub stills: bool,
    /// The app can keep its window above the others (on Linux with
    /// `keepAbove`). If not, that is for the user to do (`showWindowMenu`).
    pub above: bool,
    /// The library did not open: what is played is forgotten.
    pub forgetful: bool,
}

/// The room that takes what Kadro keeps for itself, in bytes.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Storage {
    /// Parts of videos played from the network: played again they need not come
    /// again.
    pub films: f64,
    /// The most that may be.
    pub budget: f64,
    /// Pictures of the videos in lists.
    pub covers: f64,
    /// Pictures of where videos were left. They go with the history.
    pub left: f64,
    /// The folder of all that can be fetched or made again, and the one of the
    /// rest.
    #[prop(nullable)]
    pub cache: Option<String>,
    #[prop(nullable)]
    pub data: Option<String>,
}

/// How loud the system plays films and how light its screen is, 0 to 1 as
/// people hear and see it. `null` where an app has no say in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, JsObject)]
pub struct Levels {
    pub volume: Option<f64>,
    pub light: Option<f64>,
}

/// Starting up, settings, what is kept on the disk, and what `Video` leaves to
/// the platform.
#[module]
pub struct System;

#[module]
impl System {
    /// Opens the library and puts the media backend in place. Nothing else
    /// here works before it resolved, and a `Video` mounted earlier plays
    /// without the backend.
    pub async fn start() -> Result<Started, JsError> {
        // Other threads do not know them. Tests without a window have nothing kept: the passwords
        // of their servers would take the place of those that the user's own Kadro has.
        let data = nsh_core::data_dir().filter(|_| std::env::var_os("KADRO_FORGETFUL").is_none());
        let cache = nsh_core::cache_dir();
        let opened = blocking(move || {
            let core = core::start(data, cache)?;
            let settings = core.library.settings()?.into_iter().collect();
            // Without a place for it nobody expects it to be kept.
            let forgetful = core.forgetful && core.data().is_some();
            Ok::<_, Failure>((settings, forgetful))
        });
        #[cfg(target_os = "linux")]
        drop(run_on_main_thread(crate::window::draw_edge).await);
        let backend = install_backend();
        let (settings, forgetful) = joined(opened.await)?;
        let (ours, missing) = backend.await;
        Ok(Started {
            settings,
            missing,
            hardware: ours,
            // On Linux they take GStreamer.
            stills: stills::POSSIBLE && (ours || cfg!(not(target_os = "linux"))),
            above: can_keep_above().await,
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

    /// What Kadro keeps on the disk, and where.
    pub async fn storage() -> Result<Storage, JsError> {
        let path = |folder: Option<std::path::PathBuf>| Some(folder?.to_str()?.to_owned());
        let (cache, data) = (path(nsh_core::cache_dir()), path(nsh_core::data_dir()));
        let storage = blocking(move || {
            let core = core()?;
            let disk = core.streams.disk();
            Ok(Storage {
                films: disk.map_or(0.0, |disk| disk.used() as f64),
                budget: disk.map_or(0.0, |disk| disk.budget() as f64),
                covers: core.covers.used() as f64,
                left: core.pictures.used() as f64,
                cache,
                data,
            })
        });
        Ok(joined(storage.await)?)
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

    /// Deletes what was kept of videos played from the network, or the covers,
    /// or both.
    pub async fn clear_storage(films: bool, covers: bool) -> Result<(), JsError> {
        let cleared = blocking(move || {
            let core = core()?;
            if let Some(disk) = core.streams.disk().filter(|_| films) {
                disk.clear();
            }
            if covers {
                core.covers.clear();
            }
            Ok(())
        });
        Ok(joined(cleared.await)?)
    }

    /// Shows a file in the system's file manager, or what is in a folder
    /// (desktops). NSH's `revealPath` does that only for what was chosen since
    /// the app was started.
    pub async fn reveal(path: String) -> Result<(), JsError> {
        let found = blocking(move || {
            let folder = std::fs::metadata(&path)?.is_dir();
            Ok((path, folder))
        });
        let (path, folder) = joined(found.await)?;
        let shown = if folder { open_path(path).await } else { reveal_path(path).await };
        Ok(shown.map_err(|error| Failure::new("unavailable", error))?)
    }

    /// Keeps the screen on and the system awake while a video plays, on the
    /// systems whose player does not see to it.
    pub fn keep_awake(on: bool, cx: &mut ModuleCx) {
        drop(cx.run_on_main_thread(move || awake::keep(on)));
    }

    /// Linux: has the window stay above the others, or no longer.
    pub fn keep_above(on: bool, cx: &mut ModuleCx) {
        #[cfg(target_os = "linux")]
        drop(cx.run_on_main_thread(move || crate::window::keep_above(on)));
        #[cfg(not(target_os = "linux"))]
        let _ = (on, cx);
    }

    /// Windows and Linux: the pointer is on the window's own buttons. The app hears
    /// that it left the window then.
    ///
    /// Windows knows where the pointer is, not on what: there they are in the upper
    /// right corner, in an area of this size.
    pub async fn is_pointer_on_buttons(width: f64, height: f64) -> bool {
        #[cfg(windows)]
        return crate::pointer::is_in_corner(width, height);
        #[cfg(not(windows))]
        let _ = (width, height);
        // Asked in its turn, GTK is done with what the app heard before.
        #[cfg(target_os = "linux")]
        return run_on_main_thread(crate::window::is_on_buttons).await.unwrap_or(false);
        #[cfg(not(any(windows, target_os = "linux")))]
        false
    }

    /// Linux: shows the menu that the desktop has for the window, where it
    /// was pressed last. `false` if it has none.
    pub async fn show_window_menu() -> bool {
        #[cfg(target_os = "linux")]
        {
            let (answer, shown) = tokio::sync::oneshot::channel();
            drop(run_on_main_thread(move || crate::window::show_menu(answer)).await);
            shown.await.unwrap_or(false)
        }
        #[cfg(not(target_os = "linux"))]
        false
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
pub fn joined<T, E: std::fmt::Display>(result: Result<Result<T, Failure>, E>) -> Result<T, Failure> {
    // It panicked, which the log has.
    result.map_err(|error| Failure::new("closed", error))?
}

/// Whether videos play through Kadro's own backend from now on, and what of
/// GStreamer that lacks.
///
/// Reading GStreamer's plug-ins is slow the first time: that part runs off
/// the interface's thread.
#[cfg(target_os = "linux")]
async fn install_backend() -> (bool, Option<String>) {
    use kadro_gst::InstallError;

    let ready = async {
        let failed = |error: &dyn std::fmt::Display| (error.to_string(), None);
        let known = |error: InstallError| {
            let missing = match error {
                InstallError::MissingElement(name) => Some(name.to_owned()),
                _ => None,
            };
            (error.to_string(), missing)
        };
        let prepared = blocking(kadro_gst::prepare).await;
        prepared.map_err(|error| failed(&error))?.map_err(known)?;
        let installed = run_on_main_thread(kadro_gst::install).await;
        installed.map_err(|error| failed(&error))?.map_err(known)
    };
    match ready.await {
        Ok(()) => (true, None),
        Err((error, missing)) => {
            log::warn!("videos play at 1× only: {error}");
            (false, missing)
        }
    }
}

/// The system's player stays the one that plays. It learns a few sounds and every speed, Kadro
/// gets to know it, and it gets films from Kadro.
#[cfg(windows)]
async fn install_backend() -> (bool, Option<String>) {
    fn failed<T: std::fmt::Display, E: std::fmt::Display>(
        result: Result<Result<(), T>, E>,
    ) -> Option<String> {
        result.map_or_else(|error| Some(error.to_string()), |done| done.err().map(|error| error.to_string()))
    }
    if let Some(error) = failed(blocking(kadro_mf::decode_sounds).await) {
        log::warn!("films with Dolby's sounds or DTS do not play: {error}");
    }
    if let Some(error) = failed(blocking(kadro_mf::decode_at_any_speed).await) {
        log::warn!("films stand still above 2× or 3×: {error}");
    }
    kadro_mf::give(crate::films::given);
    if let Some(error) = failed(run_on_main_thread(kadro_mf::watch).await) {
        log::warn!("there is no choice between the sounds of a film: {error}");
    }
    (false, None)
}

#[cfg(not(any(target_os = "linux", windows)))]
async fn install_backend() -> (bool, Option<String>) {
    (false, None)
}

async fn can_keep_above() -> bool {
    #[cfg(target_os = "linux")]
    return run_on_main_thread(crate::window::can_keep_above).await.unwrap_or(false);
    #[cfg(not(target_os = "linux"))]
    cfg!(any(target_os = "macos", target_os = "windows"))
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
                let what = gtk::ApplicationInhibitFlags::IDLE | gtk::ApplicationInhibitFlags::SUSPEND;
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

/// macOS: a claim under the app's name, as `pmset -g assertions` lists them.
/// `AVPlayer` makes one by itself on iOS only.
#[cfg(target_os = "macos")]
mod awake {
    use std::{
        cell::Cell,
        ffi::{CStr, c_char, c_void},
        ptr,
    };

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMAssertionCreateWithName(
            kind: *const c_void,
            level: u32,
            name: *const c_void,
            id: *mut u32,
        ) -> i32;
        fn IOPMAssertionRelease(id: u32) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCString(
            allocator: *const c_void,
            text: *const c_char,
            encoding: u32,
        ) -> *const c_void;
        fn CFRelease(object: *const c_void);
    }

    const UTF8: u32 = 0x0800_0100;
    const ON: u32 = 255;

    thread_local! {
        static HELD: Cell<Option<u32>> = const { Cell::new(None) };
    }

    /// Calls `with` with `text` as the system's own kind of string.
    fn string<T>(text: &CStr, with: impl FnOnce(*const c_void) -> T) -> Option<T> {
        // SAFETY: `text` ends with a zero, and the usual allocator is asked
        // for with null.
        let made = unsafe { CFStringCreateWithCString(ptr::null(), text.as_ptr(), UTF8) };
        if made.is_null() {
            return None;
        }
        let got = with(made);
        // SAFETY: it was made above, and nobody needs it any more.
        unsafe { CFRelease(made) };
        Some(got)
    }

    pub fn keep(on: bool) {
        match (on, HELD.get()) {
            (true, None) => {
                let held = string(c"PreventUserIdleDisplaySleep", |kind| {
                    string(c"Kadro plays a video", |name| {
                        let mut id = 0;
                        // SAFETY: both strings live for as long as the call.
                        let error = unsafe { IOPMAssertionCreateWithName(kind, ON, name, &raw mut id) };
                        (error == 0).then_some(id)
                    })
                });
                HELD.set(held.flatten().flatten());
            }
            (false, Some(held)) => {
                // SAFETY: it is one of ours, and given back once.
                unsafe { IOPMAssertionRelease(held) };
                HELD.set(None);
            }
            _ => {}
        }
    }
}

/// Windows: a state of the thread that asks, which is the interface's and
/// lives as long as the app.
#[cfg(target_os = "windows")]
mod awake {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetThreadExecutionState(state: u32) -> u32;
    }

    const FROM_NOW_ON: u32 = 0x8000_0000;
    const SYSTEM: u32 = 0x1;
    const DISPLAY: u32 = 0x2;

    pub fn keep(on: bool) {
        let state = if on { FROM_NOW_ON | SYSTEM | DISPLAY } else { FROM_NOW_ON };
        // SAFETY: it takes flags, and nothing else.
        if unsafe { SetThreadExecutionState(state) } == 0 {
            log::warn!("the screen may go dark during a film");
        }
    }
}

/// The players of phones keep the screen on by themselves.
#[cfg(any(target_os = "android", target_os = "ios"))]
mod awake {
    pub fn keep(_on: bool) {}
}
