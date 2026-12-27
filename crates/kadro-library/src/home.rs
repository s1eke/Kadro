//! Following the app's own folder: iOS gives it another path with an update.

use rusqlite::{OptionalExtension, params};

use crate::{Library, Result};

/// The setting that holds the path it had last.
const KEY: &str = "home";

impl Library {
    /// The app's own folder is at `home` now. What the library knows in it,
    /// videos with their pictures and subtitles and folders in settings, is
    /// looked for there from now on.
    pub fn follow_home(&self, home: &str) -> Result<()> {
        let home = home.trim_end_matches('/');
        let mut db = self.db();
        let transaction = db.transaction()?;
        let last: Option<String> = transaction
            .query_row("SELECT value FROM setting WHERE key = ?1", [KEY], |row| row.get(0))
            .optional()?;
        if last.as_deref() == Some(home) {
            return Ok(());
        }
        if let Some(last) = last.filter(|last| !last.is_empty()) {
            let inside = |column: &str| format!("substr({column}, 1, length(?1) + 1) = ?1 || '/'");
            let moved = |column: &str| format!("?2 || substr({column}, length(?1) + 1)");
            for (column, of, before) in [
                ("path", "kind = 'file' AND", ""),
                ("still", "", ""),
                ("subtitle", "", "file:"),
            ] {
                transaction.execute(
                    &format!(
                        "UPDATE OR IGNORE media SET {column} = {} WHERE {of} {}",
                        moved(column),
                        inside(column),
                    ),
                    params![format!("{before}{last}"), format!("{before}{home}")],
                )?;
            }
            // Lists of paths, as JSON: a slash is written as it is there.
            transaction.execute(
                "UPDATE setting SET value = replace(value, ?1, ?2) WHERE key <> ?3",
                params![format!("\"{last}/"), format!("\"{home}/"), KEY],
            )?;
        }
        transaction.execute(
            "INSERT INTO setting (key, value) VALUES (?1, ?2)
             ON CONFLICT DO UPDATE SET value = excluded.value",
            params![KEY, home],
        )?;
        transaction.commit()
    }
}

#[cfg(test)]
mod tests {
    use crate::{Choices, Details, Library, Media, Place};

    fn at(library: &Library, path: &str) -> Media {
        let place = Place::File(path.into());
        library.media_at(&place, &Details::default()).unwrap()
    }

    #[test]
    fn finds_everything_after_an_update() {
        let library = Library::in_memory().unwrap();
        library.follow_home("/var/Application/AAAA").unwrap();
        let own = at(&library, "/var/Application/AAAA/Documents/电影/a.mp4");
        let choices = Choices {
            subtitle: Some("file:/var/Application/AAAA/Library/subtitles/a.srt".into()),
            ..Choices::default()
        };
        library.save_choices(own.id, &choices).unwrap();
        library.save_still(own.id, "/var/Application/AAAA/Library/stills/1.jpg").unwrap();
        library.save_position(own.id, 600.0, 7200.0).unwrap();
        // Not in it, though the path begins alike.
        let other = at(&library, "/var/Application/AAAA2/a.mp4");
        library
            .set_setting("hiddenFolders", "[\"/var/Application/AAAA/Documents\",\"/films\"]")
            .unwrap();

        library.follow_home("/var/Application/BBBBBB").unwrap();
        let own = library.media(own.id).unwrap().unwrap();
        assert_eq!(own.place.path(), "/var/Application/BBBBBB/Documents/电影/a.mp4");
        assert_eq!(own.still.as_deref(), Some("/var/Application/BBBBBB/Library/stills/1.jpg"));
        assert_eq!(
            own.choices.subtitle.as_deref(),
            Some("file:/var/Application/BBBBBB/Library/subtitles/a.srt")
        );
        assert_eq!(own.position, 600.0);
        assert_eq!(at(&library, own.place.path()).id, own.id, "the same video");
        let other = library.media(other.id).unwrap().unwrap();
        assert_eq!(other.place.path(), "/var/Application/AAAA2/a.mp4");
        assert_eq!(
            library.setting("hiddenFolders").unwrap().as_deref(),
            Some("[\"/var/Application/BBBBBB/Documents\",\"/films\"]")
        );
    }

    #[test]
    fn stays_where_nothing_moved() {
        let library = Library::in_memory().unwrap();
        for _ in 0..2 {
            library.follow_home("/home/").unwrap();
            assert_eq!(at(&library, "/home/a.mp4").place.path(), "/home/a.mp4");
        }
        assert_eq!(library.setting("home").unwrap().as_deref(), Some("/home"));
    }
}
