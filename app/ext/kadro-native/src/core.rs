//! What the modules share: the library, the streams, and what is playing.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};

use kadro_library::{Library, NewSource, Source, secret};
use kadro_stream::{Access, Drive, Http, Streams, drive::lies_in, parse_address};
use nsh_core::prelude::blocking;
use tokio::{runtime::Runtime, sync::Semaphore};
use url::Url;

use crate::{
    covers::Covers,
    player::Open,
    stills::Pictures,
    system::joined,
    values::{Failure, Place, PlaceKind},
    whole::Walks,
};

/// How much of what was played from the network is kept on the disk, until
/// the user chooses.
const BUDGET: u64 = 2_000_000_000;

/// So many pictures are decoded for lists at a time.
pub const DECODED: u32 = if cfg!(any(target_os = "android", target_os = "ios")) { 2 } else { 4 };

pub struct Core {
    pub library: Library,
    /// The library is not on the disk: what it learns is gone with the app.
    pub forgetful: bool,
    pub http: Http,
    pub streams: Streams,
    pub pictures: Pictures,
    pub covers: Covers,
    pub walks: Walks,
    /// What is open for playing, by number.
    pub open: Mutex<HashMap<u32, Arc<Open>>>,
    /// The streams that are open for covers.
    pub lent: Mutex<HashSet<u32>>,
    /// Decoding pictures for lists: [`DECODED`] at a time.
    pub decoding: Arc<Semaphore>,
    /// Passwords asked for since the start, by server.
    passwords: Mutex<HashMap<i64, String>>,
    /// The servers that were asked for something, as they were added, with
    /// their connections.
    drives: Mutex<HashMap<i64, (Source, Drive)>>,
    /// Those that nobody added, by how the addresses begin that led to them.
    strays: Mutex<HashMap<String, Drive>>,
    data: Option<PathBuf>,
    /// Kadro's own: streams go on whatever the interface does. It lives as
    /// long as the process.
    pub runtime: &'static Runtime,
}

static CORE: RwLock<Option<Arc<Core>>> = RwLock::new(None);

/// The core, once `System.start` made it.
pub fn core() -> Result<Arc<Core>, Failure> {
    let core = CORE.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    core.clone().ok_or_else(|| Failure::new("storage", "System.start was not awaited"))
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
        covers: Covers::new(cache.as_deref()),
        walks: Walks::default(),
        open: Mutex::default(),
        lent: Mutex::default(),
        decoding: Arc::new(Semaphore::new(DECODED as usize)),
        passwords: Mutex::default(),
        drives: Mutex::default(),
        strays: Mutex::default(),
        data,
        runtime,
    });
    if made.data.is_some() && !made.forgetful {
        let core = made.clone();
        runtime.spawn(async move {
            // The start has more pressing things to do.
            tokio::time::sleep(Duration::from_secs(20)).await;
            tokio::task::spawn_blocking(move || core.tidy());
        });
    }
    // Films that are still open in the last one ask for the core as they go: not under its lock.
    let last = core.replace(made.clone());
    drop(core);
    drop(last);
    Ok(made)
}

fn open_library(folder: &Path) -> Result<Library, Failure> {
    std::fs::create_dir_all(folder)?;
    Ok(Library::open(&folder.join("library.db"))?)
}

/// Something on a server with folders, one the user added or one that an address
/// led to.
pub struct Spot {
    pub drive: Drive,
    /// Where it is there.
    pub path: String,
    server: Server,
}

enum Server {
    Added(i64),
    /// What the address begins with, a login included.
    Stray(String),
}

impl Spot {
    /// Something else on the same server.
    pub fn place(&self, path: &str) -> Place {
        match &self.server {
            Server::Added(source) => Place::server(*source, path),
            Server::Stray(beginning) => Place::address(format!("{beginning}{path}")),
        }
    }
}

/// Whether an address is one of a server with folders, which can be asked what
/// lies beside it.
pub fn is_share(address: &str) -> bool {
    address.starts_with("smb://") || address.starts_with("nfs://")
}

/// [`Core::spot`], off the interface's thread.
pub async fn spot(place: &Place) -> Result<Option<Spot>, Failure> {
    let (core, place) = (core()?, place.clone());
    joined(blocking(move || core.spot(&place)).await)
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

    /// Whether a film is open for playing.
    pub fn plays(&self) -> bool {
        !self.open.lock().unwrap().is_empty()
    }

    /// The connections to one server at once, if the user set them.
    pub fn connections(&self) -> Option<usize> {
        self.library.setting("connections").ok()??.parse().ok()
    }

    /// Deletes pictures the library knows nothing of any more.
    fn tidy(&self) {
        match self.library.stills() {
            Ok(known) => self.pictures.tidy(&known.into_iter().collect()),
            Err(error) => log::warn!("the pictures were not looked through: {error}"),
        }
    }

    /// Keeps the password of the server with the number `id`, which was
    /// `before` until now. `false` when the system has no place for it, and it
    /// is known only until the app quits. It may wait for the user: not for
    /// the interface's thread.
    pub fn save_password(&self, id: i64, before: Option<&Source>, password: &str) -> bool {
        self.passwords.lock().unwrap().insert(id, password.to_owned());
        self.drives.lock().unwrap().remove(&id);
        if self.forgetful {
            // The server goes with the app, and its number is another's in
            // the library that did not open.
            return true;
        }
        let saved = match password {
            "" if !before.is_some_and(has_password) => return true,
            "" => secret::delete(&password_name(id)),
            _ => secret::save(&password_name(id), password),
        };
        if let Err(error) = &saved {
            log::warn!("the password is not kept: {error}");
        }
        saved.is_ok()
    }

    pub fn forget_password(&self, source: &Source) {
        self.passwords.lock().unwrap().remove(&source.id);
        self.drives.lock().unwrap().remove(&source.id);
        if self.forgetful || !has_password(source) {
            return;
        }
        if let Err(error) = secret::delete(&password_name(source.id)) {
            log::warn!("the password was not deleted: {error}");
        }
    }

    /// The password of a server. `None` when the system does not give it:
    /// the server refuses then, and the app asks for it.
    fn password_of(&self, source: &Source) -> Option<String> {
        if let Some(password) = self.passwords.lock().unwrap().get(&source.id) {
            return Some(password.clone());
        }
        if self.forgetful || !has_password(source) {
            return Some(String::new());
        }
        let password = secret::load(&password_name(source.id));
        let password = password.inspect_err(|error| log::warn!("the password was not read: {error}"));
        let password = password.ok()?.unwrap_or_default();
        self.passwords.lock().unwrap().insert(source.id, password.clone());
        Some(password)
    }

    /// The server the user added as `id`, ready to be asked. It may wait for
    /// the password store: not for the interface's thread.
    pub fn drive(&self, id: i64) -> Result<Drive, Failure> {
        let source = self.library.source(id)?;
        let source = source.ok_or_else(|| Failure::new("notFound", "the server was removed"))?;
        if let Some((known, drive)) = self.drives.lock().unwrap().get(&id)
            && *known == source
        {
            return Ok(drive.clone());
        }
        let password = self.password_of(&source);
        let access = access(&source.user, password.as_deref().unwrap_or_default(), source.any_certificate);
        let drive = Drive::new(self.http.clone(), &source.address, access)?;
        if password.is_some() {
            self.drives.lock().unwrap().insert(id, (source, drive.clone()));
        }
        Ok(drive)
    }

    /// The server with the number `id` was asked as `drive` before it was kept: it
    /// goes on with those connections.
    pub fn keep_drive(&self, id: i64, drive: Drive) -> Result<(), Failure> {
        if let Some(source) = self.library.source(id)? {
            self.drives.lock().unwrap().insert(id, (source, drive));
        }
        Ok(())
    }

    /// Where something is on a server with folders. `None` for what is not on
    /// one: a file here, or an address of a web server, which lists nothing.
    /// It may wait for the password store: not for the interface's thread.
    pub fn spot(&self, place: &Place) -> Result<Option<Spot>, Failure> {
        let (drive, path, server) = match (place.kind, place.source) {
            (PlaceKind::File, _) => return Ok(None),
            (PlaceKind::Server, None) => return Err(Failure::new("address", "a place on no server")),
            (PlaceKind::Server, Some(source)) => {
                (self.drive(source)?, place.path.clone(), Server::Added(source))
            }
            (PlaceKind::Url, _) => {
                let mut address = parse_address(&place.path)?;
                if !matches!(address.scheme(), "smb" | "nfs") {
                    return Ok(None);
                }
                let added = self.source_at(&address)?.filter(|_| address.username().is_empty());
                let path = address.path().to_owned();
                address.set_path("");
                let beginning = address.to_string();
                let drive = match added {
                    Some(source) => self.drive(source.id)?,
                    None => self.stray(&beginning)?,
                };
                (drive, path, Server::Stray(beginning))
            }
        };
        Ok(Some(Spot { drive, path, server }))
    }

    fn stray(&self, beginning: &str) -> Result<Drive, Failure> {
        let mut strays = self.strays.lock().unwrap();
        if let Some(drive) = strays.get(beginning) {
            return Ok(drive.clone());
        }
        let drive = Drive::new(self.http.clone(), beginning, Access::default())?;
        // Their connections stay open: not of all there ever were.
        if strays.len() >= 8 {
            strays.clear();
        }
        strays.insert(beginning.to_owned(), drive.clone());
        Ok(drive)
    }

    /// The server on which `address` lies, if the user added that one.
    fn source_at(&self, address: &Url) -> Result<Option<Source>, Failure> {
        let sources = self.library.sources()?.into_iter();
        let on = sources.filter(|source| lies_on(address, &source.address));
        // Of one server within another, the inner.
        Ok(on.max_by_key(|source| source.address.len()))
    }

    /// What opens an address of a web server: the login of the server it lies
    /// on, if the user added that one. It may wait for the password store: not
    /// for the interface's thread.
    pub fn access_to(&self, address: &Url) -> Result<Access, Failure> {
        Ok(self.source_at(address)?.map_or_else(Access::default, |source| {
            let password = self.password_of(&source).unwrap_or_default();
            access(&source.user, &password, source.any_certificate)
        }))
    }

    /// The server `new` with the password of the one added as `id`, which
    /// stays with the host it was given for.
    pub fn drive_like(&self, id: i64, new: &NewSource) -> Result<Drive, Failure> {
        let old = self.library.source(id)?;
        let old = old.ok_or_else(|| Failure::new("notFound", "the server was removed"))?;
        let password = self.password_of(&old).unwrap_or_default();
        let access = access(&new.user, &password, new.any_certificate);
        let drive = Drive::new(self.http.clone(), &new.address, access)?;
        let same = parse_address(&old.address)?.host_str() == drive.address().host_str();
        if !password.is_empty() && !same {
            return Err(Failure::new("passwordNeeded", "another host"));
        }
        Ok(drive)
    }
}

/// Whether the system may have a password for a server. Where it cannot,
/// it is not asked: it may have to ask the user first.
fn has_password(source: &Source) -> bool {
    !source.user.is_empty() && !source.address.starts_with("nfs:")
}

/// A login goes to the server it is for, and to what lies below its address.
fn lies_on(address: &Url, server: &str) -> bool {
    parse_address(server).is_ok_and(|server| lies_in(address, &server))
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
        // However it is written.
        assert!(on(
            "https://nas.local/d%61v/My%20Films%20(1)/a.mkv",
            "https://nas.local/dav/My Films %281%29/"
        ));
        assert!(on("https://nas.local/dav//films", "https://nas.local/dav/films/"));
        assert!(on("smb://NAS/Films/Season 1/a.mkv", "smb://nas/films/season%201/"));
        assert!(on("smb://nas/ÄRA/a.mkv", "smb://nas/%C3%A4ra/"));
        assert!(on("nfs://nas/volume1/a.mkv", "nfs://nas/"));
        assert!(!on("nfs://nas/volume1/a.mkv", "nfs://nas/Volume1/"));
        assert!(!on("smb://nas/films/a.mkv", "nfs://nas/films/"));
        assert!(!on("smb://nas:4450/films/a.mkv", "smb://nas/films/"));
    }
}
