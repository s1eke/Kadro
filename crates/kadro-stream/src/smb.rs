//! Shared folders: the SMB protocol, which Windows, macOS and every NAS speak.
//!
//! Versions 2 and 3 of it. The first one is left out on purpose: it neither
//! checks nor encrypts anything, and systems have had it switched off for years.

use std::{
    collections::{HashMap, hash_map::Entry as Entered},
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use futures_util::{FutureExt, StreamExt, future::BoxFuture, stream};
use smb2::{
    ClientConfig, DirectoryEntry, ErrorKind, FileAttributes, FileReader, SmbClient, Tree, client::Connection,
    types::status::NtStatus,
};
use tokio::sync::{Mutex, MutexGuard};
use url::Url;

use crate::{
    Access, Entry, Error, Login, Result,
    drive::{escape, host_of, milliseconds, names, server_address},
    pieces::{self, Flight},
    source::{FileInfo, Opened, RemoteFile},
};

/// Where servers listen.
pub(crate) const PORT: u16 = 445;
/// How long a server may take to pick up.
const CONNECTS_IN: Duration = Duration::from_secs(5);
/// How long it may take to answer. One that wakes its disks up first tells
/// that it is there meanwhile, and gets longer.
const ANSWERS_IN: Duration = Duration::from_secs(15);
/// After so long without an answer to anything, a film is asked for over a new
/// connection: the old one may be dead, as after a change of networks.
const SILENT: Duration = Duration::from_millis(1500);

/// A folder on an SMB server, and all below it. Without a share in its address
/// it is the whole server, and the shares are the folders at its top.
#[derive(Clone)]
pub struct Smb(Arc<Server>);

struct Server {
    root: Url,
    login: Option<Arc<Login>>,
    /// What folders are looked into with, and what films are opened with: a
    /// folder of thousands is not to hold up a film.
    folders: Mutex<Option<Line>>,
    films: Mutex<Option<Line>>,
    /// How many connections were made.
    made: AtomicU64,
}

/// A connection, with the shares that were opened on it.
struct Line {
    /// Which one it is.
    number: u64,
    client: SmbClient,
    shares: HashMap<String, Tree>,
}

impl Smb {
    /// `address` as the user typed it: `smb://nas/films` or `\\nas\films`.
    pub fn new(address: &str, access: Access) -> Result<Self> {
        let (root, login) = server_address("smb", address)?;
        Ok(Smb(Arc::new(Server {
            root,
            login: login.map(Arc::new).or(access.login),
            folders: Mutex::default(),
            films: Mutex::default(),
            made: AtomicU64::new(0),
        })))
    }

    /// The address without a login, to show and to keep.
    pub fn address(&self) -> &Url {
        &self.0.root
    }

    /// What is in the folder at `path`: the shares, at the top.
    pub async fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let names = names(path)?;
        let Some((share, folders)) = names.split_first() else {
            return self.shares().await;
        };
        let found = self.0.list(share, &folders.join("/")).await?;
        let above: String = names.iter().map(|name| format!("/{}", escape(name))).collect();
        let entries = found.into_iter().filter(|entry| {
            // Windows itself does not show that.
            let hidden = entry.attributes.0 & FileAttributes::HIDDEN != 0;
            !hidden && !matches!(entry.name.as_str(), "." | "..")
        });
        Ok(entries
            .map(|entry| Entry {
                path: path_of(&above, &entry.name, entry.is_directory),
                folder: entry.is_directory,
                size: (!entry.is_directory).then_some(entry.size),
                modified: entry.modified.to_system_time().and_then(milliseconds),
                name: entry.name,
            })
            .collect())
    }

    async fn shares(&self) -> Result<Vec<Entry>> {
        let mut turn = self.0.turn(&self.0.folders, None).await;
        let found = loop {
            match turn.line().await?.client.list_shares().await {
                Ok(found) => break found,
                Err(error) => turn.failed(error).map_err(|error| match error {
                    Error::Unauthorized | Error::Unreachable(_) | Error::Timeout => error,
                    // It keeps that to itself, or has no list. What is shared
                    // can be opened all the same.
                    error => {
                        log::debug!("no list of the shares: {error}");
                        Error::Unlisted
                    }
                })?,
            }
        };
        Ok(found
            .into_iter()
            .map(|share| Entry {
                path: path_of("", &share.name, true),
                name: share.name,
                folder: true,
                size: None,
                modified: None,
            })
            .collect())
    }

    /// The file at `path`, for playing.
    pub fn file(&self, path: &str) -> Result<SmbFile> {
        let names = names(path)?;
        let (Some(share), Some(name)) = (names.first(), names.get(1..).and_then(<[_]>::last)) else {
            // A share is no film, nor is the server.
            return Err(Error::NotFound);
        };
        Ok(SmbFile {
            server: self.0.clone(),
            share: share.clone(),
            path: names[1..].join("/"),
            name: name.clone(),
            film: Mutex::default(),
        })
    }
}

fn path_of(above: &str, name: &str, folder: bool) -> String {
    format!("{above}/{}{}", escape(name), if folder { "/" } else { "" })
}

impl Server {
    /// Takes one of the connections, if it is not the one with the number `not`,
    /// which is no good any more.
    async fn turn<'a>(&'a self, line: &'a Mutex<Option<Line>>, not: Option<u64>) -> Turn<'a> {
        let mut line = line.lock().await;
        if line.as_ref().is_some_and(|line| Some(line.number) == not) {
            *line = None;
        }
        Turn { server: self, kept: line.is_some(), line }
    }

    /// What is in a folder. Only the way there is taken by one after the other: what many ask goes over
    /// the same connection at the same time.
    async fn list(&self, share: &str, folder: &str) -> Result<Vec<DirectoryEntry>> {
        let mut dead = None;
        loop {
            let mut turn = self.turn(&self.folders, dead).await;
            let kept = turn.kept;
            let (number, tree, mut line) = loop {
                let line = turn.line().await?;
                match line.way_to(share).await {
                    Ok((tree, way)) => break (line.number, tree, way),
                    Err(error) => turn.failed(error)?,
                }
            };
            drop(turn);
            match tree.list_directory(&mut line, folder).await {
                Ok(found) => return Ok(found),
                // It is on another server, which the client knows how to find.
                Err(error) if error.kind() == ErrorKind::DfsReferral => {
                    return self.list_elsewhere(share, folder).await;
                }
                Err(error) if kept && dead.is_none() && is_lost(&error) => {
                    log::debug!("a connection was dead: {error}");
                    dead = Some(number);
                }
                Err(error) => return Err(self.told(error)),
            }
        }
    }

    async fn list_elsewhere(&self, share: &str, folder: &str) -> Result<Vec<DirectoryEntry>> {
        let mut turn = self.turn(&self.folders, None).await;
        loop {
            match turn.line().await?.list(share, folder).await {
                Ok(found) => return Ok(found),
                Err(error) => turn.failed(error)?,
            }
        }
    }

    async fn connect(&self) -> Result<Line> {
        let port = self.root.port().unwrap_or(PORT);
        let config = ClientConfig {
            addr: format!("{}:{port}", host_of(&self.root)),
            timeout: CONNECTS_IN,
            response_timeout: Some(ANSWERS_IN),
            // Films are.
            compression: false,
            ..ClientConfig::default()
        };
        let logins = match &self.login {
            Some(login) => {
                let (domain, user) = split_domain(login.user());
                vec![(domain, user, login.password())]
            }
            // Some servers take the one, some only the other.
            None => vec![("", "Guest", ""), ("", "", "")],
        };
        for (domain, user, password) in logins {
            let config = ClientConfig {
                username: user.into(),
                password: password.into(),
                domain: domain.into(),
                ..config.clone()
            };
            match SmbClient::connect(config).await {
                Ok(client) => {
                    let number = self.made.fetch_add(1, Ordering::Relaxed) + 1;
                    return Ok(Line { number, client, shares: HashMap::new() });
                }
                Err(error) => match (of(&error), &error) {
                    (Error::Unauthorized | Error::Forbidden, _) => {}
                    // It was reached, and hung up before the greeting or at it,
                    // or answered in another language.
                    (
                        _,
                        smb2::Error::SendFailed { .. }
                        | smb2::Error::Disconnected
                        | smb2::Error::InvalidData { .. },
                    ) => {
                        log::debug!("no SMB 2 there: {error}");
                        return Err(Error::Dialect);
                    }
                    (error, _) => return Err(error),
                },
            }
        }
        Err(Error::Unauthorized)
    }

    /// What an error comes to for the user.
    fn told(&self, error: smb2::Error) -> Error {
        match of(&error) {
            // It lets everybody in, but not that far.
            Error::Forbidden if self.login.is_none() => Error::Unauthorized,
            error => error,
        }
    }
}

/// A connection somebody has to themselves for the moment.
struct Turn<'a> {
    server: &'a Server,
    line: MutexGuard<'a, Option<Line>>,
    /// It is from before.
    kept: bool,
}

impl Turn<'_> {
    /// The connection, which is made where there is none.
    async fn line(&mut self) -> Result<&mut Line> {
        let line = match self.line.take() {
            Some(line) => line,
            None => self.server.connect().await?,
        };
        Ok(self.line.insert(line))
    }

    /// Something came to nothing on it. A server hangs up on who says nothing
    /// for long: when one that was kept turns out to be dead, it is worth
    /// another try on a new one.
    fn failed(&mut self, error: smb2::Error) -> Result<()> {
        if is_lost(&error) {
            *self.line = None;
            if std::mem::take(&mut self.kept) {
                log::debug!("a connection was dead: {error}");
                return Ok(());
            }
        }
        Err(self.server.told(error))
    }
}

impl Line {
    /// A share, and the connection to ask for what is in it. Others may ask over that as well.
    async fn way_to(&mut self, share: &str) -> smb2::Result<(Tree, Connection)> {
        let tree = Self::open(&mut self.client, &mut self.shares, share).await?.clone();
        let connection = self.client.connection_for(&tree)?;
        Ok((tree, connection))
    }

    async fn list(&mut self, share: &str, folder: &str) -> smb2::Result<Vec<DirectoryEntry>> {
        let tree = Self::open(&mut self.client, &mut self.shares, share).await?;
        self.client.list_directory(tree, folder).await
    }

    async fn film(&mut self, share: &str, path: &str) -> smb2::Result<FileReader> {
        let tree = Self::open(&mut self.client, &mut self.shares, share).await?;
        self.client.open_file_reader(tree, path).await
    }

    async fn open<'a>(
        client: &mut SmbClient,
        shares: &'a mut HashMap<String, Tree>,
        share: &str,
    ) -> smb2::Result<&'a mut Tree> {
        Ok(match shares.entry(share.to_owned()) {
            Entered::Occupied(tree) => tree.into_mut(),
            Entered::Vacant(place) => place.insert(client.connect_share(share).await?),
        })
    }
}

/// `HOME\me` and `HOME;me` as the domain and the user. `me@example.com` is a
/// name as a whole.
fn split_domain(user: &str) -> (&str, &str) {
    user.split_once(['\\', ';']).unwrap_or(("", user))
}

fn of(error: &smb2::Error) -> Error {
    match error.kind() {
        ErrorKind::AuthRequired | ErrorKind::GuestSessionRefused | ErrorKind::SigningRequired => {
            Error::Unauthorized
        }
        ErrorKind::AccessDenied => Error::Forbidden,
        ErrorKind::NotFound | ErrorKind::InvalidName | ErrorKind::NotADirectory | ErrorKind::IsADirectory => {
            Error::NotFound
        }
        ErrorKind::SharingViolation => Error::Busy,
        ErrorKind::TimedOut => Error::Timeout,
        ErrorKind::ConnectionLost
        | ErrorKind::SessionExpired
        | ErrorKind::HostLookupFailed
        | ErrorKind::DfsTargetUnreachable => Error::Unreachable(error.to_string()),
        _ => Error::Protocol(error.to_string()),
    }
}

/// Whether a connection is of no use any more.
fn is_lost(error: &smb2::Error) -> bool {
    let ended =
        [NtStatus::NETWORK_NAME_DELETED, NtStatus::USER_SESSION_DELETED, NtStatus::NETWORK_SESSION_EXPIRED];
    matches!(error.kind(), ErrorKind::ConnectionLost | ErrorKind::SessionExpired | ErrorKind::TimedOut)
        || error.status().is_some_and(|status| ended.contains(&status))
}

/// A file in a share.
pub struct SmbFile {
    server: Arc<Server>,
    share: String,
    /// Where it is in there.
    path: String,
    name: String,
    /// As it was opened last. All requests read it.
    film: Mutex<Option<Arc<Film>>>,
}

/// An open file.
struct Film {
    /// The number of its connection.
    line: u64,
    file: FileReader,
    flight: Arc<Flight>,
    /// Since when the server has had something to answer, and did not.
    asked: std::sync::Mutex<Option<Instant>>,
    /// Its connection ended, or the server closed it.
    ended: AtomicBool,
}

impl Film {
    fn is_good(&self) -> bool {
        let waits = self.asked.lock().unwrap().map(|asked| asked.elapsed());
        !self.has_ended() && waits.is_none_or(|waits| waits < SILENT)
    }

    fn has_ended(&self) -> bool {
        self.ended.load(Ordering::Relaxed)
    }

    /// Reads a piece. That goes on when nobody waits for it any more: the answer
    /// comes all the same, and shows that the server is there.
    async fn read(self: Arc<Self>, range: Range<u64>) -> smb2::Result<Vec<u8>> {
        self.asked.lock().unwrap().get_or_insert_with(Instant::now);
        let read = tokio::spawn(async move {
            let read = self.file.read_at(range.start, range.end - range.start).await;
            *self.asked.lock().unwrap() = None;
            if let Err(error) = &read
                && (is_lost(error) || error.status() == Some(NtStatus::FILE_CLOSED))
            {
                self.ended.store(true, Ordering::Relaxed);
            }
            read
        });
        read.await.unwrap_or(Err(smb2::Error::Disconnected))
    }
}

impl SmbFile {
    /// The open file, and whether it was opened just now. It is, if it was not
    /// yet, or if it is no good any more.
    async fn film(&self) -> Result<(Arc<Film>, bool)> {
        let mut film = self.film.lock().await;
        if let Some(film) = film.as_ref().filter(|film| film.is_good()) {
            return Ok((film.clone(), false));
        }
        // Whoever reads it still may go on: the server may only be slow.
        let not = film.take().map(|film| film.line);
        let mut turn = self.server.turn(&self.server.films, not).await;
        let opened = loop {
            let line = turn.line().await?;
            let number = line.number;
            match line.film(&self.share, &self.path).await {
                Ok(file) => {
                    break Film {
                        line: number,
                        file,
                        flight: Arc::default(),
                        asked: Default::default(),
                        ended: AtomicBool::new(false),
                    };
                }
                Err(error) => turn.failed(error)?,
            }
        };
        Ok((film.insert(Arc::new(opened)).clone(), true))
    }
}

impl RemoteFile for SmbFile {
    fn open(&self, range: Range<u64>) -> BoxFuture<'_, Result<Opened>> {
        Box::pin(async move {
            loop {
                let (film, opened) = self.film().await?;
                let size = film.file.size();
                let file = film.file.info();
                if file.is_directory {
                    return Err(Error::NotFound);
                }
                let info = FileInfo {
                    size: Some(size),
                    ranges: true,
                    content_type: None,
                    tag: Some(format!("{:x}", file.modified.0)),
                    name: Some(self.name.clone()),
                };
                let read = {
                    let (film, server) = (film.clone(), self.server.clone());
                    move |range| {
                        let (film, server) = (film.clone(), server.clone());
                        let read = async move { film.read(range).await.map_err(|error| server.told(error)) };
                        read.map(|read| read.map(Into::into)).boxed()
                    }
                };
                let range = range.start..range.end.min(size);
                let start = range.start;
                let mut body = pieces::body(range, film.flight.clone(), read);
                match body.next().await {
                    // It may have died of old age.
                    Some(Err(error)) if !opened && film.has_ended() => {
                        log::debug!("a film has to be opened anew: {error}");
                    }
                    Some(Err(error)) => return Err(error),
                    first => {
                        let first = stream::iter(first);
                        return Ok(Opened { info, start, body: first.chain(body).boxed() });
                    }
                }
            }
        })
    }

    fn key(&self) -> String {
        let root = &self.server.root;
        let port = root.port().unwrap_or(PORT);
        format!("smb:{}:{port}/{}/{}", host_of(root), self.share, self.path)
    }
}
