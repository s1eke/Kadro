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

use std::{
    ops::Range,
    time::{Duration, Instant},
};

use bytes::Bytes;
use tokio::{select, sync::watch, time::timeout};

use crate::{
    Result,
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

/// The seconds of film a player begins with at the most, when it has them: it
/// takes in 1.4 at a time. It does not begin with less than that, and waits
/// for it by itself.
pub(crate) const GULP: f64 = 1.7;
/// The seconds of film it has taken in soon after it began, to have sound in
/// hand. At its usual speed that is after so many of them, at a higher one at
/// once.
const SOON: f64 = 4.1;
const AFTER: f64 = 0.45;
/// How long it takes to begin, in seconds.
const BEGINS: f64 = 0.25;
/// How much of what the line brings meanwhile is the next that is needed:
/// several requests are answered side by side.
const IN_ORDER: f64 = 0.9;
/// A line that brings less than this many times what is used up is tight. The
/// player then has up to a second of playing more in hand.
const TIGHT: f64 = 1.6;
/// How much further than the player the system reads, in bytes.
pub(crate) const BEYOND: u64 = 128 * 1024;
/// How long the picture lasts while the player waits.
const PATIENCE: Duration = Duration::from_millis(120);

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
    let headroom = session.promise().map_or(10.0, |room| room / pace.demand());
    let film = needs(pace.rate, headroom, session.link().delay);
    Start {
        film,
        pause: film > GULP,
    }
}

/// The seconds of film a player at the speed `rate` needs in hand on a line
/// that brings `headroom` times what it uses up, `delay` after it was asked.
///
/// The numbers are those with which a player simulated after the real one
/// (`tests/android`) does not have to wait again.
fn needs(rate: f64, headroom: f64, delay: Duration) -> f64 {
    // What is asked for once it has that comes after another round trip.
    let gap = delay.as_secs_f64() * rate;
    let after = AFTER + BEGINS * rate - gap;
    let after = after.max(0.0) * ((1.3 - rate) / 0.3).clamp(0.0, 1.0);
    let tight = ((TIGHT - headroom) * 2.0).clamp(0.0, 1.0);
    let film = SOON + gap - headroom * after * IN_ORDER;
    film.max(GULP) + tight * rate.clamp(1.0, 2.0)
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
}

impl Descriptor {
    pub fn new(session: Session, role: Role) -> Self {
        Descriptor {
            patience: Patience {
                held: session.held(),
                late: Duration::ZERO,
            },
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
        let mut filled = 0;
        loop {
            let data = match pace {
                Some(pace) => self.patience.next(&mut place.reader, pace).await?,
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
                Place {
                    reader,
                    used: Instant::now(),
                }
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
}

impl Patience {
    /// It did not have to wait for this long.
    fn rest(&mut self, time: Duration) {
        self.late = self.late.saturating_sub(time);
    }

    /// The next bytes. The player is told to pause when they take too long.
    async fn next(&mut self, reader: &mut Reader, pace: Pace) -> Result<Option<Bytes>> {
        let most = PATIENCE.div_f64(pace.rate.max(1.0));
        loop {
            if reader.is_leaving() {
                // It does not play on here.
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
            let next = timeout(most.saturating_sub(self.late), reader.next()).await;
            self.late += asked.elapsed();
            match next {
                Ok(data) => return data,
                Err(_) if reader.is_leaving() => {}
                Err(_) => {
                    // The line does not keep up, whatever it did before.
                    reader.hold(needs(pace.rate, 1.0, Duration::ZERO));
                    self.late = Duration::ZERO;
                }
            }
        }
    }
}
