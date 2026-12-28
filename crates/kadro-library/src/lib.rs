//! What Kadro remembers, in one SQLite file: the videos it has played and
//! where each was left, playlists, cloud sources and settings. Passwords are
//! not in it: they go to the system's own store, see [`secret`].
//!
//! Every method opens and ends its own transaction and takes well under a
//! millisecond, except the first after an update of the schema. Times of day
//! are milliseconds since 1970; playing times are seconds.

mod home;
mod media;
mod playlist;
pub mod secret;
mod settings;
mod source;

use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::Connection;

pub use media::{Choices, Details, Kind, Media, Place, is_finished, resume_at, title_of};
pub use playlist::{Item, Playlist};
pub use source::{NewSource, Source};

pub type Error = rusqlite::Error;
pub type Result<T> = std::result::Result<T, Error>;

/// Changes to the schema, in order. One that was released is never edited.
const MIGRATIONS: &[&str] = &["
    CREATE TABLE source (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL,
        address TEXT NOT NULL,
        user TEXT NOT NULL,
        any_certificate INTEGER NOT NULL,
        added INTEGER NOT NULL
    );
    CREATE TABLE media (
        id INTEGER PRIMARY KEY,
        kind TEXT NOT NULL CHECK (kind IN ('file', 'url', 'dav')),
        source INTEGER REFERENCES source ON DELETE CASCADE,
        path TEXT NOT NULL,
        title TEXT NOT NULL,
        duration REAL,
        width INTEGER,
        height INTEGER,
        position REAL NOT NULL DEFAULT 0,
        finished INTEGER NOT NULL DEFAULT 0,
        -- When it was last played. Without one it is not in the history.
        played INTEGER,
        still TEXT,
        rate REAL,
        subtitle TEXT,
        subtitle_delay REAL NOT NULL DEFAULT 0,
        added INTEGER NOT NULL
    );
    CREATE UNIQUE INDEX media_place ON media (kind, ifnull(source, 0), path);
    CREATE INDEX media_played ON media (played) WHERE played IS NOT NULL;
    CREATE TABLE playlist (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL,
        changed INTEGER NOT NULL
    );
    CREATE TABLE playlist_item (
        id INTEGER PRIMARY KEY,
        playlist INTEGER NOT NULL REFERENCES playlist ON DELETE CASCADE,
        media INTEGER NOT NULL REFERENCES media ON DELETE CASCADE,
        place INTEGER NOT NULL
    );
    CREATE INDEX playlist_item_place ON playlist_item (playlist, place);
    CREATE INDEX playlist_item_media ON playlist_item (media);
    CREATE TABLE setting (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    ) WITHOUT ROWID;
", "
    ALTER TABLE media ADD COLUMN sound INTEGER;
"];

/// The library. It may be used from any thread.
pub struct Library(Mutex<Connection>);

impl Library {
    /// Opens the library at `path`, making it if there is none.
    pub fn open(path: &Path) -> Result<Self> {
        let connection = Connection::open(path)?;
        // A crash loses at most the last seconds, never the file.
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        Self::with(connection)
    }

    /// A library that is gone with the program, for tests and for when the
    /// disk gives no place.
    pub fn in_memory() -> Result<Self> {
        Self::with(Connection::open_in_memory()?)
    }

    fn with(mut connection: Connection) -> Result<Self> {
        connection.busy_timeout(std::time::Duration::from_secs(2))?;
        connection.pragma_update(None, "foreign_keys", true)?;
        let version: usize = connection.pragma_query_value(None, "user_version", |row| {
            row.get::<_, i64>(0).map(|version| version.max(0) as usize)
        })?;
        for (index, migration) in MIGRATIONS.iter().enumerate().skip(version) {
            let transaction = connection.transaction()?;
            transaction.execute_batch(migration)?;
            transaction.pragma_update(None, "user_version", index as i64 + 1)?;
            transaction.commit()?;
        }
        Ok(Library(Mutex::new(connection)))
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        // Whatever failed left no half-done change: SQLite sees to that.
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as i64)
}

/// For tests that need one time to be after another.
#[cfg(test)]
fn wait_a_moment() {
    std::thread::sleep(std::time::Duration::from_millis(3));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_there_the_next_time() {
        let folder = std::env::temp_dir().join(format!("kadro-library-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("library.db");
        let place = Place::File("/films/a.mkv".into());
        {
            let library = Library::open(&path).unwrap();
            let media = library.media_at(&place, &Details::default()).unwrap();
            library.save_position(media.id, 61.5, 100.0).unwrap();
            library.set_setting("theme", "\"dark\"").unwrap();
        }
        let library = Library::open(&path).unwrap();
        let media = library.media_at(&place, &Details::default()).unwrap();
        assert_eq!(media.position, 61.5);
        assert_eq!(library.setting("theme").unwrap().as_deref(), Some("\"dark\""));
        drop(library);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn takes_over_what_the_first_version_kept() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(MIGRATIONS[0]).unwrap();
        db.pragma_update(None, "user_version", 1).unwrap();
        let film = "INSERT INTO media (kind, path, title, rate, added)
            VALUES ('file', '/a.mkv', 'a', 1.5, 0)";
        db.execute(film, []).unwrap();
        let library = Library::with(db).unwrap();
        let place = Place::File("/a.mkv".into());
        let media = library.media_at(&place, &Details::default()).unwrap();
        assert_eq!((media.choices.rate, media.choices.sound), (Some(1.5), None));
    }
}
