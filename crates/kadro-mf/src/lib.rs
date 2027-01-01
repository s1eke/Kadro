//! What Kadro adds to Windows' Media Foundation.
//!
//! NSH's `Video` plays through that on Windows, and stays the component that
//! plays. [`give`] has it play films that come from Kadro itself, and [`decode_sounds`]
//! those with sounds the system has no decoder for. With [`decode_at_any_speed`] it shows
//! every picture however fast it plays. [`watch`] lets the user choose between the sounds
//! of a film and know what it is, and [`Stills`] takes pictures out of one, for lists and
//! the seek bar.
//!
//! The crate is empty on other systems.

#![cfg(windows)]

mod formats;
mod given;
mod pictures;
mod player;
mod sound;
mod still;

use std::sync::OnceLock;

use windows::{
    Win32::{
        Media::MediaFoundation::{MF_VERSION, MFSTARTUP_FULL, MFStartup},
        System::Com::CoIncrementMTAUsage,
    },
    core::Error,
};

pub use formats::decodes;
pub use given::{
    File, Give, Given, Gone, Packet, Packets, SCHEME, Wait, can_be_heard, give, hold, left, needs,
};
pub use pictures::register as decode_at_any_speed;
pub use player::{Film, Picture, Sound, choose_sound, film, on_card, watch};
pub use sound::register as decode_sounds;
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
