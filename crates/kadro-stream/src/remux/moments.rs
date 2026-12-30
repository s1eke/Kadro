//! Where the moments of a film are that does not say so, as far as somebody looked.
//!
//! The index that a player gets has moments that are equally far apart. Which keyframe
//! the way from one of them begins with shows when somebody goes there. Whatever is met
//! on the way is kept in mind, so that the next one is found sooner.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, MutexGuard},
};

use super::{APART, ENTRIES, Start};
use crate::{
    Index,
    index::{Keyframes, Point},
};

/// How far apart the places are that are kept in mind, in milliseconds.
const MARKS: i64 = 400;
/// The sound of a moment is not further behind its picture, in milliseconds.
pub const BEHIND: i64 = 3000;

pub struct Moments {
    /// How far they are apart, in milliseconds, and how many there are.
    pub every: i64,
    ways: u64,
    /// The way from one begins with the last keyframe that is shown less than so many
    /// milliseconds after it.
    pub within: i64,
    /// The film plays for so many seconds, and has so many bytes.
    duration: f64,
    size: u64,
    known: Mutex<Known>,
}

/// What is known of where they are.
pub struct Known {
    /// Some places in the film: when what begins there is shown, and where that is. The
    /// last mark is the end of the film.
    marks: BTreeMap<i64, u64>,
    /// The keyframe each way begins with, as far as somebody asked.
    pub starts: HashMap<u64, Start>,
    /// The same for who wants a picture for the seek bar.
    pub glimpses: HashMap<u64, Start>,
    /// How far keyframes are apart, in milliseconds.
    pub apart: i64,
    /// How far the sound of a moment lies behind its picture, in milliseconds of
    /// film.
    behind: i64,
    index: Option<Arc<Index>>,
}

impl Known {
    /// The marks before and after a moment. Outside of the film, they are the
    /// same.
    pub fn around(&self, time: i64) -> (Start, Start) {
        let start = |(time, pos): (&i64, &u64)| Start { time: *time, pos: *pos };
        let before = self.marks.range(..=time).next_back().map(start);
        let after = self.marks.range(time + 1..).next().map(start);
        let one = before.or(after).expect("a film has a beginning");
        (before.unwrap_or(one), after.unwrap_or(one))
    }

    /// About where a moment is.
    pub fn place(&self, time: i64) -> u64 {
        let (before, after) = self.around(time);
        let share = (time - before.time) as f64 / (after.time - before.time).max(1) as f64;
        before.pos + ((after.pos - before.pos) as f64 * share.clamp(0.0, 1.0)) as u64
    }
}

impl Moments {
    /// Those of a film of `duration` seconds and `size` bytes, some places in which are
    /// known. It begins at `first`, and has a keyframe about every so many milliseconds.
    pub fn new(
        duration: f64,
        size: u64,
        first: u64,
        marks: impl IntoIterator<Item = Point>,
        apart: i64,
    ) -> Self {
        let length = ((duration * 1000.0) as u64).max(1);
        let every = APART.max(length.div_ceil(ENTRIES));
        let ms = |seconds: f64| (seconds * 1000.0) as i64;
        let marks = marks.into_iter().map(|point| (ms(point.time), point.pos));
        let known = Known {
            marks: marks.chain([(ms(duration), size)]).collect(),
            starts: HashMap::from([(0, Start { time: 0, pos: first })]),
            glimpses: HashMap::new(),
            apart,
            behind: 0,
            index: None,
        };
        Moments {
            every: every as i64,
            ways: length.div_ceil(every),
            within: every as i64,
            duration,
            size,
            known: Mutex::new(known),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// All of them, in milliseconds.
    pub fn all(&self) -> Vec<u64> {
        (0..self.ways).map(|way| way * self.every as u64).collect()
    }

    /// The way a player takes to a moment, in milliseconds.
    pub fn way_at(&self, time: i64) -> u64 {
        ((time / self.every).max(0) as u64).min(self.ways - 1)
    }

    /// Where they are, as far as that is known by now.
    pub fn index(&self) -> Arc<Index> {
        let mut known = self.lock();
        if let Some(index) = &known.index {
            return index.clone();
        }
        let point = |(time, pos): (&i64, &u64)| Point { time: *time as f64 / 1000.0, pos: *pos };
        let starts = known.starts.iter().map(|(way, start)| (*way, point((&start.time, &start.pos))));
        let keyframes = Keyframes::Found {
            every: self.every as f64 / 1000.0,
            count: self.ways,
            starts: starts.collect(),
            apart: known.apart as f64 / 1000.0,
        };
        let points = known.marks.iter().map(point).collect();
        let index = Index::found(self.duration, self.size, points, keyframes, known.behind as f64 / 1000.0);
        known.index.insert(Arc::new(index)).clone()
    }

    /// Takes note of a place.
    pub fn met(&self, place: Start) {
        let Start { time, pos } = place;
        let mut known = self.lock();
        let before = known.marks.range(..=time).next_back().map(|(time, pos)| (*time, *pos));
        let after = known.marks.range(time..).next().map(|(time, pos)| (*time, *pos));
        // Not when it is close to another one, or time ran backwards.
        let new = before.is_none_or(|(at, before)| time - at >= MARKS && before < pos)
            && after.is_none_or(|(at, after)| at - time >= MARKS && pos < after);
        if new {
            known.marks.insert(time, pos);
            known.index = None;
        }
    }

    /// Takes note of how far some sound lies behind its picture.
    pub fn lags(&self, behind: i64) {
        let mut known = self.lock();
        if behind > known.behind && behind <= BEHIND {
            known.behind = behind;
            known.index = None;
        }
    }

    /// Takes note of the keyframe that a `way` begins with.
    pub fn begins(&self, way: u64, start: Start) {
        let mut known = self.lock();
        known.apart = known.apart.max(way as i64 * self.every - start.time);
        // It is the one for all moments in between as well.
        let first = (start.time - self.within).div_euclid(self.every) + 1;
        for way in first.max(0) as u64..=way {
            known.starts.entry(way).or_insert(start);
        }
        known.index = None;
    }
}
