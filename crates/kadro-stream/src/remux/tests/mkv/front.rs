//! A film as it is, with an index in front, as GStreamer's source asks for it.

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

use super::*;
use crate::index::mkv::{Head, elements, find};

const INFO: u32 = 0x1549_a966;
const TRACKS: u32 = 0x1654_ae6b;
const CUES: u32 = 0x1c53_bb6b;
const CUE_POINT: u32 = 0xbb;

/// An answer: its code, the size it tells, and what is in it.
type Answer = (u16, u64, Vec<u8>);

/// Asks for all there is, or for what there is from a place on.
async fn get(url: &str, from: Option<u64>) -> Answer {
    ask(url, from.map(|from| (from, String::new()))).await
}

/// The same, or for some bytes from there on.
async fn ask(url: &str, range: Option<(u64, String)>) -> Answer {
    let (host, path) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
    let from = range.as_ref().map(|(from, _)| *from);
    let range = range.map(|(from, last)| format!("Range: bytes={from}-{last}\r\n")).unwrap_or_default();
    let mut line = TcpStream::connect(host).await.unwrap();
    let request = format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{range}\r\n");
    line.write_all(request.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    line.read_to_end(&mut answer).await.unwrap();
    let head = answer.windows(4).position(|bytes| bytes == b"\r\n\r\n").unwrap() + 4;
    let body = answer.split_off(head);
    let head = String::from_utf8(answer).unwrap().to_ascii_lowercase();
    let told = |name: &str| head.lines().find_map(|line| line.strip_prefix(name)).map(str::trim);
    let code = head.split(' ').nth(1).unwrap().parse().unwrap();
    let size = match (told("content-range:"), told("content-length:")) {
        (Some(range), len) => {
            let (range, size) = range.strip_prefix("bytes ").unwrap().split_once('/').unwrap();
            if code == 206 {
                let from = from.unwrap();
                assert_eq!(range, format!("{from}-{}", from + body.len() as u64 - 1));
                assert_eq!(len.unwrap(), body.len().to_string());
            }
            size.parse().unwrap()
        }
        (None, len) => len.unwrap().parse().unwrap(),
    };
    (code, size, body)
}

fn places_of(all: &[u8], mark: &[u8]) -> Vec<u64> {
    all.windows(mark.len()).zip(0..).filter(|(bytes, _)| *bytes == mark).map(|(_, at)| at).collect()
}

/// What the player reads at first: the moments of the index and their addresses, and where
/// the film begins behind it. The film is told how long it is, if it does not say so.
fn index_of(file: &[u8], all: &[u8], told: &[u8]) -> (Vec<(u64, u64)>, usize) {
    let ebml = Head::read(file).unwrap();
    let segment = (ebml.header + ebml.len.unwrap()) as usize;
    let head = Head::read(&file[segment..]).unwrap();
    assert_eq!((head.id, head.len), (SEGMENT, None));
    let begins = segment + head.header as usize;
    let first = places_of(file, &CLUSTER.to_be_bytes())[0] as usize;
    let parts: Vec<_> = elements(&file[begins..first]).collect();
    assert_eq!(parts.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [INFO, TRACKS, CUES]);
    // What it says of the film and of its tracks is as it was.
    for (data, told) in [(parts[0].1, told), (parts[1].1, &[])] {
        let data = data.strip_suffix(told).expect("how long it is");
        assert!(all.windows(data.len()).any(|bytes| bytes == data));
    }
    let cue = |(id, cue): (u32, &[u8])| {
        assert_eq!(id, CUE_POINT);
        let place = find(cue, 0xb7).unwrap();
        assert_eq!(find(place, 0xf7).map(value), Some(PICTURES));
        (value(find(cue, 0xb3).unwrap()), begins as u64 + value(find(place, 0xf1).unwrap()))
    };
    (elements(parts[2].1).map(cue).collect(), first)
}

/// Goes to every moment of a film without an index.
async fn check(recipe: Recipe, what: &str) {
    let scale = recipe.scale as u64;
    let seconds = recipe.seconds as u64;
    let told = if recipe.length == Length::Told { Vec::new() } else { recipe.duration() };
    let made = recipe.make();
    let all = std::fs::read(made.path()).unwrap();
    let clusters = places_of(&all, &CLUSTER.to_be_bytes());
    let origin = Origin::start(Files::Folder(made.dir.path().to_owned()), Conditions::default()).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let file =
        HttpFile::new(Http::new().unwrap(), origin.url("/film.mkv").parse().unwrap(), Access::default());
    let ready = streams.open(file.unwrap(), None, Config::default()).await.unwrap();
    assert!(streams.list(ready.id).await, "{what}");

    let (code, size, file) = get(&ready.url, None).await;
    assert_eq!((code, size), (200, file.len() as u64), "{what}");
    let (cues, first) = index_of(&file, &all, &told);
    assert!(file[first..] == all[clusters[0] as usize..], "{what}");
    assert_eq!(cues.len() as u64, seconds * 4, "{what}");
    assert_eq!(cues[0], (0, first as u64), "{what}");
    let every = |cue: &(u64, u64)| cue.0 * scale / 1_000_000;
    assert!(cues.iter().zip(0..).all(|(cue, at)| every(cue) == at * 250), "{what}");

    let keys = made.pictures.iter().filter(|(_, _, flags, _)| *flags == KEY);
    let keys: HashMap<_, _> = keys.map(|(_, time, _, data)| (*time, places_of(&all, data)[0])).collect();
    // From the middle on, then from the beginning.
    let end = size;
    for (cue, at) in cues.iter().zip(0..).cycle().skip(cues.len() / 2).take(cues.len()) {
        // Nobody goes to where they were told that nothing is.
        assert!(cue.1 < end, "{what}: {at}");
        let (code, size, begins) = ask(&ready.url, Some((cue.1, (cue.1 + 499).to_string()))).await;
        // It begins with the last keyframe that is shown by then, and with its cluster.
        let moment = every(cue) as i64;
        let key = made.pictures.iter().rfind(|(_, time, flags, _)| *flags == KEY && *time <= moment);
        let key = keys[&key.unwrap().1];
        let place = *clusters.iter().rfind(|cluster| **cluster < key).unwrap();
        let rest = &all[place as usize..];
        assert_eq!((code, size), (206, cue.1 + rest.len() as u64), "{what}: {at}");
        assert!(size > cues.last().unwrap().1, "{what}: {at}");
        assert!(begins == rest[..500], "{what}: {at}");
        if at % 16 != 7 {
            continue;
        }
        let (code, size, found) = get(&ready.url, Some(cue.1)).await;
        assert_eq!((code, size), (206, cue.1 + rest.len() as u64), "{what}: {at}");
        assert!(found == rest, "{what}: {at}");
        // When its connection breaks, the player goes on from there.
        let (code, size, rest) = get(&ready.url, Some(cue.1 + 1001)).await;
        assert_eq!((code, size), (206, cue.1 + found.len() as u64), "{what}: {at}");
        assert!(rest == found[1001..], "{what}: {at}");
    }

    // Whoever takes pictures goes to one moment after the other, and does not disturb the player.
    let look = streams.look(ready.id).unwrap();
    let (_, _, last) = get(&ready.url, Some(cues[20].1)).await;
    assert!(all.ends_with(&get(&look, Some(cues[3].1)).await.2));
    assert_eq!(get(&look, Some(cues[3].1 + 1001)).await.0, 416);
    assert!(get(&ready.url, Some(cues[20].1 + 1001)).await.2 == last[1001..], "{what}");
    assert_eq!(get(&ready.url, Some(cues[20].1 + last.len() as u64)).await.0, 416);
    assert_eq!(get(&ready.url, Some(1 << 50)).await.0, 416);
    streams.close(ready.id);
}

#[tokio::test(flavor = "multi_thread")]
async fn gives_a_film_as_it_is_from_every_moment_on() {
    let plain = || Recipe { cued: Cued::Never, sounds: &[PLAIN], seconds: 24, ..Recipe::default() };
    check(plain(), "plain").await;
    check(Recipe { groups: true, ..plain() }, "in groups").await;
    check(Recipe { open: true, ..plain() }, "with pictures made of two groups").await;
    check(Recipe { live: true, cluster: 900, ..plain() }, "without lengths").await;
    check(Recipe { scale: 100_000, cluster: 3000, ..plain() }, "in finer ticks").await;
    check(Recipe { group: 7, cluster: 5000, ..plain() }, "many keyframes in a cluster").await;
    check(Recipe { group: 260, cluster: 900, ..plain() }, "few keyframes").await;
    check(Recipe { group: 10_000, ..plain() }, "only one keyframe").await;
    let recording = |length| Recipe { length, live: true, cluster: 4000, group: 100, ..plain() };
    check(recording(Length::Untold), "a recording").await;
    check(recording(Length::Zero), "a recording of no length").await;
}

/// Opens a film for a player that jumps by an index. Whether it can.
async fn lists(origin: &Origin, streams: &Streams, name: &str) -> (u32, String, bool) {
    let file = HttpFile::new(Http::new().unwrap(), origin.url(name).parse().unwrap(), Access::default());
    let ready = streams.open(file.unwrap(), None, Config::default()).await.unwrap();
    let lists = streams.list(ready.id).await;
    (ready.id, ready.url, lists)
}

#[tokio::test(flavor = "multi_thread")]
async fn leaves_what_has_an_index_as_it_is() {
    let streams = Streams::start(None, 0).await.unwrap();
    for (cued, cut, expected) in [
        (Cued::First, 0, false),
        (Cued::Last, 0, false),
        // It says where its index was.
        (Cued::Last, 5000, true),
        (Cued::Never, 0, true),
    ] {
        let made = Recipe { cued, sounds: &[PLAIN], ..Recipe::default() }.make();
        let mut all = std::fs::read(made.path()).unwrap();
        all.truncate(all.len() - cut);
        std::fs::write(made.path(), &all).unwrap();
        let origin = Origin::start(Files::Folder(made.dir.path().to_owned()), Conditions::default()).await;
        let (id, url, jumps) = lists(&origin, &streams, "/film.mkv").await;
        assert!(jumps);
        let (.., file) = get(&url, None).await;
        assert_eq!(file == all, !expected);
        // Once is enough.
        assert!(streams.list(id).await && get(&url, None).await.2 == file);
        streams.close(id);
        assert!(!streams.list(id).await);
    }
    // Another kind of film.
    let made = usual(4);
    let origin = Origin::start(Files::Folder(made.dir.path().to_owned()), Conditions::default()).await;
    let (_, url, jumps) = lists(&origin, &streams, "/film.ts").await;
    assert!(jumps && get(&url, None).await.2 == std::fs::read(made.dir.path().join("film.ts")).unwrap());
}

/// How long it is tells its end, and that comes last.
#[tokio::test(flavor = "multi_thread")]
async fn begins_a_recording_that_comes_in_order_without_an_index() {
    let recording = Recipe { cued: Cued::Never, live: true, length: Length::Untold, ..Recipe::default() };
    let made = Recipe { sounds: &[PLAIN], seconds: 60, ..recording }.make();
    let all = std::fs::read(made.path()).unwrap();
    // All of it takes three seconds.
    let line = Conditions { no_ranges: true, total: Some(all.len() as u64 / 3), ..Conditions::default() };
    let origin = Origin::start(Files::Folder(made.dir.path().to_owned()), line).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let begun = Instant::now();
    let (id, url, jumps) = lists(&origin, &streams, "/film.mkv").await;
    assert!(!jumps && begun.elapsed() < Duration::from_millis(500), "{:?}", begun.elapsed());
    assert!(get(&url, None).await.2 == all);
    // Once it is here, who opens it anew gets one.
    streams.close(id);
    let (id, url, jumps) = lists(&origin, &streams, "/film.mkv").await;
    assert!(jumps && begun.elapsed() < Duration::from_millis(4500), "{:?}", begun.elapsed());
    let told = Recipe { seconds: 60, ..Recipe::default() }.duration();
    assert_eq!(index_of(&get(&url, None).await.2, &all, &told).0.len(), 240);
    assert_eq!(origin.served().len(), 1);
    streams.close(id);
}

/// The index of its own is the last to come.
#[tokio::test(flavor = "multi_thread")]
async fn begins_at_once_and_goes_to_what_has_come() {
    let made = Recipe { cued: Cued::Last, sounds: &[PLAIN], seconds: 60, ..Recipe::default() }.make();
    let all = std::fs::read(made.path()).unwrap();
    // All of it takes five seconds.
    let line = Conditions { no_ranges: true, total: Some(all.len() as u64 / 5), ..Conditions::default() };
    let origin = Origin::start(Files::Folder(made.dir.path().to_owned()), line).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let begun = Instant::now();
    let (id, url, listed) = lists(&origin, &streams, "/film.mkv").await;
    assert!(listed && begun.elapsed() < Duration::from_millis(500), "{:?}", begun.elapsed());
    // It is known where the place is before the film is here.
    streams.go(id, 30.1, 1.0);
    assert!((1.0..4.0).contains(&streams.comes(id, 30.1).unwrap()), "{:?}", streams.comes(id, 30.1));
    let begins = get(&url, None);
    let session = streams.session(id).unwrap();
    session.arrives().await;
    let took = begun.elapsed().as_secs_f64();
    assert!((2.0..4.5).contains(&took), "it is there after {took} s");
    let (.., file) = begins.await;
    let (cues, _) = index_of(&file, &all, &[]);
    let cue = cues.iter().rfind(|(time, _)| *time <= 30_100).unwrap();
    let (.., found) = get(&url, Some(cue.1)).await;
    let key = made.pictures.iter().rfind(|(_, time, flags, _)| *flags == KEY && *time <= 30_000).unwrap();
    let key = places_of(&all, &key.3)[0];
    let clusters = places_of(&all, &CLUSTER.to_be_bytes());
    let place = clusters.into_iter().rfind(|cluster| *cluster < key).unwrap();
    assert!(found == all[place as usize..]);
    assert_eq!(origin.served().len(), 1);
    streams.close(id);
}
