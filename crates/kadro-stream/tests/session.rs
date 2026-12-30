//! Sessions against a server with a bad connection: every byte right, none
//! fetched for nothing, and no fault of the server the player gets to see.

use std::{
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

use kadro_origin::{Conditions, Files, LoginKind, Origin, PASSWORD, USER, is_made};
use kadro_stream::{
    Access, Config, Disk, Error, Goal, Http, HttpFile, Login, Opening, Pace, Role, Session,
    plan::BLOCK,
};
use tempfile::tempdir;

const MIB: u64 = 1024 * 1024;

async fn origin(size: u64, conditions: Conditions) -> Origin {
    Origin::start(Files::one("/films/a.mkv", size), conditions).await
}

fn file(origin: &Origin, access: Access) -> Arc<HttpFile> {
    let url = origin.url("/films/a.mkv").parse().unwrap();
    let access = Access {
        any_certificate: true,
        ..access
    };
    Arc::new(HttpFile::new(Http::new().unwrap(), url, access).unwrap())
}

async fn open_with(origin: &Origin, disk: Option<Arc<Disk>>, config: Config) -> Session {
    match Session::open(file(origin, Access::default()), disk, config).await {
        Ok(Opening::Seekable(session)) => session,
        Ok(Opening::Sequential(info)) => panic!("no ranges: {info:?}"),
        Err(error) => panic!("{error}"),
    }
}

async fn open(origin: &Origin) -> Session {
    open_with(origin, None, Config::default()).await
}

/// Reads `range` as a player does, checking every byte.
async fn read(session: &Session, range: Range<u64>) -> Result<(), Error> {
    let mut reader = session.read(range.clone(), Role::Player);
    let mut at = range.start;
    while let Some(data) = reader.next().await? {
        assert!(is_made(at, &data), "wrong bytes at {at}");
        at += data.len() as u64;
    }
    assert_eq!(at, range.end.min(session.size()), "the end");
    Ok(())
}

/// Numbers that look random and are the same every time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_a_file_from_end_to_end_and_only_once() {
    let size = 40 * MIB + 12_345;
    let origin = origin(size, Conditions::default()).await;
    let session = open(&origin).await;
    assert_eq!(session.size(), size);
    assert_eq!(session.info().name.as_deref(), Some("a.mkv"));
    read(&session, 0..size).await.unwrap();
    assert!(
        origin.sent() <= size + size / 50,
        "{} bytes sent for {size}",
        origin.sent()
    );
    assert!(origin.most_active() <= 5, "{}", origin.most_active());
}

#[tokio::test(flavor = "multi_thread")]
async fn gives_the_right_bytes_whatever_happens() {
    let size = 48 * MIB + 77;
    let origin = origin(
        size,
        Conditions {
            handshake: Duration::from_millis(4),
            delay: Duration::from_millis(4),
            total: Some(80 * MIB),
            break_off: Some((3, 200_000)),
            ..Conditions::default()
        },
    )
    .await;
    // Little memory and a small disk: blocks come and go all the time.
    let folder = tempdir().unwrap();
    let disk = Arc::new(Disk::open(folder.path(), 12 * MIB).unwrap());
    let config = Config {
        memory: 6 * MIB,
        ahead_bytes: 4 * MIB..6 * MIB,
        ..Config::default()
    };
    let session = open_with(&origin, Some(disk), config).await;
    let readers = (1..=3).map(|seed| {
        let session = session.clone();
        tokio::spawn(async move {
            let mut dice = Dice(seed * 7919);
            for _ in 0..25 {
                let start = dice.below(size);
                let len = 1 + dice.below(3 * MIB);
                // Half of the time the player hangs up half-way.
                if dice.below(2) == 0 {
                    let mut reader = session.read(start..size, Role::Player);
                    let mut at = start;
                    while at < (start + len / 2).min(size) {
                        let data = reader.next().await.unwrap().unwrap();
                        assert!(is_made(at, &data), "wrong bytes at {at}");
                        at += data.len() as u64;
                    }
                } else {
                    read(&session, start..(start + len).min(size)).await.unwrap();
                }
                if dice.below(3) == 0 {
                    let place = dice.below(size);
                    session.aim(Some(place..place + 2 * MIB));
                }
            }
        })
    });
    for reader in readers.collect::<Vec<_>>() {
        reader.await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn plays_from_disk_what_was_seen_before() {
    let size = 12 * MIB + 5;
    let origin = origin(size, Conditions::default()).await;
    let folder = tempdir().unwrap();
    let config = Config::default;
    {
        let disk = Arc::new(Disk::open(folder.path(), 100 * MIB).unwrap());
        let session = open_with(&origin, Some(disk.clone()), config()).await;
        read(&session, 0..size).await.unwrap();
        session.close();
        let start = Instant::now();
        while disk.used() < size && start.elapsed() < Duration::from_secs(5) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(disk.used(), size);
    }
    let before = origin.sent();
    let disk = Arc::new(Disk::open(folder.path(), 100 * MIB).unwrap());
    let session = open_with(&origin, Some(disk), config()).await;
    assert_eq!(session.status().buffered, vec![0..size]);
    read(&session, 0..size).await.unwrap();
    read(&session, 5 * MIB + 3..size).await.unwrap();
    // The one request that asks whether the file is still the same.
    assert!(origin.sent() - before <= MIB, "{}", origin.sent() - before);
}

#[tokio::test(flavor = "multi_thread")]
async fn gives_what_is_at_hand_and_fetches_nothing_for_it() {
    // No reading ahead gets to the end of this one.
    let size = 500 * MIB + 5;
    let line = Conditions {
        total: Some(40 * MIB),
        ..Conditions::default()
    };
    let origin = origin(size, line).await;
    let folder = tempdir().unwrap();
    let disk = || Arc::new(Disk::open(folder.path(), 100 * MIB).unwrap());
    let right = |at: u64, len: u64, data: &[u8]| data.len() as u64 == len && is_made(at, data);
    {
        let disk = disk();
        let session = open_with(&origin, Some(disk.clone()), Config::default()).await;
        read(&session, 0..8 * MIB).await.unwrap();
        let start = Instant::now();
        while disk.used() < 8 * MIB && start.elapsed() < Duration::from_secs(5) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let data = session.at_hand(5 * MIB - 10..5 * MIB + 10).await;
        assert!(right(5 * MIB - 10, 20, &data));
        session.close();
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // Now most of it is on the disk only.
    let before = origin.sent();
    let session = open_with(&origin, Some(disk()), Config::default()).await;
    // What was on its way still arrives.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let begun = origin.sent();
    assert!(begun - before <= MIB, "{}", begun - before);
    let data = session.at_hand(3 * MIB - 70_000..4 * MIB + 70_000).await;
    assert!(right(3 * MIB - 70_000, MIB + 140_000, &data));
    let end = session.status().buffered.last().unwrap().end;
    assert!(end < size, "there is something missing");
    let data = session.at_hand(end - 5..end + 5).await;
    assert!(right(end - 5, 5, &data), "up to what is missing");
    assert!(session.at_hand(end..end + 5).await.is_empty());
    assert!(session.at_hand(size + 5..size + 9).await.is_empty());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(origin.sent(), begun);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seek_leaves_nothing_behind() {
    let size = 2000 * MIB;
    let origin = origin(
        size,
        Conditions {
            delay: Duration::from_millis(20),
            total: Some(8 * MIB),
            ..Conditions::default()
        },
    )
    .await;
    let session = open(&origin).await;
    let mut reader = session.read(0..size, Role::Player);
    reader.next().await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(reader);
    let target = 1000 * MIB;
    let start = Instant::now();
    let mut reader = session.read(target..size, Role::Player);
    let data = reader.next().await.unwrap().unwrap();
    assert!(is_made(target, &data));
    let took = start.elapsed();
    assert!(took < Duration::from_millis(200), "{took:?}");
    // Once the place left is forgotten, everything goes to the new one.
    tokio::time::sleep(Duration::from_millis(2600)).await;
    let mark = origin.served().len();
    let here = || session.status().buffered.iter().map(|part| part.end - part.start).sum::<u64>();
    let before = here();
    tokio::time::sleep(Duration::from_millis(1800)).await;
    assert!(here() > before + 8 * MIB, "{} MiB more", (here() - before) / MIB);
    for request in origin.served().split_off(mark) {
        let range = request.range.unwrap();
        assert!(range.start >= target, "{range:?} is no longer wanted");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn aiming_brings_the_place_before_the_player_asks() {
    let size = 2000 * MIB;
    let origin = origin(
        size,
        Conditions {
            handshake: Duration::from_millis(80),
            delay: Duration::from_millis(120),
            total: Some(6 * MIB),
            ..Conditions::default()
        },
    )
    .await;
    let session = open(&origin).await;
    let mut reader = session.read(0..size, Role::Player);
    reader.next().await.unwrap();
    // The user drags for a while, then holds still over a place.
    for place in [300, 420, 700] {
        session.aim(Some(place * MIB..(place + 2) * MIB));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    drop(reader);
    let start = Instant::now();
    let mut reader = session.read(700 * MIB..size, Role::Player);
    let data = reader.next().await.unwrap().unwrap();
    assert!(is_made(700 * MIB, &data));
    let took = start.elapsed();
    assert!(took < Duration::from_millis(30), "it was there: {took:?}");
}

/// The picture over the seek bar may still be on its way when the user lets go.
#[tokio::test(flavor = "multi_thread")]
async fn a_look_takes_nothing_from_a_player_that_was_just_sent_on() {
    let size = 2000 * MIB;
    let line = Conditions {
        handshake: Duration::from_millis(40),
        delay: Duration::from_millis(40),
        per_connection: Some(800_000),
        total: Some(2_200_000),
        ..Conditions::default()
    };
    let origin = origin(size, line).await;
    let session = open(&origin).await;
    session.set_pace(Pace::new(500_000.0, 1.0));
    // Three seconds of film, which the player takes in as soon as they are here.
    // After that it asks for nothing until it has used them up.
    let goal = 500 * MIB..500 * MIB + 12 * BLOCK;
    let needs = Goal {
        ranges: vec![goal.clone()],
        place: goal.start,
        pause: true,
    };
    session.go(goal.clone(), Some(needs));
    let looks = 1000 * MIB;
    let looking = tokio::spawn({
        let session = session.clone();
        async move {
            for step in 0..6 {
                let at = looks + step * 10 * MIB;
                session.read_all(at..at + 100_000, Role::Lookup).await.unwrap();
            }
        }
    });
    let mut reader = session.read(goal.start..size, Role::Player);
    while reader.pos() < goal.end {
        reader.next().await.unwrap();
    }
    looking.await.unwrap();
    let served: Vec<_> = origin.served().into_iter().filter_map(|request| request.range).collect();
    let first = served.iter().position(|range| range.start >= looks).unwrap();
    // The next four seconds were all asked for before that …
    let next = goal.end..goal.end + 16 * BLOCK;
    let ahead = served.iter().filter(|range| next.contains(&range.start));
    let ahead: Vec<_> = ahead.collect();
    let before = served[..first].iter().filter(|range| next.contains(&range.start));
    assert_eq!(before.count(), ahead.len(), "{served:?}");
    // … and no request for them was ended half-way to make room.
    assert!(ahead.iter().all(|range| range.start.is_multiple_of(BLOCK)), "{ahead:?}");
}

/// Whoever holds the seek bar is about to leave the place where the film plays
/// on. It needs no more there than to do so.
#[tokio::test(flavor = "multi_thread")]
async fn shares_the_line_with_who_holds_the_seek_bar() {
    let line = Conditions {
        delay: Duration::from_millis(40),
        per_connection: Some(400_000),
        ..Conditions::default()
    };
    let origin = origin(2000 * MIB, line).await;
    let session = open(&origin).await;
    // Three of the four connections bring just what the film takes.
    let bitrate = 1e6;
    session.set_pace(Pace::new(bitrate, 1.0));
    let mut reader = session.read(0..session.size(), Role::Player);
    let in_hand = || session.status().buffered.first().map_or(0, |run| run.end);
    while in_hand() < (2.2 * bitrate) as u64 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Plays for a while, and tells how long it had to wait at the most.
    let playing = tokio::spawn(async move {
        let begun = Instant::now();
        let mut waited = Duration::ZERO;
        while begun.elapsed() < Duration::from_secs(3) {
            let due = Duration::from_secs_f64(reader.pos() as f64 / bitrate);
            tokio::time::sleep(due.saturating_sub(begun.elapsed())).await;
            let asked = Instant::now();
            reader.next().await.unwrap();
            waited = waited.max(asked.elapsed());
        }
        waited
    });
    let place = 900 * MIB;
    session.aim(Some(place..place + 2 * MIB));
    let asked = Instant::now();
    session.read_all(place..place + MIB, Role::Glimpse).await.unwrap();
    // One connection alone would take 3 s.
    assert!(asked.elapsed() < Duration::from_millis(2300), "{:?}", asked.elapsed());
    let waited = playing.await.unwrap();
    assert!(waited < Duration::from_millis(100), "{waited:?}");
}

/// What was to come next for a picture is of no use once it is there.
#[tokio::test(flavor = "multi_thread")]
async fn who_looked_makes_way_for_who_looks() {
    let line = Conditions {
        delay: Duration::from_millis(40),
        per_connection: Some(150_000),
        ..Conditions::default()
    };
    let origin = origin(2000 * MIB, line).await;
    let session = open(&origin).await;
    // Nobody is going to play the beginning.
    session.aim(None);
    let (first, second) = (500 * MIB, 900 * MIB);
    let mut reader = session.read(first..session.size(), Role::Lookup);
    while reader.pos() < first + 4 * BLOCK {
        reader.next().await.unwrap();
    }
    // Four more are on their way, but it has its picture.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let asked = Instant::now();
    session.read_all(second..second + 4 * BLOCK, Role::Glimpse).await.unwrap();
    // A block takes 0.9 s, and they come side by side.
    assert!(asked.elapsed() < Duration::from_millis(1250), "{:?}", asked.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn rides_out_a_server_that_goes_down() {
    let size = 30 * MIB;
    let origin = origin(
        size,
        Conditions {
            total: Some(10 * MIB),
            ..Conditions::default()
        },
    )
    .await;
    let session = open(&origin).await;
    let reading = tokio::spawn({
        let session = session.clone();
        async move { read(&session, 0..size).await }
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    origin.change(|now| {
        now.down = true;
        now.break_off = Some((1, 0));
    });
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let status = session.status();
    assert!(status.trouble.is_some(), "{status:?}");
    origin.change(|now| {
        now.down = false;
        now.break_off = None;
    });
    reading.await.unwrap().unwrap();
    assert_eq!(session.status().trouble, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn holds_out_while_there_is_something_to_play() {
    let size = 400 * MIB;
    let line = Conditions {
        total: Some(40 * MIB),
        ..Conditions::default()
    };
    let origin = origin(size, line).await;
    let config = Config {
        ahead_bytes: 16 * MIB..16 * MIB,
        patience: Duration::from_secs(1),
        ..Config::default()
    };
    let session = open_with(&origin, None, config).await;
    let mut reader = session.read(0..size, Role::Player);
    let more = async |reader: &mut kadro_stream::session::Reader, to: u64| {
        while reader.pos() < to {
            reader.next().await?;
        }
        Ok::<_, Error>(())
    };
    more(&mut reader, 4 * MIB).await.unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    // Down for much longer than it is patient, but there are 16 MiB in hand.
    let down = |down: bool| origin.change(|now| now.down = down);
    down(true);
    for mib in 5..9 {
        more(&mut reader, mib * MIB).await.unwrap();
        tokio::time::sleep(Duration::from_millis(700)).await;
    }
    assert_eq!(session.status().failed, None);
    down(false);
    more(&mut reader, 60 * MIB).await.unwrap();
    // This time it does not come back.
    down(true);
    let start = Instant::now();
    assert!(more(&mut reader, size).await.is_err());
    assert!(start.elapsed() > Duration::from_secs(1), "{:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(8), "{:?}", start.elapsed());
    assert!(session.status().failed.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_is_not_waited_for_forever() {
    let size = 400 * MIB;
    let origin = origin(size, Conditions::default()).await;
    let config = Config {
        ahead_bytes: 16 * MIB..16 * MIB,
        patience: Duration::from_secs(1),
        ..Config::default()
    };
    let session = open_with(&origin, None, config).await;
    let mut reader = session.read(0..size, Role::Player);
    reader.next().await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    origin.change(|now| now.down = true);
    let place = 300 * MIB;
    let looked = session.read_all(place..place + 1000, Role::Lookup);
    let looked = tokio::time::timeout(Duration::from_secs(8), looked).await;
    assert!(looked.expect("it ends").is_err());
    // The film goes on.
    assert_eq!(session.status().failed, None);
    reader.next().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn asks_again_when_a_connection_goes_quiet() {
    let size = 4 * MIB;
    let origin = origin(
        size,
        Conditions {
            delay: Duration::from_millis(5),
            go_quiet: Some((2, 50_000)),
            ..Conditions::default()
        },
    )
    .await;
    let session = open(&origin).await;
    let start = Instant::now();
    read(&session, 0..size).await.unwrap();
    // Several go quiet, one of which alone would be given fifteen seconds.
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
}

/// A disk has to wake up, or a cloud fetches the film from elsewhere first: all
/// of a sudden an answer takes its time.
#[tokio::test(flavor = "multi_thread")]
async fn waits_for_a_server_that_takes_longer_to_answer() {
    let origin = origin(400 * MIB, Conditions::default()).await;
    let session = open(&origin).await;
    read(&session, 0..2 * MIB).await.unwrap();
    origin.change(|now| now.delay = Duration::from_secs(5));
    let start = Instant::now();
    // All of it is waited for at once.
    let needed = 300 * MIB..301 * MIB;
    let goal = Goal {
        ranges: vec![needed.clone()],
        place: needed.start,
        pause: false,
    };
    session.go(needed.clone(), Some(goal));
    let came = tokio::time::timeout(Duration::from_secs(20), read(&session, needed)).await;
    came.expect("it comes").unwrap();
    assert!(start.elapsed() < Duration::from_secs(13), "{:?}", start.elapsed());
}

/// The server takes requests, and nothing comes of them.
#[tokio::test(flavor = "multi_thread")]
async fn tells_of_a_server_that_does_not_answer() {
    let origin = origin(400 * MIB, Conditions::default()).await;
    let config = Config {
        patience: Duration::from_secs(10),
        ..Config::default()
    };
    let session = open_with(&origin, None, config).await;
    read(&session, 0..MIB).await.unwrap();
    let silent = |silent: bool| origin.change(|now| now.go_quiet = silent.then_some((1, 0)));
    silent(true);
    let waiting = tokio::spawn({
        let session = session.clone();
        async move { read(&session, 200 * MIB..201 * MIB).await }
    });
    tokio::time::sleep(Duration::from_secs(7)).await;
    let trouble = session.status().trouble;
    assert!(matches!(trouble, Some((Error::Timeout, _))), "{trouble:?}");
    // It is back, and so is the film.
    silent(false);
    let came = tokio::time::timeout(Duration::from_secs(10), waiting).await;
    came.expect("it comes").unwrap().unwrap();
    assert_eq!(session.status().trouble, None);
    // This time it stays away.
    silent(true);
    let came = read(&session, 300 * MIB..301 * MIB);
    let came = tokio::time::timeout(Duration::from_secs(40), came).await;
    assert_eq!(came.expect("it ends"), Err(Error::Timeout));
    assert_eq!(session.status().failed, Some(Error::Timeout));
}

#[tokio::test(flavor = "multi_thread")]
async fn uses_its_connections_again() {
    for secure in [false, true] {
        let size = 20 * MIB;
        let line = Conditions {
            secure,
            delay: Duration::from_millis(5),
            ..Conditions::default()
        };
        let origin = origin(size, line).await;
        let session = open(&origin).await;
        read(&session, 0..size).await.unwrap();
        let (connections, requests) = (origin.connections(), origin.served().len());
        assert!((2..=5).contains(&connections), "{connections}");
        assert!(requests > 5, "{requests}");
    }
}

/// Nobody vouches for its certificate, and nobody said to take any.
#[tokio::test(flavor = "multi_thread")]
async fn refuses_a_server_it_cannot_trust() {
    let line = Conditions {
        secure: true,
        ..Conditions::default()
    };
    let origin = origin(MIB, line).await;
    let url = origin.url("/films/a.mkv").parse().unwrap();
    let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
    let opened = Session::open(Arc::new(file), None, Config::default()).await;
    let error = opened.err().expect("it is refused");
    assert!(matches!(error, Error::Certificate(_)), "{error:?}");
    assert_eq!(origin.served().len(), 0);
}

/// The network is left for another: what comes over the connections there were
/// is lost, and nobody tells.
#[tokio::test(flavor = "multi_thread")]
async fn gets_over_a_change_of_networks() {
    for secure in [false, true] {
        let line = Conditions {
            secure,
            per_connection: Some(2 * MIB),
            ..Conditions::default()
        };
        let origin = origin(400 * MIB, line).await;
        let session = open(&origin).await;
        read(&session, 0..3 * MIB).await.unwrap();
        origin.cut();
        let start = Instant::now();
        let needed = 300 * MIB..304 * MIB;
        let goal = Goal {
            ranges: vec![needed.clone()],
            place: needed.start,
            pause: true,
        };
        session.go(needed, Some(goal));
        let mut held = session.held();
        let goes_on = held.wait_for(|held| !held);
        let goes_on = tokio::time::timeout(Duration::from_secs(40), goes_on).await;
        goes_on.expect("it goes on").unwrap();
        assert!(start.elapsed() < Duration::from_secs(8), "{:?}", start.elapsed());
        session.close();
    }
}

/// It stands still for longer than anybody waits for an answer.
#[tokio::test(flavor = "multi_thread")]
async fn goes_on_as_before_once_the_server_does() {
    let line = Conditions {
        per_connection: Some(MIB),
        ..Conditions::default()
    };
    let origin = origin(400 * MIB, line).await;
    let session = open(&origin).await;
    read(&session, 0..2 * MIB).await.unwrap();
    let asleep = |asleep: bool| origin.change(|now| now.asleep = asleep);
    asleep(true);
    let needed = 300 * MIB..308 * MIB;
    let goal = Goal {
        ranges: vec![needed.clone()],
        place: needed.start,
        pause: true,
    };
    session.go(needed, Some(goal));
    tokio::time::sleep(Duration::from_secs(17)).await;
    let trouble = session.status().trouble;
    assert!(matches!(trouble, Some((Error::Timeout, _))), "{trouble:?}");
    asleep(false);
    let start = Instant::now();
    let mut held = session.held();
    let goes_on = held.wait_for(|held| !held);
    let goes_on = tokio::time::timeout(Duration::from_secs(30), goes_on).await;
    goes_on.expect("it goes on").unwrap();
    // All four connections bring it: one alone would need eight seconds.
    assert!(start.elapsed() < Duration::from_secs(4), "{:?}", start.elapsed());
}

/// Every request fails at once, as without a network. That is one attempt, however
/// many they are.
#[tokio::test(flavor = "multi_thread")]
async fn notices_soon_that_the_server_is_back() {
    let line = Conditions {
        per_connection: Some(MIB),
        ..Conditions::default()
    };
    let origin = origin(400 * MIB, line).await;
    let session = open(&origin).await;
    read(&session, 0..2 * MIB).await.unwrap();
    let down = |down: bool| origin.change(|now| now.down = down);
    down(true);
    let waiting = tokio::spawn({
        let session = session.clone();
        async move { read(&session, 200 * MIB..204 * MIB).await }
    });
    tokio::time::sleep(Duration::from_secs(3)).await;
    down(false);
    let start = Instant::now();
    waiting.await.unwrap().unwrap();
    assert!(start.elapsed() < Duration::from_secs(4), "{:?}", start.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn makes_do_with_fewer_connections_when_told_to() {
    let size = 24 * MIB;
    let origin = origin(
        size,
        Conditions {
            delay: Duration::from_millis(5),
            most_requests: Some(2),
            ..Conditions::default()
        },
    )
    .await;
    let session = open(&origin).await;
    read(&session, 0..size).await.unwrap();
    let served = origin.served();
    let refused = served.iter().filter(|r| r.status == 503).count();
    assert!(refused < 12, "{refused} of {} refused", served.len());
}

#[tokio::test(flavor = "multi_thread")]
async fn follows_links_that_run_out() {
    let size = 60 * MIB;
    let origin = origin(
        size,
        Conditions {
            total: Some(60 * MIB),
            redirect: Some(4),
            ..Conditions::default()
        },
    )
    .await;
    let session = open(&origin).await;
    read(&session, 0..size).await.unwrap();
    let served = origin.served();
    let sent_on = served.iter().filter(|r| r.status == 302).count();
    let brought = served.iter().filter(|r| r.status == 206).count();
    // The signed address is used until it runs out, and one request asks for
    // the next, whatever the others were up to.
    assert!(brought >= 8, "{brought}");
    assert!(sent_on <= brought / 4 + 1, "{sent_on} for {brought}");
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_in() {
    for kind in [LoginKind::Basic, LoginKind::Digest] {
        let size = 10 * MIB;
        let origin = origin(
            size,
            Conditions {
                login: Some(kind),
                ..Conditions::default()
            },
        )
        .await;
        let with = |password: &str| Access {
            login: Some(Arc::new(Login::new(USER, password))),
            ..Access::default()
        };
        let opening = Session::open(file(&origin, with(PASSWORD)), None, Config::default()).await;
        let Ok(Opening::Seekable(session)) = opening else {
            panic!("{kind:?}: not opened");
        };
        read(&session, 0..size).await.unwrap();

        for access in [with("wrong"), Access::default()] {
            let refused = Session::open(file(&origin, access), None, Config::default()).await;
            assert!(matches!(refused, Err(Error::Unauthorized)), "{kind:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn says_what_is_wrong() {
    let origin = origin(MIB, Conditions::default()).await;
    let http = Http::new().unwrap();
    let open = async |url: String| {
        let file = HttpFile::new(http.clone(), url.parse().unwrap(), Access::default()).unwrap();
        match Session::open(Arc::new(file), None, Config::default()).await {
            Ok(_) => panic!("{url} opened"),
            Err(error) => error,
        }
    };
    assert_eq!(open(origin.url("/films/b.mkv")).await, Error::NotFound);
    assert!(matches!(
        open("http://127.0.0.1:9/a.mkv".into()).await,
        Error::Unreachable(_)
    ));
    // Behind a proxy it is the proxy that says so.
    let nowhere = open("http://no-such-host.invalid/a.mkv".into()).await;
    assert!(nowhere.is_transient(), "{nowhere:?}");

    origin.change(|now| now.no_ranges = true);
    let opening = Session::open(
        file(&origin, Access::default()),
        None,
        Config::default(),
    );
    assert!(matches!(opening.await, Ok(Opening::Sequential(info)) if info.size == Some(MIB)));
}

#[tokio::test(flavor = "multi_thread")]
async fn notices_that_the_file_was_replaced() {
    let origin = origin(
        64 * MIB,
        Conditions {
            total: Some(20 * MIB),
            ..Conditions::default()
        },
    )
    .await;
    let session = open(&origin).await;
    // Another server takes its place, with a file of another size.
    let address = origin.address;
    drop(origin);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let files = Files::one("/films/a.mkv", 50 * MIB);
    let replaced = loop {
        match Origin::listen(files.clone(), Conditions::default(), address).await {
            Ok(origin) => break origin,
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    };
    let result = read(&session, 30 * MIB..40 * MIB).await;
    // Connections opened before still give the old one; new ones do not.
    if let Err(error) = result {
        assert_eq!(error, Error::Changed);
    } else {
        let result = read(&session, 45 * MIB..49 * MIB).await;
        assert_eq!(result, Err(Error::Changed), "{:?}", replaced.served());
    }
    assert_eq!(session.status().failed, Some(Error::Changed));
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_ends_its_readers() {
    let origin = origin(
        64 * MIB,
        Conditions {
            total: Some(MIB),
            ..Conditions::default()
        },
    )
    .await;
    let session = open(&origin).await;
    let reading = tokio::spawn({
        let session = session.clone();
        async move { read(&session, 32 * MIB..64 * MIB).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    session.close();
    assert_eq!(reading.await.unwrap(), Err(Error::Closed));
    assert_eq!(session.status().failed, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_ahead_as_far_as_it_plays_fast() {
    let size = 1000 * MIB;
    let origin = origin(size, Conditions::default()).await;
    let config = Config {
        ahead: Duration::from_secs(10),
        ahead_bytes: 2 * MIB..200 * MIB,
        ..Config::default()
    };
    let ahead = async |session: &Session| {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let status = session.status();
        status.buffered[0].end
    };
    let session = open_with(&origin, None, config).await;
    let mut reader = session.read(0..size, Role::Player);
    reader.next().await.unwrap();
    session.set_pace(Pace::new(MIB as f64, 1.0));
    let once = ahead(&session).await;
    assert!((9 * MIB..12 * MIB).contains(&once), "{} MiB", once / MIB);
    session.set_pace(Pace::new(MIB as f64, 3.0));
    let thrice = ahead(&session).await;
    assert!((28 * MIB..33 * MIB).contains(&thrice), "{} MiB", thrice / MIB);
    // And no further.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(session.status().buffered[0].end - thrice <= 2 * BLOCK);
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_far_ahead_only_once() {
    let size = 400 * MIB;
    let line = Conditions {
        delay: Duration::from_millis(5),
        total: Some(40 * MIB),
        ..Conditions::default()
    };
    let origin = origin(size, line).await;
    // Much more is read ahead than memory holds: the rest is on the disk.
    let folder = tempdir().unwrap();
    let disk = Arc::new(Disk::open(folder.path(), 1024 * MIB).unwrap());
    let config = Config {
        memory: 8 * MIB,
        ahead_bytes: 64 * MIB..64 * MIB,
        ..Config::default()
    };
    let session = open_with(&origin, Some(disk), config).await;
    let mut reader = session.read(0..size, Role::Player);
    reader.next().await.unwrap();
    let start = Instant::now();
    while session.status().buffered.first().is_none_or(|here| here.end < 60 * MIB) {
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", session.status());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let sent = origin.sent();
    assert!(sent <= 66 * MIB, "{} MiB sent for 64", sent / MIB);
}

#[tokio::test(flavor = "multi_thread")]
async fn keeps_the_place_aimed_at_when_memory_is_full() {
    let size = 2000 * MIB;
    let origin = origin(size, Conditions::default()).await;
    let config = Config {
        memory: 16 * MIB,
        ahead_bytes: 8 * MIB..8 * MIB,
        ..Config::default()
    };
    let session = open_with(&origin, None, config).await;
    // It has played for a while: what it left behind fills the memory.
    let mut reader = session.read(0..size, Role::Player);
    while reader.pos() < 40 * MIB {
        reader.next().await.unwrap();
    }
    let place = 1500 * MIB..1504 * MIB;
    let sent = origin.sent();
    session.aim(Some(place.clone()));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let sent = origin.sent() - sent;
    assert!(sent <= 14 * MIB, "{} MiB sent for 4, and 8 ahead", sent / MIB);
    let buffered = session.status().buffered;
    let whole = buffered.iter().any(|here| here.start <= place.start && here.end >= place.end);
    assert!(whole, "{buffered:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_less_far_ahead_when_the_disk_is_full() {
    let size = 400 * MIB;
    let line = Conditions {
        delay: Duration::from_millis(5),
        total: Some(40 * MIB),
        ..Conditions::default()
    };
    let origin = origin(size, line).await;
    let folder = tempdir().unwrap();
    let disk = Arc::new(Disk::open(folder.path(), 1024 * MIB).unwrap());
    // Nothing can be written below a file.
    std::fs::remove_dir_all(folder.path()).unwrap();
    std::fs::write(folder.path(), "").unwrap();
    let config = Config {
        memory: 16 * MIB,
        ahead_bytes: 64 * MIB..64 * MIB,
        ..Config::default()
    };
    let session = open_with(&origin, Some(disk), config).await;
    let mut reader = session.read(0..size, Role::Player);
    while reader.pos() < 20 * MIB {
        reader.next().await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let sent = origin.sent();
    let buffered = session.status().buffered;
    let _ = std::fs::remove_file(folder.path());
    // Half of the memory is for what comes next.
    assert!(sent <= 32 * MIB, "{} MiB sent for 28", sent / MIB);
    // The last two MiB of them may not be worth a request yet.
    assert!(buffered.last().unwrap().end >= 26 * MIB, "{buffered:?}");
}
