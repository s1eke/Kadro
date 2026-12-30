//! A server with folders to look into, whatever it speaks.

use std::{sync::Arc, time::SystemTime};

use bytes::Bytes;
use futures_util::StreamExt;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, percent_encode};
use url::Url;

use crate::{
    Access, Dav, Error, Http, Login, Nfs, Result, Smb, http::split_login, nfs, smb, source::RemoteFile,
};

/// A folder on a server, and all below it.
#[derive(Clone)]
pub enum Drive {
    Dav(Dav),
    Smb(Smb),
    Nfs(Nfs),
}

/// A file or folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// Where it is on the server, for [`Drive::list`] and [`Drive::file`]:
    /// from the top of the server on, with what a URL does not take escaped.
    /// That of a folder ends in a slash.
    pub path: String,
    pub folder: bool,
    pub size: Option<u64>,
    /// Milliseconds since 1970.
    pub modified: Option<u64>,
}

impl Drive {
    /// `address` as the user typed it. What says nothing of how to talk to the
    /// server is taken for WebDAV.
    pub fn new(http: Http, address: &str, access: Access) -> Result<Self> {
        match scheme_of(address).as_deref() {
            Some("smb") => Smb::new(address, access).map(Drive::Smb),
            Some("nfs") => Nfs::new(address, access).map(Drive::Nfs),
            _ => Dav::new(http, address, access).map(Drive::Dav),
        }
    }

    /// The address without a login, to show and to keep.
    pub fn address(&self) -> &Url {
        match self {
            Drive::Dav(dav) => dav.address(),
            Drive::Smb(smb) => smb.address(),
            Drive::Nfs(nfs) => nfs.address(),
        }
    }

    /// Where the listing starts.
    pub fn root(&self) -> &str {
        self.address().path()
    }

    /// What is in the folder at `path`, as the server orders it.
    pub async fn list(&self, path: &str) -> Result<Vec<Entry>> {
        match self {
            Drive::Dav(dav) => dav.list(path).await,
            Drive::Smb(smb) => smb.list(path).await,
            Drive::Nfs(nfs) => nfs.list(path).await,
        }
    }

    /// The file at `path`, for playing.
    pub fn file(&self, path: &str) -> Result<Arc<dyn RemoteFile>> {
        Ok(match self {
            Drive::Dav(dav) => Arc::new(dav.file(path)?),
            Drive::Smb(smb) => Arc::new(smb.file(path)?),
            Drive::Nfs(nfs) => Arc::new(nfs.file(path)?),
        })
    }

    /// Reads a whole small file, a subtitle.
    pub async fn read(&self, path: &str, most: usize) -> Result<Vec<u8>> {
        match self {
            Drive::Dav(dav) => dav.read(path, most).await,
            Drive::Smb(smb) => read(&smb.file(path)?, most).await,
            Drive::Nfs(nfs) => read(&nfs.file(path)?, most).await,
        }
    }
}

/// Reads all of a file that has at most `most` bytes.
pub(crate) async fn read(file: &impl RemoteFile, most: usize) -> Result<Vec<u8>> {
    let mut opened = file.open(0..u64::MAX).await?;
    let mut data = Vec::new();
    while let Some(part) = opened.body.next().await {
        let part: Bytes = part?;
        data.extend_from_slice(&part);
        if data.len() > most {
            return Err(Error::Protocol(format!("more than {most} bytes")));
        }
    }
    Ok(data)
}

/// The protocol an address names, under the name Kadro has for it.
pub(crate) fn scheme_of(address: &str) -> Option<String> {
    let address = address.trim();
    // As Windows writes them: \\nas\films.
    if address.starts_with(r"\\") {
        return Some("smb".into());
    }
    let scheme = address.split_once("://")?.0.to_ascii_lowercase();
    Some(match scheme.as_str() {
        "cifs" => "smb".into(),
        _ => scheme,
    })
}

/// An address on a file server, always written the same way. What would begin a
/// query on a web server belongs to a name there.
pub(crate) fn parse(scheme: &str, address: &str) -> Result<Url> {
    let wrong = |why: &dyn std::fmt::Display| Error::Address(why.to_string());
    let address = address.trim();
    let rest = match address.split_once("://") {
        Some((_, rest)) => rest.to_owned(),
        None => address.trim_start_matches('\\').replace('\\', "/"),
    };
    let rest = rest.replace('?', "%3F").replace('#', "%23");
    let mut url = Url::parse(&format!("{scheme}://{rest}")).map_err(|error| wrong(&error))?;
    let host = url.host_str().unwrap_or_default().to_lowercase();
    if host.is_empty() {
        return Err(wrong(&"there is no server in it"));
    }
    // Only what is no host is refused, and it was one before.
    let _ = url.set_host(Some(&host));
    let usual = match scheme {
        "nfs" => nfs::PORT,
        _ => smb::PORT,
    };
    if url.port() == Some(usual) {
        let _ = url.set_port(None);
    }
    names(url.path())?;
    url.set_path(&written(url.path()));
    Ok(url)
}

/// A path always written the same way, whoever wrote it: one film has one address.
pub(crate) fn written(path: &str) -> String {
    let names = path.split('/').filter(|name| !name.is_empty());
    let mut written: String = names.map(|name| format!("/{}", rewritten(name))).collect();
    if path.ends_with('/') || written.is_empty() {
        written.push('/');
    }
    written
}

/// The same for a name in it. As bytes: on some servers a name is no text.
pub(crate) fn rewritten(name: &str) -> String {
    escape_bytes(&percent_decode_str(name).collect::<Vec<u8>>())
}

/// Whether an address leads to something in a folder, or to that folder itself.
/// Both may be written in any way that leads there.
pub fn lies_in(address: &Url, folder: &Url) -> bool {
    let host =
        |url: &Url| (url.scheme().to_owned(), url.host_str().map(str::to_owned), url.port_or_known_default());
    let path = |url: &Url| {
        let path = written(&format!("{}/", url.path()));
        match url.scheme() {
            // Shares do not tell large letters from small ones.
            "smb" => percent_decode_str(&path).decode_utf8_lossy().to_lowercase(),
            _ => path,
        }
    };
    host(address) == host(folder) && path(address).starts_with(&path(folder))
}

/// An address of a folder on a file server, and the login in it, if any.
pub(crate) fn server_address(scheme: &str, address: &str) -> Result<(Url, Option<Login>)> {
    let (mut url, login) = split_login(parse(scheme, address)?);
    if !url.path().ends_with('/') {
        url.set_path(&format!("{}/", url.path()));
    }
    Ok((url, login))
}

/// The host of an address, as the system looks it up.
pub(crate) fn host_of(url: &Url) -> String {
    percent_decode_str(url.host_str().unwrap_or_default()).decode_utf8_lossy().into_owned()
}

/// What a name has to have escaped in a path. These are the characters that
/// JavaScript's `encodeURIComponent` leaves.
const PLAIN: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

pub(crate) fn escape(name: &str) -> String {
    escape_bytes(name.as_bytes())
}

pub(crate) fn escape_bytes(name: &[u8]) -> String {
    percent_encode(name, PLAIN).to_string()
}

/// The names a path is made of.
pub(crate) fn names(path: &str) -> Result<Vec<String>> {
    let names = path.split('/').filter(|part| !part.is_empty());
    let names: Vec<_> = names.map(|part| percent_decode_str(part).decode_utf8_lossy().into_owned()).collect();
    // None of these is a name anywhere.
    match names.iter().any(|name| name == "." || name == ".." || name.contains(['/', '\0'])) {
        true => Err(Error::Address(format!("the path {path:?}"))),
        false => Ok(names),
    }
}

/// Milliseconds since 1970.
pub(crate) fn milliseconds(time: SystemTime) -> Option<u64> {
    Some(time.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_addresses_as_people_write_them() {
        let read = |address: &str| {
            let (url, login) = server_address("smb", address)?;
            Ok::<_, Error>((url.to_string(), login.map(|login| login.user().to_owned())))
        };
        let plain = |address: &str| read(address).unwrap().0;
        assert_eq!(plain("smb://NAS"), "smb://nas/");
        assert_eq!(plain(r"\\NAS\films\Season 1"), "smb://nas/films/Season%201/");
        assert_eq!(plain(" smb://nas.local:4450/影片/ "), "smb://nas.local:4450/%E5%BD%B1%E7%89%87/");
        assert_eq!(plain("smb://nas/films/%E5%BD%B1%E7%89%87"), "smb://nas/films/%E5%BD%B1%E7%89%87/");
        assert_eq!(plain("smb://nas/films/What? #1 100%"), "smb://nas/films/What%3F%20%231%20100%25/");
        assert_eq!(plain("smb://[fe80::1]/films"), "smb://[fe80::1]/films/");
        assert_eq!(
            read("smb://HOME;me:password@nas/f").unwrap(),
            ("smb://nas/f/".into(), Some("HOME;me".into()))
        );
        assert!(read("smb://").is_err());
        assert!(read("smb:///films").is_err());
        assert!(read("smb://nas/../x/%2e%2e/y").is_err() || plain("smb://nas/../x") == "smb://nas/x/");
    }

    #[test]
    fn writes_the_address_of_a_film_one_way() {
        let read = |address: &str| crate::parse_address(address).unwrap().to_string();
        let film = "smb://nas/films/%E5%BD%B1%E7%89%87/a%20%231.mkv";
        assert_eq!(read("smb://nas/films/影片/a #1.mkv"), film);
        assert_eq!(read(r"\\NAS\films\影片\a #1.mkv"), film);
        assert_eq!(read("CIFS://nas:445//films/影片/a%20%231.mkv"), film);
        assert_eq!(read(film), film);
        assert_eq!(read("smb://me@nas/films/a.mkv"), "smb://me@nas/films/a.mkv");
        assert_eq!(read("nfs://nas:2049/films/%B5%E7.mkv"), "nfs://nas/films/%B5%E7.mkv");
        assert_eq!(read("nfs://nas:2050/films/"), "nfs://nas:2050/films/");
        assert_eq!(read("webdav://nas/films/a b.mkv?x#y"), "http://nas/films/a%20b.mkv?x#y");
    }

    #[test]
    fn tells_what_an_address_speaks() {
        assert_eq!(scheme_of(r"\\nas\films").as_deref(), Some("smb"));
        assert_eq!(scheme_of(" CIFS://nas/").as_deref(), Some("smb"));
        assert_eq!(scheme_of("davs://nas/").as_deref(), Some("davs"));
        assert_eq!(scheme_of("nas.local/dav"), None);
    }

    #[test]
    fn names_go_through_paths_unharmed() {
        let name = "100% #1 [x] & \"Straße\"? 第 1 季.mp4";
        let path = format!("/films/{}/", escape(name));
        assert_eq!(names(&path).unwrap(), ["films", name]);
        assert!(names("/films/%2e%2e/x").is_err());
        assert!(names("/films/a%2Fb").is_err());
    }
}
