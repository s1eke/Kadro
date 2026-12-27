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
    Access, Config, Descriptor, Error, Goal, Http, HttpFile, Opening, Pace, Role, Session,
    descriptor::start, plan::BLOCK,
};
use tokio::time::{sleep, timeout};

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;

async fn open(size: u64, conditions: Conditions) -> (Origin, Session) {
    let origin = Origin::start(Files::one("/a.mp4", size), conditions).await;
    let url = origin.url("/a.mp4").parse().unwrap();
    let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
    match Session::open(Arc::new(file), None, Config::default()).await {
        Ok(Opening::Seekable(session)) => (origin, session),
        _ => panic!("not opened"),
    }
}

/// A line that carries `total` bytes a second, and takes a while to answer.
fn line(total: u64) -> Conditions {
    Conditions {
        delay: Duration::from_millis(20),
        total: Some(total),
        ..Conditions::default()
    }
}

/// Has the player pause until all of `range` is here.
fn pausing(range: Range<u64>) -> Option<Goal> {
    Some(Goal { range, pause: true })
}

/// A film of `bitrate` bytes a second, played as it is meant to be.
fn pace(bitrate: u64) -> Pace {
    Pace {
        bitrate: bitrate as f64,
        rate: 1.0,
    }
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
    let goal = Goal {
        range: target..target + 2 * MIB,
        pause: false,
    };
    session.go(goal.range.clone(), Some(goal));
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
    // five of them.
    assert!(done.seconds > 11.0, "{done:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn leaves_a_player_alone_that_the_line_can_feed() {
    let (_origin, session) = open(1000 * MIB, line(5 * MIB / 4)).await;
    let mut player = Player::new(&session, Film::new(MIB));
    let done = player.play(0.0, Duration::from_secs(12)).await;
    let paused: Duration = done.pauses.iter().sum();
    assert!(done.pauses.len() < 2 && paused < Duration::from_secs(4), "{done:?}");
    assert!(done.frozen + done.silent < Duration::from_millis(200), "{done:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn keeps_ahead_of_picture_and_sound_far_apart() {
    let (origin, session) = open(1000 * MIB, line(12 * MIB)).await;
    let film = Film {
        rate: 4.0,
        sound_at: Some(500 * MIB),
        ..Film::new(MIB)
    };
    let done = Player::new(&session, film).play(0.0, Duration::from_secs(8)).await;
    let paused: Duration = done.pauses.iter().sum();
    assert!(done.pauses.len() < 2 && paused < Duration::from_secs(1), "{done:?}");
    assert!(done.frozen + done.silent < Duration::from_millis(100), "{done:?}");
    // The two places are read on, not begun anew at every turn.
    let asked = origin.served().len();
    assert!(asked < 80, "{asked} requests");
}

/// A phone's line, some way from the server: `total` bytes a second.
fn far(total: u64) -> Conditions {
    Conditions {
        delay: Duration::from_millis(100),
        total: Some(total),
        ..Conditions::default()
    }
}

/// Has a film of 3 Mbit/s played, sends the player elsewhere again and again,
/// and tells what came of it each time.
async fn drags(rate: f64, total: u64) -> Vec<Played> {
    let film = Film {
        rate,
        ..Film::new(390_000)
    };
    let (_origin, session) = open(1000 * MIB, far(total)).await;
    let mut player = Player::new(&session, film);
    // Long enough to know the line.
    player.play(0.0, Duration::from_secs(4)).await;
    let mut drags = Vec::new();
    for time in [217.3, 434.6, 651.9, 869.2] {
        let start = start(&session, rate);
        drags.push(player.go(time, start.film, start.pause, Duration::from_secs(4)).await);
    }
    drags
}

/// Begins soon after every drag, and then plays without a stop.
#[tokio::test(flavor = "multi_thread")]
async fn plays_on_soon_wherever_it_is_sent() {
    // The speed, the line, and how long it may take to begin.
    let lines = [(1.0, 1_300_000, 1600), (1.0, 2_000_000, 1200), (3.0, 2_400_000, 1600)];
    let lines = lines.map(|(rate, total, most)| (tokio::spawn(drags(rate, total)), rate, most));
    for (drags, rate, most) in lines {
        for done in drags.await.unwrap() {
            assert!(done.begun < Duration::from_millis(most), "{rate}×: {done:?}");
            assert!(done.pauses.is_empty(), "{rate}×: {done:?}");
            assert!(done.frozen + done.silent < Duration::from_millis(100), "{rate}×: {done:?}");
        }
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
