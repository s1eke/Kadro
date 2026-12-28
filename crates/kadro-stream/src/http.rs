//! Requests to file servers.

use std::{
    ops::Range,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::StreamExt;
use reqwest::{
    Method, Response, StatusCode,
    header::{self, HeaderMap, HeaderName, HeaderValue},
};
use url::Url;

use crate::{
    Error, Result,
    auth::Login,
    source::{FileInfo, Opened, RemoteFile},
};

/// No answer for this long counts as none at all.
const PATIENCE: Duration = Duration::from_secs(15);
const CONNECT: Duration = Duration::from_secs(10);

/// What servers see. Nothing about the user or their machine.
const USER_AGENT: &str = concat!("Kadro/", env!("CARGO_PKG_VERSION"));

/// The HTTP clients every source shares, so their connections are reused.
#[derive(Clone)]
pub struct Http {
    /// Checks certificates.
    strict: reqwest::Client,
    /// Takes any certificate, for servers whose owner said so (a NAS at home
    /// with one it signed itself).
    lenient: reqwest::Client,
}

impl Http {
    pub fn new() -> Result<Self> {
        Ok(Http {
            strict: client(false)?,
            lenient: client(true)?,
        })
    }

    fn client(&self, any_certificate: bool) -> &reqwest::Client {
        if any_certificate {
            &self.lenient
        } else {
            &self.strict
        }
    }
}

fn client(any_certificate: bool) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls(any_certificate)?)
        .user_agent(USER_AGENT)
        .connect_timeout(CONNECT)
        .read_timeout(PATIENCE)
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_nodelay(true)
        .build()
        .map_err(Error::from)
}

fn tls(any_certificate: bool) -> Result<rustls::ClientConfig> {
    // Deprecated for want of post-quantum algorithms. The provider that has
    // them needs a C++ toolchain and CMake for every mobile target.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let broken = |error: rustls::Error| Error::Certificate(error.to_string());
    let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(broken)?;
    let mut config = if any_certificate {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
            .with_no_client_auth()
    } else {
        #[cfg(not(target_os = "android"))]
        {
            let verifier = rustls_platform_verifier::Verifier::new(provider).map_err(broken)?;
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(verifier))
                .with_no_client_auth()
        }
        #[cfg(target_os = "android")]
        {
            let roots = rustls::RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            builder.with_root_certificates(roots).with_no_client_auth()
        }
    };
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(config)
}

/// Takes any certificate, but still has the server prove it holds its key.
#[derive(Debug)]
struct AnyCertificate(Arc<rustls::crypto::CryptoProvider>);

mod any_certificate {
    use rustls::{
        DigitallySignedStruct, Error, SignatureScheme,
        client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        crypto::{verify_tls12_signature, verify_tls13_signature},
        pki_types::{CertificateDer, ServerName, UnixTime},
    };

    impl ServerCertVerifier for super::AnyCertificate {
        fn verify_server_cert(
            &self,
            _: &CertificateDer<'_>,
            _: &[CertificateDer<'_>],
            _: &ServerName<'_>,
            _: &[u8],
            _: UnixTime,
        ) -> Result<ServerCertVerified, Error> {
            Ok(ServerCertVerified::assertion())
        }

        fn verify_tls12_signature(
            &self,
            message: &[u8],
            certificate: &CertificateDer<'_>,
            signed: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            let schemes = &self.0.signature_verification_algorithms;
            verify_tls12_signature(message, certificate, signed, schemes)
        }

        fn verify_tls13_signature(
            &self,
            message: &[u8],
            certificate: &CertificateDer<'_>,
            signed: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            let schemes = &self.0.signature_verification_algorithms;
            verify_tls13_signature(message, certificate, signed, schemes)
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.0.signature_verification_algorithms.supported_schemes()
        }
    }
}

/// How to talk to one server: the login and the headers it wants.
#[derive(Clone, Debug, Default)]
pub struct Access {
    pub login: Option<Arc<Login>>,
    /// Extra headers (`Referer`, `Cookie`, …) some servers insist on.
    pub headers: Vec<(String, String)>,
    /// Take any certificate from this server.
    pub any_certificate: bool,
}

impl Access {
    pub fn with_login(user: &str, password: &str) -> Self {
        Access {
            login: Some(Arc::new(Login::new(user, password))),
            ..Access::default()
        }
    }

    fn header_map(&self) -> Result<HeaderMap> {
        let mut map = HeaderMap::new();
        for (name, value) in &self.headers {
            let name = HeaderName::try_from(name.as_str())
                .map_err(|_| Error::Address(format!("header name {name:?}")))?;
            let value = HeaderValue::from_str(value)
                .map_err(|_| Error::Address(format!("value of the header {name}")))?;
            map.append(name, value);
        }
        Ok(map)
    }
}

impl Http {
    /// Sends a request, logging in when the server asks. Any status but 401
    /// is the caller's to judge.
    pub(crate) async fn send(
        &self,
        access: &Access,
        method: Method,
        url: &Url,
        headers: &[(HeaderName, String)],
        body: Option<&'static str>,
    ) -> Result<Response> {
        let own = access.header_map()?;
        // Asked at most three times: without a login, with one, and with a
        // fresh nonce.
        for _ in 0..3 {
            let client = self.client(access.any_certificate);
            let mut request = client.request(method.clone(), url.clone());
            request = request.headers(own.clone());
            for (name, value) in headers {
                request = request.header(name, value);
            }
            if let Some(body) = body {
                request = request.body(body);
            }
            if let Some(login) = &access.login {
                let uri = &url[url::Position::BeforePath..url::Position::AfterQuery];
                let encrypted = url.scheme() == "https";
                if let Some(answer) = login.header(method.as_str(), uri, encrypted) {
                    request = request.header(header::AUTHORIZATION, answer);
                }
            }
            let response = request.send().await?;
            if response.status() != StatusCode::UNAUTHORIZED {
                return Ok(response);
            }
            let asked = response
                .headers()
                .get_all(header::WWW_AUTHENTICATE)
                .iter()
                .filter_map(|value| value.to_str().ok());
            match &access.login {
                Some(login) if login.challenged(asked) => {}
                _ => return Err(Error::Unauthorized),
            }
        }
        Err(Error::Unauthorized)
    }
}

impl Http {
    /// Reads a whole file of at most `most` bytes.
    pub(crate) async fn read(&self, access: &Access, url: &Url, most: usize) -> Result<Vec<u8>> {
        let mut response = self.send(access, Method::GET, url, &[], None).await?;
        if !response.status().is_success() {
            return Err(Error::of_status(response.status().as_u16()));
        }
        let mut data = Vec::new();
        while let Some(part) = response.chunk().await? {
            data.extend_from_slice(&part);
            if data.len() > most {
                return Err(Error::Protocol(format!("more than {most} bytes")));
            }
        }
        Ok(data)
    }
}

/// The address in `text`. `webdav:`, `dav:` and their secure kin are HTTP under
/// other names, which file managers use.
pub fn parse_address(text: &str) -> Result<Url> {
    let text = text.trim();
    let plain = text.split_once("://").and_then(|(scheme, rest)| {
        let scheme = match scheme.to_ascii_lowercase().as_str() {
            "webdav" | "dav" => "http",
            "webdavs" | "davs" => "https",
            _ => return None,
        };
        Some(format!("{scheme}://{rest}"))
    });
    let address = plain.as_deref().unwrap_or(text);
    Url::parse(address).map_err(|error| Error::Address(error.to_string()))
}

/// Splits a login out of an address (`https://me:secret@host/…`).
pub fn split_login(mut url: Url) -> (Url, Option<Login>) {
    let decode = |text: &str| {
        percent_encoding::percent_decode_str(text)
            .decode_utf8_lossy()
            .into_owned()
    };
    if url.username().is_empty() {
        return (url, None);
    }
    let login = Login::new(
        decode(url.username()),
        decode(url.password().unwrap_or_default()),
    );
    // Only addresses without a host refuse this.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    (url, Some(login))
}

/// A file on an HTTP server: a direct link, or one a WebDAV listing gave.
pub struct HttpFile {
    http: Http,
    url: Url,
    access: Access,
    /// Where the server last sent us on to (a cloud drive's download host),
    /// so later reads save the detour.
    moved: Mutex<Option<Url>>,
    /// Held by the request that asks for a new place when the old one ran
    /// out: drives limit how often they give one.
    asking: tokio::sync::Mutex<()>,
}

impl HttpFile {
    pub fn new(http: Http, url: Url, mut access: Access) -> Result<Self> {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(Error::Address(format!("the scheme {}", url.scheme())));
        }
        let (url, login) = split_login(url);
        if let Some(login) = login {
            access.login = Some(Arc::new(login));
        }
        Ok(HttpFile {
            http,
            url,
            access,
            moved: Mutex::default(),
            asking: tokio::sync::Mutex::default(),
        })
    }

    /// Its address, without a login.
    pub fn url(&self) -> &Url {
        &self.url
    }

    /// Its first bytes, `most` at most: whether it is there, and what it is.
    pub async fn beginning(&self, most: usize) -> Result<Vec<u8>> {
        let mut opened = self.open(0..most as u64).await?;
        let mut data = Vec::with_capacity(most);
        while data.len() < most
            && let Some(part) = opened.body.next().await
        {
            data.extend_from_slice(&part?);
        }
        data.truncate(most);
        Ok(data)
    }

    /// The whole file, which has at most `most` bytes: a subtitle for one.
    pub async fn read(&self, most: usize) -> Result<Vec<u8>> {
        self.http.read(&self.access, &self.url, most).await
    }

    /// What `access` allows sending to `url`: a login and cookies stay with
    /// the server they are for.
    fn access_for(&self, url: &Url) -> Access {
        if url.origin() == self.url.origin() {
            return self.access.clone();
        }
        let private = ["authorization", "cookie", "proxy-authorization"];
        Access {
            login: None,
            headers: self
                .access
                .headers
                .iter()
                .filter(|(name, _)| !private.contains(&name.to_ascii_lowercase().as_str()))
                .cloned()
                .collect(),
            any_certificate: self.access.any_certificate,
        }
    }

    fn moved(&self) -> Option<Url> {
        self.moved.lock().unwrap().clone()
    }

    async fn request(&self, range: &Range<u64>) -> Result<Response> {
        let mut stale = None;
        loop {
            let moved = self.moved();
            if let Some(url) = &moved
                && moved != stale
            {
                if let Ok(response) = self.ask(url, range).await {
                    return Ok(response);
                }
                // Signed addresses run out: start over from the one we know.
                stale = moved;
            }
            let turn = match stale {
                Some(_) => Some(self.asking.lock().await),
                None => None,
            };
            if stale.is_some() && self.moved() != stale {
                // Another request found the new place meanwhile.
                drop(turn);
                continue;
            }
            let response = self.ask(&self.url, range).await?;
            let landed = Some(response.url().clone()).filter(|url| *url != self.url);
            *self.moved.lock().unwrap() = landed;
            return Ok(response);
        }
    }

    /// Asks `url` for `range`. Any status but success is an error.
    async fn ask(&self, url: &Url, range: &Range<u64>) -> Result<Response> {
        let range = if range.end == u64::MAX {
            format!("bytes={}-", range.start)
        } else {
            format!("bytes={}-{}", range.start, range.end - 1)
        };
        let headers = [(header::RANGE, range)];
        let access = self.access_for(url);
        let sent = self.http.send(&access, Method::GET, url, &headers, None);
        let response = sent.await?;
        if response.status().is_success() {
            Ok(response)
        } else {
            Err(Error::of_status(response.status().as_u16()))
        }
    }
}

impl RemoteFile for HttpFile {
    fn open(&self, range: Range<u64>) -> futures_util::future::BoxFuture<'_, Result<Opened>> {
        Box::pin(async move {
            let response = self.request(&range).await?;
            let headers = response.headers();
            let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
            let partial = response.status() == StatusCode::PARTIAL_CONTENT;
            let (start, size) = if partial {
                let range = text(header::CONTENT_RANGE).ok_or_else(|| {
                    Error::Protocol("a partial answer without Content-Range".into())
                })?;
                content_range(range)
                    .ok_or_else(|| Error::Protocol(format!("Content-Range: {range}")))?
            } else {
                (0, response.content_length())
            };
            let info = FileInfo {
                size,
                ranges: partial,
                content_type: text(header::CONTENT_TYPE).map(str::to_owned),
                tag: text(header::ETAG)
                    .or_else(|| text(header::LAST_MODIFIED))
                    .map(str::to_owned),
                name: text(header::CONTENT_DISPOSITION)
                    .and_then(disposition_name)
                    .or_else(|| last_segment(&self.url)),
            };
            let body = response.bytes_stream().map(|data| data.map_err(Error::from));
            Ok(Opened {
                info,
                start,
                body: body.boxed(),
            })
        })
    }

    fn key(&self) -> String {
        // A signature in the query changes with every link to the same file:
        // the size and tag tell files apart instead.
        let host = self.url.host_str().unwrap_or_default();
        let port = self.url.port_or_known_default().unwrap_or_default();
        format!("http:{host}:{port}{}", self.url.path())
    }
}

/// `bytes 0-1023/4096` as where it starts and the whole size.
fn content_range(text: &str) -> Option<(u64, Option<u64>)> {
    let range = text.trim().strip_prefix("bytes")?.trim_start();
    let (range, size) = range.split_once('/')?;
    let (start, _) = range.split_once('-')?;
    let size = match size.trim() {
        "*" => None,
        size => Some(size.parse().ok()?),
    };
    Some((start.trim().parse().ok()?, size))
}

/// The file name in a `Content-Disposition` header (RFC 6266).
fn disposition_name(text: &str) -> Option<String> {
    let mut plain = None;
    for part in text.split(';').skip(1) {
        let Some((name, value)) = part.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"');
        match name.trim().to_ascii_lowercase().as_str() {
            "filename*" => {
                let encoded = value.splitn(3, '\'').nth(2)?;
                let name = percent_encoding::percent_decode_str(encoded).decode_utf8();
                return name.ok().map(|name| name.into_owned());
            }
            "filename" => plain = Some(value),
            _ => {}
        }
    }
    // Many servers put percent-encoded UTF-8 where plain text belongs.
    let plain = plain.filter(|name| !name.is_empty())?;
    let decoded = percent_encoding::percent_decode_str(plain).decode_utf8();
    Some(decoded.map_or_else(|_| plain.to_owned(), |name| name.into_owned()))
}

/// The last part of an address's path, decoded.
pub(crate) fn last_segment(url: &Url) -> Option<String> {
    let segment = url.path_segments()?.rfind(|part| !part.is_empty())?;
    let name = percent_encoding::percent_decode_str(segment).decode_utf8_lossy();
    Some(name.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_content_range() {
        assert_eq!(content_range("bytes 0-1/4096"), Some((0, Some(4096))));
        assert_eq!(content_range("bytes 5-9/*"), Some((5, None)));
        assert_eq!(content_range("bytes */4096"), None);
        assert_eq!(content_range("pages 1-2/3"), None);
    }

    #[test]
    fn reads_file_names() {
        let name = |text| disposition_name(text);
        assert_eq!(
            name("attachment; filename=\"a b.mkv\"").as_deref(),
            Some("a b.mkv")
        );
        assert_eq!(
            name("attachment; filename=\"x.mkv\"; filename*=UTF-8''%E7%AC%AC1%E9%9B%86.mkv")
                .as_deref(),
            Some("第1集.mkv")
        );
        assert_eq!(
            name("inline; filename=%E7%AC%AC1%E9%9B%86.mkv").as_deref(),
            Some("第1集.mkv")
        );
        assert_eq!(name("inline"), None);
        let url = Url::parse("https://host/%E7%94%B5%E5%BD%B1/a%20b.mp4?sign=1").unwrap();
        assert_eq!(last_segment(&url).as_deref(), Some("a b.mp4"));
    }

    #[test]
    fn takes_the_login_out_of_an_address() {
        let url = Url::parse("https://me%40home:p%3Ass@host/a.mp4").unwrap();
        let (url, login) = split_login(url);
        assert_eq!(url.as_str(), "https://host/a.mp4");
        let header = login.unwrap().header("GET", "/a.mp4", true).unwrap();
        // me@home:p:ss
        assert_eq!(header, "Basic bWVAaG9tZTpwOnNz");
    }

    #[test]
    fn keeps_secrets_to_the_server_they_are_for() {
        let access = Access {
            login: Some(Arc::new(Login::new("me", "secret"))),
            headers: vec![
                ("Cookie".into(), "session=1".into()),
                ("Referer".into(), "https://host/".into()),
            ],
            any_certificate: false,
        };
        let url = Url::parse("https://host/a.mp4").unwrap();
        let file = HttpFile::new(Http::new().unwrap(), url, access).unwrap();
        let elsewhere = Url::parse("https://cdn.example/a.mp4").unwrap();
        let sent = file.access_for(&elsewhere);
        assert!(sent.login.is_none());
        assert_eq!(sent.headers.len(), 1);
        let again = Url::parse("https://host/b.mp4").unwrap();
        assert!(file.access_for(&again).login.is_some());
    }

    #[test]
    fn webdav_addresses_are_http() {
        let read = |text| parse_address(text).unwrap().to_string();
        assert_eq!(read(" webdav://nas:5005/a%20b.mkv"), "http://nas:5005/a%20b.mkv");
        assert_eq!(read("DAVS://nas/a.mkv"), "https://nas/a.mkv");
        assert_eq!(read("rtsp://nas/a"), "rtsp://nas/a");
        assert!(matches!(parse_address("nas/a.mkv"), Err(Error::Address(_))));
    }

    #[test]
    fn opens_http_only() {
        let url = Url::parse("ftp://host/a.mp4").unwrap();
        let file = HttpFile::new(Http::new().unwrap(), url, Access::default());
        assert!(matches!(file, Err(Error::Address(_))));
    }
}
