//! Shared folders as Unix has them: NFS, version 3 (RFC 1813).
//!
//! A server tells which of its folders it shares, and each has to be mounted:
//! that gives a handle for it, and so do all looks further down. There is no
//! opening and closing, and handles outlive connections.

mod rpc;

use std::{
    collections::HashMap,
    ops::Range,
    sync::Arc,
    time::{Duration, SystemTime},
};

use bytes::{Bytes, BytesMut};
use futures_util::{FutureExt, StreamExt, future::BoxFuture, stream};
use percent_encoding::percent_decode_str;
use tokio::{
    sync::{Mutex, OnceCell},
    time::timeout,
};
use url::Url;

use self::rpc::{Answer, Args, Caller, Identity, Program};
use crate::{
    Access, Entry, Error, Result,
    drive::{escape_bytes, host_of, milliseconds, names, server_address},
    pieces::{self, Flight},
    source::{FileInfo, Opened, RemoteFile},
};

const NFS: Program = (100_003, 3);
const MOUNT: Program = (100_005, 3);
/// Who knows where the others listen, and where it does itself.
const PORTS: Program = (100_000, 2);
const PORTS_AT: u16 = 111;
pub(crate) const PORT: u16 = 2049;

/// Who calls where the system numbers its users for itself alone: nobody.
const NOBODY: u32 = 65534;
/// How long a server may take to tell that it is one.
const GREETS_IN: Duration = Duration::from_secs(5);
/// How many bytes of a listing to ask for at once: of names, and in all.
const NAMES: u32 = 32 * 1024;
const LISTING: u32 = 128 * 1024;
/// How many links lead on from one to the next, at the most.
const LINKS: usize = 8;
/// How many things in a folder are looked at together.
const TOGETHER: usize = 16;
/// After so long without an answer to anything, a film is asked for over a new
/// connection: the old one may be dead, as after a change of networks.
const SILENT: Duration = Duration::from_millis(1500);

/// A name on the server. Those are bytes to it, whatever they are meant to say.
type Name = Vec<u8>;
/// What a server calls a file or folder by.
type Handle = Bytes;

/// A folder on an NFS server, and all below it.
#[derive(Clone)]
pub struct Nfs(Arc<Server>);

struct Server {
    root: Url,
    identity: Identity,
    line: Mutex<Option<Arc<Line>>>,
}

/// A connection, and what was learned over it.
struct Line {
    host: String,
    identity: Identity,
    nfs: Caller,
    /// Where to mount.
    mount: u16,
    /// The folders it shares, if it tells.
    exports: OnceCell<Option<Vec<Vec<Name>>>>,
    /// Handles of folders, by their way from the top.
    folders: std::sync::Mutex<HashMap<Vec<Name>, Handle>>,
    /// How much of a file it gives at once.
    most: OnceCell<u32>,
}

#[derive(Clone, Debug)]
struct Node {
    handle: Handle,
    kind: Kind,
    size: u64,
    /// Seconds and nanoseconds since 1970.
    modified: (u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    File,
    Folder,
    Link,
    Other,
}

impl Nfs {
    /// `address` as the user typed it: `nfs://nas/volume1/films`. The login may
    /// tell the number of a user and a group on the server, `1000:100`.
    pub fn new(address: &str, access: Access) -> Result<Self> {
        let (root, login) = server_address("nfs", address)?;
        let login = login.map(Arc::new).or(access.login);
        let identity = match login {
            Some(login) => {
                let (user, group) = login.user().split_once(':').unwrap_or((login.user(), login.password()));
                let user = user.trim().parse();
                let user = user.map_err(|_| Error::Address("a user is a number for NFS".into()))?;
                Identity { user, group: group.trim().parse().unwrap_or(user) }
            }
            None => own_identity(),
        };
        Ok(Nfs(Arc::new(Server { root, identity, line: Mutex::default() })))
    }

    /// The address without a login, to show and to keep.
    pub fn address(&self) -> &Url {
        &self.0.root
    }

    /// What is in the folder at `path`: at the top, the folders it shares.
    pub async fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let names = raw(path)?;
        let mut turn = Turn::new(&self.0);
        loop {
            let line = turn.line().await?;
            match line.list(&names).await {
                Ok(entries) => return Ok(entries),
                Err(error) => turn.failed(&line, error).await?,
            }
        }
    }

    /// The file at `path`, for playing.
    pub fn file(&self, path: &str) -> Result<NfsFile> {
        let names = raw(path)?;
        let name = names.last().ok_or(Error::NotFound)?;
        let name = String::from_utf8_lossy(name).into_owned();
        Ok(NfsFile { server: self.0.clone(), names, name, found: Mutex::default(), flight: Arc::default() })
    }
}

/// The user's own numbers, which a server at home may know.
fn own_identity() -> Identity {
    #[cfg(all(unix, not(any(target_os = "android", target_os = "ios"))))]
    {
        use std::os::unix::fs::MetadataExt;
        let home = std::env::var_os("HOME").and_then(|home| std::fs::metadata(home).ok());
        if let Some(home) = home {
            return Identity { user: home.uid(), group: home.gid() };
        }
    }
    Identity { user: NOBODY, group: NOBODY }
}

/// The names a path is made of, as the server has them.
fn raw(path: &str) -> Result<Vec<Name>> {
    names(path)?;
    let names = path.split('/').filter(|part| !part.is_empty());
    Ok(names.map(|part| percent_decode_str(part).collect()).collect())
}

/// The way of some names, as in [`Entry::path`].
fn path_of(names: &[Name]) -> String {
    names.iter().map(|name| format!("/{}", escape_bytes(name))).collect()
}

/// Goes after something on the server. What was kept from before may turn out to
/// be dead, a connection as well as a handle, and gets another chance.
struct Turn<'a> {
    server: &'a Server,
    kept: bool,
}

impl<'a> Turn<'a> {
    fn new(server: &'a Server) -> Self {
        Turn { server, kept: false }
    }

    async fn line(&mut self) -> Result<Arc<Line>> {
        let (line, kept) = self.server.line(None).await?;
        self.kept = kept;
        Ok(line)
    }

    async fn failed(&mut self, line: &Arc<Line>, error: Error) -> Result<()> {
        if !line.nfs.has_ended() && !matches!(error, Error::Changed | Error::Timeout) {
            return Err(error);
        }
        self.server.drop_line(line).await;
        if self.kept {
            log::debug!("a connection was dead: {error}");
            return Ok(());
        }
        // Its handles are gone, and so is what they were for.
        Err(if error == Error::Changed { Error::NotFound } else { error })
    }
}

impl Server {
    /// The connection, and whether it is from before. It is made anew where the
    /// one there is has ended, or is `not` any good.
    async fn line(&self, not: Option<&Arc<Line>>) -> Result<(Arc<Line>, bool)> {
        let mut line = self.line.lock().await;
        let good = |line: &&Arc<Line>| !line.nfs.has_ended() && not.is_none_or(|not| !Arc::ptr_eq(line, not));
        if let Some(line) = line.as_ref().filter(good) {
            return Ok((line.clone(), true));
        }
        let made = Line::connect(&self.root, self.identity).await?;
        Ok((line.insert(Arc::new(made)).clone(), false))
    }

    async fn drop_line(&self, line: &Arc<Line>) {
        let mut own = self.line.lock().await;
        if own.as_ref().is_some_and(|own| Arc::ptr_eq(own, line)) {
            *own = None;
        }
    }
}

impl Line {
    async fn connect(root: &Url, identity: Identity) -> Result<Self> {
        let host = host_of(root);
        let ports = async || {
            let knows = Caller::connect(&host, PORTS_AT, identity).await?;
            Ok::<_, Error>((port_of(&knows, NFS).await?, port_of(&knows, MOUNT).await?))
        };
        let (nfs, mount) = match root.port() {
            // As one that is reached through a tunnel, and does it all there.
            Some(port) => {
                let nfs = Caller::connect(&host, port, identity).await?;
                match timeout(GREETS_IN, nfs.call(MOUNT, 0, Args::default())).await {
                    Ok(Ok(_)) => (nfs, port),
                    Ok(Err(Error::Dialect)) => (nfs, ports().await?.1),
                    // It hangs up on that, or says nothing: something else.
                    Ok(Err(Error::Unreachable(_))) | Err(_) => return Err(Error::Dialect),
                    Ok(Err(error)) => return Err(error),
                }
            }
            None => match tokio::join!(ports(), Caller::connect(&host, PORT, identity)) {
                (Ok((PORT, mount)), Ok(nfs)) => (nfs, mount),
                (Ok((nfs, mount)), _) => (Caller::connect(&host, nfs, identity).await?, mount),
                // Nobody tells where the others are.
                (Err(Error::Unreachable(_)), nfs) => (nfs?, PORT),
                (Err(error), _) => return Err(error),
            },
        };
        let (exports, folders, most) = Default::default();
        Ok(Line { host, identity, nfs, mount, exports, folders, most })
    }

    /// Asks the program that shares folders. It is seldom needed.
    async fn mounts(&self, procedure: u32, args: Args) -> Result<Answer> {
        let mounts = Caller::connect(&self.host, self.mount, self.identity).await?;
        mounts.call(MOUNT, procedure, args).await
    }

    /// The folders it shares, if it tells.
    async fn exports(&self) -> Result<Option<&Vec<Vec<Name>>>> {
        let asks = async || match self.mounts(5, Args::default()).await.and_then(exports) {
            Ok(exports) => Ok(Some(exports)),
            Err(error) if error.is_transient() && !matches!(error, Error::Protocol(_)) => Err(error),
            // There is nothing to mount with, as on one that only knows NFS 4.
            Err(Error::Dialect) if self.mounts(0, Args::default()).await.is_err() => Err(Error::Dialect),
            Err(error) => {
                log::debug!("no list of what is shared: {error}");
                Ok(None)
            }
        };
        Ok(self.exports.get_or_try_init(asks).await?.as_ref())
    }

    async fn mount(&self, folder: &[Name]) -> Result<Handle> {
        let mut path = folder.iter().flat_map(|name| [b"/", &name[..]].concat()).collect::<Vec<u8>>();
        if path.is_empty() {
            path.push(b'/');
        }
        let mut answer = self.mounts(1, Args::default().bytes(&path)).await?;
        match answer.u32()? {
            0 => answer.bytes(),
            1 | 13 => Err(Error::Export),
            2 | 20 | 63 => Err(Error::NotFound),
            status => Err(Error::Protocol(format!("a folder cannot be mounted: {status}"))),
        }
    }

    /// The deepest folder on the way that there is a handle for, or that can be
    /// mounted: how far down it is, and the handle.
    async fn start(&self, names: &[Name]) -> Result<(usize, Handle)> {
        let shared = |exports: &Vec<Vec<Name>>| {
            let above = exports.iter().filter(|export| names.starts_with(export));
            above.map(Vec::len).max()
        };
        let exports = self.exports().await?;
        // One that is shared by itself is not what the one above has there.
        let least = exports.and_then(shared).unwrap_or(0);
        for deep in (least..=names.len()).rev() {
            let known = self.folders.lock().unwrap().get(&names[..deep]).cloned();
            if let Some(handle) = known {
                return Ok((deep, handle));
            }
        }
        // Without a list, or for one that leaves it out, there is only trying.
        let deepest = if exports.and_then(shared).is_some() { least } else { names.len() };
        let mut error = Error::NotFound;
        for deep in (least..=deepest).rev() {
            match self.mount(&names[..deep]).await {
                Ok(handle) => {
                    self.keep(&names[..deep], &handle);
                    return Ok((deep, handle));
                }
                Err(Error::NotFound) => {}
                Err(refused @ Error::Export) => error = refused,
                Err(error) => return Err(error),
            }
        }
        Err(error)
    }

    fn keep(&self, folder: &[Name], handle: &Handle) {
        let mut folders = self.folders.lock().unwrap();
        // Nobody looks into so many at once.
        if folders.len() > 1000 {
            folders.clear();
        }
        folders.insert(folder.to_vec(), handle.clone());
    }

    async fn call(&self, procedure: u32, args: Args) -> Result<Answer> {
        let mut answer = self.nfs.call(NFS, procedure, args).await?;
        match answer.u32()? {
            0 => Ok(answer),
            status => Err(of_status(status)),
        }
    }

    async fn attributes(&self, handle: &Handle) -> Result<Node> {
        let mut answer = self.call(1, Args::default().bytes(handle)).await?;
        node(&mut answer, handle.clone())
    }

    async fn look_up(&self, folder: &Handle, name: &[u8]) -> Result<Node> {
        let mut answer = self.call(3, Args::default().bytes(folder).bytes(name)).await?;
        let handle = answer.bytes()?;
        match answer.yes()? {
            true => node(&mut answer, handle),
            false => self.attributes(&handle).await,
        }
    }

    /// Finds what is at the end of a way, and of all links on it.
    async fn find(&self, names: &[Name]) -> Result<Node> {
        let mut names = names.to_vec();
        'links: for _ in 0..=LINKS {
            let (mut deep, mut handle) = self.start(&names).await?;
            let mut node = None;
            while deep < names.len() {
                let next = self.look_up(&handle, &names[deep]).await?;
                if next.kind == Kind::Link {
                    let to = self.call(5, Args::default().bytes(&next.handle)).await;
                    names = followed(&names, deep, &link(to?)?);
                    continue 'links;
                }
                deep += 1;
                handle = next.handle.clone();
                if next.kind == Kind::Folder {
                    self.keep(&names[..deep], &handle);
                }
                node = Some(next);
            }
            return match node {
                Some(node) => Ok(node),
                None => self.attributes(&handle).await,
            };
        }
        Err(Error::NotFound)
    }

    async fn list(&self, names: &[Name]) -> Result<Vec<Entry>> {
        let exports = self.exports().await?;
        let within = exports.is_some_and(|exports| exports.iter().any(|export| names.starts_with(export)));
        if !within {
            // Above what is shared there are only the ways to that.
            let exports = exports.map_or(&[][..], Vec::as_slice);
            let below: Vec<_> = exports.iter().filter(|export| export.starts_with(names)).collect();
            if !below.is_empty() {
                return Ok(shares(&below, names.len()));
            }
            if names.is_empty() {
                return Err(Error::Unlisted);
            }
        }
        let folder = self.find(names).await?;
        if folder.kind != Kind::Folder {
            return Err(Error::NotFound);
        }
        let found = self.read_folder(&folder.handle).await?;
        let above = path_of(names);
        let looks = found.into_iter().map(|(name, node)| {
            let (above, folder) = (&above, &folder.handle);
            async move {
                let node = match node {
                    Some(node) => Ok(node),
                    None => self.look_up(folder, &name).await,
                };
                let node = match node {
                    Ok(node) if node.kind == Kind::Link => {
                        let way = [names, std::slice::from_ref(&name)].concat();
                        self.find(&way).await
                    }
                    node => node,
                };
                match node {
                    Ok(node) => Ok(entry(above, &name, &node)),
                    // A link that leads nowhere, or what is gone by now.
                    Err(Error::NotFound | Error::Forbidden | Error::Export) => Ok(None),
                    Err(error) => Err(error),
                }
            }
        });
        let mut entries = Vec::new();
        let mut looks = stream::iter(looks).buffered(TOGETHER);
        while let Some(entry) = looks.next().await {
            entries.extend(entry?);
        }
        Ok(entries)
    }

    /// The names in a folder, with what they are for, as far as that is told.
    async fn read_folder(&self, folder: &Handle) -> Result<Vec<(Name, Option<Node>)>> {
        // Some servers only know the plain listing.
        match self.read_listing(folder, true).await {
            Err(Error::Dialect) => self.read_listing(folder, false).await,
            listing => listing,
        }
    }

    async fn read_listing(&self, folder: &Handle, full: bool) -> Result<Vec<(Name, Option<Node>)>> {
        let mut found = Vec::new();
        let (mut cookie, mut verifier) = (0, 0);
        loop {
            let args = Args::default().bytes(folder).u64(cookie).u64(verifier);
            let mut answer = match full {
                true => self.call(17, args.u32(NAMES).u32(LISTING)).await?,
                false => self.call(16, args.u32(NAMES)).await?,
            };
            skip_attributes(&mut answer)?;
            verifier = answer.u64()?;
            let before = found.len();
            while answer.yes()? {
                answer.skip(8)?;
                let name = answer.bytes()?.to_vec();
                cookie = answer.u64()?;
                let mut told = None;
                if full {
                    let attributes = answer.yes()?.then(|| node(&mut answer, Handle::new())).transpose()?;
                    let handle = answer.yes()?.then(|| answer.bytes()).transpose()?;
                    told = attributes.zip(handle).map(|(node, handle)| Node { handle, ..node });
                }
                if name != b"." && name != b".." {
                    found.push((name, told));
                }
            }
            let end = answer.yes()?;
            if end || found.len() == before {
                return Ok(found);
            }
        }
    }

    /// How much of a file it gives at once.
    async fn most(&self, file: &Handle) -> Result<u32> {
        let asks = async || {
            let mut answer = self.call(19, Args::default().bytes(file)).await?;
            skip_attributes(&mut answer)?;
            Ok::<_, Error>(answer.u32()?.max(4096))
        };
        match self.most.get_or_try_init(asks).await {
            Ok(most) => Ok(*most),
            // What every server takes.
            Err(error) if !error.is_transient() => Ok(32 * 1024),
            Err(error) => Err(error),
        }
    }

    /// Reads what is in `range`, or less at the end of the file.
    async fn read(&self, file: &Handle, range: Range<u64>) -> Result<Bytes> {
        let most = u64::from(self.most(file).await?);
        let len = range.end - range.start;
        let mut data = BytesMut::new();
        while (data.len() as u64) < len {
            let at = range.start + data.len() as u64;
            let count = (range.end - at).min(most) as u32;
            let mut answer = self.call(6, Args::default().bytes(file).u64(at).u32(count)).await?;
            skip_attributes(&mut answer)?;
            answer.skip(4)?;
            let end = answer.yes()?;
            let part = answer.bytes()?;
            if part.len() as u64 == len {
                return Ok(part);
            }
            data.extend_from_slice(&part);
            if end || part.is_empty() {
                break;
            }
        }
        Ok(data.freeze())
    }
}

async fn port_of(knows: &Caller, (program, version): Program) -> Result<u16> {
    const TCP: u32 = 6;
    const TELL_PORT: u32 = 3;
    let args = Args::default().u32(program).u32(version).u32(TCP).u32(0);
    match u16::try_from(knows.call(PORTS, TELL_PORT, args).await?.u32()?) {
        // It is not there, or only in another version.
        Err(_) | Ok(0) => Err(Error::Dialect),
        Ok(port) => Ok(port),
    }
}

fn exports(mut answer: Answer) -> Result<Vec<Vec<Name>>> {
    let mut exports = Vec::new();
    while answer.yes()? {
        let folder = answer.bytes()?;
        let names = folder.split(|byte| *byte == b'/').filter(|name| !name.is_empty());
        exports.push(names.map(<[_]>::to_vec).collect());
        // Whom it is for, it finds out when somebody comes.
        while answer.yes()? {
            answer.bytes()?;
        }
    }
    Ok(exports)
}

/// Folders that are shared, as they show `deep` down on the way to them. Each
/// goes by its own name, or by all of the way where two have the same.
fn shares(exports: &[&Vec<Name>], deep: usize) -> Vec<Entry> {
    let text = |names: &[Name]| String::from_utf8_lossy(&names.join(&b'/')).into_owned();
    let mut entries: Vec<_> = exports
        .iter()
        .map(|export| {
            let same = exports.iter().filter(|other| other.last() == export.last()).count();
            let from = if same > 1 { deep } else { export.len() - 1 };
            Entry {
                name: text(&export[from..]),
                path: format!("{}/", path_of(export)),
                folder: true,
                size: None,
                modified: None,
            }
        })
        .collect();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    entries.dedup();
    entries
}

fn entry(above: &str, name: &Name, node: &Node) -> Option<Entry> {
    let folder = match node.kind {
        Kind::File => false,
        Kind::Folder => true,
        Kind::Link | Kind::Other => return None,
    };
    let modified = SystemTime::UNIX_EPOCH + Duration::new(node.modified.0.into(), node.modified.1);
    Some(Entry {
        name: String::from_utf8_lossy(name).into_owned(),
        path: format!("{above}/{}{}", escape_bytes(name), if folder { "/" } else { "" }),
        folder,
        size: (!folder).then_some(node.size),
        modified: milliseconds(modified),
    })
}

/// Reads the attributes of a file, which are at the front of the answer.
fn node(answer: &mut Answer, handle: Handle) -> Result<Node> {
    let kind = match answer.u32()? {
        1 => Kind::File,
        2 => Kind::Folder,
        5 => Kind::Link,
        _ => Kind::Other,
    };
    // Rights, links, user and group.
    answer.skip(16)?;
    let size = answer.u64()?;
    // What it takes up, devices, and when it was last read.
    answer.skip(8 + 8 + 8 + 8 + 8)?;
    let modified = (answer.u32()?, answer.u32()?);
    answer.skip(8)?;
    // Garbage in it would be no time.
    Ok(Node { handle, kind, size, modified: (modified.0, modified.1.min(999_999_999)) })
}

fn skip_attributes(answer: &mut Answer) -> Result<()> {
    if answer.yes()? {
        answer.skip(84)?;
    }
    Ok(())
}

fn link(mut answer: Answer) -> Result<Name> {
    skip_attributes(&mut answer)?;
    Ok(answer.bytes()?.to_vec())
}

/// The way that `names` stand for, as the one `deep` down is a link `to`
/// somewhere. What is before it is no link.
fn followed(names: &[Name], deep: usize, to: &[u8]) -> Vec<Name> {
    let mut way = if to.starts_with(b"/") { Vec::new() } else { names[..deep].to_vec() };
    for name in to.split(|byte| *byte == b'/') {
        match name {
            b"" | b"." => {}
            b".." => _ = way.pop(),
            name => way.push(name.to_vec()),
        }
    }
    way.extend_from_slice(&names[deep + 1..]);
    way
}

fn of_status(status: u32) -> Error {
    match status {
        // To this user, and to somebody who calls from here.
        13 => Error::Forbidden,
        1 => Error::Export,
        2 | 6 | 19 | 20 | 21 | 63 => Error::NotFound,
        // The handle is no good any more.
        70 | 10001 => Error::Changed,
        10004 => Error::Dialect,
        // It has to fetch the file from somewhere first.
        10008 => Error::Busy,
        status => Error::Protocol(format!("NFS status {status}")),
    }
}

/// A file in a shared folder.
pub struct NfsFile {
    server: Arc<Server>,
    names: Vec<Name>,
    name: String,
    /// What was found there, and the connection it is read over.
    found: Mutex<Option<(Arc<Line>, Node)>>,
    flight: Arc<Flight>,
}

/// How much of what a film is read with is from before, and may be dead.
#[derive(Clone, Copy, PartialEq)]
enum Kept {
    Nothing,
    Handle,
    All,
}

impl NfsFile {
    /// Finds the file, or a new connection for it.
    async fn found(&self) -> Result<(Arc<Line>, Node, Kept)> {
        let mut found = self.found.lock().await;
        if let Some((line, node)) = &mut *found {
            if line.nfs.is_good(SILENT) {
                return Ok((line.clone(), node.clone(), Kept::All));
            }
            *line = self.server.line(Some(line)).await?.0;
            return Ok((line.clone(), node.clone(), Kept::Handle));
        }
        let mut turn = Turn::new(&self.server);
        loop {
            let line = turn.line().await?;
            match line.find(&self.names).await {
                Ok(node) if node.kind == Kind::File => {
                    *found = Some((line.clone(), node.clone()));
                    return Ok((line, node, Kept::Nothing));
                }
                Ok(_) => return Err(Error::NotFound),
                Err(error) => turn.failed(&line, error).await?,
            }
        }
    }
}

impl RemoteFile for NfsFile {
    fn open(&self, range: Range<u64>) -> BoxFuture<'_, Result<Opened>> {
        Box::pin(async move {
            loop {
                let (line, node, kept) = self.found().await?;
                let info = FileInfo {
                    size: Some(node.size),
                    ranges: true,
                    content_type: None,
                    tag: Some(format!("{:x}.{:x}", node.modified.0, node.modified.1)),
                    name: Some(self.name.clone()),
                };
                let read = {
                    let (line, handle) = (line.clone(), node.handle.clone());
                    move |range| {
                        let (line, handle) = (line.clone(), handle.clone());
                        async move { line.read(&handle, range).await }.boxed()
                    }
                };
                let range = range.start..range.end.min(node.size);
                let start = range.start;
                let mut body = pieces::body(range, self.flight.clone(), read);
                match body.next().await {
                    // The file was replaced, or the server gives its handles anew.
                    Some(Err(Error::Changed)) if kept != Kept::Nothing => {
                        log::debug!("a film has to be found anew");
                        *self.found.lock().await = None;
                    }
                    // The server hung up while nothing was asked for.
                    Some(Err(error)) if kept == Kept::All && line.nfs.has_ended() => {
                        log::debug!("a connection was dead: {error}");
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
        format!("nfs:{}:{port}{}", host_of(root), path_of(&self.names))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn way(path: &str) -> Vec<Name> {
        raw(path).unwrap()
    }

    #[test]
    fn follows_links() {
        let at = way("/srv/films/new/a.mkv");
        assert_eq!(followed(&at, 2, b"../old/"), way("/srv/old/a.mkv"));
        assert_eq!(followed(&at, 2, b"/volume1/./films"), way("/volume1/films/a.mkv"));
        assert_eq!(followed(&at, 3, b"b.mkv"), way("/srv/films/new/b.mkv"));
        assert_eq!(followed(&at, 3, b"../../../../../x"), way("/x"));
    }

    #[test]
    fn names_shared_folders_so_that_they_differ() {
        let exports = [way("/volume1/video"), way("/volume2/video"), way("/volume1/music")];
        let shown = shares(&exports.iter().collect::<Vec<_>>(), 0);
        let shown: Vec<_> = shown.iter().map(|entry| (entry.name.as_str(), entry.path.as_str())).collect();
        assert_eq!(
            shown,
            [
                ("music", "/volume1/music/"),
                ("volume1/video", "/volume1/video/"),
                ("volume2/video", "/volume2/video/"),
            ]
        );
    }

    #[test]
    fn keeps_names_that_are_no_text() {
        // As a volume from before Unicode has them.
        let name = b"\xb5\xe7\xd3\xb0.mkv".to_vec();
        assert_eq!(way(&path_of(&[b"films".to_vec(), name.clone()])), [b"films".to_vec(), name]);
        assert!(raw("/films/%2e%2e/x").is_err());
    }

    #[test]
    fn knows_who_calls() {
        let who = |address: &str, access| Nfs::new(address, access).map(|nfs| nfs.0.identity);
        let numbers = Identity { user: 1026, group: 100 };
        assert_eq!(who("nfs://1026:100@nas/films", Access::default()), Ok(numbers));
        assert_eq!(who("nfs://nas/films", Access::with_login("1026:100", "")), Ok(numbers));
        assert_eq!(who("nfs://nas/", Access::with_login("5", "")), Ok(Identity { user: 5, group: 5 }));
        assert!(who("nfs://nas/", Access::with_login("me", "")).is_err());
        assert_eq!(who("nfs://nas/", Access::default()), Ok(own_identity()));
    }
}
