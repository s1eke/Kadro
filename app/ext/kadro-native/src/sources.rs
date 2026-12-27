//! The WebDAV servers the user added.

use kadro_library::NewSource;
use kadro_stream::Dav;
use nsh_core::prelude::*;

use crate::{
    core::{access, core},
    library::changed,
    system::joined,
    values::Failure,
};

/// A WebDAV server.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Source {
    pub id: i64,
    pub name: String,
    /// Without the login.
    pub address: String,
    pub user: String,
    /// Its certificate is taken as it is: many a server at home signed its
    /// own.
    pub any_certificate: bool,
}

/// What the user types to add a server.
#[derive(Clone, Debug, PartialEq, JsObject)]
#[prop(exact)]
pub struct SourceForm {
    /// Empty: named after the address.
    pub name: String,
    pub address: String,
    pub user: String,
    /// `null` keeps the one it has.
    #[prop(nullable)]
    pub password: Option<String>,
    pub any_certificate: bool,
}

/// What came of adding or changing a server.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Added {
    pub id: i64,
    /// Its name, also when the user gave it none.
    pub name: String,
    /// The password is kept. When not, the system has no place for it, and
    /// Kadro asks again after the next start.
    pub remembered: bool,
}

impl From<kadro_library::Source> for Source {
    fn from(source: kadro_library::Source) -> Self {
        Source {
            id: source.id,
            name: source.name,
            address: source.address,
            user: source.user,
            any_certificate: source.any_certificate,
        }
    }
}

/// The WebDAV servers the user added.
#[module]
pub struct Sources;

#[module]
impl Sources {
    /// In the order they were added.
    pub async fn list() -> Result<Vec<Source>, JsError> {
        let sources = blocking(|| Ok(core()?.library.sources()?));
        let sources = joined(sources.await)?;
        Ok(sources.into_iter().map(Source::from).collect())
    }

    /// Adds a server, or changes the one with `id`, once it answered. Rejects
    /// with its reason when it does not.
    pub async fn save(form: SourceForm, id: Option<i64>) -> Result<Added, JsError> {
        let core = core()?;
        // Changed without a word about the password: with the one it has.
        let password = match (form.password, id) {
            (Some(password), _) => Some(password),
            (None, None) => Some(String::new()),
            (None, Some(_)) => None,
        };
        let access = access(
            &form.user,
            password.as_deref().unwrap_or_default(),
            form.any_certificate,
        );
        let mut dav = Dav::new(core.http.clone(), &form.address, access).map_err(Failure::from)?;
        if let (None, Some(id)) = (&password, id) {
            let (core, address) = (core.clone(), dav.address().to_string());
            let new = NewSource {
                name: form.name.clone(),
                address,
                user: form.user.clone(),
                any_certificate: form.any_certificate,
            };
            dav = joined(blocking(move || core.dav_like(id, &new)).await)?;
        }
        let root = dav.root().to_owned();
        let address = dav.address().clone();
        let listed = core.runtime.spawn(async move { dav.list(&root).await.map(drop) });
        let listed = listed.await.map_err(|error| Failure::new("closed", error))?;
        listed.map_err(Failure::from)?;

        let name = match form.name.trim() {
            "" => address.host_str().unwrap_or("WebDAV").to_owned(),
            name => name.to_owned(),
        };
        let new = NewSource {
            name,
            address: address.to_string(),
            user: form.user,
            any_certificate: form.any_certificate,
        };
        let added = blocking(move || {
            let id = match id {
                Some(id) => {
                    core.library.update_source(id, &new)?;
                    id
                }
                None => core.library.add_source(&new)?.id,
            };
            let remembered = match password {
                Some(password) => core.save_password(id, &password),
                None => true,
            };
            Ok(Added {
                id,
                name: new.name,
                remembered,
            })
        });
        let added = joined(added.await)?;
        changed(|changes| changes.sources += 1);
        Ok(added)
    }

    /// Removes a server, and what was played from it out of the history.
    pub async fn remove(id: i64) -> Result<(), JsError> {
        let removed = blocking(move || {
            let core = core()?;
            core.library.delete_source(id)?;
            core.forget_password(id);
            Ok(())
        });
        joined(removed.await)?;
        changed(|changes| {
            changes.sources += 1;
            changes.history += 1;
            changes.playlists += 1;
        });
        Ok(())
    }
}
