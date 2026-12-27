//! Playlists.

use rusqlite::{OptionalExtension, params};

use crate::{Library, Media, Result, media, now};

#[derive(Clone, Debug, PartialEq)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    pub changed: i64,
    pub count: u32,
    /// Of all of its videos together, once each is known.
    pub duration: Option<f64>,
}

/// A video in a playlist. The same one may be there twice.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: i64,
    pub media: Media,
}

impl Library {
    /// All playlists, the last changed first.
    pub fn playlists(&self) -> Result<Vec<Playlist>> {
        let db = self.db();
        let mut statement = db.prepare_cached(
            "SELECT playlist.id, playlist.name, playlist.changed,
                count(media.id),
                iif(count(media.id) = count(media.duration), sum(media.duration), NULL)
             FROM playlist
             LEFT JOIN playlist_item ON playlist_item.playlist = playlist.id
             LEFT JOIN media ON media.id = playlist_item.media
             GROUP BY playlist.id ORDER BY playlist.changed DESC, playlist.id DESC",
        )?;
        let read = |row: &rusqlite::Row| {
            Ok(Playlist {
                id: row.get(0)?,
                name: row.get(1)?,
                changed: row.get(2)?,
                count: row.get(3)?,
                duration: row.get(4)?,
            })
        };
        statement.query_map([], read)?.collect()
    }

    pub fn create_playlist(&self, name: &str) -> Result<i64> {
        let db = self.db();
        db.execute(
            "INSERT INTO playlist (name, changed) VALUES (?1, ?2)",
            params![name.trim(), now()],
        )?;
        Ok(db.last_insert_rowid())
    }

    pub fn rename_playlist(&self, id: i64, name: &str) -> Result<()> {
        self.db().execute(
            "UPDATE playlist SET name = ?2, changed = ?3 WHERE id = ?1",
            params![id, name.trim(), now()],
        )?;
        Ok(())
    }

    pub fn delete_playlist(&self, id: i64) -> Result<()> {
        self.db().execute("DELETE FROM playlist WHERE id = ?1", [id])?;
        Ok(())
    }

    /// The videos in a playlist, in its order.
    pub fn playlist_items(&self, id: i64) -> Result<Vec<Item>> {
        let db = self.db();
        let order = "JOIN playlist_item ON playlist_item.media = media.id
             WHERE playlist_item.playlist = ?1
             ORDER BY playlist_item.place, playlist_item.id";
        let media = media::select(&db, order, [id])?;
        let mut statement = db.prepare_cached(
            "SELECT id FROM playlist_item WHERE playlist = ?1 ORDER BY place, id",
        )?;
        let ids = statement.query_map([id], |row| row.get(0))?;
        let ids = ids.collect::<Result<Vec<i64>>>()?;
        let items = ids.into_iter().zip(media);
        Ok(items.map(|(id, media)| Item { id, media }).collect())
    }

    /// Puts videos at the end of a playlist.
    pub fn add_to_playlist(&self, id: i64, media: &[i64]) -> Result<()> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        let last: Option<i64> = transaction.query_row(
            "SELECT max(place) FROM playlist_item WHERE playlist = ?1",
            [id],
            |row| row.get(0),
        )?;
        for (place, media) in (last.unwrap_or(0) + 1..).zip(media) {
            transaction.execute(
                "INSERT INTO playlist_item (playlist, media, place) VALUES (?1, ?2, ?3)",
                params![id, media, place],
            )?;
        }
        touch(&transaction, id)?;
        transaction.commit()
    }

    pub fn remove_from_playlist(&self, item: i64) -> Result<()> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        let playlist = playlist_of(&transaction, item)?;
        transaction.execute("DELETE FROM playlist_item WHERE id = ?1", [item])?;
        if let Some(playlist) = playlist {
            touch(&transaction, playlist)?;
        }
        transaction.commit()
    }

    /// Moves an item to be the `index`-th of its playlist.
    pub fn move_in_playlist(&self, item: i64, index: usize) -> Result<()> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        let Some(playlist) = playlist_of(&transaction, item)? else {
            return Ok(());
        };
        let mut order = {
            let mut statement = transaction
                .prepare("SELECT id FROM playlist_item WHERE playlist = ?1 ORDER BY place, id")?;
            let ids = statement.query_map([playlist], |row| row.get(0))?;
            ids.collect::<Result<Vec<i64>>>()?
        };
        order.retain(|id| *id != item);
        order.insert(index.min(order.len()), item);
        for (place, id) in (1_i64..).zip(order) {
            transaction.execute(
                "UPDATE playlist_item SET place = ?2 WHERE id = ?1",
                params![id, place],
            )?;
        }
        touch(&transaction, playlist)?;
        transaction.commit()
    }
}

fn playlist_of(db: &rusqlite::Connection, item: i64) -> Result<Option<i64>> {
    let sql = "SELECT playlist FROM playlist_item WHERE id = ?1";
    db.query_row(sql, [item], |row| row.get(0)).optional()
}

fn touch(db: &rusqlite::Connection, playlist: i64) -> Result<()> {
    let sql = "UPDATE playlist SET changed = ?2 WHERE id = ?1";
    db.execute(sql, params![playlist, now()]).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Details, Place, wait_a_moment};

    fn add(library: &Library, name: &str) -> i64 {
        let place = Place::File(format!("/{name}.mkv"));
        library.media_at(&place, &Details::default()).unwrap().id
    }

    fn order(library: &Library, playlist: i64) -> String {
        let items = library.playlist_items(playlist).unwrap();
        items.into_iter().map(|item| item.media.title).collect()
    }

    #[test]
    fn keeps_videos_in_order() {
        let library = Library::in_memory().unwrap();
        let list = library.create_playlist(" 周末 ").unwrap();
        let [a, b, c] = ["a", "b", "c"].map(|name| add(&library, name));
        library.add_to_playlist(list, &[a, b]).unwrap();
        library.add_to_playlist(list, &[c, a]).unwrap();
        assert_eq!(order(&library, list), "abca");

        let items = library.playlist_items(list).unwrap();
        library.move_in_playlist(items[2].id, 0).unwrap();
        assert_eq!(order(&library, list), "caba");
        library.move_in_playlist(items[2].id, 99).unwrap();
        assert_eq!(order(&library, list), "abac");
        library.remove_from_playlist(items[0].id).unwrap();
        assert_eq!(order(&library, list), "bac");

        library.save_position(a, 5.0, 60.0).unwrap();
        library.save_position(b, 5.0, 30.0).unwrap();
        let lists = library.playlists().unwrap();
        assert_eq!(lists.len(), 1);
        assert_eq!((lists[0].name.as_str(), lists[0].count), ("周末", 3));
        // Nobody knows how long `c` is.
        assert_eq!(lists[0].duration, None);
        library.save_duration(c, 10.0).unwrap();
        // What played it knows better.
        library.save_duration(a, 1.0).unwrap();
        assert_eq!(library.playlists().unwrap()[0].duration, Some(100.0));
    }

    #[test]
    fn outlives_the_history() {
        let library = Library::in_memory().unwrap();
        let list = library.create_playlist("x").unwrap();
        let a = add(&library, "a");
        library.save_position(a, 50.0, 100.0).unwrap();
        library.add_to_playlist(list, &[a]).unwrap();
        library.forget_all().unwrap();
        assert!(library.history("", 9).unwrap().is_empty());
        let items = library.playlist_items(list).unwrap();
        assert_eq!((items.len(), items[0].media.position), (1, 0.0));
    }

    #[test]
    fn shows_the_last_changed_first() {
        let library = Library::in_memory().unwrap();
        let one = library.create_playlist("one").unwrap();
        wait_a_moment();
        let two = library.create_playlist("two").unwrap();
        let names = || -> Vec<String> {
            let lists = library.playlists().unwrap();
            lists.into_iter().map(|list| list.name).collect()
        };
        assert_eq!(names(), ["two", "one"]);
        wait_a_moment();
        library.rename_playlist(one, "1").unwrap();
        assert_eq!(names(), ["1", "two"]);
        library.delete_playlist(two).unwrap();
        assert_eq!(names(), ["1"]);
        library.move_in_playlist(12345, 0).unwrap();
    }
}
