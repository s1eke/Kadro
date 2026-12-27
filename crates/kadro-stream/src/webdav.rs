//! Browsing a WebDAV server (RFC 4918).

use std::{sync::Arc, time::SystemTime};

use percent_encoding::percent_decode_str;
use quick_xml::{
    escape::resolve_predefined_entity,
    events::Event,
    name::{Namespace, ResolveResult},
    reader::NsReader,
};
use reqwest::{Method, header};
use url::Url;

use crate::{
    Access, Error, Http, HttpFile, Result,
    http::split_login,
};

/// What to ask about each file.
const PROPERTIES: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<propfind xmlns="DAV:"><prop><resourcetype/><getcontentlength/><getlastmodified/></prop></propfind>"#;

/// A listing larger than this is no folder of videos.
const LARGEST: usize = 32 * 1024 * 1024;

/// A folder on a WebDAV server, and all below it.
#[derive(Clone)]
pub struct Dav {
    http: Http,
    root: Url,
    access: Access,
}

/// A file or folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// Where it is on the server, for [`Dav::list`] and [`Dav::file`].
    pub path: String,
    pub folder: bool,
    pub size: Option<u64>,
    /// Milliseconds since 1970.
    pub modified: Option<u64>,
}

impl Dav {
    /// `address` as the user typed it: `https://` is taken for granted.
    pub fn new(http: Http, address: &str, mut access: Access) -> Result<Self> {
        let address = address.trim();
        let address = if address.contains("://") {
            address.to_owned()
        } else {
            format!("https://{address}")
        };
        // `webdav:`, `dav:` and their secure kin are HTTP under other names.
        let address = match address.split_once("://") {
            Some(("webdav" | "dav", rest)) => format!("http://{rest}"),
            Some(("webdavs" | "davs", rest)) => format!("https://{rest}"),
            _ => address,
        };
        let url = Url::parse(&address).map_err(|error| Error::Address(error.to_string()))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(Error::Address(format!("the scheme {}", url.scheme())));
        }
        let (mut root, login) = split_login(url);
        if let Some(login) = login {
            access.login = Some(Arc::new(login));
        }
        if !root.path().ends_with('/') {
            root.set_path(&format!("{}/", root.path()));
        }
        root.set_query(None);
        root.set_fragment(None);
        Ok(Dav { http, root, access })
    }

    /// The address without a login, to show and to keep.
    pub fn address(&self) -> &Url {
        &self.root
    }

    /// Where the listing starts.
    pub fn root(&self) -> &str {
        self.root.path()
    }

    /// What is in the folder at `path`, as the server orders it.
    pub async fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let mut url = self.url(path)?;
        if !url.path().ends_with('/') {
            // Some servers send a folder without the slash elsewhere, and a
            // redirected PROPFIND comes back as a GET.
            url.set_path(&format!("{}/", url.path()));
        }
        let method = Method::from_bytes(b"PROPFIND").expect("a valid method");
        let headers = [
            (header::HeaderName::from_static("depth"), "1".to_owned()),
            (header::CONTENT_TYPE, "application/xml".to_owned()),
        ];
        let sent = self
            .http
            .send(&self.access, method, &url, &headers, Some(PROPERTIES));
        let mut response = sent.await?;
        match response.status().as_u16() {
            207 => {}
            // A web server, but not one for WebDAV.
            200 | 405 | 501 => {
                return Err(Error::Protocol("this is not a WebDAV server".into()));
            }
            status => return Err(Error::of_status(status)),
        }
        let mut body = Vec::new();
        while let Some(data) = response.chunk().await? {
            body.extend_from_slice(&data);
            if body.len() > LARGEST {
                return Err(Error::Protocol("the listing is too long".into()));
            }
        }
        parse(&body, url.path())
    }

    /// The file at `path`, for playing.
    pub fn file(&self, path: &str) -> Result<HttpFile> {
        HttpFile::new(self.http.clone(), self.url(path)?, self.access.clone())
    }

    /// Reads a whole small file, a subtitle.
    pub async fn read(&self, path: &str, most: usize) -> Result<Vec<u8>> {
        let url = self.url(path)?;
        self.http.read(&self.access, &url, most).await
    }

    fn url(&self, path: &str) -> Result<Url> {
        if !path.starts_with('/') || path.starts_with("//") {
            return Err(Error::Address(format!("the path {path:?}")));
        }
        let mut url = self.root.clone();
        url.set_path(path);
        Ok(url)
    }
}

/// Reads a multi-status answer about the folder at `asked`.
fn parse(xml: &[u8], asked: &str) -> Result<Vec<Entry>> {
    // Servers must write UTF-8. A name in something else costs that name only.
    let xml = String::from_utf8_lossy(xml);
    let mut reader = NsReader::from_str(xml.trim_start_matches('\u{feff}'));
    let broken = |error: quick_xml::Error| Error::Protocol(format!("the listing: {error}"));
    let mut entries: Vec<Entry> = Vec::new();
    let mut current: Option<Entry> = None;
    // The property whose text comes next.
    let mut property = String::new();
    let mut text = String::new();
    loop {
        let (namespace, event) = reader.read_resolved_event().map_err(broken)?;
        let dav = matches!(namespace, ResolveResult::Bound(Namespace("DAV:")));
        match event {
            Event::Start(tag) if dav => {
                property = tag.local_name().as_ref().to_owned();
                text.clear();
                match property.as_str() {
                    "response" => {
                        current = Some(Entry {
                            name: String::new(),
                            path: String::new(),
                            folder: false,
                            size: None,
                            modified: None,
                        });
                    }
                    "collection" => {
                        if let Some(entry) = &mut current {
                            entry.folder = true;
                        }
                    }
                    _ => {}
                }
            }
            Event::Empty(tag) if dav && tag.local_name().as_ref() == "collection" => {
                if let Some(entry) = &mut current {
                    entry.folder = true;
                }
            }
            Event::Text(part) => text += &part,
            Event::CData(part) => text += &part,
            Event::GeneralRef(reference) => match reference.resolve_char_ref() {
                Ok(Some(c)) => text.push(c),
                _ => text += resolve_predefined_entity(&reference).unwrap_or_default(),
            },
            Event::End(tag) if dav => {
                let ended = tag.local_name().as_ref().to_owned();
                if ended == "response" {
                    entries.extend(current.take().filter(|entry| !entry.path.is_empty()));
                } else if ended == property
                    && let Some(entry) = &mut current
                {
                    let text = text.trim();
                    match ended.as_str() {
                        "href" if entry.path.is_empty() => entry.path = path_of(text),
                        "getcontentlength" => entry.size = text.parse().ok(),
                        "getlastmodified" => {
                            entry.modified = httpdate::parse_http_date(text)
                                .ok()
                                .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
                                .map(|since| since.as_millis() as u64);
                        }
                        _ => {}
                    }
                }
                property.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(children(entries, asked))
}

/// The path in an `href`: some servers write whole addresses there, with a
/// host name that means nothing outside their network.
fn path_of(href: &str) -> String {
    let path = match href.split_once("://") {
        Some((_, rest)) => rest.find('/').map_or("/", |start| &rest[start..]),
        None => href,
    };
    let path = path.split(['?', '#']).next().unwrap_or(path);
    format!("/{}", path.trim_start_matches('/'))
}

/// The entries in the folder asked for, without the folder itself.
///
/// Behind a proxy that rewrites paths, a server gives other paths than it is
/// reached by. The folder is in its own listing, so what follows its path is
/// right in any case, and goes after the path that was asked for.
fn children(entries: Vec<Entry>, asked: &str) -> Vec<Entry> {
    let decoded = |path: &str| percent_decode_str(path).decode_utf8_lossy().into_owned();
    let bare = |path: &str| decoded(path).trim_end_matches('/').to_owned();
    let own = entries
        .iter()
        .map(|entry| bare(&entry.path))
        .min_by_key(String::len)
        .unwrap_or_default();
    let asked = asked.trim_end_matches('/');
    let mut children = Vec::new();
    for mut entry in entries {
        let path = entry.path.trim_end_matches('/').to_owned();
        if bare(&path) == own {
            continue;
        }
        let Some(name) = path.rsplit('/').next().filter(|name| !name.is_empty()) else {
            continue;
        };
        entry.name = decoded(name);
        entry.path = format!("{asked}/{name}");
        if entry.folder {
            entry.path.push('/');
            entry.size = None;
        }
        children.push(entry);
    }
    children
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(xml: &str, asked: &str) -> Vec<(String, String, bool, Option<u64>)> {
        parse(xml.as_bytes(), asked)
            .unwrap()
            .into_iter()
            .map(|entry| (entry.name, entry.path, entry.folder, entry.size))
            .collect()
    }

    #[test]
    fn reads_what_apache_and_nginx_write() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:" xmlns:ns0="DAV:">
<D:response xmlns:lp1="DAV:" xmlns:lp2="http://apache.org/dav/props/">
<D:href>/dav/%E7%94%B5%E5%BD%B1/</D:href>
<D:propstat><D:prop><lp1:resourcetype><D:collection/></lp1:resourcetype></D:prop>
<D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
<D:response xmlns:lp1="DAV:">
<D:href>/dav/%E7%94%B5%E5%BD%B1/Tom%20%26%20Jerry%20%5B1080p%5D.mkv</D:href>
<D:propstat><D:prop><lp1:resourcetype/><lp1:getcontentlength>1234567890123</lp1:getcontentlength>
<lp1:getlastmodified>Sun, 06 Nov 1994 08:49:37 GMT</lp1:getlastmodified></D:prop>
<D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
<D:response xmlns:lp1="DAV:">
<D:href>/dav/%E7%94%B5%E5%BD%B1/%E7%AC%AC1%E5%AD%A3</D:href>
<D:propstat><D:prop><lp1:resourcetype><D:collection></D:collection></lp1:resourcetype></D:prop>
</D:propstat></D:response>
</D:multistatus>"#;
        let asked = "/dav/%E7%94%B5%E5%BD%B1/";
        assert_eq!(
            names(xml, asked),
            [
                (
                    "Tom & Jerry [1080p].mkv".into(),
                    "/dav/%E7%94%B5%E5%BD%B1/Tom%20%26%20Jerry%20%5B1080p%5D.mkv".into(),
                    false,
                    Some(1_234_567_890_123)
                ),
                (
                    "第1季".into(),
                    "/dav/%E7%94%B5%E5%BD%B1/%E7%AC%AC1%E5%AD%A3/".into(),
                    true,
                    None
                ),
            ]
        );
        let modified = parse(xml.as_bytes(), asked).unwrap()[0].modified;
        assert_eq!(modified, Some(784_111_777_000));
    }

    #[test]
    fn reads_a_default_namespace_and_entities() {
        let xml = r#"<multistatus xmlns="DAV:">
<response><href>http://10.0.0.2:5005/video/</href><propstat><prop><resourcetype><collection/></resourcetype></prop></propstat></response>
<response><href>http://10.0.0.2:5005/video/a&amp;b&#39;s.mp4</href><propstat><prop><resourcetype/><getcontentlength>5</getcontentlength></prop></propstat></response>
</multistatus>"#;
        assert_eq!(
            names(xml, "/video/"),
            [("a&b's.mp4".into(), "/video/a&b's.mp4".into(), false, Some(5))]
        );
    }

    #[test]
    fn puts_right_paths_a_proxy_changed() {
        let xml = r#"<d:multistatus xmlns:d="DAV:">
<d:response><d:href>/remote.php/files/me/films/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response>
<d:response><d:href>/remote.php/files/me/films/a.mkv</d:href><d:propstat><d:prop><d:resourcetype/></d:prop></d:propstat></d:response>
</d:multistatus>"#;
        assert_eq!(
            names(xml, "/cloud/films"),
            [("a.mkv".into(), "/cloud/films/a.mkv".into(), false, None)]
        );
    }

    #[test]
    fn ignores_what_other_namespaces_say() {
        let xml = r#"<d:multistatus xmlns:d="DAV:" xmlns:x="urn:x">
<d:response><d:href>/v/</d:href></d:response>
<d:response><d:href>/v/a.mkv</d:href><d:propstat><d:prop><x:getcontentlength>9</x:getcontentlength><x:collection/></d:prop></d:propstat></d:response>
</d:multistatus>"#;
        assert_eq!(
            names(xml, "/v/"),
            [("a.mkv".into(), "/v/a.mkv".into(), false, None)]
        );
        assert!(parse(b"<html><body>hello", "/").unwrap().is_empty());
        assert!(parse(b"<a></b>", "/").is_err());
    }

    #[test]
    fn takes_addresses_as_people_type_them() {
        let root = |address: &str| {
            let dav = Dav::new(Http::new().unwrap(), address, Access::default());
            dav.map(|dav| dav.address().to_string())
        };
        assert_eq!(root("nas.local/dav").unwrap(), "https://nas.local/dav/");
        assert_eq!(root(" http://nas:5005 ").unwrap(), "http://nas:5005/");
        assert_eq!(root("davs://nas/x").unwrap(), "https://nas/x/");
        assert_eq!(root("dav://nas/x/").unwrap(), "http://nas/x/");
        assert_eq!(root("https://me:pw@nas/").unwrap(), "https://nas/");
        assert!(root("ftp://nas/").is_err());
        assert!(root("").is_err());
    }
}
