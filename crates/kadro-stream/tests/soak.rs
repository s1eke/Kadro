//! Somebody who cannot sit still, on lines of every kind: they drag, skip,
//! pause and change the speed for as long as `KADRO_SOAK` says (in seconds for
//! each line, 5 by itself). Whatever they do, every byte is right, no wait is
//! longer than the line explains, and little is fetched for nothing.
//!
//! The bounds are wide, for machines that are busy. What really comes of it is
//! printed: `KADRO_SOAK=60 cargo test --release -p kadro-stream --test soak --
//! --test-threads=1 --nocapture`.

use std::{
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

use kadro_origin::{Conditions, Files, Origin, is_made};
use kadro_stream::{
    Access, Config, Disk, Http, HttpFile, Opening, Pace, Role, Session, plan::BLOCK,
};

const MIB: u64 = 1024 * 1024;
const SIZE: u64 = 3000 * MIB;
/// Bytes a second of a film in 4K.
const BITRATE: f64 = 3.0 * MIB as f64;
const LINE: u64 = 16 * MIB;

/// Numbers that look random and are the same every time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn of(&mut self, range: Range<u64>) -> u64 {
        range.start + self.below(range.end - range.start)
    }
}

#[derive(Debug, Default)]
struct Seen {
    /// From letting go of the seek bar to the first second of film.
    after_seeks: Vec<Duration>,
    /// While it played.
    stalls: Vec<Duration>,
    sent: u64,
    /// Bytes of the file that were here in the end.
    kept: u64,
}

impl Seen {
    fn longest(waits: &[Duration]) -> Duration {
        waits.iter().max().copied().unwrap_or_default()
    }
}

fn soak() -> Duration {
    let seconds = std::env::var("KADRO_SOAK").ok();
    Duration::from_secs(seconds.and_then(|text| text.parse().ok()).unwrap_or(5))
}

/// Watches a film on such a line. `disk` or not, memory is short.
async fn watch(name: &str, line: Conditions, disk: bool, seed: u64) -> Seen {
    let origin = Origin::start(Files::one("/film.mkv", SIZE), line).await;
    let url = origin.url("/film.mkv").parse().unwrap();
    let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
    let folder = std::env::temp_dir().join(format!("kadro-soak-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let kept = disk.then(|| Arc::new(Disk::open(&folder, 8000 * MIB).unwrap()));
    let config = Config {
        memory: 48 * MIB,
        ..Config::default()
    };
    let session = match Session::open(Arc::new(file), kept, config).await {
        Ok(Opening::Seekable(session)) => session,
        _ => panic!("it opens"),
    };

    let mut seen = Seen::default();
    let mut dice = Dice(seed);
    let mut rate = 1.0;
    session.set_pace(Pace { bitrate: BITRATE, rate });
    let mut reader = session.read(0..SIZE, Role::Player);
    let ends = Instant::now() + soak();
    while Instant::now() < ends {
        // It plays for a while: what is due is read, as far as it is here.
        let (from, since) = (reader.pos(), Instant::now());
        let play = Duration::from_millis(dice.of(200..1500));
        while since.elapsed() < play {
            let due = from + (since.elapsed().as_secs_f64() * BITRATE * rate) as u64 + BLOCK;
            while reader.pos() < due.min(SIZE) {
                let (at, asked) = (reader.pos(), Instant::now());
                let data = reader.next().await.unwrap().unwrap();
                assert!(is_made(at, &data), "wrong bytes at {at}");
                let wait = asked.elapsed();
                if wait > Duration::from_millis(100) {
                    seen.stalls.push(wait);
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        match dice.below(8) {
            0 => tokio::time::sleep(Duration::from_millis(dice.of(100..1200))).await,
            1 | 2 => {
                rate = [0.5, 1.0, 1.5, 2.0, 3.0][dice.below(5) as usize];
                session.set_pace(Pace { bitrate: BITRATE, rate });
            }
            skip => {
                let near = skip < 5;
                let target = match near {
                    true => reader.pos().saturating_sub(20 * MIB) + dice.below(60 * MIB),
                    false => dice.below(SIZE - 100 * MIB),
                };
                if !near {
                    // The seek bar passes some places, and shows a picture of each.
                    for _ in 0..dice.of(1..7) {
                        let place = dice.below(SIZE - 100 * MIB);
                        session.aim(Some(place..place + 6 * MIB));
                        let look = session.clone();
                        tokio::spawn(async move {
                            let _ = look.read_all(place..place + MIB, Role::Lookup).await;
                        });
                        tokio::time::sleep(Duration::from_millis(dice.of(20..120))).await;
                    }
                    session.aim(Some(target..target + 6 * MIB));
                    tokio::time::sleep(Duration::from_millis(dice.of(0..300))).await;
                }
                let asked = Instant::now();
                session.go(target..target + 6 * MIB, None);
                reader = session.read(target..SIZE, Role::Player);
                while reader.pos() < target + BITRATE as u64 {
                    let at = reader.pos();
                    let data = reader.next().await.unwrap().unwrap();
                    assert!(is_made(at, &data), "wrong bytes at {at}");
                }
                seen.after_seeks.push(asked.elapsed());
            }
        }
    }
    seen.sent = origin.sent();
    seen.kept = session.status().buffered.iter().map(|here| here.end - here.start).sum();
    session.close();
    let _ = std::fs::remove_dir_all(&folder);
    let (mut after, stalls) = (seen.after_seeks.clone(), seen.stalls.iter().sum::<Duration>());
    after.sort();
    eprintln!(
        "{name}: {} seeks, half within {:?}, all within {:?}; {} stalls, {stalls:?} in all, the longest {:?}; {} MiB sent, {} kept",
        after.len(),
        after.get(after.len() / 2).copied().unwrap_or_default(),
        Seen::longest(&seen.after_seeks),
        seen.stalls.len(),
        Seen::longest(&seen.stalls),
        seen.sent / MIB,
        seen.kept / MIB,
    );
    seen
}

fn line() -> Conditions {
    Conditions {
        handshake: Duration::from_millis(40),
        delay: Duration::from_millis(40),
        total: Some(LINE),
        ..Conditions::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_good_line() {
    let seen = watch("good", line(), true, 11).await;
    assert!(Seen::longest(&seen.after_seeks) < Duration::from_secs(3), "{seen:?}");
    assert!(Seen::longest(&seen.stalls) < Duration::from_secs(2), "{seen:?}");
    // What is under way when they go elsewhere is lost.
    let lost = seen.sent - seen.kept;
    assert!(lost < seen.kept / 5 + 16 * MIB, "{} MiB for nothing", lost / MIB);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_good_line_and_no_disk() {
    let seen = watch("memory", line(), false, 12).await;
    assert!(Seen::longest(&seen.after_seeks) < Duration::from_secs(3), "{seen:?}");
    assert!(Seen::longest(&seen.stalls) < Duration::from_secs(2), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_limits_every_connection() {
    let slow = Conditions {
        per_connection: Some(3 * MIB),
        delay: Duration::from_millis(120),
        ..line()
    };
    let seen = watch("limits", slow, true, 13).await;
    assert!(Seen::longest(&seen.after_seeks) < Duration::from_secs(6), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn connections_that_break() {
    let breaks = Conditions {
        break_off: Some((3, 300_000)),
        ..line()
    };
    let seen = watch("breaks", breaks, true, 14).await;
    assert!(Seen::longest(&seen.after_seeks) < Duration::from_secs(8), "{seen:?}");
    assert!(Seen::longest(&seen.stalls) < Duration::from_secs(6), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn connections_that_go_quiet() {
    let quiet = Conditions {
        go_quiet: Some((5, 200_000)),
        ..line()
    };
    let seen = watch("quiet", quiet, true, 15).await;
    assert!(Seen::longest(&seen.after_seeks) < Duration::from_secs(12), "{seen:?}");
    assert!(Seen::longest(&seen.stalls) < Duration::from_secs(10), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_takes_two_requests_at_once() {
    let few = Conditions {
        most_requests: Some(2),
        ..line()
    };
    let seen = watch("few", few, true, 16).await;
    assert!(Seen::longest(&seen.after_seeks) < Duration::from_secs(8), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn links_that_run_out() {
    let moving = Conditions {
        redirect: Some(5),
        ..line()
    };
    let seen = watch("moving", moving, true, 17).await;
    assert!(Seen::longest(&seen.after_seeks) < Duration::from_secs(6), "{seen:?}");
}
