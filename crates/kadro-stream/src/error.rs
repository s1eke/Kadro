//! What can go wrong between Kadro and a server.

use std::fmt;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why a remote file or folder could not be read.
///
/// The app words these for its user by [`code`](Error::code); the texts here
/// are for logs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The address is not one Kadro can open.
    Address(String),
    /// The server could not be reached: no network, no such host, refused.
    Unreachable(String),
    /// The server's certificate is not trusted.
    Certificate(String),
    /// The server wants a login, or refused the one it got.
    Unauthorized,
    /// The server refuses this file to this user.
    Forbidden,
    /// There is no such file.
    NotFound,
    /// The server asks for fewer requests.
    Busy,
    /// Any other HTTP status.
    Status(u16),
    /// The server gives this device nothing of what it exports, or only to
    /// programs with special rights.
    Export,
    /// The server does not tell which folders it shares: the address has to.
    Unlisted,
    /// The server's answer makes no sense.
    Protocol(String),
    /// The server does not speak the protocol, or only a version of it that is
    /// given up everywhere.
    Dialect,
    /// The server stopped answering.
    Timeout,
    /// What the server sent is no video: a web page, most of the time.
    NotMedia,
    /// The file is not the one that was opened: it was replaced meanwhile.
    Changed,
    /// The disk does not take what has to be kept of the file.
    Storage,
    /// The stream was closed.
    Closed,
}

impl Error {
    /// Whether trying again may help.
    pub fn is_transient(&self) -> bool {
        match self {
            Error::Unreachable(_) | Error::Timeout | Error::Busy => true,
            Error::Protocol(_) => true,
            Error::Status(status) => *status >= 500,
            Error::Address(_)
            | Error::Dialect
            | Error::Export
            | Error::Unlisted
            | Error::Certificate(_)
            | Error::Unauthorized
            | Error::Forbidden
            | Error::NotFound
            | Error::NotMedia
            | Error::Changed
            | Error::Storage
            | Error::Closed => false,
        }
    }

    /// A stable name for the app to pick its message by.
    pub fn code(&self) -> &'static str {
        match self {
            Error::Address(_) => "address",
            Error::Unreachable(_) => "unreachable",
            Error::Certificate(_) => "certificate",
            Error::Unauthorized => "unauthorized",
            Error::Forbidden => "forbidden",
            Error::NotFound => "notFound",
            Error::Busy => "busy",
            Error::Status(_) => "server",
            Error::Protocol(_) => "protocol",
            Error::Dialect => "dialect",
            Error::Export => "export",
            Error::Unlisted => "unlisted",
            Error::Timeout => "timeout",
            Error::NotMedia => "notMedia",
            Error::Changed => "changed",
            Error::Storage => "storage",
            Error::Closed => "closed",
        }
    }

    pub(crate) fn of_status(status: u16) -> Self {
        match status {
            401 | 407 => Error::Unauthorized,
            403 => Error::Forbidden,
            404 | 410 => Error::NotFound,
            408 | 504 => Error::Timeout,
            429 | 503 => Error::Busy,
            status => Error::Status(status),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Address(why) => write!(f, "not an address Kadro can open: {why}"),
            Error::Unreachable(why) => write!(f, "the server cannot be reached: {why}"),
            Error::Certificate(why) => write!(f, "the server's certificate is not trusted: {why}"),
            Error::Unauthorized => f.write_str("the server did not accept the login"),
            Error::Forbidden => f.write_str("the server refuses access"),
            Error::NotFound => f.write_str("there is no such file on the server"),
            Error::Busy => f.write_str("the server is busy"),
            Error::Status(status) => write!(f, "the server answered with status {status}"),
            Error::Protocol(why) => write!(f, "the server's answer makes no sense: {why}"),
            Error::Export => f.write_str("the server does not export this to this device"),
            Error::Unlisted => f.write_str("the server does not tell what it shares"),
            Error::Dialect => f.write_str("the server does not speak the protocol, or only an old version"),
            Error::Timeout => f.write_str("the server stopped answering"),
            Error::NotMedia => f.write_str("the server sent something else than a video"),
            Error::Changed => f.write_str("the file changed on the server"),
            Error::Storage => f.write_str("the disk does not take the file"),
            Error::Closed => f.write_str("the stream was closed"),
        }
    }
}

impl std::error::Error for Error {}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        // The address may carry a signature or a login: it stays out of logs.
        let error = error.without_url();
        let mut texts = vec![error.to_string()];
        let mut source = std::error::Error::source(&error);
        while let Some(inner) = source {
            texts.push(inner.to_string());
            source = inner.source();
        }
        let why = texts.join(": ");
        if error.is_timeout() {
            Error::Timeout
        } else if why.contains("certificate") {
            Error::Certificate(why)
        } else if error.is_builder() {
            Error::Address(why)
        } else {
            Error::Unreachable(why)
        }
    }
}
