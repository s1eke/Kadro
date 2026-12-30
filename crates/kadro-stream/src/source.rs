//! What the streaming core needs of a place files are in.
//!
//! A new kind of source (SFTP, a drive's own API) implements [`RemoteFile`];
//! caching, read-ahead and the loopback server come with it.

use std::{ops::Range, sync::Arc};

use bytes::Bytes;
use futures_util::{future::BoxFuture, stream::BoxStream};

use crate::Result;

/// What a server says about a file as it hands out its bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileInfo {
    /// The whole file's size, when the server knows it.
    pub size: Option<u64>,
    /// Whether the server gives parts of the file. Without that there is no
    /// seeking, and nothing to cache by.
    pub ranges: bool,
    pub content_type: Option<String>,
    /// Changes when the file does (an `ETag`, or the time it was modified).
    pub tag: Option<String>,
    pub name: Option<String>,
}

/// The bytes of a file from [`start`](Opened::start) on.
pub struct Opened {
    pub info: FileInfo,
    pub start: u64,
    pub body: BoxStream<'static, Result<Bytes>>,
}

/// A file somewhere else, read in parts.
pub trait RemoteFile: Send + Sync + 'static {
    /// Opens the bytes in `range`, which goes to the end of the file when it
    /// ends at [`u64::MAX`]. A server without ranges answers from 0.
    fn open(&self, range: Range<u64>) -> BoxFuture<'_, Result<Opened>>;

    /// What the file is cached under, together with its size and tag. The
    /// same file gives the same key from one day to the next, and it holds no
    /// secret.
    fn key(&self) -> String;

    /// Where a player that comes from elsewhere gets it, without a login, if
    /// there is such an address.
    fn address(&self) -> Option<String> {
        None
    }
}

impl<T: RemoteFile + ?Sized> RemoteFile for Arc<T> {
    fn open(&self, range: Range<u64>) -> BoxFuture<'_, Result<Opened>> {
        (**self).open(range)
    }

    fn key(&self) -> String {
        (**self).key()
    }

    fn address(&self) -> Option<String> {
        (**self).address()
    }
}
