//! A stream read as a file, the way Android's player and its helpers do.

mod android;

use std::{
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

use android::{Film, Played, Player};
use kadro_origin::{Conditions, Files, Origin, is_made};
use kadro_stream::{
    Access, Config, Descriptor, Error, Goal, Http, HttpFile, Opening, Pace, Role, Session, descriptor::start,
    plan::BLOCK,
};
use tokio::time::{sleep, timeout};

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;

async fn open(size: u64, conditions: Conditions) -> (Origin, Session) {
    open_with(size, conditions, Config::default()).await
}

async fn open_with(size: u64, conditions: Conditions, config: Config) -> (Origin, Session) {
    let origin = Origin::start(Files::one("/a.mp4", size), conditions).await;
    let url = origin.url("/a.mp4").parse().unwrap();
    let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
    match Session::open(Arc::new(file), None, config).await {
        Ok(Opening::Seekable(session)) => (origin, session),
        _ => panic!("not opened"),
    }
}

/// Reads ahead so many seconds, whatever the film.
fn ahead(seconds: u64) -> Config {
    Config { ahead: Duration::from_secs(seconds), ahead_bytes: BLOCK..256 * MIB, ..Config::default() }
}

/// Waits until `len` bytes from `pos` on are here, in one piece.
async fn comes(session: &Session, pos: u64, len: u64) {
    let asked = Instant::now();
    loop {
        let buffered = session.status().buffered;
        let piece = buffered.iter().find(|piece| piece.contains(&pos));
        let here = piece.map_or(0, |piece| piece.end - pos);
        if here >= len {
            break;
        }
        let late = asked.elapsed() > Duration::from_secs(10);
        assert!(!late, "at {} KiB only {} KiB are here", pos / KIB, here / KIB);
        sleep(Duration::from_millis(5)).await;
    }
}

/// A line that carries `total` bytes a second, and takes a while to answer.
fn line(total: u64) -> Conditions {
    Conditions { delay: Duration::from_millis(20), total: Some(total), ..Conditions::default() }
}

/// Has the player pause until all of `range` is here.
fn pausing(range: Range<u64>) -> Option<Goal> {
    Some(Goal { place: range.start, ranges: vec![range], pause: true })
}

/// A film of `bitrate` bytes a second, played as it is meant to be.
fn pace(bitrate: u64) -> Pace {
    Pace::new(bitrate as f64, 1.0)
}

/// Reads `len` bytes at `pos` and checks them. Tells how long it took.
async fn read(file: &mut Descriptor, pos: u64, len: u64) -> Duration {
    let begun = Instant::now();
    let mut bytes = vec![0; len as usize];
    let got = file.read(pos, &mut bytes).await.unwrap();
    assert_eq!(got as u64, len.min(file.size().saturating_sub(pos)), "at {pos}");
    assert!(is_made(pos, &bytes[..got]), "wrong bytes at {pos}");
    begun.elapsed()
}

#[tokio::test(flavor = "multi_thread")]
async fn gives_the_right_bytes_in_any_order() {
    let size = 40 * MIB + 321;
    let (_origin, session) = open(size, Conditions::default()).await;
    let mut file = Descriptor::new(session, Role::Player);
    let mut dice = 7919u64;
    for _ in 0..400 {
        dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let roll = dice >> 20;
        read(&mut file, roll % size, 1 + roll % (300 * KIB)).await;
    }
    read(&mut file, size - 10, 4 * KIB).await;
    read(&mut file, size + 5, 4 * KIB).await;
    read(&mut file, 0, 0).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seek_has_the_line_to_itself() {
    let (origin, session) = open(1000 * MIB, line(2 * MIB)).await;
    session.set_pace(pace(MIB));
    let mut file = Descriptor::new(session.clone(), Role::Player);
    for part in 0..8 {
        read(&mut file, part * 128 * KIB, 128 * KIB).await;
    }
    sleep(Duration::from_millis(300)).await;
    let target = 500 * MIB;
    let mark = origin.served().len();
    let needed = target..target + 2 * MIB;
    let goal = Goal { ranges: vec![needed.clone()], place: target, pause: false };
    session.go(needed, Some(goal));
    // It still reads where it was, for a moment.
    read(&mut file, MIB, 128 * KIB).await;
    sleep(Duration::from_millis(50)).await;
    let begun = Instant::now();
    for part in 0..16 {
        read(&mut file, target + part * 128 * KIB, 128 * KIB).await;
    }
    // Two of its seconds at twice its speed; a little is under way in vain.
    let took = begun.elapsed();
    assert!(took < Duration::from_millis(1300), "{took:?}");
    let elsewhere = origin.served()[mark..]
        .iter()
        .filter(|request| request.range.as_ref().unwrap().start < target)
        .count();
    assert!(elsewhere <= 1, "{:?}", &origin.served()[mark..]);
}

#[tokio::test(flavor = "multi_thread")]
async fn goes_on_after_a_short_jump() {
    let (_origin, session) = open(1000 * MIB, line(3 * MIB)).await;
    session.set_pace(pace(MIB));
    let mut file = Descriptor::new(session.clone(), Role::Player);
    read(&mut file, 0, 128 * KIB).await;
    // Ten seconds on, all of it here by then.
    sleep(Duration::from_millis(1500)).await;
    let target = 3 * MIB;
    session.go(target..target + 2 * MIB, None);
    let took = read(&mut file, target, 128 * KIB).await;
    assert!(took < Duration::from_millis(50), "{took:?}");
    // It is the same place: read ahead of as before.
    sleep(Duration::from_millis(2000)).await;
    let here = session.status().buffered[0].end;
    assert!(here > 8 * MIB, "{} KiB", here / KIB);
}

#[tokio::test(flavor = "multi_thread")]
async fn has_a_player_pause_before_it_runs_dry() {
    // Played faster than the line brings it.
    let film = Film::new(3 * MIB / 2);
    let (_origin, session) = open(1000 * MIB, line(MIB)).await;
    let done = Player::new(&session, film).play(0.0, Duration::from_secs(25)).await;
    // Seldom and for a while, not at every block, and never without a word.
    assert!((2..=6).contains(&done.pauses.len()), "{done:?}");
    assert!(done.pauses.iter().all(|pause| *pause > Duration::from_millis(500)), "{done:?}");
    assert!(done.frozen + done.silent < Duration::from_millis(200), "{done:?}");
    // The line brings 17 seconds of film. It may just have filled up, with
    // six of them.
    assert!(done.seconds > 10.0, "{done:?}");
}

/// The line is fast enough, but the request that brings what the player takes in
/// next goes quiet. The others go on meanwhile, and so does the player as soon as
/// it has that: it does not wait for a good deal more.
#[tokio::test(flavor = "multi_thread")]
async fn waits_for_no_more_than_what_is_late() {
    let film = Film::new(MIB);
    let (origin, session) = open(1000 * MIB, line(9 * MIB / 4)).await;
    let mut player = Player::new(&session, film);
    player.play(0.0, Duration::from_secs(4)).await;
    // It goes on with a little more than three seconds of film, and takes in
    // four of them at once.
    origin.change(|conditions| conditions.quiet_at = Some(film.picture(203_700)));
    let start = start(&session, film.pace());
    let done = player.go(200.0, start.film, start.pause, Duration::from_secs(5)).await;
    assert_eq!(done.pauses.len(), 1, "{done:?}");
    assert!(done.pauses[0] < Duration::from_millis(1000), "{done:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn leaves_a_player_alone_that_the_line_can_feed() {
    let (_origin, session) = open(1000 * MIB, line(5 * MIB / 4)).await;
    let mut player = Player::new(&session, Film::new(MIB));
    let done = player.play(0.0, Duration::from_secs(12)).await;
    let paused: Duration = done.pauses.iter().sum();
    assert!(done.pauses.len() < 2 && paused < Duration::from_millis(4500), "{done:?}");
    assert!(done.frozen + done.silent < Duration::from_millis(200), "{done:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn keeps_ahead_of_picture_and_sound_far_apart() {
    let (origin, session) = open(1000 * MIB, line(12 * MIB)).await;
    let film = Film { rate: 4.0, sound_at: Some(500 * MIB), ..Film::new(MIB) };
    let done = Player::new(&session, film).play(0.0, Duration::from_secs(8)).await;
    let paused: Duration = done.pauses.iter().sum();
    assert!(done.pauses.len() < 2 && paused < Duration::from_secs(1), "{done:?}");
    assert!(done.frozen + done.silent < Duration::from_millis(100), "{done:?}");
    // The two places are read on, not begun anew at every turn: hardly anything
    // is asked for twice.
    let mut asked: Vec<_> = origin.served().into_iter().filter_map(|request| request.range).collect();
    asked.sort_by_key(|range| range.start);
    let again = asked.windows(2).map(|two| two[0].end.saturating_sub(two[1].start)).sum::<u64>();
    assert!(again < 2 * MIB, "{} KiB of {asked:?}", again / KIB);
}

/// A phone's line, some way from the server: `total` bytes a second.
fn far(total: u64) -> Conditions {
    Conditions {
        handshake: Duration::from_millis(100),
        delay: Duration::from_millis(100),
        total: Some(total),
        ..Conditions::default()
    }
}

/// Has a film played, sends the player elsewhere again and again, and tells
/// what came of it each time.
async fn drags(film: Film, line: Conditions) -> Vec<Played> {
    let (_origin, session) = open(1000 * MIB, line).await;
    let mut player = Player::new(&session, film);
    // Long enough to know the line.
    player.play(0.0, Duration::from_secs(4)).await;
    let mut drags = Vec::new();
    for time in [217.3, 434.6, 651.9, 869.2] {
        let start = start(&session, film.pace());
        drags.push(player.go(time, start.film, start.pause, Duration::from_secs(4)).await);
    }
    drags
}

/// Begins soon after every drag, and then plays without a stop.
#[tokio::test(flavor = "multi_thread")]
async fn plays_on_soon_wherever_it_is_sent() {
    let usual = Film::new(390_000);
    let faster = Film { rate: 3.0, ..usual };
    // A second and a half of MP3 is less than what is taken in at a time.
    let mp3 = Film { packet: 26, ..Film::new(506_000) };
    let limited = Conditions { per_connection: Some(500_000), ..far(1_100_000) };
    // The film, the line, and how long it may take to begin.
    let lines = [
        (usual, far(1_300_000), 1600),
        (usual, far(2_000_000), 1200),
        (faster, far(2_400_000), 1600),
        (mp3, limited, 3000),
    ];
    let lines = lines.map(|(film, line, most)| (tokio::spawn(drags(film, line)), film, most));
    for (drags, film, most) in lines {
        for done in drags.await.unwrap() {
            assert!(done.begun < Duration::from_millis(most), "{film:?}: {done:?}");
            assert!(done.pauses.is_empty(), "{film:?}: {done:?}");
            assert!(done.frozen + done.silent < Duration::from_millis(100), "{film:?}: {done:?}");
        }
    }
}

/// The system keeps what was read, and does not ask for that again when the
/// user goes back to it.
#[tokio::test(flavor = "multi_thread")]
async fn stays_ahead_of_a_player_that_does_not_read() {
    let (_origin, session) = open_with(1000 * MIB, line(32 * MIB), ahead(10)).await;
    session.set_pace(pace(MIB));
    let mut file = Descriptor::new(session.clone(), Role::Player);
    read(&mut file, 0, 128 * KIB).await;
    let target = 500 * MIB;
    session.go(target..target + 2 * MIB, pausing(target..target + 2 * MIB));
    // Ten of its seconds, but for what is not worth another request yet.
    let ahead = 7 * MIB;
    comes(&session, target, ahead).await;
    // It plays for half a minute, by its own account.
    for gone in [8, 16, 24, 32] {
        session.is_at(target + gone * MIB);
        comes(&session, target + gone * MIB, ahead).await;
    }
    // Then it reads again, and that is where it is.
    let place = target + 36 * MIB;
    let took = read(&mut file, place, 128 * KIB).await;
    assert!(took < Duration::from_millis(50), "{took:?}");
    comes(&session, place, ahead).await;
}

/// Reading ahead is for later. It does not hold up what is needed next.
#[tokio::test(flavor = "multi_thread")]
async fn what_comes_next_has_the_line_to_itself() {
    let (origin, session) = open_with(1000 * MIB, far(2 * MIB), ahead(10)).await;
    session.set_pace(pace(MIB / 2));
    session.is_at(0);
    comes(&session, 0, 3 * MIB).await;
    // It plays for a while. One request at a time is enough for that, and
    // brings a lot at once.
    for second in 0..12 {
        session.is_at(second * MIB / 2);
        sleep(Duration::from_millis(400)).await;
    }
    for target in [200 * MIB, 400 * MIB, 600 * MIB] {
        let mark = origin.served().len();
        session.go(target..target + MIB, pausing(target..target + MIB));
        // It went on, and is about to need three seconds of film: a third of
        // them is missing.
        comes(&session, target, MIB + BLOCK).await;
        let later = target + 3 * MIB / 2;
        let served = origin.served().split_off(mark);
        let ahead = served.iter().filter(|request| request.range.as_ref().unwrap().start >= later);
        assert_eq!(ahead.count(), 0, "{served:?}");
        comes(&session, target, 4 * MIB).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_sent_elsewhere_waits_for_what_it_needs() {
    let (_origin, session) = open(1000 * MIB, line(2 * MIB)).await;
    session.set_pace(pace(MIB));
    let mut file = Descriptor::new(session.clone(), Role::Player);
    read(&mut file, 0, 128 * KIB).await;
    let mut held = session.held();
    let target = 500 * MIB;
    // From the keyframe to where it is to begin, and a second of playing.
    let needed = target..target + 3 * MIB;
    let begun = Instant::now();
    session.go(needed.clone(), pausing(needed));
    assert!(*held.borrow_and_update());
    // It reads the sound at the far end first, then rests.
    read(&mut file, target + 2 * MIB, 64 * KIB).await;
    timeout(Duration::from_secs(5), held.changed()).await.unwrap().unwrap();
    assert!(!*held.borrow());
    let took = begun.elapsed();
    assert!(took < Duration::from_millis(1900), "{took:?}");
    let took = read(&mut file, target, 3 * MIB).await;
    assert!(took < Duration::from_millis(200), "{took:?}");
    // Back where everything is: no pause at all.
    session.go(0..64 * KIB, pausing(0..64 * KIB));
    assert!(!held.has_changed().unwrap());
}

/// Android's answers nobody while it waits for what it reads where it was sent.
#[tokio::test(flavor = "multi_thread")]
async fn a_player_stays_until_the_rest_comes_in_a_moment() {
    let (origin, session) = open(1000 * MIB, line(2 * MIB)).await;
    session.set_pace(pace(MIB));
    let mut file = Descriptor::new(session.clone(), Role::Player);
    read(&mut file, 0, 4 * MIB).await;
    let mut held = session.held();
    // It would wait by itself.
    let go = |range: Range<u64>| {
        session.go(range.clone(), pausing(range).map(|goal| Goal { pause: false, ..goal }))
    };
    let soon = Duration::from_secs(5);

    // Half a second is no trouble.
    go(300 * MIB..301 * MIB);
    assert!(session.awaits() && !session.is_far() && !*held.borrow_and_update());
    timeout(soon, session.arrives()).await.unwrap();
    assert!(!session.awaits() && !held.has_changed().unwrap());

    // Three seconds are. It is sent there for the last of them, and goes on after that.
    let begun = Instant::now();
    go(500 * MIB..506 * MIB);
    assert!(session.is_far() && *held.borrow_and_update());
    timeout(soon, session.nears()).await.unwrap();
    let nears = begun.elapsed();
    assert!(session.awaits() && !session.is_far() && *held.borrow());
    timeout(soon, session.arrives()).await.unwrap();
    let last = begun.elapsed() - nears;
    assert!(nears > soon / 5 && last > soon / 10 && last < soon * 2 / 5, "{nears:?}, then {last:?}");
    assert!(!session.awaits() && !*held.borrow_and_update());

    // The server falls silent.
    origin.change(|now| now.asleep = true);
    go(700 * MIB..701 * MIB);
    assert!(!session.is_far() && !*held.borrow());
    timeout(soon, held.changed()).await.unwrap().unwrap();
    assert!(!session.is_far() && *held.borrow_and_update());
    origin.change(|now| now.asleep = false);
    timeout(4 * soon, session.arrives()).await.unwrap();
    assert!(!*held.borrow());
    // Nobody waits for a file that is closed.
    origin.change(|now| now.asleep = true);
    go(100 * MIB..120 * MIB);
    let waits = tokio::spawn({
        let session = session.clone();
        async move { tokio::join!(session.nears(), session.arrives()) }
    });
    sleep(Duration::from_millis(50)).await;
    assert!(!waits.is_finished());
    session.close();
    timeout(soon, waits).await.unwrap().unwrap();
}

/// What a player sent elsewhere is still reading comes in one piece, however
/// little of it there is at a time.
#[tokio::test(flavor = "multi_thread")]
async fn brings_what_is_still_read_with_few_requests() {
    let (origin, session) = open(1000 * MIB, line(MIB)).await;
    session.set_pace(pace(MIB / 2));
    let mut file = Descriptor::new(session.clone(), Role::Player);
    read(&mut file, 0, 128 * KIB).await;
    let needed = 500 * MIB..520 * MIB;
    session.go(needed.clone(), pausing(needed));
    let elsewhere = 100 * MIB..101 * MIB;
    let begun = Instant::now();
    // Not where a block begins: the system reads as it likes.
    for part in 0..4 {
        read(&mut file, elsewhere.start + 16 * KIB + part * 128 * KIB, 128 * KIB).await;
    }
    let took = begun.elapsed();
    assert!(took < Duration::from_secs(4), "{took:?}");
    let served = origin.served();
    let requests = served.iter().filter(|request| elsewhere.contains(&request.range.as_ref().unwrap().start));
    let requests = requests.count();
    assert!(requests <= 6, "{requests}: {served:?}");
}

/// It was thought to need more than it does: what is left to bring lies with
/// one connection, until the others take their share.
#[tokio::test(flavor = "multi_thread")]
async fn everyone_helps_with_what_is_left() {
    let limited = Conditions { per_connection: Some(MIB), ..far(100 * MIB) };
    let (_origin, session) = open(1000 * MIB, limited).await;
    sleep(Duration::from_millis(1500)).await;
    let place = 500 * MIB;
    let first = place..place + 24 * MIB;
    session.go(first.clone(), pausing(first));
    sleep(Duration::from_millis(600)).await;
    let begun = Instant::now();
    session.revise(pausing(place..place + 4 * MIB).unwrap());
    comes(&session, place, 4 * MIB).await;
    // One alone would take three and a half seconds.
    let took = begun.elapsed();
    assert!(took < Duration::from_millis(1500), "{took:?}");
    assert!(!session.awaits());
}

/// The same, by less: what was begun for later is needed right after that. It
/// is not stopped, to be asked for again a moment later.
#[tokio::test(flavor = "multi_thread")]
async fn goes_on_with_what_is_needed_next() {
    let (origin, session) = open(1000 * MIB, far(4 * MIB)).await;
    session.set_pace(pace(MIB));
    sleep(Duration::from_millis(1500)).await;
    let mark = origin.served().len();
    let place = 500 * MIB;
    let first = place..place + 4 * MIB;
    session.go(first.clone(), pausing(first));
    sleep(Duration::from_millis(400)).await;
    session.revise(pausing(place..place + 2 * MIB).unwrap());
    comes(&session, place, 4 * MIB).await;
    let served = origin.served().split_off(mark);
    let mut asked: Vec<_> = served.into_iter().filter_map(|request| request.range).collect();
    asked.sort_by_key(|range| range.start);
    assert!(asked.windows(2).all(|two| two[0].end <= two[1].start), "{asked:?}");
}

/// Nothing is kept but in memory, and the keyframe before is far away: there is
/// no room for all of it at once.
#[tokio::test(flavor = "multi_thread")]
async fn asks_a_player_to_wait_for_no_more_than_can_be_kept() {
    let config = Config { memory: 8 * MIB, ..Config::default() };
    let (origin, session) = open_with(1000 * MIB, line(40 * MIB), config).await;
    let mut held = session.held();
    let needed = 500 * MIB..520 * MIB;
    session.go(needed.clone(), pausing(needed.clone()));
    assert!(*held.borrow_and_update());
    let waited = timeout(Duration::from_secs(3), held.changed()).await;
    assert!(waited.is_ok(), "it waits for what cannot come");
    assert!(!*held.borrow());
    // It takes in the rest as it comes, and nothing is asked for twice.
    let mut file = Descriptor::new(session.clone(), Role::Player);
    read(&mut file, needed.start, 20 * MIB).await;
    let sent = origin.sent() / MIB;
    assert!(sent < 28, "{sent} MiB");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paused_player_gets_past_quiet_connections() {
    let (origin, session) = open(1000 * MIB, line(20 * MIB)).await;
    origin.change(|conditions| conditions.go_quiet = Some((2, 50_000)));
    let mut held = session.held();
    // Nobody reads: it pauses, and may well have enough for the moment.
    let needed = 500 * MIB..502 * MIB;
    session.go(needed.clone(), pausing(needed));
    assert!(*held.borrow_and_update());
    timeout(Duration::from_secs(20), held.changed()).await.unwrap().unwrap();
    assert!(!*held.borrow());
}

#[tokio::test(flavor = "multi_thread")]
async fn lets_go_of_a_player_that_waits() {
    let (_origin, session) = open(100 * MIB, line(64 * KIB)).await;
    let waiting = tokio::spawn({
        let mut file = Descriptor::new(session.clone(), Role::Player);
        async move { file.read(50 * MIB, &mut vec![0; BLOCK as usize]).await }
    });
    sleep(Duration::from_millis(300)).await;
    assert!(session.status().waiting);
    let begun = Instant::now();
    session.let_go();
    assert_eq!(waiting.await.unwrap(), Err(Error::Closed));
    assert!(begun.elapsed() < Duration::from_millis(50));
    // Pictures can still be taken out of it.
    let mut look = Descriptor::new(session.clone(), Role::Lookup);
    read(&mut look, 60 * MIB, 4 * KIB).await;
    assert_eq!(session.status().failed, None);
}
