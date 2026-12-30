//! The servers the user added.

use rusqlite::{Row, params};

use crate::{Library, Result, now};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub id: i64,
    pub name: String,
    /// Without the login.
    pub address: String,
    pub user: String,
    /// Take any certificate: many a server at home signed its own.
    pub any_certificate: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSource {
    pub name: String,
    pub address: String,
    pub user: String,
    pub any_certificate: bool,
}

fn read(row: &Row) -> Result<Source> {
    Ok(Source {
        id: row.get(0)?,
        name: row.get(1)?,
        address: row.get(2)?,
        user: row.get(3)?,
        any_certificate: row.get(4)?,
    })
}

const SELECT: &str = "SELECT id, name, address, user, any_certificate FROM source";

impl Library {
    /// In the order they were added.
    pub fn sources(&self) -> Result<Vec<Source>> {
        let db = self.db();
        let mut statement = db.prepare_cached(&format!("{SELECT} ORDER BY added, id"))?;
        statement.query_map([], read)?.collect()
    }

    pub fn source(&self, id: i64) -> Result<Option<Source>> {
        Ok(self.sources()?.into_iter().find(|source| source.id == id))
    }

    pub fn add_source(&self, new: &NewSource) -> Result<Source> {
        let db = self.db();
        db.execute(
            "INSERT INTO source (name, address, user, any_certificate, added)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![new.name.trim(), new.address, new.user, new.any_certificate, now()],
        )?;
        let id = db.last_insert_rowid();
        db.query_row(&format!("{SELECT} WHERE id = ?1"), [id], read)
    }

    pub fn update_source(&self, id: i64, new: &NewSource) -> Result<()> {
        self.db().execute(
            "UPDATE source SET name = ?2, address = ?3, user = ?4, any_certificate = ?5
             WHERE id = ?1",
            params![id, new.name.trim(), new.address, new.user, new.any_certificate],
        )?;
        Ok(())
    }

    /// Removes a server, and with it what was played from there. Gives the
    /// pictures nobody needs any more.
    pub fn delete_source(&self, id: i64) -> Result<Vec<String>> {
        let mut db = self.db();
        let change = db.transaction()?;
        let stills = change
            .prepare("SELECT still FROM media WHERE source = ?1 AND still IS NOT NULL")?
            .query_map([id], |row| row.get(0))?
            .collect::<Result<_>>()?;
        change.execute("DELETE FROM source WHERE id = ?1", [id])?;
        change.commit()?;
        Ok(stills)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Details, Place};

    #[test]
    fn keeps_servers() {
        let library = Library::in_memory().unwrap();
        let mut new = NewSource {
            name: "家里 ".into(),
            address: "https://nas.local/dav/".into(),
            user: "me".into(),
            any_certificate: true,
        };
        let source = library.add_source(&new).unwrap();
        assert_eq!((source.name.as_str(), source.any_certificate), ("家里", true));
        new.name = "NAS".into();
        library.update_source(source.id, &new).unwrap();
        assert_eq!(library.sources().unwrap()[0].name, "NAS");
        assert_eq!(library.source(source.id + 1).unwrap(), None);

        let place = Place::Server { source: source.id, path: "/a.mkv".into() };
        let media = library.media_at(&place, &Details::default()).unwrap();
        library.save_position(media.id, 50.0, 100.0).unwrap();
        library.save_still(media.id, "/data/1.jpg").unwrap();
        assert_eq!(library.stills().unwrap(), ["/data/1.jpg"]);
        assert_eq!(library.delete_source(source.id).unwrap(), ["/data/1.jpg"]);
        assert!(library.sources().unwrap().is_empty());
        assert!(library.history("", 9).unwrap().is_empty(), "it cannot be played any more");
    }
}
