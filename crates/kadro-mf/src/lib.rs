//! What Kadro adds to Windows' Media Foundation.
//!
//! NSH's `Video` plays through that on Windows, and stays the component that
//! plays. [`Stills`] takes pictures out of a video, for lists and the seek bar.
//!
//! The crate is empty on other systems.

#![cfg(windows)]

mod still;

use std::sync::OnceLock;

use windows::{
    Win32::{
        Media::MediaFoundation::{MF_VERSION, MFSTARTUP_FULL, MFStartup},
        System::Com::CoIncrementMTAUsage,
    },
    core::Error,
};

pub use still::{StillError, Stills, Stopper};

/// Has Media Foundation ready, once for the program.
fn start() -> Result<(), Error> {
    static STARTED: OnceLock<Result<(), Error>> = OnceLock::new();
    let started = STARTED.get_or_init(|| {
        // SAFETY: both may be called at any time, on any thread. Every thread that
        // says nothing else may use such objects from here on.
        unsafe {
            CoIncrementMTAUsage()?;
            MFStartup(MF_VERSION, MFSTARTUP_FULL)
        }
    });
    started.clone()
}
