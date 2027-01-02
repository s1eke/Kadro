//! The servers the user added.

use kadro_library::NewSource;
use kadro_stream::Drive;
use nsh_core::prelude::*;
use percent_encoding::percent_decode_str;
use url::Url;

use crate::{
    core::{access, core, is_share},
    library::changed,
    system::joined,
    values::Failure,
};

/// A server with folders: WebDAV, SMB or NFS, as its address says.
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

/// What the user types to add a server. For NFS `user` is empty, or the number
/// of a user there and that of a group, `1000:100`.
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

/// The servers the user added.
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
    pub async fn save(mut form: SourceForm, id: Option<i64>) -> Result<Added, JsError> {
        let core = core()?;
        form.user = form.user.trim().to_owned();
        // Changed without a word about the password: with the one it has.
        let password = match (form.password, id) {
            _ if form.user.is_empty() => Some(String::new()),
            (Some(password), _) => Some(password),
            (None, None) => Some(String::new()),
            (None, Some(_)) => None,
        };
        let access = access(&form.user, password.as_deref().unwrap_or_default(), form.any_certificate);
        let mut drive = Drive::new(core.http.clone(), &form.address, access).map_err(Failure::from)?;
        if let (None, Some(id)) = (&password, id) {
            let (core, address) = (core.clone(), drive.address().to_string());
            let new = NewSource {
                name: form.name.clone(),
                address,
                user: form.user.clone(),
                any_certificate: form.any_certificate,
            };
            drive = joined(blocking(move || core.drive_like(id, &new)).await)?;
        }
        let listed = core.runtime.spawn({
            let drive = drive.clone();
            async move { drive.list(drive.root()).await.map(drop) }
        });
        let listed = listed.await.map_err(|error| Failure::new("closed", error))?;
        listed.map_err(Failure::from)?;

        let name = match form.name.trim() {
            "" => name_of(drive.address()),
            name => name.to_owned(),
        };
        let new = NewSource {
            name,
            address: drive.address().to_string(),
            user: form.user,
            any_certificate: form.any_certificate,
        };
        let added = blocking(move || {
            let before = id.map(|id| core.library.source(id)).transpose()?.flatten();
            let id = match id {
                Some(id) => {
                    core.library.update_source(id, &new)?;
                    id
                }
                None => core.library.add_source(&new)?.id,
            };
            let remembered = match password {
                Some(password) => core.save_password(id, before.as_ref(), &password),
                None => true,
            };
            core.keep_drive(id, drive)?;
            core.walks.forget();
            Ok(Added { id, name: new.name, remembered })
        });
        let added = joined(added.await)?;
        changed(|changes| changes.sources += 1);
        Ok(added)
    }

    /// Removes a server, and what was played from it out of the history.
    pub async fn remove(id: i64) -> Result<(), JsError> {
        let removed = blocking(move || {
            let core = core()?;
            let source = core.library.source(id)?;
            core.pictures.delete(core.library.delete_source(id)?);
            core.covers.forget(id);
            core.walks.forget();
            if let Some(source) = source {
                core.forget_password(&source);
            }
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

/// What a server is called whom the user gives no name: a shared folder by its
/// own, others by where they are.
fn name_of(address: &Url) -> String {
    let folder = address.path().trim_end_matches('/').rsplit('/').next();
    let folder = folder.filter(|folder| is_share(address.as_str()) && !folder.is_empty());
    match folder {
        Some(folder) => percent_decode_str(folder).decode_utf8_lossy().into_owned(),
        None => address.host_str().unwrap_or("Kadro").to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_servers_after_their_addresses() {
        let name = |address: &str| name_of(&address.parse().unwrap());
        assert_eq!(name("smb://nas.local/films/%E7%94%B5%E5%BD%B1/"), "电影");
        assert_eq!(name("smb://nas.local/"), "nas.local");
        assert_eq!(name("https://nas.local/dav/"), "nas.local");
    }
}
