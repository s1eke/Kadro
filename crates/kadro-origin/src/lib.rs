//! A file server with a bad connection.
//!
//! Kadro's tests play against it, and so can a real player: `cargo run -p
//! kadro-origin -- --help`. It serves a folder, or files made up on the spot
//! whose every byte is known, and behaves as badly as its [`Conditions`] say.
//!
//! It is for tests only: it reads any file under the folder it is given. It
//! writes none: one that is deleted is there again the next time.

mod secure;

use std::{
    collections::{BTreeMap, HashSet},
    convert::Infallible,
    io,
    net::SocketAddr,
    ops::Range,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, AtomicUsize, Ordering},
    },
    task::{Context, Poll},
    time::{Duration, SystemTime},
};

use bytes::Bytes;
use futures_util::{StreamExt, stream, stream::BoxStream};
use http_body_util::{BodyExt, Either, Full, StreamBody};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode,
    body::{Frame, Incoming},
    header::{self, HeaderValue},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use md5::{Digest, Md5};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::Instant,
};

/// How the server and the line to it behave.
#[derive(Clone, Debug, Default)]
pub struct Conditions {
    /// Speak HTTPS, with a certificate nobody vouches for.
    pub secure: bool,
    /// Added to every new connection: the round trips of TCP and TLS.
    pub handshake: Duration,
    /// Added to every request: the round trip, and the server's thinking.
    pub delay: Duration,
    /// Bytes a second for each connection.
    pub per_connection: Option<u64>,
    /// Bytes a second for all of them together.
    pub total: Option<u64>,
    /// Answer 503 to more requests than this at once.
    pub most_requests: Option<usize>,
    /// Break every n-th answer off after this many bytes.
    pub break_off: Option<(u32, u64)>,
    /// Go quiet, without hanging up, in every n-th answer after this many
    /// bytes.
    pub go_quiet: Option<(u32, u64)>,
    /// The same, in the first answer that comes to this place in a file.
    pub quiet_at: Option<u64>,
    /// Refuse everything, as when the server is down.
    pub down: bool,
    /// Do nothing at all, as a machine that sleeps, or one behind a line that is
    /// cut. Once it wakes up, it answers who is still waiting.
    pub asleep: bool,
    /// Ignore `Range`, as plain servers do.
    pub no_ranges: bool,
    /// Send every request on to a signed address, good for this many
    /// requests.
    pub redirect: Option<u32>,
    pub login: Option<LoginKind>,
    /// Tell of every part of a file sent, on the standard error.
    pub tell: bool,
}

/// The login the server asks for: always `kadro` and `sesame`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginKind {
    Basic,
    Digest,
}

pub const USER: &str = "kadro";
pub const PASSWORD: &str = "sesame";

/// What there is to serve.
#[derive(Clone, Debug)]
pub enum Files {
    /// Files made up on the spot: their paths and sizes.
    Made(BTreeMap<String, u64>),
    /// A folder on disk.
    Folder(PathBuf),
}

impl Files {
    /// One made-up file.
    pub fn one(path: &str, size: u64) -> Self {
        Files::Made(BTreeMap::from([(path.to_owned(), size)]))
    }
}

/// A request the server answered.
#[derive(Clone, Debug, PartialEq)]
pub struct Served {
    pub method: String,
    pub path: String,
    pub range: Option<Range<u64>>,
    pub status: u16,
}

/// The running server. It stops when dropped.
pub struct Origin {
    pub address: SocketAddr,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
}

struct Shared {
    files: Files,
    conditions: Mutex<Conditions>,
    log: Mutex<Vec<Served>>,
    sent: Mutex<u64>,
    /// When the line is free again.
    line: Mutex<Option<Instant>>,
    active: AtomicUsize,
    most_active: AtomicUsize,
    answers: AtomicU32,
    signature: AtomicU32,
    signature_uses: AtomicU32,
    nonces: AtomicU32,
    /// Files somebody asked to delete: they are only denied.
    gone: Mutex<HashSet<String>>,
    /// How many connections there were, and how many of them are cut.
    connections: AtomicU32,
    cut: AtomicU32,
}

type Body = Either<Full<Bytes>, StreamBody<BoxStream<'static, io::Result<Frame<Bytes>>>>>;

impl Origin {
    pub async fn start(files: Files, conditions: Conditions) -> Self {
        Self::listen(files, conditions, ([127, 0, 0, 1], 0).into())
            .await
            .expect("a port is free")
    }

    pub async fn listen(
        files: Files,
        conditions: Conditions,
        address: SocketAddr,
    ) -> io::Result<Self> {
        #[cfg(windows)]
        tick_often();
        let listener = TcpListener::bind(address).await?;
        let address = listener.local_addr()?;
        let shared = Arc::new(Shared {
            files,
            conditions: Mutex::new(conditions),
            log: Mutex::default(),
            sent: Mutex::default(),
            line: Mutex::default(),
            active: AtomicUsize::new(0),
            most_active: AtomicUsize::new(0),
            answers: AtomicU32::new(0),
            signature: AtomicU32::new(1),
            signature_uses: AtomicU32::new(0),
            nonces: AtomicU32::new(1),
            gone: Mutex::default(),
            connections: AtomicU32::new(0),
            cut: AtomicU32::new(0),
        });
        let serving = shared.clone();
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let _ = stream.set_nodelay(true);
                tokio::spawn(serving.clone().serve(stream));
            }
        });
        Ok(Origin {
            address,
            shared,
            task,
        })
    }

    /// The address of a path on this server.
    pub fn url(&self, path: &str) -> String {
        let secure = self.shared.conditions.lock().unwrap().secure;
        let scheme = if secure { "https" } else { "http" };
        format!("{scheme}://{}{path}", self.address)
    }

    /// Changes the conditions from the next request on.
    pub fn change(&self, change: impl FnOnce(&mut Conditions)) {
        change(&mut self.shared.conditions.lock().unwrap());
    }

    /// Has nothing get through any more on the connections there are, and tells
    /// nobody: as when a network is left for another. New ones are fine.
    pub fn cut(&self) {
        let all = self.shared.connections.load(Ordering::Relaxed);
        self.shared.cut.store(all, Ordering::Relaxed);
    }

    /// How many connections there were so far.
    pub fn connections(&self) -> u32 {
        self.shared.connections.load(Ordering::Relaxed)
    }

    /// Every request so far.
    pub fn served(&self) -> Vec<Served> {
        self.shared.log.lock().unwrap().clone()
    }

    /// Bytes of files sent so far.
    pub fn sent(&self) -> u64 {
        *self.shared.sent.lock().unwrap()
    }

    /// The most requests that were under way at once.
    pub fn most_active(&self) -> usize {
        self.shared.most_active.load(Ordering::Relaxed)
    }
}

impl Drop for Origin {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// What a plain web server says a file is, by its name.
fn content_type(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("mp4") => "video/mp4",
        Some("mkv") => "video/x-matroska",
        Some("m3u8") => "application/vnd.apple.mpegurl",
        Some("html") => "text/html; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// The bytes of made-up files: any stretch can be told right or wrong without
/// having the rest.
pub fn made(range: Range<u64>) -> Vec<u8> {
    range.map(made_byte).collect()
}

fn made_byte(at: u64) -> u8 {
    // SplitMix64, so that no two places look alike.
    let mut word = (at / 8).wrapping_add(0x9e37_79b9_7f4a_7c15);
    word = (word ^ word >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    word = (word ^ word >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    (word ^ word >> 31).to_le_bytes()[(at % 8) as usize]
}

/// Whether `data` is what a made-up file has at `at`.
pub fn is_made(at: u64, data: &[u8]) -> bool {
    data.iter()
        .zip(at..)
        .all(|(byte, at)| *byte == made_byte(at))
}

/// Counts a request while it is being answered.
struct Active(Arc<Shared>);

impl Active {
    fn new(shared: &Arc<Shared>) -> (Self, usize) {
        let now = shared.active.fetch_add(1, Ordering::Relaxed) + 1;
        shared.most_active.fetch_max(now, Ordering::Relaxed);
        (Active(shared.clone()), now)
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A connection, until it is cut.
struct Socket {
    stream: TcpStream,
    number: u32,
    shared: Arc<Shared>,
}

impl Socket {
    /// The stream, as long as something gets through.
    fn open(&mut self) -> Option<Pin<&mut TcpStream>> {
        let cut = self.shared.cut.load(Ordering::Relaxed);
        (self.number > cut).then(|| Pin::new(&mut self.stream))
    }
}

impl AsyncRead for Socket {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        self.open().map_or(Poll::Pending, |stream| stream.poll_read(cx, buf))
    }
}

impl AsyncWrite for Socket {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.open().map_or(Poll::Pending, |stream| stream.poll_write(cx, data))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.open().map_or(Poll::Pending, |stream| stream.poll_flush(cx))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.open().map_or(Poll::Pending, |stream| stream.poll_shutdown(cx))
    }
}

/// What a path names.
enum Found {
    File { size: u64, modified: SystemTime },
    Folder(Vec<Listed>),
    Nothing,
}

struct Listed {
    name: String,
    folder: bool,
    size: u64,
    modified: SystemTime,
}

impl Shared {
    async fn serve(self: Arc<Self>, stream: TcpStream) {
        let socket = Socket {
            stream,
            number: self.connections.fetch_add(1, Ordering::Relaxed) + 1,
            shared: self.clone(),
        };
        self.awake().await;
        let conditions = self.conditions.lock().unwrap().clone();
        tokio::time::sleep(conditions.handshake).await;
        let service = service_fn(move |request| {
            let shared = self.clone();
            async move { Ok::<_, Infallible>(shared.answer(request).await) }
        });
        let server = http1::Builder::new();
        // Whatever ends a connection, a new one can be made.
        let _ = if !conditions.secure {
            server.serve_connection(TokioIo::new(socket), service).await
        } else if let Ok(stream) = secure::accept(socket).await {
            server.serve_connection(TokioIo::new(stream), service).await
        } else {
            Ok(())
        };
    }

    async fn answer(self: Arc<Self>, request: Request<Incoming>) -> Response<Body> {
        self.awake().await;
        let (active, now) = Active::new(&self);
        let conditions = self.conditions.lock().unwrap().clone();
        let method = request.method().clone();
        let path = request.uri().path().to_owned();
        let query = request.uri().query().unwrap_or_default().to_owned();
        let headers = request.headers().clone();
        // A request's body is read, or the connection cannot be used again.
        let _ = request.into_body().collect().await;

        tokio::time::sleep(conditions.delay).await;
        let range = range_of(&headers);
        let mut response = self
            .respond(&conditions, now, &method, &path, &query, &headers, active)
            .await;
        response
            .headers_mut()
            .insert(header::SERVER, HeaderValue::from_static("kadro-origin"));
        self.log.lock().unwrap().push(Served {
            method: method.to_string(),
            path,
            range: range.map(|(start, end)| start..end.unwrap_or(u64::MAX)),
            status: response.status().as_u16(),
        });
        response
    }

    #[allow(clippy::too_many_arguments)]
    async fn respond(
        self: &Arc<Self>,
        conditions: &Conditions,
        now: usize,
        method: &Method,
        path: &str,
        query: &str,
        headers: &HeaderMap,
        active: Active,
    ) -> Response<Body> {
        if conditions.down {
            return plain(StatusCode::BAD_GATEWAY);
        }
        if conditions.most_requests.is_some_and(|most| now > most) {
            return plain(StatusCode::SERVICE_UNAVAILABLE);
        }
        let signed = query.strip_prefix("signature=");
        if let Some(kind) = conditions.login
            && signed.is_none()
            && let Err(ask) = self.check_login(kind, method, headers)
        {
            let mut response = plain(StatusCode::UNAUTHORIZED);
            let ask = HeaderValue::from_str(&ask).expect("a plain header");
            response.headers_mut().insert(header::WWW_AUTHENTICATE, ask);
            return response;
        }
        if let Some(good_for) = conditions.redirect
            && method == Method::GET
        {
            let current = self.signature.load(Ordering::Relaxed);
            match signed.and_then(|text| text.parse::<u32>().ok()) {
                None => {
                    let mut response = plain(StatusCode::FOUND);
                    let to = format!("{path}?signature={current}");
                    let to = HeaderValue::from_str(&to).expect("a plain header");
                    response.headers_mut().insert(header::LOCATION, to);
                    return response;
                }
                Some(signature) if signature == current => {
                    let uses = self.signature_uses.fetch_add(1, Ordering::Relaxed) + 1;
                    if uses >= good_for {
                        self.signature.fetch_add(1, Ordering::Relaxed);
                        self.signature_uses.store(0, Ordering::Relaxed);
                    }
                }
                Some(_) => return plain(StatusCode::FORBIDDEN),
            }
        }
        let name = percent_encoding::percent_decode_str(path)
            .decode_utf8_lossy()
            .into_owned();
        if method == Method::DELETE {
            self.gone.lock().unwrap().insert(name);
            return plain(StatusCode::NO_CONTENT);
        }
        if self.gone.lock().unwrap().contains(&name) {
            return plain(StatusCode::NOT_FOUND);
        }
        let found = self.find(&name).await;
        match (method.as_str(), found) {
            (_, Found::Nothing) => plain(StatusCode::NOT_FOUND),
            ("PROPFIND", found) => {
                let deep = headers.get("depth").is_some_and(|depth| depth != "0");
                listing(&name, &found, deep)
            }
            ("GET" | "HEAD", Found::File { size, modified }) => {
                let head = method == Method::HEAD;
                let range = range_of(headers).filter(|_| !conditions.no_ranges);
                self.file(conditions, &name, size, modified, range, head, active)
            }
            ("OPTIONS", _) => {
                let mut response = plain(StatusCode::OK);
                response
                    .headers_mut()
                    .insert("dav", HeaderValue::from_static("1"));
                response
            }
            _ => plain(StatusCode::METHOD_NOT_ALLOWED),
        }
    }

    async fn find(&self, name: &str) -> Found {
        match &self.files {
            Files::Made(files) => {
                let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
                if let Some(size) = files.get(name) {
                    return Found::File {
                        size: *size,
                        modified,
                    };
                }
                let folder = format!("{}/", name.trim_end_matches('/'));
                let mut listed = BTreeMap::new();
                for (path, size) in files {
                    let Some(rest) = path.strip_prefix(&folder) else {
                        continue;
                    };
                    let (name, inner) = match rest.split_once('/') {
                        Some((name, _)) => (name, true),
                        None => (rest, false),
                    };
                    listed.insert(name.to_owned(), (inner, *size));
                }
                if listed.is_empty() && folder != "/" {
                    return Found::Nothing;
                }
                Found::Folder(
                    listed
                        .into_iter()
                        .map(|(name, (folder, size))| Listed {
                            name,
                            folder,
                            size: if folder { 0 } else { size },
                            modified,
                        })
                        .collect(),
                )
            }
            Files::Folder(root) => {
                if name.split('/').any(|part| part == "..") {
                    return Found::Nothing;
                }
                let path = root.join(name.trim_start_matches('/'));
                let Ok(about) = tokio::fs::metadata(&path).await else {
                    return Found::Nothing;
                };
                let modified = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                if about.is_file() {
                    return Found::File {
                        size: about.len(),
                        modified,
                    };
                }
                let mut listed = Vec::new();
                if let Ok(mut entries) = tokio::fs::read_dir(&path).await {
                    while let Ok(Some(entry)) = entries.next_entry().await {
                        if let Ok(about) = tokio::fs::metadata(entry.path()).await {
                            listed.push(Listed {
                                name: entry.file_name().to_string_lossy().into_owned(),
                                folder: about.is_dir(),
                                size: about.len(),
                                modified: about.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                            });
                        }
                    }
                }
                Found::Folder(listed)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn file(
        self: &Arc<Self>,
        conditions: &Conditions,
        name: &str,
        size: u64,
        modified: SystemTime,
        range: Option<(u64, Option<u64>)>,
        head: bool,
        active: Active,
    ) -> Response<Body> {
        let (status, range) = match range {
            None => (StatusCode::OK, 0..size),
            Some((start, _)) if start >= size => {
                return plain(StatusCode::RANGE_NOT_SATISFIABLE);
            }
            Some((start, end)) => (
                StatusCode::PARTIAL_CONTENT,
                start..end.unwrap_or(size).min(size),
            ),
        };
        let answer = self.answers.fetch_add(1, Ordering::Relaxed) + 1;
        let every = |rule: Option<(u32, u64)>| {
            rule.filter(|(n, _)| answer.is_multiple_of(*n))
                .map(|(_, after)| after)
        };
        let source = match &self.files {
            Files::Made(_) => Source::Made,
            Files::Folder(root) => Source::File(root.join(name.trim_start_matches('/')), None),
        };
        let body = Sending {
            shared: self.clone(),
            source,
            at: range.start,
            end: range.end,
            begun: (range.start, Instant::now()),
            sent: 0,
            tell: conditions.tell && !head,
            per_connection: conditions.per_connection,
            free: Instant::now(),
            break_off: every(conditions.break_off),
            go_quiet: every(conditions.go_quiet),
            _active: active,
        };
        let mut response = Response::new(if head {
            Either::Left(Full::default())
        } else {
            Either::Right(StreamBody::new(
                stream::unfold(Some(body), |body| async move {
                    let mut body = body?;
                    match body.next().await {
                        Ok(Some(data)) => Some((Ok(Frame::data(data)), Some(body))),
                        Ok(None) => None,
                        Err(error) => Some((Err(error), None)),
                    }
                })
                .boxed(),
            ))
        });
        *response.status_mut() = status;
        let headers = response.headers_mut();
        let mut add = |name, value: String| {
            headers.insert(name, HeaderValue::from_str(&value).expect("a plain header"));
        };
        add(header::CONTENT_LENGTH, (range.end - range.start).to_string());
        add(header::CONTENT_TYPE, content_type(name).into());
        add(header::LAST_MODIFIED, httpdate::fmt_http_date(modified));
        if !conditions.no_ranges {
            add(header::ACCEPT_RANGES, "bytes".into());
        }
        if status == StatusCode::PARTIAL_CONTENT {
            let range = format!("bytes {}-{}/{size}", range.start, range.end - 1);
            add(header::CONTENT_RANGE, range);
        }
        response
    }

    async fn awake(&self) {
        while self.conditions.lock().unwrap().asleep {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Whether this is where an answer is to go quiet. The next one gets past.
    fn goes_quiet(&self, range: Range<u64>) -> bool {
        let mut conditions = self.conditions.lock().unwrap();
        conditions.quiet_at.take_if(|at| range.contains(at)).is_some()
    }

    /// Waits until `len` more bytes fit through the shared line.
    async fn wait_for_line(&self, len: u64) {
        let Some(total) = self.conditions.lock().unwrap().total else {
            return;
        };
        let turn = {
            let mut line = self.line.lock().unwrap();
            let start = line.map_or_else(Instant::now, from);
            let end = start + Duration::from_secs_f64(len as f64 / total as f64);
            *line = Some(end);
            end
        };
        tokio::time::sleep_until(turn).await;
    }

    fn check_login(
        &self,
        kind: LoginKind,
        method: &Method,
        headers: &HeaderMap,
    ) -> Result<(), String> {
        let given = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        match kind {
            // kadro:sesame
            LoginKind::Basic if given == "Basic a2Fkcm86c2VzYW1l" => Ok(()),
            LoginKind::Basic => Err("Basic realm=\"origin\"".into()),
            LoginKind::Digest => {
                let field = |name: &str| {
                    let rest = given.split_once(&format!("{name}="))?.1;
                    let rest = rest.strip_prefix('"').unwrap_or(rest);
                    rest.split(['"', ',']).next()
                };
                let right = (|| {
                    let hash = |text: String| -> String {
                        let hash = Md5::digest(text);
                        hash.iter().map(|byte| format!("{byte:02x}")).collect()
                    };
                    let secret = hash(format!("{USER}:origin:{PASSWORD}"));
                    let request = hash(format!("{method}:{}", field("uri")?));
                    let (nonce, count) = (field("nonce")?, field("nc")?);
                    let client = field("cnonce")?;
                    let wanted =
                        hash(format!("{secret}:{nonce}:{count}:{client}:auth:{request}"));
                    Some(field("response")? == wanted)
                })();
                if right == Some(true) {
                    return Ok(());
                }
                let nonce = self.nonces.fetch_add(1, Ordering::Relaxed);
                Err(format!(
                    "Digest realm=\"origin\", qop=\"auth\", nonce=\"n{nonce}\""
                ))
            }
        }
    }
}

enum Source {
    Made,
    File(PathBuf, Option<tokio::fs::File>),
}

/// An answer on its way out.
struct Sending {
    shared: Arc<Shared>,
    source: Source,
    at: u64,
    end: u64,
    begun: (u64, Instant),
    sent: u64,
    tell: bool,
    per_connection: Option<u64>,
    /// When this connection may send again.
    free: Instant,
    break_off: Option<u64>,
    go_quiet: Option<u64>,
    _active: Active,
}

impl Drop for Sending {
    fn drop(&mut self) {
        if self.tell {
            let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
            let now = now.unwrap_or_default().as_secs_f64();
            let (from, begun) = self.begun;
            let took = begun.elapsed().as_secs_f64();
            eprintln!(
                "{:.2} to {now:.2}: {} of {} KiB from {} KiB on",
                now - took,
                self.sent / 1024,
                (self.end - from) / 1024,
                from / 1024,
            );
        }
    }
}

impl Sending {
    async fn next(&mut self) -> io::Result<Option<Bytes>> {
        let len = (self.end - self.at).min(16 * 1024);
        if len == 0 {
            return Ok(None);
        }
        if self.break_off.is_some_and(|after| self.sent >= after) {
            return Err(io::ErrorKind::ConnectionReset.into());
        }
        let quiet = self.go_quiet.is_some_and(|after| self.sent >= after);
        if quiet || self.shared.goes_quiet(self.at..self.at + len) {
            std::future::pending::<()>().await;
        }
        self.shared.awake().await;
        self.shared.wait_for_line(len).await;
        if let Some(rate) = self.per_connection {
            self.free = from(self.free) + Duration::from_secs_f64(len as f64 / rate as f64);
            tokio::time::sleep_until(self.free).await;
        }
        let range = self.at..self.at + len;
        let data = match &mut self.source {
            Source::Made => made(range),
            Source::File(path, open) => {
                let file = match open {
                    Some(file) => file,
                    None => {
                        let mut file = tokio::fs::File::open(path).await?;
                        file.seek(io::SeekFrom::Start(self.at)).await?;
                        open.insert(file)
                    }
                };
                let mut data = vec![0; len as usize];
                file.read_exact(&mut data).await?;
                data
            }
        };
        self.at += len;
        self.sent += len;
        *self.shared.sent.lock().unwrap() += len;
        Ok(Some(Bytes::from(data)))
    }
}

/// When the next piece takes a line that is free at `free`. Whoever wakes up a
/// little late makes up for it: a line that lost as much with every piece would be
/// slower than it was asked to be.
fn from(free: Instant) -> Instant {
    let now = Instant::now();
    if now.saturating_duration_since(free) < Duration::from_millis(20) { free } else { now }
}

/// Has this program woken up when it asked for it. By itself the clock of Windows
/// ticks every 16 ms, and nobody wakes up between two ticks.
#[cfg(windows)]
fn tick_often() {
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn timeBeginPeriod(milliseconds: u32) -> u32;
    }
    // SAFETY: it takes a number, and nothing else.
    unsafe { timeBeginPeriod(1) };
}

/// `Range: bytes=a-b` as where it starts and, exclusive, where it ends.
fn range_of(headers: &HeaderMap) -> Option<(u64, Option<u64>)> {
    let text = headers.get(header::RANGE)?.to_str().ok()?;
    let (start, end) = text.strip_prefix("bytes=")?.split_once('-')?;
    let end = match end {
        "" => None,
        end => Some(end.parse::<u64>().ok()? + 1),
    };
    Some((start.parse().ok()?, end))
}

fn plain(status: StatusCode) -> Response<Body> {
    let mut response = Response::new(Either::Left(Full::default()));
    *response.status_mut() = status;
    response
}

/// A WebDAV multi-status answer.
fn listing(name: &str, found: &Found, deep: bool) -> Response<Body> {
    use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
    const PATH: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'/')
        .remove(b'.')
        .remove(b'-')
        .remove(b'_');
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:multistatus xmlns:D=\"DAV:\">\n",
    );
    let mut entry = |path: &str, folder: bool, size: u64, modified: SystemTime| {
        let path = utf8_percent_encode(path, PATH);
        let slash = if folder && !path.to_string().ends_with('/') {
            "/"
        } else {
            ""
        };
        let kind = if folder { "<D:collection/>" } else { "" };
        let length = if folder {
            String::new()
        } else {
            format!("<D:getcontentlength>{size}</D:getcontentlength>")
        };
        let modified = httpdate::fmt_http_date(modified);
        xml += &format!(
            "<D:response><D:href>{path}{slash}</D:href><D:propstat><D:prop>\
             <D:resourcetype>{kind}</D:resourcetype>{length}\
             <D:getlastmodified>{modified}</D:getlastmodified>\
             </D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>\n"
        );
    };
    match found {
        Found::File { size, modified } => entry(name, false, *size, *modified),
        Found::Folder(listed) => {
            entry(name, true, 0, SystemTime::now());
            let folder = name.trim_end_matches('/');
            for file in listed.iter().filter(|_| deep) {
                let path = format!("{folder}/{}", file.name);
                entry(&path, file.folder, file.size, file.modified);
            }
        }
        Found::Nothing => unreachable!("answered with 404"),
    }
    xml += "</D:multistatus>\n";
    let mut response = Response::new(Either::Left(Full::from(xml)));
    *response.status_mut() = StatusCode::MULTI_STATUS;
    let kind = HeaderValue::from_static("application/xml; charset=utf-8");
    response.headers_mut().insert(header::CONTENT_TYPE, kind);
    response
}
