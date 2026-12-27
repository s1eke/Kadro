//! Settings: a value for a name. What they mean is up to the app.

use rusqlite::{OptionalExtension, params};

use crate::{Library, Result};

impl Library {
    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        let db = self.db();
        let mut statement = db.prepare_cached("SELECT value FROM setting WHERE key = ?1")?;
        statement.query_row([key], |row| row.get(0)).optional()
    }

    /// All of them, for the app to start with.
    pub fn settings(&self) -> Result<Vec<(String, String)>> {
        let db = self.db();
        let mut statement = db.prepare_cached("SELECT key, value FROM setting ORDER BY key")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.db().execute(
            "INSERT INTO setting (key, value) VALUES (?1, ?2)
             ON CONFLICT DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_settings() {
        let library = Library::in_memory().unwrap();
        assert_eq!(library.setting("a").unwrap(), None);
        library.set_setting("a", "1").unwrap();
        library.set_setting("a", "2").unwrap();
        library.set_setting("b", "x").unwrap();
        assert_eq!(library.setting("a").unwrap().as_deref(), Some("2"));
        let all = library.settings().unwrap();
        assert_eq!(all, [("a".into(), "2".into()), ("b".into(), "x".into())]);
    }
}
