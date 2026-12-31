//! The server on the loopback interface that players read from.
//!
//! An address is `http://127.0.0.1:<port>/<token>/<name>`. The token is a
//! secret of its own for every stream: other programs on the machine, and
//! pages in a browser, cannot guess one, and it says nothing about the file.

use std::{
    collections::HashMap,
    convert::Infallible,
    io,
    net::{Ipv4Addr, SocketAddr},
    ops::Range,
    sync::{Arc, Mutex},
};

use bytes::Bytes;
use futures_util::{StreamExt, stream, stream::BoxStream};
use http_body_util::{Either, Empty, StreamBody};
use hyper::{
    Method, Request, Response, StatusCode,
    body::{Frame, Incoming},
    header::{self, HeaderValue},
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use socket2::SockRef;
use tokio::{net::TcpListener, task::JoinHandle};

use crate::{
    Error, Result, index,
    remux::front::{Front, Stretch},
    session::{Role, Session},
    source::{FileInfo, RemoteFile},
};

/// Ends the address of a reader who only takes a look here and there, for
/// whom nothing is read ahead.
const LOOK: &str = "look";

/// How much of a film is looked at to tell whether its player needs to know how long it is.
const BEGINNING: usize = 64 * 1024;

/// What is not escaped in the name at the end of an address.
const NAME: &AsciiSet = &NON_ALPHANUMERIC.remove(b'.').remove(b'-').remove(b'_');

/// Serves open streams to the players on this machine.
pub struct Server {
    shared: Arc<Shared>,
    listening: Mutex<Listening>,
}

struct Listening {
    port: u16,
    task: JoinHandle<()>,
}

#[derive(Default)]
struct Shared {
    streams: Mutex<HashMap<String, Stream>>,
}

/// What an address stands for.
#[derive(Clone)]
enum Stream {
    Seekable(Session, HeaderValue),
    /// With an index in front.
    Listed(Session, HeaderValue, Arc<Front>),
    /// Handed on as it comes, from the start, and whether it is always told how long it is.
    Sequential(Arc<dyn RemoteFile>, HeaderValue, bool),
}

type Body = Either<Empty<Bytes>, StreamBody<BoxStream<'static, io::Result<Frame<Bytes>>>>>;

impl Server {
    /// Starts to listen, on a port the system picks.
    pub async fn start() -> io::Result<Self> {
        let shared = Arc::<Shared>::default();
        let listening = Listening::start(shared.clone(), 0).await?;
        Ok(Server { shared, listening: Mutex::new(listening) })
    }

    /// Listens again, on the same port, if the system took the socket away:
    /// a phone does that to an app it suspended. Addresses stay good.
    pub async fn revive(&self) -> io::Result<()> {
        let port = self.port();
        if self.answers(port).await {
            return Ok(());
        }
        self.listening.lock().unwrap().task.abort();
        let listening = Listening::start(self.shared.clone(), port).await?;
        *self.listening.lock().unwrap() = listening;
        Ok(())
    }

    async fn answers(&self, port: u16) -> bool {
        if self.listening.lock().unwrap().task.is_finished() {
            return false;
        }
        let connect = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port));
        tokio::time::timeout(std::time::Duration::from_secs(1), connect)
            .await
            .is_ok_and(|connected| connected.is_ok())
    }

    pub fn port(&self) -> u16 {
        self.listening.lock().unwrap().port
    }

    /// Gives `session` an address. `name` ends it, as some players tell the
    /// format by the extension.
    pub fn serve(&self, session: Session, name: &str) -> Address {
        let kind = content_type(name, session.info());
        self.add(Stream::Seekable(session, kind), name)
    }

    /// Puts an index in front of what is at an address. Whoever reads from there already
    /// gets the rest as it was.
    pub fn list(&self, address: &Address, front: Front) {
        if let Some(stream) = self.shared.streams.lock().unwrap().get_mut(&address.token)
            && let Stream::Seekable(session, kind) = stream
        {
            *stream = Stream::Listed(session.clone(), kind.clone(), Arc::new(front));
        }
    }

    /// Gives a file an address that can only be read from the start. Who reads there is told how
    /// long it is if that `tells_size`, or if there is no playing it otherwise.
    pub fn serve_sequential(
        &self,
        file: Arc<dyn RemoteFile>,
        info: &FileInfo,
        name: &str,
        tells_size: bool,
    ) -> Address {
        let kind = content_type(name, info);
        self.add(Stream::Sequential(file, kind, tells_size), name)
    }

    fn add(&self, stream: Stream, name: &str) -> Address {
        let token: String = crate::random::<16>().iter().map(|byte| format!("{byte:02x}")).collect();
        self.shared.streams.lock().unwrap().insert(token.clone(), stream);
        let url = format!("http://127.0.0.1:{}/{token}/{}", self.port(), utf8_percent_encode(name, NAME));
        Address { token, url }
    }

    /// Takes an address back. Connections to it end with their stream.
    pub fn remove(&self, address: &Address) {
        self.shared.streams.lock().unwrap().remove(&address.token);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.listening.lock().unwrap().task.abort();
    }
}

/// Where a player finds a stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    token: String,
    pub url: String,
}

impl Address {
    /// The same stream for a second reader: one that takes single pictures
    /// while the player plays. It is served, but the player comes first.
    pub fn look(&self) -> String {
        format!("{}?{LOOK}", self.url)
    }
}

/// What the system may hold between the server and a player. By itself it
/// would take several megabytes, and a session would believe the player to be
/// that much further than it is.
const SEND_BUFFER: usize = 256 * 1024;

impl Listening {
    async fn start(shared: Arc<Shared>, port: u16) -> io::Result<Self> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await?;
        let port = listener.local_addr()?.port();
        let task = tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((socket, _)) => {
                        let _ = socket.set_nodelay(true);
                        let buffer = SockRef::from(&socket).set_send_buffer_size(SEND_BUFFER);
                        if let Err(error) = buffer {
                            log::debug!("the send buffer stays as it is: {error}");
                        }
                        tokio::spawn(connection(socket, shared.clone()));
                    }
                    Err(error) if fleeting(&error) => {}
                    Err(error) => {
                        log::warn!("the loopback server stopped: {error}");
                        break;
                    }
                }
            }
        });
        Ok(Listening { port, task })
    }
}

/// Whether accepting may work the next time.
fn fleeting(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionAborted | io::ErrorKind::ConnectionReset | io::ErrorKind::Interrupted
    )
}

async fn connection(socket: tokio::net::TcpStream, shared: Arc<Shared>) {
    let service = service_fn(move |request| {
        let response = respond(&shared, &request);
        async move { Ok::<_, Infallible>(response.await) }
    });
    // A player that hangs up mid-answer is how every seek begins.
    let _ = hyper::server::conn::http1::Builder::new()
        .keep_alive(true)
        .serve_connection(TokioIo::new(socket), service)
        .await;
}

fn respond(shared: &Shared, request: &Request<Incoming>) -> impl Future<Output = Response<Body>> + use<> {
    let stream = find(shared, request.uri().path());
    let method = request.method().clone();
    let range = request.headers().get(header::RANGE).cloned();
    let role = match request.uri().query() {
        Some(LOOK) => Role::Lookup,
        _ => Role::Player,
    };
    async move {
        let Some(stream) = stream else {
            return status(StatusCode::NOT_FOUND);
        };
        if method != Method::GET && method != Method::HEAD {
            return status(StatusCode::METHOD_NOT_ALLOWED);
        }
        let head = method == Method::HEAD;
        match stream {
            Stream::Seekable(session, kind) => part(&session, kind, range.as_ref(), role, head),
            Stream::Listed(session, kind, front) => {
                listed(&session, kind, &front, range.as_ref(), role, head).await
            }
            Stream::Sequential(file, kind, tells_size) => whole(file, kind, tells_size, head).await,
        }
    }
}

fn find(shared: &Shared, path: &str) -> Option<Stream> {
    let token = path.strip_prefix('/')?.split('/').next()?;
    shared.streams.lock().unwrap().get(token).cloned()
}

/// Answers with the part of the file asked for.
fn part(
    session: &Session,
    kind: HeaderValue,
    range: Option<&HeaderValue>,
    role: Role,
    head: bool,
) -> Response<Body> {
    let size = session.size();
    let (code, range) = match range.map(|range| parse_range(range.as_bytes(), size)) {
        None | Some(Asked::All) => (StatusCode::OK, 0..size),
        Some(Asked::Part(range)) => (StatusCode::PARTIAL_CONTENT, range),
        Some(Asked::Beyond) => return beyond(size),
    };
    let stretch = Stretch { head: Bytes::new(), film: range.clone() };
    let body = if head { Either::Left(Empty::new()) } else { bytes_of(session, stretch, role) };
    given(code, kind, range, size, body)
}

/// Answers with what there is at an address of a film with an index in front. How much that is
/// depends on the moment it stands for.
async fn listed(
    session: &Session,
    kind: HeaderValue,
    front: &Front,
    range: Option<&HeaderValue>,
    role: Role,
    head: bool,
) -> Response<Body> {
    let most = front.size();
    let (code, asked) = match range.map(|range| parse_range(range.as_bytes(), most)) {
        None | Some(Asked::All) => (StatusCode::OK, 0..most),
        Some(Asked::Part(range)) => (StatusCode::PARTIAL_CONTENT, range),
        Some(Asked::Beyond) => return beyond(most),
    };
    let mut stretch = match front.from(asked.start, role).await {
        Ok(Some(stretch)) => stretch,
        Ok(None) => return beyond(asked.start),
        Err(error) => {
            log::debug!("a moment was not found: {error}");
            return status(StatusCode::BAD_GATEWAY);
        }
    };
    let size = asked.start + stretch.size();
    stretch.cut(asked.end - asked.start);
    let range = asked.start..asked.start + stretch.size();
    let body = if head { Either::Left(Empty::new()) } else { bytes_of(session, stretch, role) };
    given(code, kind, range, size, body)
}

fn bytes_of(session: &Session, stretch: Stretch, role: Role) -> Body {
    let Stretch { head, film } = stretch;
    let head = (!head.is_empty()).then(|| Ok(Frame::data(head)));
    let reader = session.read(film, role);
    let film = stream::unfold(Some(reader), |reader| async move {
        let mut reader = reader?;
        match reader.next().await {
            Ok(Some(data)) => Some((Ok(Frame::data(data)), Some(reader))),
            Ok(None) => None,
            // The connection breaks, which a player takes for what it is.
            Err(error) => Some((Err(io::Error::other(error)), None)),
        }
    });
    Either::Right(StreamBody::new(stream::iter(head).chain(film).boxed()))
}

/// Tells that something of `size` bytes ends before the place asked for.
fn beyond(size: u64) -> Response<Body> {
    let mut response = status(StatusCode::RANGE_NOT_SATISFIABLE);
    response.headers_mut().insert(header::CONTENT_RANGE, value(&format!("bytes */{size}")));
    response
}

/// Gives the bytes in `range` of something that has `size` of them.
fn given(code: StatusCode, kind: HeaderValue, range: Range<u64>, size: u64, body: Body) -> Response<Body> {
    let mut response = Response::new(body);
    *response.status_mut() = code;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, kind);
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(range.end - range.start));
    if code == StatusCode::PARTIAL_CONTENT {
        let range = format!("bytes {}-{}/{size}", range.start, range.end - 1);
        headers.insert(header::CONTENT_RANGE, value(&range));
    }
    response
}

/// Hands a file on as the server gives it.
async fn whole(file: Arc<dyn RemoteFile>, kind: HeaderValue, tells_size: bool, head: bool) -> Response<Body> {
    let opened = match file.open(0..u64::MAX).await {
        Ok(opened) => opened,
        Err(Error::NotFound) => return status(StatusCode::NOT_FOUND),
        Err(error) => {
            log::debug!("a stream did not open: {error}");
            return status(StatusCode::BAD_GATEWAY);
        }
    };
    let (mut size, mut data) = (opened.info.size, opened.body);
    if size.is_some() && !tells_size {
        let (beginning, all) = begin(data).await;
        size = size.filter(|_| index::needs_its_size(&beginning));
        data = all;
    }
    let body = if head {
        Either::Left(Empty::new())
    } else {
        let data = data.map(|data| data.map(Frame::data).map_err(io::Error::other));
        Either::Right(StreamBody::new(data.boxed()))
    };
    let mut response = Response::new(body);
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, kind);
    // Windows keeps gigabytes of films among the pages of the web otherwise.
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(size) = size {
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    }
    response
}

/// Waits for the beginning of what comes. All of it still comes with the other.
async fn begin(mut data: BoxStream<'static, Result<Bytes>>) -> (Vec<u8>, BoxStream<'static, Result<Bytes>>) {
    let (mut beginning, mut came) = (Vec::new(), Vec::new());
    while beginning.len() < BEGINNING
        && let Some(next) = data.next().await
    {
        let ends = next.is_err();
        beginning.extend_from_slice(next.as_deref().unwrap_or_default());
        came.push(next);
        if ends {
            break;
        }
    }
    (beginning, stream::iter(came).chain(data).boxed())
}

fn status(code: StatusCode) -> Response<Body> {
    let mut response = Response::new(Either::Left(Empty::new()));
    *response.status_mut() = code;
    response
}

fn value(text: &str) -> HeaderValue {
    HeaderValue::from_str(text).expect("numbers make a header value")
}

/// What a `Range` header asks for.
#[derive(Debug, PartialEq)]
enum Asked {
    All,
    Part(Range<u64>),
    /// Past the end of the file.
    Beyond,
}

/// Reads a `Range` header. As the standard has it, one that makes no sense,
/// or asks for several parts, is answered with the whole file.
fn parse_range(range: &[u8], size: u64) -> Asked {
    let parsed = (|| {
        let text = std::str::from_utf8(range).ok()?;
        let (first, last) = text.trim().strip_prefix("bytes=")?.split_once('-')?;
        let number = |text: &str| text.trim().parse::<u64>().ok();
        if first.trim().is_empty() {
            let len = number(last)?;
            return Some(size.saturating_sub(len)..if len == 0 { 0 } else { size });
        }
        let first = number(first)?;
        if last.trim().is_empty() {
            return Some(first..size);
        }
        let last = number(last)?;
        (last >= first).then(|| first..size.min(last.saturating_add(1)))
    })();
    match parsed {
        None => Asked::All,
        Some(range) if range.start >= size || range.is_empty() => Asked::Beyond,
        Some(range) => Asked::Part(range),
    }
}

/// The type a player is told. Servers often say `application/octet-stream`,
/// which some players refuse, so the name's extension comes first.
fn content_type(name: &str, info: &FileInfo) -> HeaderValue {
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    let by_name = match extension.as_deref().unwrap_or_default() {
        "mp4" | "m4v" => Some("video/mp4"),
        "mov" => Some("video/quicktime"),
        "mkv" => Some("video/x-matroska"),
        "webm" => Some("video/webm"),
        "avi" => Some("video/x-msvideo"),
        "wmv" => Some("video/x-ms-wmv"),
        "flv" => Some("video/x-flv"),
        "ts" | "m2ts" | "mts" => Some("video/mp2t"),
        "mpg" | "mpeg" | "vob" => Some("video/mpeg"),
        "3gp" => Some("video/3gpp"),
        "ogv" | "ogm" => Some("video/ogg"),
        "mp3" => Some("audio/mpeg"),
        "m4a" => Some("audio/mp4"),
        "aac" => Some("audio/aac"),
        "flac" => Some("audio/flac"),
        "ogg" | "opus" | "oga" => Some("audio/ogg"),
        "wav" => Some("audio/wav"),
        _ => None,
    };
    let told = info.content_type.as_deref();
    let told = told.filter(|kind| kind.starts_with("video/") || kind.starts_with("audio/"));
    let kind = by_name.or(told).unwrap_or("video/mp4");
    HeaderValue::from_str(kind).unwrap_or(HeaderValue::from_static("video/mp4"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ranges_as_players_write_them() {
        let read = |text: &str| parse_range(text.as_bytes(), 1000);
        assert_eq!(read("bytes=0-1"), Asked::Part(0..2));
        assert_eq!(read("bytes=0-"), Asked::Part(0..1000));
        assert_eq!(read("bytes=200-"), Asked::Part(200..1000));
        assert_eq!(read("bytes=200-5000"), Asked::Part(200..1000));
        assert_eq!(read("bytes=-100"), Asked::Part(900..1000));
        assert_eq!(read("bytes=-5000"), Asked::Part(0..1000));
        assert_eq!(read("bytes=1000-"), Asked::Beyond);
        assert_eq!(read("bytes=-0"), Asked::Beyond);
        for odd in ["bytes=5-2", "bytes=a-b", "items=0-1", "bytes=0-1,5-6", ""] {
            assert_eq!(read(odd), Asked::All, "{odd}");
        }
    }

    #[test]
    fn names_the_type_by_extension_first() {
        let told = |name: &str, kind: &str| {
            let info = FileInfo { content_type: Some(kind.into()), ..FileInfo::default() };
            content_type(name, &info).to_str().unwrap().to_owned()
        };
        assert_eq!(told("a.MKV", "application/octet-stream"), "video/x-matroska");
        assert_eq!(told("a", "video/webm"), "video/webm");
        assert_eq!(told("a", "text/html"), "video/mp4");
        assert_eq!(told("第1集.mp4", ""), "video/mp4");
    }
}
