//! What the modules share: the library, the streams, and what is playing.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
};

use kadro_library::{Library, NewSource, Source, secret};
use kadro_stream::{Access, Dav, Http, Streams, parse_address};
use tokio::{runtime::Runtime, sync::Semaphore};
use url::Url;

use crate::{player::Open, stills::Pictures, values::Failure};

/// How much of what was played from the network is kept on the disk, until
/// the user chooses.
const BUDGET: u64 = 2 * 1024 * 1024 * 1024;

pub struct Core {
    pub library: Library,
    /// The library is not on the disk: what it learns is gone with the app.
    pub forgetful: bool,
    pub http: Http,
    pub streams: Streams,
    pub pictures: Pictures,
    /// What is open for playing, by number.
    pub open: Mutex<HashMap<u32, Arc<Open>>>,
    /// Decoding pictures for lists: a few at a time.
    pub decoding: Arc<Semaphore>,
    /// Passwords asked for since the start, by server.
    passwords: Mutex<HashMap<i64, String>>,
    data: Option<PathBuf>,
    /// Kadro's own: streams go on whatever the interface does. It lives as
    /// long as the process.
    pub runtime: &'static Runtime,
}

static CORE: RwLock<Option<Arc<Core>>> = RwLock::new(None);

/// The core, once `System.start` made it.
pub fn core() -> Result<Arc<Core>, Failure> {
    let core = CORE.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    core.clone()
        .ok_or_else(|| Failure::new("storage", "System.start was not awaited"))
}

/// Opens what Kadro keeps under `data`, or finds it open. It reads the disk:
/// not for the interface's thread.
pub fn start(data: Option<PathBuf>, cache: Option<PathBuf>) -> Result<Arc<Core>, Failure> {
    let mut core = CORE.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    // A library in memory is not looked for: every test of the interface
    // begins with an empty one.
    if let Some(core) = &*core
        && data.is_some()
        && core.data == data
    {
        return Ok(core.clone());
    }
    let runtime = match &*core {
        Some(core) => core.runtime,
        None => {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("kadro-stream")
                .enable_all()
                .build()?;
            Box::leak(Box::new(runtime))
        }
    };
    let (library, forgetful) = match data.as_deref().map(open_library) {
        Some(Ok(library)) => (library, false),
        failed => {
            if let Some(Err(error)) = failed {
                log::error!("the library did not open: {error:?}");
            }
            (Library::in_memory()?, true)
        }
    };
    if cfg!(target_os = "ios")
        && let Some(home) = std::env::var_os("HOME").and_then(|home| home.into_string().ok())
    {
        library.follow_home(&home)?;
    }
    let budget = library.setting("cacheBudget")?;
    let budget = budget.and_then(|budget| budget.parse::<f64>().ok());
    let streams = Streams::start(
        cache.as_ref().map(|cache| cache.join("stream")),
        budget.map_or(BUDGET, |budget| budget as u64),
    );
    let made = Arc::new(Core {
        library,
        forgetful,
        http: Http::new()?,
        streams: runtime.block_on(streams)?,
        pictures: Pictures::new(data.as_deref(), cache.as_deref()),
        open: Mutex::default(),
        decoding: Arc::new(Semaphore::new(2)),
        passwords: Mutex::default(),
        data,
        runtime,
    });
    *core = Some(made.clone());
    Ok(made)
}

fn open_library(folder: &Path) -> Result<Library, Failure> {
    std::fs::create_dir_all(folder)?;
    Ok(Library::open(&folder.join("library.db"))?)
}

/// The name a server's password is kept under.
fn password_name(source: i64) -> String {
    format!("source-{source}")
}

impl Core {
    /// Where Kadro keeps what must not be lost.
    pub fn data(&self) -> Option<&Path> {
        self.data.as_deref()
    }

    /// Keeps a server's password. `false` when the system has no place for
    /// it, and it is known only until the app quits. It may wait for the
    /// user: not for the interface's thread.
    pub fn save_password(&self, source: i64, password: &str) -> bool {
        let mut passwords = self.passwords.lock().unwrap();
        passwords.insert(source, password.to_owned());
        drop(passwords);
        if self.forgetful {
            // The server goes with the app, and its number is another's in
            // the library that did not open.
            return true;
        }
        let saved = match password {
            "" => secret::delete(&password_name(source)),
            _ => secret::save(&password_name(source), password),
        };
        if let Err(error) = &saved {
            log::warn!("the password is not kept: {error}");
        }
        saved.is_ok()
    }

    pub fn forget_password(&self, source: i64) {
        self.passwords.lock().unwrap().remove(&source);
        if self.forgetful {
            return;
        }
        if let Err(error) = secret::delete(&password_name(source)) {
            log::warn!("the password was not deleted: {error}");
        }
    }

    /// The server the user added as `id`, ready to be asked. It may wait for
    /// the password store: not for the interface's thread.
    pub fn dav(&self, id: i64) -> Result<Dav, Failure> {
        let source = self.library.source(id)?;
        let source = source.ok_or_else(|| Failure::new("notFound", "the server was removed"))?;
        let known = self.passwords.lock().unwrap().get(&id).cloned();
        let password = match known {
            Some(password) => password,
            None if source.user.is_empty() || self.forgetful => String::new(),
            None => {
                let password = match secret::load(&password_name(id)) {
                    Ok(password) => password.unwrap_or_default(),
                    // Without it the server refuses, and the app asks for it.
                    Err(error) => {
                        log::warn!("the password was not read: {error}");
                        return self.dav_with(&source, "");
                    }
                };
                self.passwords.lock().unwrap().insert(id, password.clone());
                password
            }
        };
        self.dav_with(&source, &password)
    }

    /// What opens `address`: the login of the server it lies on, if the user
    /// added that one. It may wait for the password store: not for the
    /// interface's thread.
    pub fn access_to(&self, address: &Url) -> Result<Access, Failure> {
        let sources = self.library.sources()?.into_iter();
        let on = sources.filter(|source| lies_on(address, &source.address));
        // Of one server within another, the inner.
        match on.max_by_key(|source| source.address.len()) {
            Some(source) => Ok(self.dav(source.id)?.access().clone()),
            None => Ok(Access::default()),
        }
    }

    /// The server `new` with the password of the one added as `id`, which
    /// stays with the host it was given for.
    pub fn dav_like(&self, id: i64, new: &NewSource) -> Result<Dav, Failure> {
        // Asks the password store, if nobody did yet.
        let old = self.dav(id)?;
        let password = self.passwords.lock().unwrap().get(&id).cloned();
        let password = password.unwrap_or_default();
        let access = access(&new.user, &password, new.any_certificate);
        let dav = Dav::new(self.http.clone(), &new.address, access)?;
        if !password.is_empty() && old.address().host_str() != dav.address().host_str() {
            return Err(Failure::new("passwordNeeded", "another host"));
        }
        Ok(dav)
    }

    fn dav_with(&self, source: &Source, password: &str) -> Result<Dav, Failure> {
        let access = access(&source.user, password, source.any_certificate);
        Ok(Dav::new(self.http.clone(), &source.address, access)?)
    }
}

/// A login goes to the server it is for, and to what lies below its address.
fn lies_on(address: &Url, server: &str) -> bool {
    parse_address(server).is_ok_and(|server| {
        address.origin() == server.origin() && address.path().starts_with(server.path())
    })
}

pub fn access(user: &str, password: &str, any_certificate: bool) -> Access {
    let mut access = match user {
        "" => Access::default(),
        _ => Access::with_login(user, password),
    };
    access.any_certificate = any_certificate;
    access
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_opens_what_lies_on_its_server_only() {
        let on = |address: &str, server| lies_on(&parse_address(address).unwrap(), server);
        assert!(on("https://nas.local/dav/films/a.mkv", "https://nas.local/dav/"));
        assert!(on("webdavs://nas.local/dav/a.mkv", "https://nas.local/dav/"));
        assert!(on("https://nas.local:443/dav/a.mkv", "https://nas.local/dav/"));
        assert!(!on("https://nas.local/davos/a.mkv", "https://nas.local/dav/"));
        assert!(!on("https://nas.local/dav/../other/a.mkv", "https://nas.local/dav/"));
        assert!(!on("https://nas.local/dav/%2e%2e/other/a.mkv", "https://nas.local/dav/"));
        assert!(!on("http://nas.local/dav/a.mkv", "https://nas.local/dav/"));
        assert!(!on("https://nas.local:5006/dav/a.mkv", "https://nas.local/dav/"));
        assert!(!on("https://nas.local.example.com/dav/a.mkv", "https://nas.local/dav/"));
        assert!(!on("https://nas.local@example.com/dav/a.mkv", "https://nas.local/dav/"));
    }
}
