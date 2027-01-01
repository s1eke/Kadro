//! Windows' player, as far as it matters to who brings the film: what it takes in when, and what
//! comes of a wait. Its habits were measured (Windows 11).

use std::{
    ops::Range,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use kadro_origin::{Conditions, Files, Origin};
use kadro_stream::{Config, Playing, Role, Session, Steady, Streams};
use tempfile::{TempDir, tempdir};
use tokio::{task::JoinHandle, time::sleep};

use super::{film, url_file, write};

/// The seconds of film it has to have in hand to show anything: so many pictures are on their
/// way through it.
const NEEDS: f64 = 1.4;
/// So many more it takes in as fast as they come.
const AHEAD: f64 = 3.0;

/// The film has so many seconds, a keyframe every five of them, and takes so many bytes for one.
const SECONDS: f64 = 60.0;
const APART: f64 = 5.0;
const BITRATE: f64 = 500_000.0;
/// The seconds a picture is seen for.
const PICTURE: f64 = 0.1;

/// Where the player is, and up to where it has the film in hand, in seconds.
#[derive(Clone, Copy, Default)]
struct Hands {
    at: f64,
    here: f64,
    /// Its clock runs.
    runs: bool,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Hands>>);

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Hands> {
        self.0.lock().unwrap()
    }
}

impl Steady for Shared {
    fn left(&self) -> Option<f64> {
        let Hands { at, here, runs } = *self.lock();
        runs.then_some(here - NEEDS - at)
    }

    fn needs(&self) -> f64 {
        NEEDS
    }
}

/// What came of playing for a while. All of it is in seconds.
#[derive(Debug, Default)]
struct Played {
    /// How long it took to begin.
    begun: f64,
    /// How long the picture stood still while the clock went on.
    frozen: f64,
    /// How long it had played before each pause it was told to make, and how long that was.
    pauses: Vec<(f64, f64)>,
    /// How long it stood still, and nobody could see why.
    unsaid: f64,
}

struct Player {
    _folder: TempDir,
    origin: Origin,
    streams: Streams,
    id: u32,
    session: Session,
    hands: Shared,
    reading: Option<JoinHandle<()>>,
}

impl Player {
    /// On a line that brings so many times what the film takes.
    async fn on(line: f64) -> Self {
        let folder = tempdir().unwrap();
        write(&folder, "a.mp4", &film(SECONDS as u32, APART as u32, (BITRATE * PICTURE) as u32));
        let total = Some((BITRATE * line) as u64);
        let line = Conditions { delay: Duration::from_millis(40), total, ..Conditions::default() };
        let origin = Origin::start(Files::Folder(folder.path().to_owned()), line).await;
        let streams = Streams::start(None, 0).await.unwrap();
        let ready = streams.open(url_file(&origin, "/a.mp4"), None, Config::default());
        let id = ready.await.unwrap().id;
        let (session, hands) = (streams.session(id).unwrap(), Shared::default());
        session.asks(Arc::new(hands.clone()));
        Player { _folder: folder, origin, streams, id, session, hands, reading: None }
    }

    /// Goes to a place in the film and plays on from there for so many seconds. The line brings
    /// nothing for some of them.
    async fn go(&mut self, place: f64, wall: f64, quiet: Range<f64>) -> Played {
        if let Some(reading) = self.reading.take() {
            reading.abort();
            // What it has just read would count for the new place otherwise.
            let _ = reading.await;
        }
        *self.hands.lock() = Hands { at: place, here: (place / APART).floor() * APART, runs: false };
        self.streams.go(self.id, place, 1.0);
        let mut file = self.streams.descriptor(self.id, Role::Player).unwrap();
        let hands = self.hands.clone();
        self.reading = Some(tokio::spawn(async move {
            loop {
                let Hands { at, here, .. } = *hands.lock();
                if here > at + NEEDS + AHEAD || here >= SECONDS {
                    sleep(Duration::from_millis(5)).await;
                    continue;
                }
                let mut picture = vec![0; (BITRATE * PICTURE) as usize];
                // Behind the head of the file.
                file.read((BITRATE * here) as u64 + 2000, &mut picture).await.unwrap();
                hands.lock().here = here + PICTURE;
            }
        }));

        let held = self.session.held();
        let (asked, mut played) = (Instant::now(), Played::default());
        // When it began, since when it stands or runs, and since when it does so for want of film.
        let (mut begun, mut since) = (None::<Instant>, asked);
        let (mut before, mut told) = (asked, asked);
        while begun.is_none_or(|begun| begun.elapsed().as_secs_f64() < wall) {
            sleep(Duration::from_millis(10)).await;
            let gone = before.elapsed().as_secs_f64();
            before = Instant::now();
            let asleep = begun.is_some_and(|begun| quiet.contains(&begun.elapsed().as_secs_f64()));
            self.origin.change(|line| line.asleep = asleep);

            let says = self.streams.progress(self.id, 0.0).unwrap().waiting;
            let is_held = *held.borrow();
            let mut hands = self.hands.lock();
            let has = hands.here >= hands.at + NEEDS || hands.here >= SECONDS;
            if hands.runs && is_held {
                assert!(self.session.is_dry());
                played.pauses.push((since.elapsed().as_secs_f64(), 0.0));
                (hands.runs, since) = (false, before);
            } else if hands.runs {
                hands.at += gone;
                played.frozen += if has { 0.0 } else { gone };
            } else if is_held || begun.is_none() && !has {
                // A moment's wait is not worth a word.
                let long = since.elapsed() > Duration::from_millis(250);
                played.unsaid += if is_held && long && !says { gone } else { 0.0 };
                assert!(begun.is_some() || !self.session.is_dry());
            } else {
                match played.pauses.last_mut() {
                    None => played.begun = asked.elapsed().as_secs_f64(),
                    Some((_, pause)) => *pause = since.elapsed().as_secs_f64(),
                }
                begun.get_or_insert(before);
                (hands.runs, since) = (true, before);
            }
            if told.elapsed() > Duration::from_secs(1) {
                told = before;
                let playing = Playing { time: hands.at, rate: 1.0, duration: SECONDS };
                self.streams.playing(self.id, playing);
            }
        }
        played
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(reading) = self.reading.take() {
            reading.abort();
        }
    }
}

/// Its clock would go on without a picture. So it is kept until it can show one, and does not
/// run dry after that on a line that brings enough.
#[tokio::test(flavor = "multi_thread")]
async fn begins_with_enough_to_go_on() {
    // How much the line brings, and how long it may take to begin, at first and elsewhere.
    let lines = [(4.0, 1.3, 1.0), (2.0, 2.2, 3.5), (1.3, 3.8, 5.7), (1.15, 4.5, 6.6)];
    let plays = lines.map(|(line, first, other)| {
        tokio::spawn(async move {
            let mut player = Player::on(line).await;
            for (place, most) in [(0.0, first), (32.3, other)] {
                let played = player.go(place, 10.0, 0.0..0.0).await;
                assert!(played.begun < most, "{line} at {place}: {played:?}");
                assert!(played.pauses.is_empty(), "{line} at {place}: {played:?}");
                assert!(played.frozen + played.unsaid == 0.0, "{line} at {place}: {played:?}");
            }
        })
    });
    for play in plays {
        play.await.unwrap();
    }
}

/// On a slower line it cannot but wait. It is told to before it runs dry, and always says so.
#[tokio::test(flavor = "multi_thread")]
async fn waits_in_time_where_the_line_does_not_keep_up() {
    let plays = [(0.6, 8.5), (0.8, 6.5)].map(|(line, most)| {
        tokio::spawn(async move {
            let mut player = Player::on(line).await;
            let played = player.go(0.0, 20.0, 0.0..0.0).await;
            assert!(played.begun < most, "{line}: {played:?}");
            assert!(played.frozen + played.unsaid == 0.0, "{line}: {played:?}");
            // Not all the time, but a good while after the one before.
            assert!((1..=4).contains(&played.pauses.len()), "{line}: {played:?}");
            assert!(played.pauses.iter().all(|(before, _)| *before > 2.5), "{line}: {played:?}");
        })
    });
    for play in plays {
        play.await.unwrap();
    }
}

/// It has some seconds in hand, and says itself how many: what is late is not missed yet.
#[tokio::test(flavor = "multi_thread")]
async fn goes_on_as_long_as_it_has_something_in_hand() {
    let mut player = Player::on(1.3).await;
    let short = player.go(0.0, 9.0, 4.0..5.0).await;
    assert!(short.pauses.is_empty() && short.frozen == 0.0, "{short:?}");
    let long = player.go(30.0, 12.0, 3.0..9.0).await;
    let [(before, pause)] = long.pauses[..] else {
        panic!("{long:?}");
    };
    assert!((4.0..8.5).contains(&before) && pause > 0.5, "{long:?}");
    assert!(long.frozen + long.unsaid == 0.0, "{long:?}");
}
