//! How a remote video plays over a bad connection: straight from the server,
//! and through `kadro-stream`.
//!
//! It takes minutes and a film, so it only runs when asked to:
//!
//! ```sh
//! KADRO_FILM=film.mkv cargo test --release -p kadro-gst -- --ignored --nocapture smooth
//! ```

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use gst::glib;
use kadro_origin::{Conditions, Files, Origin};
use kadro_stream::{Access, Config, Http, HttpFile, Playing, Streams};

use super::*;

/// How it went: seconds, but for the shares.
#[derive(Debug, Default)]
struct Run {
    first_frame: f64,
    /// By speed, the share of the time the picture stood still.
    still: Vec<(f64, f64)>,
    /// From letting the seek bar go to the picture moving on.
    seeks: Vec<f64>,
}

struct Player<'a> {
    engine: Rc<Engine>,
    seeked: Rc<Cell<bool>>,
    prepared: Rc<Cell<bool>>,
    context: &'a glib::MainContext,
    streams: Option<(&'a Streams, u32)>,
    rate: f64,
    told: Cell<Option<Instant>>,
}

impl Player<'_> {
    fn turn(&self) {
        self.context.iteration(false);
        std::thread::sleep(Duration::from_millis(2));
        // What the app does once a second.
        if let Some((streams, id)) = self.streams
            && self.told.get().is_none_or(|at| at.elapsed() > Duration::from_secs(1))
        {
            self.told.set(Some(Instant::now()));
            streams.playing(
                id,
                Playing {
                    time: self.time(),
                    rate: self.rate,
                    duration: self.engine.duration().nseconds() as f64 / 1e9,
                },
            );
        }
    }

    fn until(&self, done: impl Fn() -> bool) -> f64 {
        let start = Instant::now();
        while !done() {
            assert!(!self.engine.failed.get(), "the stream failed");
            assert!(start.elapsed() < Duration::from_secs(60), "stuck");
            self.turn();
        }
        start.elapsed().as_secs_f64()
    }

    fn time(&self) -> f64 {
        self.engine.position().nseconds() as f64 / 1e9
    }

    fn set_rate(&mut self, rate: f64) {
        self.rate = rate;
        self.told.set(None);
        self.seeked.set(false);
        self.engine.set_rate(rate);
        self.turn();
    }

    /// The share of the next `wall` seconds the picture stands still.
    fn still(&self, wall: f64) -> f64 {
        let (from, start) = (self.time(), Instant::now());
        while start.elapsed().as_secs_f64() < wall {
            self.turn();
        }
        let played = (self.time() - from) / self.rate;
        (1.0 - played / start.elapsed().as_secs_f64()).max(0.0)
    }

    /// Goes to `time`, held there on the seek bar for `held` seconds.
    fn seek(&self, time: f64, held: f64) -> f64 {
        if let Some((streams, id)) = self.streams {
            streams.aim(id, Some(time));
        }
        self.still(held);
        self.seeked.set(false);
        self.engine.seek(gst::ClockTime::from_seconds_f64(time));
        let start = Instant::now();
        self.until(|| self.seeked.get());
        if let Some((streams, id)) = self.streams {
            streams.aim(id, None);
        }
        self.until(|| self.time() > time + 0.2 * self.rate);
        start.elapsed().as_secs_f64() - 0.2
    }
}

fn play(url: &str, streams: Option<(&Streams, u32)>) -> Run {
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            let sink = |name| {
                gst::ElementFactory::make(name)
                    .property("sync", true)
                    .build()
                    .unwrap()
            };
            let (video, audio) = (sink("fakesink"), sink("fakesink"));
            let prepared = Rc::new(Cell::new(false));
            let seeked = Rc::new(Cell::new(false));
            let (tell_prepared, tell_seeked) = (prepared.clone(), seeked.clone());
            let engine = Engine::open(url, &video, Some(&audio), 1.0, move |event| match event {
                Event::Prepared { .. } => tell_prepared.set(true),
                Event::Seeked => tell_seeked.set(true),
                other => panic!("{other:?}"),
            })
            .unwrap();
            let mut player = Player {
                engine,
                seeked,
                prepared,
                context: &context,
                streams,
                rate: 1.0,
                told: Cell::new(None),
            };
            let mut run = Run {
                first_frame: player.until(|| player.prepared.get()),
                ..Run::default()
            };
            player.engine.play();
            for rate in [1.0, 2.0, 3.0] {
                player.set_rate(rate);
                run.still.push((rate, player.still(12.0)));
            }
            player.set_rate(1.0);
            for time in [200.0, 120.0, 250.0, 150.0, 280.0] {
                run.seeks.push(player.seek(time, 0.6));
                player.still(1.0);
            }
            run
        })
        .unwrap()
}

#[test]
#[ignore = "takes minutes and a film"]
fn smooth() {
    gst::init().unwrap();
    let film = PathBuf::from(std::env::var("KADRO_FILM").expect("KADRO_FILM names a film"));
    let name = film.file_name().unwrap().to_str().unwrap().to_owned();
    let folder = film.parent().unwrap().to_path_buf();
    let ms = Duration::from_millis;
    let lines = [
        (
            "a server in the same country",
            Conditions {
                handshake: ms(60),
                delay: ms(40),
                per_connection: Some(2_500_000),
                total: Some(10_000_000),
                ..Conditions::default()
            },
        ),
        (
            "a server on another continent",
            Conditions {
                handshake: ms(400),
                delay: ms(200),
                per_connection: Some(1_500_000),
                total: Some(6_000_000),
                ..Conditions::default()
            },
        ),
    ];
    let runtime = tokio::runtime::Runtime::new().unwrap();
    for (line, conditions) in lines {
        let start = |conditions| {
            let files = Files::Folder(folder.clone());
            runtime.block_on(Origin::start(files, conditions))
        };
        let origin = start(conditions.clone());
        let direct = play(&origin.url(&format!("/{name}")), None);

        let origin = start(conditions);
        let streams = runtime.block_on(Streams::start(None, 0)).unwrap();
        let url = origin.url(&format!("/{name}")).parse().unwrap();
        let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
        let asked = Instant::now();
        let ready = runtime.block_on(streams.open(file, None, Config::default()));
        let ready = ready.unwrap();
        let opened = asked.elapsed().as_secs_f64();
        let mut ours = play(&ready.url, Some((&streams, ready.id)));
        ours.first_frame += opened;

        println!("\n{name}, {line}");
        for (who, run) in [("direct", &direct), ("kadro", &ours)] {
            let still: Vec<String> = run
                .still
                .iter()
                .map(|(rate, share)| format!("{rate}×: {:.0}%", share * 100.0))
                .collect();
            let seeks: Vec<String> = run.seeks.iter().map(|s| format!("{s:.2}")).collect();
            println!(
                "  {who:<7} first frame {:.2} s; standing still {}; seeks {} s",
                run.first_frame,
                still.join(", "),
                seeks.join(" ")
            );
        }
        for (rate, share) in &ours.still {
            assert!(*share < 0.08, "{line}: at {rate}× it stood still {share}");
        }
    }
}
