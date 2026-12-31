//! Remote video without the waiting.
//!
//! The players Kadro runs on (AVPlayer, Android's MediaPlayer, Media
//! Foundation, GStreamer) each fetch remote files in their own way: one
//! connection, a few seconds ahead, and all of it thrown away on a seek.
//! Fast playback uses up those few seconds in no time, and every drag of the
//! seek bar starts from nothing.
//!
//! This crate puts one engine in front of all of them. The player reads an
//! address on the loopback interface; behind it, a [`Session`] fetches the
//! file over several connections, far enough ahead for the bitrate and the
//! speed it is played at, keeps what it got in memory and on disk, and begins
//! to fetch the place the user drags to before they let go.
//!
//! - [`source`]: what a kind of remote file has to offer.
//! - [`plan`]: which part to fetch next, as a pure function.
//! - [`session`]: one open file, its blocks, readers and requests.
//! - `line`: what the way to the server has shown it can do.
//! - [`server`]: the loopback server players read from.
//! - [`descriptor`]: the same as a file, for players that take one.
//! - [`index`]: what the video is made of, and which byte a moment of it is at.
//! - [`remux`]: a film in a wrapping a player does not get along with, or with
//!   sounds it does not know, as one it can play.
//! - [`drive`]: a server with folders to look into, whatever it speaks:
//!   [`webdav`], [`smb`] or [`nfs`].
//! - `pieces`: a file read over one connection that takes several questions at
//!   once.
//! - [`streams`]: all of it together, as the app uses it.

mod auth;
mod bits;
mod client;
pub mod descriptor;
mod disk;
pub mod drive;
mod error;
mod http;
pub mod index;
mod line;
pub mod nfs;
mod pieces;
pub mod plan;
pub mod remux;
pub mod server;
pub mod session;
pub mod smb;
pub mod source;
pub mod streams;
pub mod webdav;

pub use auth::Login;
pub use descriptor::{Appetite, Descriptor, Steady};
pub use disk::Disk;
pub use drive::{Drive, Entry};
pub use error::{Error, Result};
pub use http::{Access, Http, HttpFile, parse_address};
pub use index::{Contents, Index};
pub use nfs::Nfs;
pub use session::{Config, Goal, Opening, Pace, Role, Session, Status};
pub use smb::Smb;
pub use source::RemoteFile;
pub use streams::{Playing, Progress, Ready, StreamFile, Streams};
pub use webdav::Dav;

/// Random bytes from the system, for tokens and nonces.
pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the system gives random numbers");
    bytes
}
