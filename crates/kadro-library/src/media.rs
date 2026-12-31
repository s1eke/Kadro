//! Videos: where they are, how far they were watched, how they are played.

use percent_encoding::percent_decode_str;
use rusqlite::{Connection, OptionalExtension, Row, named_params, params};

use crate::{Library, Result, now};

/// Where a video is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// A file on this device.
    File(String),
    /// An address on the network.
    Url(String),
    /// A file on a server the user added.
    Server { source: i64, path: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Url,
    Server,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::File => "file",
            Kind::Url => "url",
            // The word is from when WebDAV was all that servers spoke.
            Kind::Server => "dav",
        }
    }
}

impl Place {
    pub fn kind(&self) -> Kind {
        match self {
            Place::File(_) => Kind::File,
            Place::Url(_) => Kind::Url,
            Place::Server { .. } => Kind::Server,
        }
    }

    pub fn source(&self) -> Option<i64> {
        match self {
            Place::Server { source, .. } => Some(*source),
            _ => None,
        }
    }

    pub fn path(&self) -> &str {
        match self {
            Place::File(path) | Place::Url(path) | Place::Server { path, .. } => path,
        }
    }

    /// What to call a video that is there, until somebody knows better.
    fn title(&self) -> String {
        match self {
            // On this device a `%20` is part of a name.
            Place::File(path) => title_of(path),
            Place::Url(path) | Place::Server { path, .. } => {
                let path = path.split(['?', '#']).next().unwrap_or(path).trim_end_matches('/');
                let name = path.rsplit('/').next().unwrap_or(path);
                title_of(&percent_decode_str(name).decode_utf8_lossy())
            }
        }
    }
}

/// What is known about a video before it is played.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    /// What to call it; its file name when `None`.
    pub title: Option<String>,
}

/// A video Kadro knows.
#[derive(Clone, Debug, PartialEq)]
pub struct Media {
    pub id: i64,
    pub place: Place,
    pub title: String,
    pub duration: Option<f64>,
    pub size: Option<(u32, u32)>,
    /// Where it was left.
    pub position: f64,
    /// It was watched to the end, credits aside.
    pub finished: bool,
    pub played: Option<i64>,
    /// A picture of it, where it was left.
    pub still: Option<String>,
    pub choices: Choices,
}

/// How the user plays this video.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choices {
    /// The speed, when it is not the usual one.
    pub rate: Option<f64>,
    /// The subtitle file: a path, an address, or empty for none at all.
    /// `None` leaves the choice to Kadro.
    pub subtitle: Option<String>,
    /// Seconds the subtitles come later.
    pub subtitle_delay: f64,
    /// The number of its sound, when it is not to be the usual one.
    pub sound: Option<u32>,
}

/// How long the credits take, about.
fn credits(duration: f64) -> f64 {
    (duration * 0.04).clamp(2.0, 180.0)
}

/// Whether a video left at `position` was watched to the end.
pub fn is_finished(position: f64, duration: f64) -> bool {
    duration > 0.0 && position >= duration - credits(duration)
}

/// Where to go on with a video left at `position`; `None` starts it over. The
/// first seconds are not worth going back to. One without a length is a broadcast:
/// there is no way back in that.
pub fn resume_at(position: f64, duration: Option<f64>) -> Option<f64> {
    let duration = duration.filter(|duration| *duration > 0.0)?;
    let watched = position >= 10.0 || position > duration * 0.1;
    (watched && position > 2.0 && !is_finished(position, duration)).then_some(position)
}

const COLUMNS: &str = "media.id, media.kind, media.source, media.path, media.title, \
    media.duration, media.width, media.height, media.position, media.finished, \
    media.played, media.still, media.rate, media.subtitle, media.subtitle_delay, \
    media.sound";

fn read(row: &Row) -> Result<Media> {
    let path: String = row.get(3)?;
    let place = match (row.get_ref(1)?.as_str()?, row.get(2)?) {
        ("dav", Some(source)) => Place::Server { source, path },
        ("url", _) => Place::Url(path),
        _ => Place::File(path),
    };
    let size: (Option<u32>, Option<u32>) = (row.get(6)?, row.get(7)?);
    Ok(Media {
        id: row.get(0)?,
        place,
        title: row.get(4)?,
        duration: row.get(5)?,
        size: size.0.zip(size.1),
        position: row.get(8)?,
        finished: row.get(9)?,
        played: row.get(10)?,
        still: row.get(11)?,
        choices: Choices {
            rate: row.get(12)?,
            subtitle: row.get(13)?,
            subtitle_delay: row.get(14)?,
            sound: row.get(15)?,
        },
    })
}

/// Reads media with what follows `FROM media` in `rest`.
pub(crate) fn select(db: &Connection, rest: &str, params: impl rusqlite::Params) -> Result<Vec<Media>> {
    let mut statement = db.prepare_cached(&format!("SELECT {COLUMNS} FROM media {rest}"))?;
    statement.query_map(params, read)?.collect()
}

impl Library {
    /// What is known about the video at `place`, which is remembered from now
    /// on. It is in the history once it was [played](Self::save_position).
    pub fn media_at(&self, place: &Place, details: &Details) -> Result<Media> {
        let db = self.db();
        let title = match &details.title {
            Some(title) => title.clone(),
            None => place.title(),
        };
        db.prepare_cached(
            "INSERT INTO media (kind, source, path, title, added)
             VALUES (:kind, :source, :path, :title, :now)
             ON CONFLICT DO UPDATE SET title = iif(:given, excluded.title, title)",
        )?
        .execute(named_params! {
            ":kind": place.kind().name(),
            ":source": place.source(),
            ":path": place.path(),
            ":title": title,
            ":given": details.title.is_some(),
            ":now": now(),
        })?;
        let found = select(
            &db,
            "WHERE kind = ?1 AND ifnull(source, 0) = ifnull(?2, 0) AND path = ?3",
            params![place.kind().name(), place.source(), place.path()],
        )?;
        found.into_iter().next().ok_or(rusqlite::Error::QueryReturnedNoRows)
    }

    pub fn media(&self, id: i64) -> Result<Option<Media>> {
        Ok(select(&self.db(), "WHERE id = ?1", [id])?.into_iter().next())
    }

    /// Several at once, for a list of files: those Kadro knows among `paths`.
    pub fn known(&self, places: &[Place]) -> Result<Vec<Media>> {
        let db = self.db();
        let mut known = Vec::new();
        for place in places {
            known.extend(select(
                &db,
                "WHERE kind = ?1 AND ifnull(source, 0) = ifnull(?2, 0) AND path = ?3",
                params![place.kind().name(), place.source(), place.path()],
            )?);
        }
        Ok(known)
    }

    /// Remembers where a video is, and puts it at the top of the history.
    pub fn save_position(&self, id: i64, position: f64, duration: f64) -> Result<()> {
        let known = duration > 0.0;
        self.db()
            .prepare_cached(
                "UPDATE media SET position = :position, finished = :finished,
                    duration = iif(:known, :duration, duration), played = :now
                 WHERE id = :id",
            )?
            .execute(named_params! {
                ":id": id,
                ":position": position.max(0.0),
                ":finished": is_finished(position, duration),
                ":duration": duration,
                ":known": known,
                ":now": now(),
            })?;
        Ok(())
    }

    /// Remembers how long a video plays, by what its file says: until it is played.
    pub fn save_duration(&self, id: i64, duration: f64) -> Result<()> {
        self.db().execute(
            "UPDATE media SET duration = ?2 WHERE id = ?1 AND duration IS NULL",
            params![id, duration],
        )?;
        Ok(())
    }

    pub fn save_picture_size(&self, id: i64, width: u32, height: u32) -> Result<()> {
        self.db()
            .execute("UPDATE media SET width = ?2, height = ?3 WHERE id = ?1", params![id, width, height])?;
        Ok(())
    }

    /// Keeps a picture of a video, and gives back the one it replaces.
    pub fn save_still(&self, id: i64, still: &str) -> Result<Option<String>> {
        let db = self.db();
        let old = db
            .query_row("SELECT still FROM media WHERE id = ?1", [id], |row| row.get(0))
            .optional()?
            .flatten();
        db.execute("UPDATE media SET still = ?2 WHERE id = ?1", params![id, still])?;
        Ok(old.filter(|old: &String| old != still))
    }

    /// The pictures that are kept of videos.
    pub fn stills(&self) -> Result<Vec<String>> {
        let db = self.db();
        let mut statement = db.prepare("SELECT still FROM media WHERE still IS NOT NULL")?;
        statement.query_map([], |row| row.get(0))?.collect()
    }

    pub fn save_choices(&self, id: i64, choices: &Choices) -> Result<()> {
        self.db().execute(
            "UPDATE media SET rate = ?2, subtitle = ?3, subtitle_delay = ?4, sound = ?5
             WHERE id = ?1",
            params![id, choices.rate, choices.subtitle, choices.subtitle_delay, choices.sound],
        )?;
        Ok(())
    }

    /// What was played, the last first. `search` is looked for in titles.
    pub fn history(&self, search: &str, limit: u32) -> Result<Vec<Media>> {
        let pattern = format!("%{}%", escape(search.trim()));
        select(
            &self.db(),
            "WHERE played IS NOT NULL AND title LIKE ?1 ESCAPE '\\'
             ORDER BY played DESC LIMIT ?2",
            params![pattern, limit],
        )
    }

    /// What was begun and not finished, the last first.
    pub fn unfinished(&self, limit: u32) -> Result<Vec<Media>> {
        let begun = select(
            &self.db(),
            "WHERE played IS NOT NULL AND NOT finished ORDER BY played DESC LIMIT 200",
            [],
        )?;
        let worth = begun.into_iter().filter(|media| resume_at(media.position, media.duration).is_some());
        Ok(worth.take(limit as usize).collect())
    }

    /// Takes a video out of the history, and forgets where it was left. Gives
    /// back its picture, to be deleted.
    pub fn forget(&self, id: i64) -> Result<Option<String>> {
        let stills = self.forget_where("id = ?1", [id])?;
        Ok(stills.into_iter().next())
    }

    /// Forgets all of the history. Gives back the pictures, to be deleted.
    pub fn forget_all(&self) -> Result<Vec<String>> {
        self.forget_where("played IS NOT NULL", [])
    }

    fn forget_where(&self, which: &str, params: impl rusqlite::Params + Clone) -> Result<Vec<String>> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        let stills = {
            let mut statement = transaction.prepare(&format!("SELECT still FROM media WHERE {which}"))?;
            let rows = statement.query_map(params.clone(), |row| row.get::<_, Option<String>>(0))?;
            rows.collect::<Result<Vec<_>>>()?
        };
        transaction.execute(
            &format!(
                "UPDATE media SET played = NULL, position = 0, finished = 0, still = NULL
                 WHERE {which}"
            ),
            params,
        )?;
        // What no playlist holds need not be known any more.
        transaction.execute(
            "DELETE FROM media WHERE played IS NULL
                AND id NOT IN (SELECT media FROM playlist_item)",
            [],
        )?;
        transaction.commit()?;
        Ok(stills.into_iter().flatten().collect())
    }
}

/// A name to show for a file, by its path or its name: that without the extension.
pub fn title_of(path: &str) -> String {
    let name = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next();
    let name = name.unwrap_or(path);
    // A year or a version is no file extension.
    match name.rsplit_once('.') {
        Some((stem, kind))
            if !stem.is_empty()
                && (2..=5).contains(&kind.len())
                && kind.chars().all(|c| c.is_ascii_alphanumeric())
                && !kind.chars().all(|c| c.is_ascii_digit()) =>
        {
            stem.to_owned()
        }
        _ => name.to_owned(),
    }
}

/// Text for `LIKE`, where `%` and `_` mean themselves.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NewSource, wait_a_moment};

    fn file(library: &Library, path: &str) -> Media {
        let place = Place::File(path.into());
        library.media_at(&place, &Details::default()).unwrap()
    }

    fn titles(media: Vec<Media>) -> Vec<String> {
        media.into_iter().map(|media| media.title).collect()
    }

    #[test]
    fn goes_on_where_it_was_left() {
        let two_hours = Some(7200.0);
        assert_eq!(resume_at(3000.0, two_hours), Some(3000.0));
        assert_eq!(resume_at(5.0, two_hours), None, "barely begun");
        assert_eq!(resume_at(7100.0, two_hours), None, "the credits");
        assert_eq!(resume_at(6900.0, two_hours), Some(6900.0));
        assert_eq!(resume_at(5.0, Some(20.0)), Some(5.0), "a short clip");
        assert_eq!(resume_at(1.0, Some(5.0)), None);
        assert_eq!(resume_at(600.0, None), None, "a broadcast");
        assert!(is_finished(20.0, 20.0));
        assert!(!is_finished(20.0, 0.0), "a live stream");
    }

    #[test]
    fn knows_a_video_by_its_place() {
        let library = Library::in_memory().unwrap();
        let first = file(&library, "/films/A.Film.2019.mkv");
        assert_eq!(first.title, "A.Film.2019");
        assert_eq!(first.played, None);
        library.save_position(first.id, 100.0, 1000.0).unwrap();
        library.save_picture_size(first.id, 1920, 1080).unwrap();
        let again = file(&library, "/films/A.Film.2019.mkv");
        assert_eq!(again.id, first.id);
        assert_eq!((again.position, again.duration), (100.0, Some(1000.0)));
        assert_eq!(again.size, Some((1920, 1080)));

        // The same path on two servers is two videos.
        let server = |name: &str| {
            library
                .add_source(&NewSource {
                    name: name.into(),
                    address: format!("https://{name}/"),
                    user: String::new(),
                    any_certificate: false,
                })
                .unwrap()
        };
        let at = |source| {
            let place = Place::Server { source, path: "/a.mkv".into() };
            let details = Details { title: Some("第一集".into()) };
            library.media_at(&place, &details).unwrap()
        };
        let (one, two) = (at(server("one").id), at(server("two").id));
        assert_ne!(one.id, two.id);
        assert_eq!(one.title, "第一集");
        assert_eq!(at(one.place.source().unwrap()).id, one.id);
        assert_eq!(library.known(&[one.place, Place::Url("x".into())]).unwrap().len(), 1);
    }

    #[test]
    fn names_videos_after_their_files() {
        for (path, title) in [
            ("/a/b/Film.mkv", "Film"),
            ("C:\\Videos\\Film.mp4", "Film"),
            ("/a/影片 100%.mkv", "影片 100%"),
            ("/a/Film%20A.mkv", "Film%20A"),
            ("/a/Film 2.0", "Film 2.0"),
            ("/a/Film.1999", "Film.1999"),
            ("/a/.hidden", ".hidden"),
        ] {
            assert_eq!(Place::File(path.into()).title(), title, "{path}");
        }
        for (address, title) in [
            ("https://host/x/Film%20A.mp4?token=1.2", "Film A"),
            ("https://host/x/Film%20(2019)#t=5", "Film (2019)"),
            ("smb://nas/films/%E5%BD%B1%E7%89%87/", "影片"),
            ("nfs://nas/films/100%2520.mkv", "100%20"),
            ("https://host/100%.mkv", "100%"),
            ("https://host/live", "live"),
            ("https://host/?film=a/b.mkv", "host"),
        ] {
            assert_eq!(Place::Url(address.into()).title(), title, "{address}");
        }
        let place = Place::Server { source: 1, path: "/%E5%BD%B1%E7%89%87/a%20%231%3F%20100%25.mkv".into() };
        assert_eq!(place.title(), "a #1? 100%");
    }

    #[test]
    fn keeps_a_history() {
        let library = Library::in_memory().unwrap();
        for (path, position) in [("/a.mkv", 50.0), ("/b.mkv", 1.0), ("/c_100%.mkv", 999.0)] {
            let media = file(&library, path);
            library.save_position(media.id, position, 1000.0).unwrap();
            wait_a_moment();
        }
        file(&library, "/never played.mkv");
        let live = library.media_at(&Place::Url("http://a/live".into()), &Details::default()).unwrap();
        library.save_position(live.id, 500.0, 0.0).unwrap();
        assert_eq!(titles(library.unfinished(10).unwrap()), ["a"]);
        assert_eq!(library.forget(live.id).unwrap(), None);
        assert_eq!(titles(library.history("", 10).unwrap()), ["c_100%", "b", "a"]);
        assert_eq!(titles(library.history("", 2).unwrap()), ["c_100%", "b"]);
        assert_eq!(titles(library.history("0%", 10).unwrap()), ["c_100%"]);
        assert_eq!(titles(library.history("_", 10).unwrap()), ["c_100%"]);
        assert_eq!(titles(library.unfinished(10).unwrap()), ["a"]);

        // Played again, it is the last one.
        let a = file(&library, "/a.mkv");
        library.save_position(a.id, 60.0, 0.0).unwrap();
        assert_eq!(titles(library.history("", 1).unwrap()), ["a"]);
        assert_eq!(library.media(a.id).unwrap().unwrap().duration, Some(1000.0));

        assert_eq!(library.save_still(a.id, "/stills/1.jpg").unwrap(), None);
        let old = library.save_still(a.id, "/stills/2.jpg").unwrap();
        assert_eq!(old.as_deref(), Some("/stills/1.jpg"));
        assert_eq!(library.forget(a.id).unwrap().as_deref(), Some("/stills/2.jpg"));
        assert_eq!(library.media(a.id).unwrap(), None);
        library.forget_all().unwrap();
        assert!(library.history("", 10).unwrap().is_empty());
    }

    #[test]
    fn keeps_how_a_video_is_played() {
        let library = Library::in_memory().unwrap();
        let media = file(&library, "/a.mkv");
        assert_eq!(media.choices, Choices::default());
        let choices = Choices {
            rate: Some(1.5),
            subtitle: Some("/a.zh.srt".into()),
            subtitle_delay: -0.5,
            sound: Some(1),
        };
        library.save_choices(media.id, &choices).unwrap();
        assert_eq!(file(&library, "/a.mkv").choices, choices);
    }
}
