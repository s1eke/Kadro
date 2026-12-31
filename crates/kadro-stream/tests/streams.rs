//! The crate as the app uses it: a WebDAV folder, a file in it, and a player
//! that reads the address it is given.

mod android;
mod windows;

use std::{
    path::Path,
    pin::pin,
    sync::Arc,
    time::{Duration, Instant},
};

use android::{Film, Played, Player};
use futures_util::TryStreamExt;
use kadro_origin::{Conditions, Files, LoginKind, Origin, PASSWORD, USER, made};
use kadro_stream::{Access, Config, Dav, Error, Http, HttpFile, Playing, RemoteFile, Role, Streams};
use tempfile::{TempDir, tempdir};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    select,
    time::sleep,
};

const MIB: u64 = 1024 * 1024;

fn write(folder: &TempDir, path: impl AsRef<Path>, data: &[u8]) {
    let path = folder.path().join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
}

/// Reads `len` bytes at `start` as a player would: status and body.
async fn get(url: &str, start: u64, len: u64) -> (u16, Vec<u8>) {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    let mut line = TcpStream::connect(host).await.unwrap();
    let end = start + len - 1;
    let request = format!(
        "GET /{path} HTTP/1.1\r\nHost: {host}\r\nRange: bytes={start}-{end}\r\nConnection: close\r\n\r\n"
    );
    line.write_all(request.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    line.read_to_end(&mut answer).await.unwrap();
    let split = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&answer[..split]).into_owned();
    let status = head[9..12].parse().unwrap();
    (status, answer[split + 4..].to_vec())
}

fn url_file(origin: &Origin, path: &str) -> HttpFile {
    let url = origin.url(path).parse().unwrap();
    HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn browses_and_plays_from_a_webdav_server() {
    let folder = tempdir().unwrap();
    let film: Vec<u8> = (0..3 * MIB).map(|i| (i % 251) as u8).collect();
    write(&folder, "电影/第 1 季/Tom & Jerry [1080p] #1.mkv", &film);
    write(&folder, "电影/第 1 季/Tom & Jerry [1080p] #1.zh.srt", b"1\n00:00:01,000 --> 00:00:02,000\nHi\n");
    // On Windows no file has a question mark in its name.
    let odd = if cfg!(windows) { "100% real!.mp4" } else { "100% real?.mp4" };
    write(&folder, odd, b"x");
    for login in [LoginKind::Basic, LoginKind::Digest] {
        let conditions = Conditions { login: Some(login), ..Conditions::default() };
        let origin = Origin::start(Files::Folder(folder.path().to_owned()), conditions).await;
        let http = Http::new().unwrap();
        let address = origin.url("/");

        let stranger = Dav::new(http.clone(), &address, Access::default()).unwrap();
        assert_eq!(stranger.list("/").await, Err(Error::Unauthorized));

        let access = Access::with_login(USER, PASSWORD);
        let dav = Dav::new(http, &address, access).unwrap();
        let mut top = dav.list(dav.address().path()).await.unwrap();
        top.sort_by_key(|entry| !entry.folder);
        assert_eq!(top.len(), 2, "{top:?}");
        assert_eq!((top[0].name.as_str(), top[0].folder), ("电影", true));
        assert_eq!((top[1].name.as_str(), top[1].size), (odd, Some(1)));
        assert!(top[1].modified.unwrap() > 1_700_000_000_000);

        let season = dav.list(&top[0].path).await.unwrap();
        assert_eq!(season[0].name, "第 1 季");
        let files = dav.list(&season[0].path).await.unwrap();
        let named = |end: &str| files.iter().find(|file| file.name.ends_with(end)).unwrap();
        let subtitle = dav.read(&named(".srt").path, 1000).await.unwrap();
        assert!(subtitle.ends_with(b"Hi\n"));
        assert!(dav.read(&named(".srt").path, 10).await.is_err());

        let streams = Streams::start(None, 0).await.unwrap();
        let file = dav.file(&named(".mkv").path).unwrap();
        let ready = streams.open(file, None, Config::default()).await.unwrap();
        assert!(ready.cached);
        assert_eq!(ready.name.as_deref(), Some("Tom & Jerry [1080p] #1.mkv"));
        assert_eq!(ready.size, Some(3 * MIB));
        let (status, data) = get(&ready.url, 2 * MIB, 1000).await;
        assert_eq!(status, 206);
        assert!(data == film[2 * MIB as usize..][..1000]);

        streams.close(ready.id);
        assert_eq!(get(&ready.url, 0, 10).await.0, 404);
        assert_eq!(streams.progress(ready.id, 0.0), None);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn tells_progress_on_the_clock_of_the_player() {
    // 100 s at 1 MiB a second, over a line that carries 2 MiB a second.
    let origin = Origin::start(
        Files::one("/a.mkv", 100 * MIB),
        Conditions { total: Some(2 * MIB), ..Conditions::default() },
    )
    .await;
    let streams = Streams::start(None, 0).await.unwrap();
    let ready =
        streams.open(url_file(&origin, "/a.mkv"), Some("名字".into()), Config::default()).await.unwrap();
    assert_eq!(ready.name.as_deref(), Some("名字"));
    let playing = Playing { time: 0.0, rate: 1.0, duration: 100.0 };
    streams.playing(ready.id, playing);
    let url = ready.url.clone();
    let player = tokio::spawn(async move { get(&url, 0, 100 * MIB).await });
    sleep(Duration::from_secs(5)).await;

    let progress = streams.progress(ready.id, 0.0).unwrap();
    let first = &progress.buffered[0];
    assert_eq!(first.start, 0.0);
    assert!((6.0..13.0).contains(&first.end), "{progress:?}");
    assert!((1.5e6..2.6e6).contains(&progress.speed), "{progress:?}");
    // Twice the bitrate comes in: 2× is what this line can play.
    let fastest = progress.fastest.expect("measured by now");
    assert!((1.6..2.4).contains(&fastest), "{progress:?}");
    assert_eq!((progress.trouble, progress.failed), (None, None));

    // Dragged to 0:50, the place is there before the player asks.
    streams.aim(ready.id, Some(50.0));
    sleep(Duration::from_millis(1500)).await;
    let progress = streams.progress(ready.id, 0.0).unwrap();
    assert!(progress.buffered.iter().any(|time| time.start <= 50.0 && time.end > 50.0), "{progress:?}");
    let (_, data) = get(&ready.url, 50 * MIB, 1000).await;
    assert!(data == made(50 * MIB..50 * MIB + 1000));
    streams.close(ready.id);
    player.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn leaves_playlists_to_the_player_and_refuses_pages() {
    let folder = tempdir().unwrap();
    write(&folder, "live.m3u8", b"#EXTM3U\n#EXTINF:4,\na.ts\n");
    write(&folder, "page.html", b"<!doctype html><title>Log in</title>");
    write(&folder, "a.mp4", &[7; 5000]);
    let origin = Origin::start(Files::Folder(folder.path().to_owned()), Conditions::default()).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let live = streams.open(url_file(&origin, "/live.m3u8"), None, Config::default());
    let live = live.await.unwrap();
    assert!(!live.cached);
    assert_eq!(live.url, origin.url("/live.m3u8"));
    let page = streams.open(url_file(&origin, "/page.html"), None, Config::default());
    assert_eq!(page.await, Err(Error::NotMedia));
}

#[tokio::test(flavor = "multi_thread")]
async fn hands_on_what_never_ends() {
    let plain = Conditions { no_ranges: true, ..Conditions::default() };
    let origin = Origin::start(Files::one("/live.ts", 2 << 40), plain).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let live = streams.open(url_file(&origin, "/live.ts"), None, Config::default()).await.unwrap();
    assert!(!live.cached && !live.jumps);
    assert_eq!(streams.comes(live.id, 0.0), None);
    let mut line = TcpStream::connect(&live.url["http://".len()..][.."127.0.0.1:00000".len()]).await.unwrap();
    let path = &live.url["http://127.0.0.1:00000".len()..];
    line.write_all(format!("GET {path} HTTP/1.1\r\nHost: a\r\n\r\n").as_bytes()).await.unwrap();
    let mut answer = vec![0; MIB as usize];
    line.read_exact(&mut answer).await.unwrap();
    let head = answer.windows(4).position(|end| end == b"\r\n\r\n").unwrap() + 4;
    assert!(answer[head..] == made(0..MIB - head as u64));
    // Nobody else is to keep it.
    assert!(String::from_utf8_lossy(&answer[..head]).contains("cache-control: no-store\r\n"));
}

/// There is no room to keep them, and the server gives them from their beginning only.
#[tokio::test(flavor = "multi_thread")]
async fn tells_how_long_a_film_is_where_that_is_needed() {
    let films: [(&str, &[u8], bool); 6] = [
        ("cues.mkv", b"\x1a\x45\xdf\xa3", false),
        ("film.wmv", b"\x30\x26\xb2\x75", false),
        ("film.avi", b"RIFF\0\0\x30\0AVI LIST", true),
        ("song.wav", b"RIFF\0\0\x30\0WAVEfmt ", true),
        ("fast.mp4", b"\0\0\0\x0cftypisom\0\0\x10\0moov", false),
        ("late.mov", b"\0\0\0\x0cftypisom\0\x20\0\0mdat", true),
    ];
    let folder = tempdir().unwrap();
    let whole = |begins: &[u8]| [begins, &made(0..3 * MIB)].concat();
    films.iter().for_each(|(name, begins, _)| write(&folder, name, &whole(begins)));
    let plain = Conditions { no_ranges: true, ..Conditions::default() };
    let origin = Origin::start(Files::Folder(folder.path().to_owned()), plain).await;
    let streams = Streams::start(None, 0).await.unwrap();
    for (name, begins, needed) in films {
        for tells_size in [true, false] {
            let config = Config { memory: MIB, tells_size, ..Config::default() };
            let ready = streams.open(url_file(&origin, &format!("/{name}")), None, config).await.unwrap();
            let size = begins.len() as u64 + 3 * MIB;
            assert!(!ready.cached && !ready.jumps && ready.size == Some(size));
            let player = HttpFile::new(Http::new().unwrap(), ready.url.parse().unwrap(), Access::default());
            let opened = player.unwrap().open(0..u64::MAX).await.unwrap();
            assert_eq!(opened.info.size, (tells_size || needed).then_some(size), "{name}");
            let data: Vec<_> = opened.body.try_collect().await.unwrap();
            assert!(data.concat() == whole(begins), "{name}");
        }
    }
}

/// A film from a server without ranges, with its index in front.
#[tokio::test(flavor = "multi_thread")]
async fn tells_when_a_place_comes() {
    let folder = tempdir().unwrap();
    // 200 KB a second for two minutes, which takes six seconds.
    let all = film(120, 10, 20_000);
    write(&folder, "a.mp4", &all);
    let line = Conditions { no_ranges: true, total: Some(4_000_000), ..Conditions::default() };
    let origin = Origin::start(Files::Folder(folder.path().to_owned()), line).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let ready = streams.open(url_file(&origin, "/a.mp4"), None, Config::default()).await.unwrap();
    assert!(ready.cached && ready.jumps);
    let id = ready.id;
    sleep(Duration::from_secs(2)).await;
    let comes = |time: f64| streams.comes(id, time).unwrap();
    assert_eq!(comes(10.0), 0.0);
    // Two of five and a bit have gone by.
    assert!((2.0..4.2).contains(&comes(100.0)), "{}", comes(100.0));
    assert_eq!(streams.progress(id, 10.0).unwrap().wait, None);
    streams.go(id, 100.0, 1.0);
    let begun = Instant::now();
    // The player is told to stay where it is, and to go there for the last second.
    let session = streams.session(id).unwrap();
    assert!(session.is_far() && *session.held().borrow());
    let (_, nears, wait) = tokio::join!(
        session.arrives(),
        async {
            session.nears().await;
            begun.elapsed().as_secs_f64()
        },
        async {
            sleep(Duration::from_millis(500)).await;
            streams.progress(id, 100.0).unwrap().wait.unwrap()
        }
    );
    let took = begun.elapsed().as_secs_f64();
    assert!(took < 5.0 && (took - 0.5 - wait).abs() < 1.0, "{wait} s were told, after {took} s it was there");
    assert!((0.3..1.7).contains(&(took - nears)), "it is to go there after {nears} s of {took}");
    assert!(!*session.held().borrow());
    let mut file = streams.descriptor(id, Role::Player).unwrap();
    assert_eq!(file.read(20_000_000, &mut [0; 1000]).await, Ok(1000));
    assert!(begun.elapsed().as_secs_f64() < took + 0.1);
    assert_eq!(comes(95.0), 0.0);
    assert_eq!(origin.served().len(), 1);
    streams.close(id);
    assert_eq!(streams.comes(id, 10.0), None);
}

/// Asked again, such a server begins anew.
#[tokio::test(flavor = "multi_thread")]
async fn goes_on_with_what_comes_for_who_opens_it_again() {
    let line = Conditions { no_ranges: true, total: Some(8_000_000), ..Conditions::default() };
    let origin = Origin::start(Files::one("/a", 40 * MIB), line).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let open = |path: &str| streams.open(url_file(&origin, path), None, Config::default());
    let first = open("/a?1").await.unwrap();
    let mut far = streams.descriptor(first.id, Role::Player).unwrap();
    let waits = tokio::spawn(async move { far.read(30 * MIB, &mut [0; 100]).await });
    sleep(Duration::from_millis(500)).await;
    assert!(!waits.is_finished());
    streams.let_go(first.id);
    assert_eq!(waits.await.unwrap(), Err(Error::Closed));
    streams.close(first.id);

    let second = open("/a?1").await.unwrap();
    assert!(second.cached && second.jumps && second.id != first.id);
    assert_eq!(get(&first.url, 0, 10).await.0, 404);
    assert_eq!(origin.served().len(), 1);
    let begun = Instant::now();
    // It outlasts the moment that the first one stays for.
    assert!(get(&second.url, 24 * MIB, 1000).await == (206, made(24 * MIB..24 * MIB + 1000)));
    assert!((2.1..3.2).contains(&begun.elapsed().as_secs_f64()), "{:?}", begun.elapsed());
    assert_eq!(origin.served().len(), 1);

    // Another address may be another film.
    streams.close(second.id);
    let other = open("/a?2").await.unwrap();
    assert_eq!(origin.served().len(), 2);
    streams.close(other.id);
    sleep(Duration::from_millis(2500)).await;
    let sent = origin.sent();
    sleep(Duration::from_millis(500)).await;
    assert_eq!(origin.sent(), sent, "nobody has it open");
}

#[tokio::test(flavor = "multi_thread")]
async fn shows_how_a_small_file_begins() {
    let folder = tempdir().unwrap();
    write(&folder, "a.srt", b"1\n00:00:01,000 --> 00:00:02,000\nHi\n");
    let origin = Origin::start(Files::Folder(folder.path().to_owned()), Conditions::default()).await;
    for no_ranges in [false, true] {
        origin.change(|conditions| conditions.no_ranges = no_ranges);
        let there = url_file(&origin, "/a.srt");
        assert_eq!(there.beginning(4).await.unwrap(), b"1\n00");
        assert_eq!(there.beginning(4000).await.unwrap(), there.read(4000).await.unwrap());
        assert!(there.read(4).await.is_err());
        assert_eq!(url_file(&origin, "/b.srt").beginning(4).await, Err(Error::NotFound));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_look_fetches_little_more_than_it_reads() {
    let origin = Origin::start(Files::one("/a.mkv", 100 * MIB), Conditions::default()).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let ready = streams.open(url_file(&origin, "/a.mkv"), None, Config::default());
    let ready = ready.await.unwrap();
    // What opening the file and reading its index took.
    sleep(Duration::from_millis(500)).await;
    let before = origin.sent();
    let look = streams.look(ready.id).unwrap();
    let (status, data) = get(&look, 50 * MIB, 1000).await;
    assert_eq!(status, 206);
    assert!(data == made(50 * MIB..50 * MIB + 1000));
    sleep(Duration::from_millis(500)).await;
    let sent = origin.sent() - before;
    assert!(sent <= MIB, "{sent} bytes for a look");
    streams.close(ready.id);
    assert_eq!(streams.look(ready.id), None);
}

/// An MP4 of `seconds` with ten frames a second of `frame` bytes each, and a
/// keyframe every `gop` seconds.
fn film(seconds: u32, gop: u32, frame: u32) -> Vec<u8> {
    film_with(0, seconds, gop, frame)
}

/// The same with an index that is so many bytes longer.
fn film_with(more: usize, seconds: u32, gop: u32, frame: u32) -> Vec<u8> {
    fn atom(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
        let data = parts.concat();
        [&(data.len() as u32 + 8).to_be_bytes()[..], kind, &data].concat()
    }
    fn numbers(numbers: impl IntoIterator<Item = u32>) -> Vec<u8> {
        numbers.into_iter().flat_map(u32::to_be_bytes).collect()
    }
    let head = |media: u32| {
        let keyframes = seconds.div_ceil(gop);
        let tables = [
            atom(b"stts", &[&numbers([0, 1, seconds * 10, 1])]),
            atom(b"stss", &[&numbers([0, keyframes]), &numbers((0..keyframes).map(|n| n * gop * 10 + 1))]),
            // Every second is a chunk.
            atom(b"stsc", &[&numbers([0, 1, 1, 10, 1])]),
            atom(b"stsz", &[&numbers([0, frame, seconds * 10])]),
            atom(b"stco", &[&numbers([0, seconds]), &numbers((0..seconds).map(|n| media + n * 10 * frame))]),
        ];
        let minf = atom(b"minf", &[&atom(b"stbl", &[&tables.concat()])]);
        let hdlr = atom(b"hdlr", &[&numbers([0, 0]), b"vide", &[0; 12]]);
        let mdhd = atom(b"mdhd", &[&numbers([0, 0, 0, 10, seconds * 10, 0])]);
        let trak = atom(b"trak", &[&atom(b"mdia", &[&mdhd, &hdlr, &minf])]);
        let mvhd = atom(b"mvhd", &[&numbers([0, 0, 0, 1000, seconds * 1000]), &[0; 80]]);
        let udta = atom(b"udta", &[&vec![0; more]]);
        [atom(b"ftyp", &[b"isom\0\0\0\0"]), atom(b"moov", &[&mvhd, &trak, &udta])].concat()
    };
    let media = head(0).len() as u32 + 8;
    let mut film = head(media);
    film.extend((seconds * 10 * frame + 8).to_be_bytes());
    film.extend(b"mdat");
    film.resize((media + seconds * 10 * frame) as usize, 7);
    film
}

#[tokio::test(flavor = "multi_thread")]
async fn goes_on_at_the_keyframe_before_where_a_film_was_left() {
    let folder = tempdir().unwrap();
    // 200 KB a second, a keyframe every ten, or every forty.
    write(&folder, "a.mp4", &film(120, 10, 20_000));
    write(&folder, "b.mp4", &film(120, 40, 20_000));
    let slow =
        Conditions { delay: Duration::from_millis(50), total: Some(1_000_000), ..Conditions::default() };
    let origin = Origin::start(Files::Folder(folder.path().to_owned()), slow).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let open = async |name: &str| {
        let ready = streams.open(url_file(&origin, name), None, Config::default());
        ready.await.unwrap().id
    };
    let near = async |id: u32, time: f64, to: f64| {
        let place = streams.resume(id, time).await;
        assert!((place - to).abs() < 0.01, "{time} leads to {place}");
    };
    let id = open("/a.mp4").await;
    near(id, 78.0, 70.0).await;
    // Less than a second of film from there: no wait to speak of.
    near(id, 71.0, 71.0).await;
    // Whoever comes back again does not lose more every time.
    near(id, 70.005, 70.005).await;
    let mut file = streams.descriptor(id, Role::Player).unwrap();
    file.read(70 * 200_000, &mut vec![0; 2 * MIB as usize]).await.unwrap();
    near(id, 78.0, 78.0).await;
    // Half a minute is too much to see again.
    near(open("/b.mp4").await, 78.0, 78.0).await;
    streams.close(id);
    near(id, 78.0, 78.0).await;
}

/// A player that opens a film takes in its beginning, wherever it is sent: 128
/// packets of sound, and the pictures with them.
#[tokio::test(flavor = "multi_thread")]
async fn brings_the_beginning_then_the_place_and_nothing_else() {
    // A megabyte a second, a keyframe every ten.
    let folder = tempdir().unwrap();
    write(&folder, "a.mp4", &film(100, 10, 100_000));
    let slow =
        Conditions { delay: Duration::from_millis(50), total: Some(3_300_000), ..Conditions::default() };
    let origin = Origin::start(Files::Folder(folder.path().to_owned()), slow).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let ready = streams.open(url_file(&origin, "/a.mp4"), None, Config::default());
    let id = ready.await.unwrap().id;
    let begun = Instant::now();
    let place = streams.resume(id, 78.0).await;
    assert!((place - 70.0).abs() < 0.01, "{place}");
    streams.go(id, place, 1.0);
    let mut held = streams.session(id).unwrap().held();
    let mut file = streams.descriptor(id, Role::Player).unwrap();
    file.read(0, &mut vec![0; 2_900_000]).await.unwrap();
    // It had the line to itself, and what is needed there comes after it.
    let took = begun.elapsed();
    assert!(took < Duration::from_millis(1400), "{took:?}");
    // The line is known by now: it is to wait for all it needs on this one.
    assert!(*held.borrow_and_update());
    held.changed().await.unwrap();
    assert!(!*held.borrow());
    for request in origin.served() {
        let start = request.range.unwrap().start;
        let place = 69_900_000..76_000_000;
        assert!(start < 3_300_000 || place.contains(&start), "why {start}?");
    }
    // What it begins with there is here by then.
    let begun = Instant::now();
    file.read(70_005_000, &mut vec![0; 1_800_000]).await.unwrap();
    assert!(begun.elapsed() < Duration::from_millis(100), "{:?}", begun.elapsed());
}

/// Some take in more of it than most. That is no film running dry.
#[tokio::test(flavor = "multi_thread")]
async fn pauses_nobody_on_the_way_to_where_they_are_sent() {
    let folder = tempdir().unwrap();
    write(&folder, "a.mp4", &film(100, 10, 100_000));
    let slow =
        Conditions { delay: Duration::from_millis(50), total: Some(2_500_000), ..Conditions::default() };
    let origin = Origin::start(Files::Folder(folder.path().to_owned()), slow).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let ready = streams.open(url_file(&origin, "/a.mp4"), None, Config::default());
    let id = ready.await.unwrap().id;
    // Its index is read before it is sent anywhere, and then the player opens it.
    streams.resume(id, 70.0).await;
    streams.go(id, 70.0, 1.0);
    let mut held = streams.session(id).unwrap().held();
    let mut file = streams.descriptor(id, Role::Player).unwrap();
    file.read(0, &mut vec![0; 2_900_000]).await.unwrap();
    held.wait_for(|held| !held).await.unwrap();
    // Longer than what it begins with lasts.
    sleep(Duration::from_millis(1200)).await;
    let mut more = vec![0; 1_000_000];
    let mut reading = pin!(file.read(4_000_000, &mut more));
    loop {
        select! {
            read = &mut reading => break assert_eq!(read, Ok(1_000_000)),
            _ = held.changed() => assert!(!*held.borrow_and_update(), "it is only passing"),
        }
    }
}

/// Opens a film on a line some way off, and has it played for a while.
async fn opens(bitrate: u32, rate: f64, line: Conditions) -> Played {
    let folder = tempdir().unwrap();
    // That of a film of two hours.
    let index = 500_000;
    write(&folder, "a.mp4", &film_with(index, 30, 5, bitrate / 10));
    let line =
        Conditions { handshake: Duration::from_millis(100), delay: Duration::from_millis(100), ..line };
    let origin = Origin::start(Files::Folder(folder.path().to_owned()), line).await;
    let streams = Arc::new(Streams::start(None, 0).await.unwrap());
    let ready = streams.open(url_file(&origin, "/a.mp4"), None, Config::default());
    let id = ready.await.unwrap().id;
    let film = Film { rate, begins_at: index as u64, ..Film::new(bitrate.into()) };
    let mut player = Player::of(&streams, id, film);
    player.go(0.0, 0.0, false, Duration::from_secs(7)).await
}

/// Nothing is known about a line when a film is opened. It begins soon all the
/// same, and does not stop again.
#[tokio::test(flavor = "multi_thread")]
async fn plays_on_once_it_has_begun() {
    let all = |total| Conditions { total: Some(total), ..Conditions::default() };
    let each = |limit| Conditions { per_connection: Some(limit), ..Conditions::default() };
    // Bytes a second of film, the speed, the line, and how long it may take.
    let films = [
        ("usual", 390_000, 1.0, all(1_300_000), 2200),
        ("twice", 390_000, 2.0, all(1_300_000), 2700),
        ("limited", 390_000, 1.0, each(400_000), 2600),
        ("large", 3_000_000, 1.0, all(6_000_000), 2600),
        ("both", 3_000_000, 1.0, each(1_500_000), 3700),
    ];
    let films =
        films.map(|(name, bitrate, rate, line, most)| (name, tokio::spawn(opens(bitrate, rate, line)), most));
    for (name, played, most) in films {
        let played = played.await.unwrap();
        assert!(played.begun < Duration::from_millis(most), "{name}: {played:?}");
        assert!(played.pauses.is_empty(), "{name}: {played:?}");
        let stood = played.frozen + played.silent;
        assert!(stood < Duration::from_millis(100), "{name}: {played:?}");
    }
}

/// To show a moment, a player takes in all that is between it and the keyframe
/// before at once. What it needs soon is what comes after the moment.
#[tokio::test(flavor = "multi_thread")]
async fn plays_on_wherever_the_last_keyframe_is() {
    let bitrate = 500_000;
    let folder = tempdir().unwrap();
    write(&folder, "a.mp4", &film(100, 5, bitrate / 10));
    let line = Conditions {
        handshake: Duration::from_millis(40),
        delay: Duration::from_millis(40),
        per_connection: Some(500_000),
        total: Some(1_100_000),
        ..Conditions::default()
    };
    let origin = Origin::start(Files::Folder(folder.path().to_owned()), line).await;
    let streams = Arc::new(Streams::start(None, 0).await.unwrap());
    let ready = streams.open(url_file(&origin, "/a.mp4"), None, Config::default());
    let id = ready.await.unwrap().id;
    let film = Film { packet: 23, apart: Some(5000), ..Film::new(bitrate.into()) };
    let mut player = Player::of(&streams, id, film);
    player.go(0.0, 0.0, false, Duration::from_secs(4)).await;
    for time in [44.6, 79.2] {
        let played = player.go(time, 0.0, false, Duration::from_secs(3)).await;
        assert!(played.pauses.is_empty(), "{time}: {played:?}");
        let stood = played.frozen + played.silent;
        assert!(stood < Duration::from_millis(100), "{time}: {played:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn goes_to_the_keyframe_where_the_rest_would_take_long() {
    // 200 KB a second, a keyframe every ten.
    let folder = tempdir().unwrap();
    write(&folder, "a.mp4", &film(120, 10, 20_000));
    let slow = Conditions { total: Some(1_200_000), ..Conditions::default() };
    let origin = Origin::start(Files::Folder(folder.path().to_owned()), slow).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let ready = streams.open(url_file(&origin, "/a.mp4"), None, Config::default());
    let id = ready.await.unwrap().id;
    assert_eq!(streams.contents(id).await.unwrap().frame_rate, Some(10.0));
    // Nothing is known about the line yet: as exact as can be.
    assert_eq!(streams.landing(id, 78.0, 10.0), 78.0);

    let mut file = streams.descriptor(id, Role::Player).unwrap();
    file.read(0, &mut vec![0; 2 * MIB as usize]).await.unwrap();
    let near = |time: f64, slack: f64, to: f64| {
        let landing = streams.landing(id, time, slack);
        assert!((landing - to).abs() < 0.01, "{time} leads to {landing}");
    };
    // What is between it and the keyframe before would take a second to come.
    near(74.0, 10.0, 70.0);
    near(78.0, 10.0, 80.0);
    // Less than that is given, the way is short, or all is here.
    near(74.0, 3.0, 74.0);
    near(78.0, 1.0, 78.0);
    near(70.5, 10.0, 70.5);
    near(5.0, 10.0, 5.0);

    // At a keyframe the player begins as soon as it has what it reads. The
    // line is there for that alone.
    streams.playing(id, Playing { time: 5.0, rate: 1.0, duration: 0.0 });
    let mut held = streams.session(id).unwrap().held();
    let second = |n: u64| n * 200_000 + 5_000;
    let mut film = vec![0; 1_000_000];
    let begun = Instant::now();
    streams.go(id, streams.landing(id, 74.0, 10.0), 1.0);
    assert!(!*held.borrow());
    file.read(second(70), &mut film[..200_000]).await.unwrap();
    // All it needs to begin is 0.6 MB, and comes side by side.
    assert!(begun.elapsed() < Duration::from_millis(800), "{:?}", begun.elapsed());

    // Further on it pauses until all from the keyframe on is here, and what
    // it begins with.
    let begun = Instant::now();
    streams.go(id, 94.0, 1.0);
    assert!(*held.borrow_and_update());
    held.changed().await.unwrap();
    assert!(!*held.borrow());
    assert!(begun.elapsed() < Duration::from_millis(1800), "{:?}", begun.elapsed());
    let begun = Instant::now();
    file.read(second(90), &mut film).await.unwrap();
    assert!(begun.elapsed() < Duration::from_millis(100), "{:?}", begun.elapsed());
}
