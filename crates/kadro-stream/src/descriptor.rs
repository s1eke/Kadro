//! A stream as a file: read anywhere, in any order.
//!
//! Android's player keeps a cache of its own in front of an address on the
//! network and, after every seek, waits until that holds some seconds. What
//! it is given as a file it plays as soon as the bytes are there. The files
//! come from Android itself (`StorageManager.openProxyFileDescriptor`); this
//! is what answers their reads.
//!
//! A player does not expect a file to be slow, though. This one takes in
//! picture and sound by turns, a third of a second of the one and a second
//! and a half of the other. When it has to wait for a piece of sound, it is
//! the picture that runs out: it stands still while the sound goes on, and
//! what was to be seen in the meantime is skipped. So [`Session::held`] tells
//! when it had better pause, and when there is enough to go on.
//!
//! Windows' player reads such a file as well, from inside the process. It is a [`Steady`] one.

use std::{
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

use bytes::Bytes;
use tokio::{select, sync::watch, time::timeout};

use crate::{
    Result,
    plan::Link,
    session::{Pace, Reader, Role, Session},
};

/// Players take picture and sound by turns, a little apart: that is one
/// place.
const NEAR: u64 = 4 * 1024 * 1024;
/// How many places are read by turns, at most: the picture, the sound where
/// it is stored elsewhere, and the index.
const PLACES: usize = 3;
/// A place nobody read for this long, while others were, is left.
const FORGOTTEN: Duration = Duration::from_secs(10);

/// The packets of sound a player takes in at a time, however long each of them
/// plays, and how long one does as a rule.
const PACKETS: f64 = 64.0;
const USUAL_PACKET: Duration = Duration::from_nanos(1024 * 1_000_000_000 / 48_000);
/// It asks for more sound when so many seconds of it are left, at twice the
/// speed for so many more. It takes in twice as much then as it does at a time.
const LEFT: f64 = 0.9;
const LEFT_FASTER: f64 = 1.5;
/// The pictures it takes in at a time, those it wants to have in hand soon after
/// it began, and how many there are in a second as a rule.
const PICTURES: f64 = 8.0;
const PICTURES_SOON: f64 = 32.0;
const USUAL_RATE: f64 = 24.0;
/// How long it takes to begin, in seconds, at the least.
const BEGINS: f64 = 0.17;
/// How much of what the line can bring comes while it is asked for one short
/// stretch after the other.
const IN_STRETCHES: f64 = 0.92;
/// How much of what one connection seems to bring is sure to come.
const SURELY: f64 = 0.85;
/// By how many seconds a film goes before its bitrate: it begins with a
/// keyframe, and the sound of a moment may come after its picture.
const UNEVEN: f64 = 0.15;
/// A line that brings less than this many times what is used up is tight. The
/// player then has up to a second of playing more in hand.
const TIGHT: f64 = 1.6;
/// One that brings this much feeds its player. When that runs dry all the same,
/// something was late.
const FEEDS: f64 = 1.1;
/// The seconds of film a player that ran dry waits for, at the least.
const LEAST: f64 = 0.5;
/// One that reads nothing for so long has taken in all it wanted.
const RESTS: Duration = Duration::from_millis(60);
/// How much further than the player the system reads, in bytes.
pub(crate) const BEYOND: u64 = 128 * 1024;
/// How many pictures there are to be seen while the player waits, and how long
/// they last at the least, and at the most: with few of them the sound would end.
const PATIENCE: f64 = 3.0;
const PATIENCE_LEAST: f64 = 0.12;
const PATIENCE_MOST: f64 = 0.6;

/// A player that takes in all it can get for some seconds ahead, as soon as it comes, and
/// knows what it has.
pub trait Steady: Send + Sync {
    /// For how many more seconds of film it has all it needs, if nothing more comes. Nothing
    /// when it stands still.
    fn left(&self) -> Option<f64>;
    /// How many seconds of film it has to have in hand to show anything.
    fn needs(&self) -> f64;
}

/// How often it is asked for that when it waits.
const ASKED: Duration = Duration::from_millis(30);
/// With so many seconds left, at the usual speed, it has to pause.
const LOW: f64 = 0.2;
/// Those it takes in as fast as they come.
const STEADY: f64 = 3.0;
/// How far ahead it is seen to that it does not run dry, in seconds.
const FORESEEN: usize = 6;

/// How much a player takes in at a time, which depends on what the film is made
/// of. Measured (API 30 and 36) with packets of sound of 20 to 96 ms, and with 2
/// to 60 pictures a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Appetite {
    /// The seconds of sound it takes in at a time. None if it is [`Steady`].
    sound: f64,
    /// The seconds a picture is seen for.
    picture: f64,
    /// Those a steady one has to have in hand.
    needs: f64,
}

impl Default for Appetite {
    fn default() -> Self {
        Appetite::new(None, None)
    }
}

impl Appetite {
    /// By how long a packet of sound plays, and by the pictures in a second.
    pub fn new(packet: Option<Duration>, frame_rate: Option<f64>) -> Self {
        Appetite {
            sound: PACKETS * packet.unwrap_or(USUAL_PACKET).as_secs_f64(),
            picture: 1.0 / frame_rate.unwrap_or(USUAL_RATE),
            needs: 0.0,
        }
    }

    /// That of a [`Steady`] player.
    pub(crate) fn steady(needs: f64) -> Self {
        Appetite { sound: 0.0, picture: 1.0 / USUAL_RATE, needs }
    }

    pub(crate) fn is_steady(&self) -> bool {
        self.sound == 0.0
    }

    /// How many bytes behind those it needs are read with them.
    pub(crate) fn beyond(&self) -> u64 {
        if self.is_steady() { 2 * BEYOND } else { BEYOND }
    }

    /// The seconds of film it begins with at the most, when it has them. It does
    /// not begin without so much sound, and waits for it by itself.
    pub(crate) fn first(&self) -> f64 {
        (self.sound + 0.3).max(2.0 * PICTURES * self.picture)
    }

    /// The seconds of film it takes in from the beginning when it opens one,
    /// before it goes where it is sent: it does so twice.
    pub(crate) fn opens(&self) -> f64 {
        (2.0 * self.sound + 0.3).max(2.0 * PICTURES * self.picture)
    }

    /// The seconds of film it has taken in soon after it began.
    pub(crate) fn soon(&self) -> f64 {
        if self.is_steady() {
            return self.needs + STEADY;
        }
        (3.0 * self.sound + 0.3).max(PICTURES_SOON * self.picture)
    }

    /// How many seconds of film what it begins with lasts, at the least.
    pub(crate) fn lasts(&self) -> f64 {
        BEGINS + self.sound.min(PICTURES * self.picture)
    }

    /// How long it may wait before the picture stands still.
    fn patience(&self) -> Duration {
        let pictures = PATIENCE * self.picture;
        Duration::from_secs_f64(pictures.clamp(PATIENCE_LEAST, PATIENCE_MOST))
    }
}

/// What a player needs in hand to go on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    /// The seconds of film.
    pub film: f64,
    /// It would begin with less, and has to be told to pause until then.
    pub pause: bool,
}

/// What a player needs of the stream to begin where it uses it up at `pace`,
/// and to go on without a wait. A line of which nothing is known yet gets the
/// benefit of the doubt.
pub fn start(session: &Session, pace: Pace) -> Start {
    let line = Line {
        headroom: session.promise().map_or(10.0, |room| room / pace.demand()),
        link: session.link(),
        pace,
    };
    let appetite = pace.appetite;
    if appetite.is_steady() {
        // It would begin with next to nothing more.
        return Start { film: appetite.needs + line.falls_short(), pause: true };
    }
    let pictures = PICTURES_SOON * appetite.picture - line.brings(appetite.lasts());
    let film = line.needs().max(pictures);
    Start {
        film,
        // For what it begins with it waits by itself. To pause for hardly more
        // than that would only take time.
        pause: film > appetite.first() + UNEVEN,
    }
}

/// A line on which a film is played.
///
/// The numbers are those with which a player simulated after the real one
/// (`tests/android`) does not have to wait again.
#[derive(Clone, Copy)]
struct Line {
    pace: Pace,
    /// It brings so many times what is used up.
    headroom: f64,
    link: Link,
}

impl Line {
    /// The seconds of film it brings, right behind what is here, while `film`
    /// seconds of it are played.
    fn brings(&self, film: f64) -> f64 {
        let Link { delay, alone, .. } = self.link;
        let connections = self.link.connections as f64;
        let stretch = self.link.stretch();
        // After every stretch a connection waits for the answer to its next
        // request. The others bring more meanwhile, unless it is the server
        // that gives each of them only so much.
        let each = stretch / (delay.as_secs_f64() + stretch / alone);
        let most = connections * each / self.pace.demand();
        let all = most.min(self.headroom * IN_STRETCHES) * film;
        // Until those stretches are complete, only what the first connection
        // brings follows on the rest.
        let stretch = stretch / self.pace.bitrate;
        let first = all / connections * SURELY;
        if first < stretch {
            return first;
        }
        // Half of the others are not through with theirs, as a rule.
        (all - stretch * (connections - 1.0) / 2.0).max(first)
    }

    /// The seconds of film a player needs in hand to have its sound in time.
    fn needs(&self) -> f64 {
        let Pace { rate, appetite, .. } = self.pace;
        let faster = rate.clamp(1.0, 2.0);
        // It plays for a while before it asks for more. At a high speed it asks
        // at once.
        let plays = appetite.sound - LEFT - LEFT_FASTER * (faster - 1.0);
        let after = (plays + BEGINS * rate).max(0.0) * (plays / 0.45).clamp(0.0, 1.0);
        let film = 3.0 * appetite.sound + UNEVEN - self.brings(after);
        film.max(appetite.first()) + self.spare()
    }

    /// By how many seconds of film it will be behind a [`Steady`] player at the most: with so
    /// many more in hand, all the rest comes in time. If the line does not keep up, it will not
    /// in any case. Then the next wait is to be a good while off, but nobody wants to wait for
    /// that now.
    fn falls_short(&self) -> f64 {
        let line = if self.headroom < FEEDS { Line { headroom: 1.0, ..*self } } else { *self };
        let short = (1..=10 * FORESEEN).map(|tenths| {
            let film = tenths as f64 / 10.0;
            film - line.brings(film)
        });
        short.fold(0.0, f64::max) + UNEVEN + line.spare()
    }

    /// The seconds of film to have in hand beyond that, on a line that is tight.
    fn spare(&self) -> f64 {
        let tight = ((TIGHT - self.headroom) * 2.0).clamp(0.0, 1.0);
        tight * self.pace.rate.clamp(1.0, 2.0)
    }

    /// The seconds of film a player that ran dry needs in hand to go on. It has
    /// taken in so many since it last rested.
    fn lacks(&self, taken: f64) -> f64 {
        if self.pace.appetite.is_steady() {
            return self.falls_short().max(LEAST);
        }
        if self.headroom < FEEDS {
            // The line does not keep up, whatever it did before. The next wait is
            // to be a good while off.
            return Line { headroom: 1.0, ..*self }.needs();
        }
        // The line brings in time what it takes in after that.
        let rest = 2.0 * self.pace.appetite.sound + UNEVEN - taken;
        rest.max(LEAST) + self.spare()
    }
}

/// A stream open as a file.
pub struct Descriptor {
    session: Session,
    role: Role,
    places: Vec<Place>,
    patience: Patience,
}

/// Where the file is being read.
struct Place {
    reader: Reader,
    used: Instant,
    /// Where it was read on after a rest: from there on, a player takes in so
    /// much before it rests again.
    since: u64,
}

impl Descriptor {
    pub fn new(session: Session, role: Role) -> Self {
        Descriptor {
            patience: Patience { held: session.held(), late: Duration::ZERO, steady: session.steady() },
            session,
            role,
            places: Vec::new(),
        }
    }

    pub fn size(&self) -> u64 {
        self.session.size()
    }

    /// Fills `into` with the bytes from `pos` on, as soon as they are here.
    /// Tells how many: fewer only at the end of the file.
    pub async fn read(&mut self, pos: u64, into: &mut [u8]) -> Result<usize> {
        if let Some(last) = self.places.last() {
            self.patience.rest(last.used.elapsed());
        }
        self.turn_to(pos..pos.saturating_add(into.len() as u64));
        let pace = self.pace();
        let place = self.places.last_mut().expect("the one turned to");
        if place.used.elapsed() > RESTS {
            place.since = pos;
        }
        let mut filled = 0;
        loop {
            let data = match pace {
                Some(pace) => self.patience.next(place, pace).await?,
                None => place.reader.next().await?,
            };
            let Some(data) = data else {
                break;
            };
            into[filled..][..data.len()].copy_from_slice(&data);
            filled += data.len();
        }
        place.used = Instant::now();
        Ok(filled)
    }

    /// How fast it is played, when it is.
    fn pace(&self) -> Option<Pace> {
        self.session.pace().filter(|_| self.role == Role::Player)
    }

    /// Has `range` read next, at the place it belongs to: one read before, or
    /// a new one. It becomes the last one.
    fn turn_to(&mut self, range: Range<u64>) {
        let away = |place: &Place| place.reader.pos().abs_diff(range.start);
        let nearest = (0..self.places.len()).min_by_key(|&i| away(&self.places[i]));
        let known = nearest.filter(|&i| away(&self.places[i]) <= NEAR);
        let place = match known {
            Some(i) => {
                let mut place = self.places.remove(i);
                place.reader.turn_to(range);
                place
            }
            None => {
                // It arrived: nobody goes on where it was.
                self.places.retain(|place| !place.reader.is_leaving());
                let reader = self.session.read(range, self.role);
                if let Some(pace) = self.pace() {
                    let start = start(&self.session, pace);
                    reader.begins(start.film, start.pause);
                }
                Place { since: reader.pos(), reader, used: Instant::now() }
            }
        };
        self.places.retain(|place| place.used.elapsed() < FORGOTTEN);
        if self.places.len() == PLACES {
            self.places.remove(0);
        }
        self.places.push(place);
    }
}

/// How long a player may be kept waiting.
struct Patience {
    /// Whether it pauses.
    held: watch::Receiver<bool>,
    /// How long it has been waiting of late.
    late: Duration,
    /// Whether it runs dry, if it says so itself.
    steady: Option<Arc<dyn Steady>>,
}

impl Patience {
    /// It did not have to wait for this long.
    fn rest(&mut self, time: Duration) {
        self.late = self.late.saturating_sub(time);
    }

    /// The next bytes. The player is told to pause when they take too long.
    async fn next(&mut self, place: &mut Place, pace: Pace) -> Result<Option<Bytes>> {
        let Place { reader, since, .. } = place;
        let most = pace.appetite.patience().div_f64(pace.rate.max(1.0));
        loop {
            if reader.is_passed() {
                return reader.next().await;
            }
            if *self.held.borrow_and_update() {
                select! {
                    biased;
                    data = reader.next() => return data,
                    _ = self.held.changed() => continue,
                }
            }
            let asked = Instant::now();
            let wait = if self.steady.is_some() { ASKED } else { most.saturating_sub(self.late) };
            let next = timeout(wait, reader.next()).await;
            self.late += asked.elapsed();
            let low = LOW * pace.rate.max(1.0);
            let lasts = |player: &Arc<dyn Steady>| player.left().is_none_or(|left| left > low);
            let lasts = self.steady.as_ref().is_some_and(lasts);
            match next {
                Ok(data) => return data,
                Err(_) if lasts || reader.is_passed() => {}
                Err(_) => {
                    let line = Line { pace, headroom: reader.speed() / pace.demand(), link: reader.link() };
                    reader.hold(line.lacks(reader.lasts(*since)));
                    self.late = Duration::ZERO;
                }
            }
        }
    }
}
