//! A stream read as a file, the way Android's player and its helpers do.

use std::{
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

use kadro_origin::{Conditions, Files, Origin, is_made};
use kadro_stream::{
    Access, Config, Descriptor, Error, Goal, Http, HttpFile, Opening, Pace, Role, Session,
    plan::BLOCK,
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

/// What came of playing for a while.
#[derive(Debug, Default)]
struct Played {
    /// How long the picture stood still while the sound went on.
    frozen: Duration,
    /// How long there was no sound either, though nobody paused it.
    silent: Duration,
    /// The pauses it was told to make.
    pauses: Vec<Duration>,
    /// The seconds it played.
    seconds: f64,
}

/// Plays a film from the start on as Android's player plays a file: one
/// thread takes in picture and sound by turns, eight pictures or 64 pieces of
/// sound at a time, whenever little is left of one of them. The clock goes
/// with the sound. That is next to the picture, or in a place of its own.
async fn play(session: &Session, pace: Pace, sound_at: Option<u64>, wall: Duration) -> Played {
    // In milliseconds of film.
    const PICTURE: u64 = 40;
    const SOUND: u64 = 21;
    const PICTURES_AHEAD: u64 = 200;
    const SOUND_AHEAD: u64 = 1000;
    let bitrate = pace.bitrate as u64;
    let sound_place = move |time: u64| match sound_at {
        Some(start) => start + 32 * KIB * time / 1000,
        None => bitrate * time / 1000,
    };
    let mut file = Descriptor::new(session.clone(), Role::Player);
    let held = session.held();
    let clock = Arc::new(AtomicU64::new(0));
    // Until when there is picture, and sound.
    let (picture, sound) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let reading = tokio::spawn({
        let (clock, picture, sound) = (clock.clone(), picture.clone(), sound.clone());
        async move {
            loop {
                let now = clock.load(Relaxed);
                let (pictures, sounds) = (picture.load(Relaxed), sound.load(Relaxed));
                if pictures < now + PICTURES_AHEAD {
                    for time in (pictures..).step_by(PICTURE as usize).take(8) {
                        read(&mut file, bitrate * time / 1000, bitrate * PICTURE / 1000).await;
                        picture.store(time + PICTURE, Relaxed);
                    }
                } else if sounds < now + SOUND_AHEAD {
                    for time in (sounds..).step_by(SOUND as usize).take(64) {
                        read(&mut file, sound_place(time), 4 * KIB).await;
                        sound.store(time + SOUND, Relaxed);
                    }
                } else {
                    sleep(Duration::from_millis(5)).await;
                }
            }
        }
    });
    // It begins once it has taken in some of both.
    while sound.load(Relaxed) < 64 * SOUND {
        sleep(Duration::from_millis(5)).await;
    }
    session.set_pace(pace);
    let (begun, mut time, mut done) = (Instant::now(), 0.0, Played::default());
    let mut paused: Option<Instant> = None;
    let mut before = Instant::now();
    while begun.elapsed() < wall {
        sleep(Duration::from_millis(10)).await;
        let gone = before.elapsed();
        before = Instant::now();
        if *held.borrow() {
            paused.get_or_insert(before);
            continue;
        }
        if let Some(since) = paused.take() {
            done.pauses.push(since.elapsed());
        }
        if time >= sound.load(Relaxed) as f64 {
            done.silent += gone;
            continue;
        }
        time += gone.as_secs_f64() * 1000.0 * pace.rate;
        clock.store(time as u64, Relaxed);
        if time >= picture.load(Relaxed) as f64 {
            done.frozen += gone;
        }
    }
    reading.abort();
    done.seconds = time / 1000.0;
    done
}

#[tokio::test(flavor = "multi_thread")]
async fn has_a_player_pause_before_it_runs_dry() {
    // Played faster than the line brings it.
    let bitrate = 3 * MIB / 2;
    let (_origin, session) = open(1000 * MIB, line(MIB)).await;
    let done = play(&session, pace(bitrate), None, Duration::from_secs(25)).await;
    // Seldom and for a while, not at every block, and never without a word.
    assert!((2..=6).contains(&done.pauses.len()), "{done:?}");
    assert!(done.pauses.iter().all(|pause| *pause > Duration::from_millis(500)), "{done:?}");
    assert!(done.frozen + done.silent < Duration::from_millis(200), "{done:?}");
    // The line brings 17 seconds of film. It may just have filled up.
    assert!(done.seconds > 12.0, "{done:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn leaves_a_player_alone_that_the_line_can_feed() {
    let (_origin, session) = open(1000 * MIB, line(5 * MIB / 4)).await;
    let done = play(&session, pace(MIB), None, Duration::from_secs(12)).await;
    let paused: Duration = done.pauses.iter().sum();
    assert!(done.pauses.len() < 2 && paused < Duration::from_secs(4), "{done:?}");
    assert!(done.frozen + done.silent < Duration::from_millis(200), "{done:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn keeps_ahead_of_picture_and_sound_far_apart() {
    let (origin, session) = open(1000 * MIB, line(12 * MIB)).await;
    let fast = Pace {
        rate: 4.0,
        ..pace(MIB)
    };
    let done = play(&session, fast, Some(500 * MIB), Duration::from_secs(8)).await;
    let paused: Duration = done.pauses.iter().sum();
    assert!(done.pauses.len() < 2 && paused < Duration::from_secs(1), "{done:?}");
    assert!(done.frozen + done.silent < Duration::from_millis(100), "{done:?}");
    // The two places are read on, not begun anew at every turn.
    let asked = origin.served().len();
    assert!(asked < 80, "{asked} requests");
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
