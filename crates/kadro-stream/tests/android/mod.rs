//! Android's player, as far as the file it plays is concerned. Its habits
//! were measured (API 30 and 36): what it reads when, and what comes of a
//! wait.

// Every test file takes what it needs of this.
#![allow(dead_code)]

use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

use kadro_stream::{Appetite, Descriptor, Goal, Pace, Playing, Role, Session, StreamFile, Streams};
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
    time::sleep,
};

/// What the system asks for at a time.
const PART: u64 = 128 * 1024;

/// Milliseconds of film in a picture.
const PICTURE: u64 = 40;
/// How many of them it takes in at a time, and how many packets of sound.
const PICTURES: u64 = 8;
const PACKETS: u64 = 64;
/// It takes in more pictures when less than this is left.
const PICTURES_LEFT: u64 = 200;
/// From having what it begins with to the first sound, at the least.
const BEGINS: Duration = Duration::from_millis(170);

/// A film, and how it is played.
#[derive(Clone, Copy, Debug)]
pub struct Film {
    /// Bytes a second, at its usual speed.
    pub bitrate: u64,
    pub rate: f64,
    /// Where its picture begins: after the index, if that is at the front.
    pub begins_at: u64,
    /// Where the sound is, when it is not next to the picture.
    pub sound_at: Option<u64>,
    /// Milliseconds of film in a packet of sound.
    pub packet: u64,
    /// Milliseconds from one keyframe to the next. Without that, there is one
    /// wherever it is sent.
    pub apart: Option<u64>,
}

impl Film {
    /// Played as it is meant to be.
    pub fn new(bitrate: u64) -> Self {
        Film {
            bitrate,
            rate: 1.0,
            begins_at: 0,
            sound_at: None,
            packet: 21,
            apart: None,
        }
    }

    pub fn pace(&self) -> Pace {
        Pace {
            appetite: Appetite::new(Some(Duration::from_millis(self.packet)), None),
            ..Pace::new(self.bitrate as f64, self.rate)
        }
    }

    /// The place of a moment, in milliseconds.
    pub fn picture(&self, time: u64) -> u64 {
        self.begins_at + self.bitrate * time / 1000
    }

    /// The keyframe it starts from to show a moment. It takes in the picture
    /// from there on.
    fn keyframe(&self, time: u64) -> u64 {
        self.apart.map_or(time, |apart| time / apart * apart)
    }

    /// It takes in more sound when less than this is left, in milliseconds.
    fn sound_left(&self) -> u64 {
        900 + (1500.0 * (self.rate.clamp(1.0, 2.0) - 1.0)) as u64
    }

    fn sound(&self, time: u64) -> u64 {
        match self.sound_at {
            Some(start) => start + 32 * 1024 * time / 1000,
            None => self.picture(time),
        }
    }
}

/// What came of playing for a while.
#[derive(Clone, Debug, Default)]
pub struct Played {
    /// How long it took to begin.
    pub begun: Duration,
    /// How long the picture stood still while the sound went on.
    pub frozen: Duration,
    /// How long there was no sound either, though nobody paused it.
    pub silent: Duration,
    /// The pauses it was told to make after it began.
    pub pauses: Vec<Duration>,
    /// The seconds of film it played.
    pub seconds: f64,
}

/// Who the player is told of, and tells where it is.
enum App {
    Session(Session),
    /// The way the real one does it.
    Streams(Arc<Streams>, u32),
}

impl App {
    /// It is at `time`, in seconds, and just began or not.
    fn hears(&self, film: &Film, time: f64, begins: bool) {
        match self {
            App::Session(session) if begins => session.set_pace(film.pace()),
            App::Session(session) => session.is_at(film.picture((time * 1000.0) as u64)),
            App::Streams(streams, id) => streams.playing(
                *id,
                Playing {
                    time,
                    rate: film.rate,
                    duration: 0.0,
                },
            ),
        }
    }
}

pub struct Player {
    app: App,
    film: Film,
    file: Pages,
    held: watch::Receiver<bool>,
    reading: Option<JoinHandle<()>>,
}

impl Player {
    pub fn new(session: &Session, film: Film) -> Self {
        Player {
            file: Pages::of(StreamFile::Plain(Box::new(Descriptor::new(session.clone(), Role::Player)))),
            held: session.held(),
            app: App::Session(session.clone()),
            film,
            reading: None,
        }
    }

    /// The player of a stream the app opened.
    pub fn of(streams: &Arc<Streams>, id: u32, film: Film) -> Self {
        let file = streams.descriptor(id, Role::Player).expect("it is open");
        Player {
            file: Pages::of(file),
            held: streams.held(id).expect("it is open"),
            app: App::Streams(streams.clone(), id),
            film,
            reading: None,
        }
    }

    /// Goes to `time`, as the app does, and plays on from there for `wall`. It is
    /// told of `film` seconds it needs.
    pub async fn go(&mut self, time: f64, film: f64, pause: bool, wall: Duration) -> Played {
        let moment = (time * 1000.0) as u64;
        let place = self.film.picture(moment);
        let start = self.film.picture(self.film.keyframe(moment));
        let range = |film: f64| start..place + (self.film.bitrate as f64 * film) as u64;
        let needed = start..range(film).end + PART;
        let goal = Goal {
            ranges: vec![needed],
            place,
            pause: pause || start < place,
        };
        match &self.app {
            App::Session(session) => session.go(range(2.0), Some(goal)),
            App::Streams(streams, id) => streams.go(*id, time, self.film.rate),
        }
        self.play(time, wall).await
    }

    /// Plays from `time` on for `wall`: one thread takes in picture and sound
    /// by turns, and the clock goes with the sound.
    pub async fn play(&mut self, time: f64, wall: Duration) -> Played {
        if let Some(reading) = self.reading.take() {
            reading.abort();
        }
        let start = (time * 1000.0) as u64;
        let clock = Arc::new(AtomicU64::new(start));
        // Until when there is picture, and sound.
        let picture = Arc::new(AtomicU64::new(self.film.keyframe(start)));
        let sound = Arc::new(AtomicU64::new(start));
        self.reading = Some(tokio::spawn({
            let (mut file, film) = (self.file.clone(), self.film);
            let (clock, picture, sound) = (clock.clone(), picture.clone(), sound.clone());
            async move {
                // How often it is to take in sound.
                let mut turns = 1;
                loop {
                    let now = clock.load(Relaxed);
                    let (pictures, sounds) = (picture.load(Relaxed), sound.load(Relaxed));
                    if turns == 0 && sounds < now + film.sound_left() {
                        // While it takes in some, the last of what it had is
                        // used up: it wants more again.
                        turns = 2;
                    }
                    if pictures < now + PICTURES_LEFT {
                        for n in 0..PICTURES {
                            let time = pictures + n * PICTURE;
                            let len = film.bitrate * PICTURE / 1000;
                            file.touch(film.picture(time), len).await;
                            picture.store(time + PICTURE, Relaxed);
                        }
                    } else if turns > 0 {
                        turns -= 1;
                        for n in 0..PACKETS {
                            let time = sounds + n * film.packet;
                            file.touch(film.sound(time), 4096).await;
                            sound.store(time + film.packet, Relaxed);
                        }
                    } else {
                        sleep(Duration::from_millis(5)).await;
                    }
                }
            }
        }));

        // It begins once it has taken in some of both, and is not paused.
        let asked = Instant::now();
        let sounds = start + PACKETS * self.film.packet;
        while picture.load(Relaxed) < start || sound.load(Relaxed) < sounds || *self.held.borrow() {
            sleep(Duration::from_millis(5)).await;
        }
        sleep(BEGINS).await;
        // The app knows how it is played by now.
        self.app.hears(&self.film, time, true);
        let mut done = Played {
            begun: asked.elapsed(),
            ..Played::default()
        };
        let (begun, mut time) = (Instant::now(), start as f64);
        let (mut before, mut paused) = (begun, None);
        let mut told = begun;
        while begun.elapsed() < wall {
            sleep(Duration::from_millis(10)).await;
            let gone = before.elapsed();
            before = Instant::now();
            // The app tells once a second.
            if told.elapsed() > Duration::from_secs(1) {
                told = before;
                self.app.hears(&self.film, time / 1000.0, false);
            }
            if *self.held.borrow() {
                paused.get_or_insert(before);
                continue;
            }
            if let Some(since) = paused.take() {
                done.pauses.push(before - since);
            }
            if time >= sound.load(Relaxed) as f64 {
                done.silent += gone;
                continue;
            }
            time += gone.as_secs_f64() * 1000.0 * self.film.rate;
            clock.store(time as u64, Relaxed);
            if time >= picture.load(Relaxed) as f64 {
                done.frozen += gone;
            }
        }
        done.pauses.extend(paused.map(|since| before - since));
        done.seconds = (time - start as f64) / 1000.0;
        done
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(reading) = self.reading.take() {
            reading.abort();
        }
    }
}

/// The file as the player has it: the system asks for one part at a time,
/// keeps it, and asks for the next one as soon as the player is in it.
#[derive(Clone)]
struct Pages {
    ask: mpsc::UnboundedSender<u64>,
    here: watch::Receiver<HashSet<u64>>,
}

impl Pages {
    fn of(mut file: StreamFile) -> Self {
        let (ask, mut asked) = mpsc::unbounded_channel();
        let (tell, here) = watch::channel(HashSet::new());
        tokio::spawn(async move {
            while let Some(part) = asked.recv().await {
                if !tell.borrow().contains(&part) {
                    file.read(part * PART, &mut vec![0; PART as usize]).await.unwrap();
                    tell.send_modify(|here| {
                        here.insert(part);
                    });
                }
            }
        });
        Pages { ask, here }
    }

    async fn touch(&mut self, pos: u64, len: u64) {
        for part in pos / PART..=(pos + len - 1) / PART {
            if !self.here.borrow().contains(&part) {
                let _ = self.ask.send(part);
                let _ = self.here.wait_for(|here| here.contains(&part)).await;
            }
            if !self.here.borrow().contains(&(part + 1)) {
                let _ = self.ask.send(part + 1);
            }
        }
    }
}
