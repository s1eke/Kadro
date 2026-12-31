//! Somebody who watches a film over a bad connection: straight from the server, and
//! through `kadro-stream`.
//!
//! The crates with the players have them watch. It takes minutes and a film, so only
//! when asked to: `-p kadro-gst` on Linux, `-p kadro-native` on Windows.
//!
//! ```sh
//! KADRO_FILM=/path/to/film.mkv cargo test --release -p kadro-gst -- --ignored --nocapture smooth
//! ```

#[cfg(windows)]
pub mod engine;

use std::{
    cell::Cell,
    fmt,
    path::PathBuf,
    time::{Duration, Instant},
};

use kadro_origin::{Conditions, Files, Origin};
use kadro_stream::{Access, Config, Http, HttpFile, Playing, Streams};

/// A player with a film in it.
pub trait Player {
    /// Lets it go on for a moment. It panics once the film failed.
    fn turn(&self);
    /// It has a picture, and can begin.
    fn ready(&self) -> bool;
    fn play(&self);
    /// Of the picture that is shown, in seconds.
    fn time(&self) -> f64;
    fn duration(&self) -> f64;
    fn set_rate(&self, rate: f64);
    fn seek(&self, time: f64);
    /// It is where it was sent last.
    fn there(&self) -> bool;
}

/// What the app would tell its core meanwhile. Nothing, when the film comes from the
/// server itself.
#[derive(Clone, Copy)]
pub struct Core<'a> {
    stream: Option<(&'a Streams, u32)>,
    /// When the user chose the film.
    asked: Instant,
}

impl Core<'_> {
    /// The number of the stream, if the film comes through one.
    pub fn stream(&self) -> Option<u32> {
        self.stream.map(|(_, id)| id)
    }
}

/// How it went: seconds, but for the shares.
#[derive(Debug, Default)]
pub struct Run {
    /// From choosing it to the picture moving.
    begins: f64,
    /// By speed, the share of the time the picture stood still after that.
    still: Vec<(f64, f64)>,
    /// From letting the seek bar go to the picture moving on.
    jumps: Vec<f64>,
}

impl fmt::Display for Run {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "begins after {:.2} s; standing still", self.begins)?;
        for (rate, share) in &self.still {
            write!(f, " {rate}×: {:.0}%", share * 100.0)?;
        }
        write!(f, "; jumps")?;
        for jump in &self.jumps {
            write!(f, " {jump:.2}")?;
        }
        write!(f, " s")
    }
}

/// The picture stands still when no other has come for so long.
const STILL: Duration = Duration::from_millis(250);

/// Two servers whose lines are slow, but faster than a film of 8 Mbit/s needs at three
/// times its speed.
fn lines() -> [(&'static str, Conditions); 2] {
    let line = |handshake, delay, per_connection| Conditions {
        handshake: Duration::from_millis(handshake),
        delay: Duration::from_millis(delay),
        per_connection: Some(per_connection),
        total: Some(per_connection * 4),
        ..Conditions::default()
    };
    [
        ("a server in the same country", line(60, 40, 2_500_000)),
        ("a server on another continent", line(400, 200, 1_500_000)),
    ]
}

/// Has the film `KADRO_FILM` names watched by `play`, which opens the address and hands
/// the player to [`watch`]: from the server, and as one of these streams. It has to be five
/// minutes long.
pub fn compare(streams: &Streams, play: impl Fn(&str, Core) -> Run) {
    let film = PathBuf::from(std::env::var("KADRO_FILM").expect("KADRO_FILM names a film"));
    let name = film.file_name().unwrap().to_str().unwrap();
    let folder = film.parent().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let mut stood = Vec::new();
    for (line, conditions) in lines() {
        println!("\n{name}, {line}");
        let start = |conditions| {
            let origin = Origin::start(Files::Folder(folder.to_owned()), conditions);
            let origin = runtime.block_on(origin);
            let url = origin.url(&format!("/{name}"));
            (origin, url)
        };
        let (_origin, url) = start(conditions.clone());
        println!("  direct  {}", play(&url, Core { stream: None, asked: Instant::now() }));

        let (_origin, url) = start(conditions);
        let file = HttpFile::new(Http::new().unwrap(), url.parse().unwrap(), Access::default());
        let asked = Instant::now();
        let ready = streams.open(file.unwrap(), None, Config::default());
        let ready = runtime.block_on(ready).unwrap();
        let ours = play(&ready.url, Core { stream: Some((streams, ready.id)), asked });
        streams.close(ready.id);
        println!("  kadro   {ours}");
        let still = ours.still.iter().filter(|(_, share)| *share >= 0.05);
        stood.extend(still.map(|(rate, share)| format!("{line}: at {rate}× it stood still {share:.2}")));
    }
    // Only now: what the other server gave is worth knowing all the same.
    assert!(stood.is_empty(), "{}", stood.join("\n"));
}

/// Watches it at three speeds, then goes to and fro in it.
pub fn watch(player: &dyn Player, core: Core) -> Run {
    let mut viewer = Viewer { player, core, rate: 1.0, told: Cell::new(None) };
    viewer.until(|| player.ready());
    player.play();
    viewer.until(|| player.time() > 0.2);
    let mut run = Run { begins: core.asked.elapsed().as_secs_f64() - 0.2, ..Run::default() };
    for rate in [1.0, 2.0, 3.0] {
        viewer.set_rate(rate);
        run.still.push((rate, viewer.still(12.0)));
    }
    viewer.set_rate(1.0);
    for time in [200.0, 120.0, 250.0, 150.0, 280.0] {
        run.jumps.push(viewer.jump(time, 0.6));
        viewer.still(1.0);
    }
    run
}

struct Viewer<'a> {
    player: &'a dyn Player,
    core: Core<'a>,
    rate: f64,
    told: Cell<Option<Instant>>,
}

impl Viewer<'_> {
    fn turn(&self) {
        self.player.turn();
        // What the app does once a second.
        if let Some((streams, id)) = self.core.stream
            && self.told.get().is_none_or(|at| at.elapsed() > Duration::from_secs(1))
        {
            self.told.set(Some(Instant::now()));
            let (time, duration) = (self.player.time(), self.player.duration());
            streams.playing(id, Playing { time, rate: self.rate, duration });
        }
    }

    fn until(&self, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(60), "stuck");
            self.turn();
        }
    }

    fn set_rate(&mut self, rate: f64) {
        self.rate = rate;
        self.told.set(None);
        self.player.set_rate(rate);
        self.turn();
    }

    /// The share of the next `wall` seconds the picture stands still.
    fn still(&self, wall: f64) -> f64 {
        let start = Instant::now();
        let (mut shown, mut since) = (self.player.time(), start);
        let mut still = Duration::ZERO;
        let mut over = false;
        while !over {
            self.turn();
            over = start.elapsed().as_secs_f64() >= wall;
            if over || self.player.time() != shown {
                if since.elapsed() > STILL {
                    still += since.elapsed();
                }
                (shown, since) = (self.player.time(), Instant::now());
            }
        }
        still.as_secs_f64() / wall
    }

    /// Goes to `time`, held there on the seek bar for `held` seconds.
    fn jump(&self, time: f64, held: f64) -> f64 {
        let aim = |time| {
            if let Some((streams, id)) = self.core.stream {
                streams.aim(id, time);
            }
        };
        aim(Some(time));
        self.still(held);
        let start = Instant::now();
        self.player.seek(time);
        self.until(|| self.player.there());
        aim(None);
        // The picture of before is still there for a while.
        let goes_on = time + 0.2 * self.rate..time + 5.0;
        self.until(|| goes_on.contains(&self.player.time()));
        start.elapsed().as_secs_f64() - 0.2
    }
}
