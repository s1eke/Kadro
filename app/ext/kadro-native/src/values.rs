//! What crosses between Rust and TSX.

use kadro_library as library;
use kadro_stream as stream;
use nsh_core::prelude::*;

use crate::stills;

/// Why something did not work. In TSX an `Error` with a `code`.
#[derive(Clone, Debug)]
pub struct Failure {
    code: &'static str,
    /// For the log, in English.
    detail: String,
}

impl Failure {
    pub fn new(code: &'static str, detail: impl ToString) -> Self {
        Failure { code, detail: detail.to_string() }
    }
}

impl From<stream::Error> for Failure {
    fn from(error: stream::Error) -> Self {
        Failure::new(error.code(), error)
    }
}

impl From<library::Error> for Failure {
    fn from(error: library::Error) -> Self {
        Failure::new("storage", error)
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        let code = match error.kind() {
            std::io::ErrorKind::NotFound => "notFound",
            std::io::ErrorKind::PermissionDenied => "unreadable",
            _ => "file",
        };
        Failure::new(code, error)
    }
}

impl From<Failure> for JsError {
    fn from(failure: Failure) -> Self {
        JsError::Error(failure.detail).with_code(failure.code)
    }
}

/// What a `Place` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PropEnum)]
pub enum PlaceKind {
    /// On this device.
    File,
    /// At an address, mostly on the network: a web server's, or `smb:` and
    /// `nfs:`. On Android other apps give `content:` addresses, which are on this
    /// device.
    Url,
    /// On a server the user added.
    Server,
}

/// Where a video or a folder is.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Place {
    pub kind: PlaceKind,
    /// A path on this device or on the server, or an address.
    pub path: String,
    /// The server's id, for one on a server.
    #[prop(skip_none)]
    pub source: Option<i64>,
}

impl Place {
    pub fn file(path: impl Into<String>) -> Self {
        Place { kind: PlaceKind::File, path: path.into(), source: None }
    }

    pub fn address(path: impl Into<String>) -> Self {
        Place { kind: PlaceKind::Url, path: path.into(), source: None }
    }

    pub fn server(source: i64, path: impl Into<String>) -> Self {
        Place { kind: PlaceKind::Server, path: path.into(), source: Some(source) }
    }
}

impl From<library::Place> for Place {
    fn from(place: library::Place) -> Self {
        match place {
            library::Place::File(path) => Place::file(path),
            library::Place::Server { source, path } => Place::server(source, path),
            library::Place::Url(path) => Place::address(path),
        }
    }
}

impl TryFrom<Place> for library::Place {
    type Error = Failure;

    fn try_from(place: Place) -> Result<Self, Failure> {
        Ok(match (place.kind, place.source) {
            (PlaceKind::File, _) => library::Place::File(place.path),
            (PlaceKind::Url, _) => library::Place::Url(place.path),
            (PlaceKind::Server, Some(source)) => library::Place::Server { source, path: place.path },
            (PlaceKind::Server, None) => {
                return Err(Failure::new("address", "a place on no server"));
            }
        })
    }
}

/// A video Kadro knows, and how far it was watched.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Media {
    pub id: i64,
    pub place: Place,
    pub title: String,
    /// In seconds, once it was opened.
    #[prop(nullable)]
    pub duration: Option<f64>,
    #[prop(nullable)]
    pub width: Option<u32>,
    #[prop(nullable)]
    pub height: Option<u32>,
    /// Where it was left, in seconds.
    pub position: f64,
    /// Where to go on. `null`: from the start.
    #[prop(nullable)]
    pub resume: Option<f64>,
    /// It was watched to the end, credits aside.
    pub finished: bool,
    /// When it was last played, in milliseconds since 1970.
    #[prop(nullable)]
    pub played: Option<f64>,
    /// The path of a picture of where it was left.
    #[prop(nullable)]
    pub still: Option<String>,
    /// The speed it is played at, when the user chose one for it.
    #[prop(nullable)]
    pub rate: Option<f64>,
    /// The subtitles the user chose: an id of `Subtitles.find`, or `""` for
    /// none. `null` leaves it to Kadro.
    #[prop(nullable)]
    pub subtitle: Option<String>,
    /// Seconds the subtitles come later.
    pub subtitle_delay: f64,
    /// The number of the sound the user chose, in `Player.sounds`. `null` is
    /// the usual one.
    #[prop(nullable)]
    pub sound: Option<u32>,
}

impl From<library::Media> for Media {
    fn from(media: library::Media) -> Self {
        let resume = match media.finished {
            true => None,
            false => library::resume_at(media.position, media.duration),
        };
        Media {
            id: media.id,
            place: media.place.into(),
            title: media.title,
            duration: media.duration,
            width: media.size.map(|size| size.0),
            height: media.size.map(|size| size.1),
            position: media.position,
            resume,
            finished: media.finished,
            played: media.played.map(|played| played as f64),
            still: media.still.filter(|still| stills::is_there(still)),
            rate: media.choices.rate,
            subtitle: media.choices.subtitle,
            subtitle_delay: media.choices.subtitle_delay,
            sound: media.choices.sound,
        }
    }
}

/// A file or folder in a listing.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Entry {
    pub name: String,
    pub place: Place,
    pub folder: bool,
    /// In bytes.
    #[prop(nullable)]
    pub size: Option<f64>,
    /// In milliseconds since 1970.
    #[prop(nullable)]
    pub modified: Option<f64>,
    /// In seconds, where the system knows it (videos on a phone).
    #[prop(nullable)]
    pub duration: Option<f64>,
    /// What Kadro remembers of the video, if it was ever opened.
    #[prop(nullable)]
    pub media: Option<Media>,
}

/// What there is anew, so that the interface asks for it again: numbers that only
/// ever grow.
#[derive(Clone, Debug, Default, PartialEq, JsObject)]
pub struct Changes {
    pub history: u32,
    pub playlists: u32,
    pub sources: u32,
    /// What other apps give Kadro to play: `Browser.handedOver` has it (Android).
    pub given: u32,
}
