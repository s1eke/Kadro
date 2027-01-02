//! Kadro's core, as the app's TSX sees it: thin modules over the crates in
//! `crates/`, which know nothing of the interface.
//!
//! What waits for a disk, a decoder or a server is `async` here and runs off
//! the interface's thread. What fails rejects with an error whose `code` the
//! app has words for (`error.*` in `locales/`).

#[cfg(target_os = "android")]
mod android;
mod browser;
mod core;
mod covers;
mod disk;
#[cfg(any(target_os = "android", test))]
mod documents;
mod facts;
#[cfg(windows)]
mod films;
mod glimpses;
mod inside;
mod library;
mod light;
mod player;
#[cfg(windows)]
mod pointer;
mod sounds;
mod sources;
mod stills;
mod subtitles;
mod system;
mod values;
mod whole;
#[cfg(target_os = "linux")]
mod window;

use nsh_core::prelude::*;

#[native_module("kadro-native")]
fn native(registry: &mut Registry) {
    registry
        .module::<system::System>()
        .module::<library::Library>()
        .module::<browser::Browser>()
        .module::<sources::Sources>()
        .module::<player::Player>()
        .module::<subtitles::Subtitles>();
}
