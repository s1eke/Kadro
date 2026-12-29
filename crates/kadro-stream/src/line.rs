//! What the way to the server has shown of itself: how long an answer takes,
//! and how much comes in a second, on one connection and on all of them.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use crate::plan::Link;

/// The time the download speed is averaged over.
pub const SPEED_OVER: Duration = Duration::from_secs(2);
/// For how many seconds the line has to be at work to tell something about it,
/// and how many tell more.
const TOLD_BY: f64 = 0.25;
const SHOWN_IN: f64 = 0.4;
/// For how long what was held up on its way comes in, once it does.
const AT_ONCE: Duration = Duration::from_millis(150);

pub struct Line {
    /// What to expect of the server.
    pub link: Link,
    /// Whether as many requests as there may be were seen being answered at
    /// once.
    together: bool,
    arrivals: VecDeque<Arrival>,
    /// The most bytes a second that came for a while, soon after opening.
    shown: Option<f64>,
    /// Since when every connection has had work to do, and the bytes a second
    /// that came then.
    full: Option<Instant>,
    capacity: Option<f64>,
}

/// Bytes that came in.
struct Arrival {
    at: Instant,
    len: u64,
    /// How many requests were being answered until then.
    answered: u32,
    /// Something was in the way, and what was held up comes at once: until
    /// then, all of it is one with these.
    until: Option<Instant>,
}

/// What came in while something was on its way.
#[derive(Default)]
struct Flow {
    bytes: f64,
    /// Seconds.
    time: f64,
}

impl Line {
    pub fn new(link: Link) -> Self {
        Line {
            link,
            together: false,
            arrivals: VecDeque::new(),
            shown: None,
            full: None,
            capacity: None,
        }
    }

    /// The server took so long to answer.
    pub fn answered(&mut self, took: Duration) {
        // A long time may have been an exception, or had a connection to make.
        // A short one was possible.
        let share = if took < self.link.delay { 0.5 } else { 0.2 };
        self.link.delay = self.link.delay.mul_f64(1.0 - share) + took.mul_f64(share);
    }

    /// Some bytes came. So many requests were `flowing` until then, of those
    /// whose answer had `begun`.
    pub fn brought(&mut self, now: Instant, len: u64, flowing: u32, begun: u32) {
        if let Some(last) = self.arrivals.back_mut()
            && last.until.is_some_and(|until| now < until)
        {
            last.at = now;
            last.len += len;
            return;
        }
        // The first may have come long before anybody looked.
        let late = flowing == 0 && (begun > 0 || self.arrivals.is_empty());
        self.arrivals.push_back(Arrival {
            at: now,
            len,
            answered: if late { begun } else { flowing },
            until: late.then(|| now + AT_ONCE),
        });
        let old = |arrival: &Arrival| now - arrival.at > SPEED_OVER;
        while self.arrivals.front().is_some_and(old) {
            self.arrivals.pop_front();
        }
    }

    /// A request got so many bytes since the `first` one came.
    pub fn finished(&mut self, first: Instant, now: Instant, got: u64) {
        // Some of it may have waited on the way, and come at once.
        let took = (now - first).max(Duration::from_millis(50));
        let speed = got as f64 / took.as_secs_f64();
        if self.full.is_none_or(|since| since > first) {
            self.link.alone = self.link.alone * 0.7 + speed * 0.3;
        }
    }

    /// Whether every connection has work to do, from now on.
    pub fn is_full(&mut self, full: bool, now: Instant) {
        match full {
            true => _ = self.full.get_or_insert(now),
            false => self.full = None,
        }
    }

    /// Bytes a second, `over` the last moments: [`SPEED_OVER`] at most.
    pub fn speed(&self, now: Instant, over: Duration) -> f64 {
        let recent = self.arrivals.iter().filter(|arrival| now - arrival.at < over);
        let bytes: u64 = recent.map(|arrival| arrival.len).sum();
        bytes as f64 / over.as_secs_f64()
    }

    /// For how long a request that is being answered may bring nothing. After
    /// more than that, something is in its way.
    pub fn stuck(&self) -> Duration {
        (self.link.delay * 2).max(Duration::from_millis(100))
    }

    /// Bytes a second there is room for. Soon after opening that is the best
    /// it has shown: it may turn out to have more, never less by much.
    pub fn room(&self) -> Option<f64> {
        self.capacity.or(self.shown)
    }

    /// The same, once it is certain.
    pub fn capacity(&self) -> Option<f64> {
        self.capacity
    }

    /// What there will be room for, see
    /// [`Session::promise`](crate::Session::promise).
    pub fn promise(&self) -> Option<f64> {
        // The best it has shown may be from when some of them still connected.
        let all = self.link.speed * self.link.connections as f64;
        self.capacity.or(self.shown.map(|shown| shown.max(all)))
    }

    /// What came in since a moment, over `most` seconds at the most, while at
    /// least so many requests were being answered.
    fn flow(&self, since: Instant, most: f64, answered: u32) -> Flow {
        let mut flow = Flow::default();
        let latest = self.arrivals.iter().rev();
        for (next, before) in latest.clone().zip(latest.skip(1)) {
            if before.at < since || flow.time >= most {
                break;
            }
            if next.answered >= answered {
                let gap = (next.at - before.at).as_secs_f64();
                flow.bytes += next.len as f64;
                flow.time += gap;
            }
        }
        flow
    }

    /// Looks at what the line can do, when there was enough to do to tell. A
    /// player that has all it wants takes no more than it plays.
    pub fn measure(&mut self, now: Instant) {
        let over = self.full.map_or(Duration::ZERO, |since| (now - since).min(SPEED_OVER));
        if over > SPEED_OVER.mul_f64(0.8) {
            let speed = self.speed(now, over);
            self.capacity = Some(match self.capacity {
                Some(known) => known * 0.6 + speed * 0.4,
                None => speed,
            });
        }
        self.expect();
    }

    /// Looks at what to expect of one connection beside the others. As long as
    /// they were not seen at work together, it may be that they have to divide
    /// what there is.
    pub fn expect(&mut self) {
        if let Some(first) = self.arrivals.front().filter(|_| self.capacity.is_none()) {
            let flow = self.flow(first.at, SHOWN_IN, 1);
            let told = if self.shown.is_none() { TOLD_BY } else { SHOWN_IN };
            if flow.time >= told {
                self.shown = Some((flow.bytes / flow.time).max(self.shown.unwrap_or(0.0)));
            }
        }
        let Some(room) = self.room() else {
            return;
        };
        // One that is answered while the others still connect has the line to
        // itself. So it is only what all of them bring at once that tells.
        let all = self.link.connections;
        let together = self.full.map(|since| self.flow(since, f64::MAX, all as u32));
        if let Some(flow) = together.filter(|flow| flow.time >= TOLD_BY) {
            self.link.speed = flow.bytes / flow.time / all as f64;
            self.together = true;
        } else if let Some(shown) = self.shown.filter(|_| !self.together) {
            self.link.speed = shown / self.link.connections as f64;
        }
        self.link.alone = self.link.alone.min(room).max(self.link.speed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: f64 = 1e6;

    /// A line at some moment, and how much comes at a time.
    struct Test {
        line: Line,
        now: Instant,
    }

    impl Test {
        fn new() -> Self {
            let mut line = Line::new(Link::default());
            line.answered(Duration::from_millis(50));
            Test {
                line,
                now: Instant::now(),
            }
        }

        /// So many `requests` bring `speed` bytes a second for so many
        /// `seconds`.
        fn flows(&mut self, requests: u32, speed: f64, seconds: f64) -> &mut Self {
            let every = Duration::from_millis(10);
            for _ in 0..(seconds * 100.0) as u32 {
                self.now += every;
                self.brings((speed * every.as_secs_f64()) as u64, requests, requests)
            }
            self
        }

        fn brings(&mut self, len: u64, flowing: u32, begun: u32) {
            self.line.brought(self.now, len, flowing, begun);
            self.line.expect();
        }

        /// Nothing comes for so many `seconds`.
        fn waits(&mut self, seconds: f64) -> &mut Self {
            self.now += Duration::from_secs_f64(seconds);
            self
        }

        /// What was on its way comes at once.
        fn catches_up(&mut self, requests: u32, bytes: f64) -> &mut Self {
            self.brings((bytes / 20.0) as u64, 0, requests);
            for _ in 0..19 {
                self.now += Duration::from_millis(1);
                self.brings((bytes / 20.0) as u64, requests, requests);
            }
            self
        }

        #[track_caller]
        fn has_room_for(&self, speed: f64) {
            let room = self.line.room().expect("it was at work for a while");
            assert!((speed * 0.9..speed * 1.1).contains(&room), "{room:.0}, not {speed:.0}");
        }

        #[track_caller]
        fn promises(&self, speed: f64) {
            let promise = self.line.promise().expect("it was at work for a while");
            assert!((speed * 0.9..speed * 1.1).contains(&promise), "{promise:.0}, not {speed:.0}");
        }
    }

    #[test]
    fn sees_what_comes_in_a_second() {
        let mut test = Test::new();
        test.flows(1, MB, 0.2);
        assert_eq!(test.line.room(), None);
        test.flows(1, MB, 0.4).has_room_for(MB);
        // More of them bring more, until the line is full.
        test.flows(3, 3.0 * MB, 0.5).has_room_for(3.0 * MB);
        test.flows(4, 3.5 * MB, 0.5).has_room_for(3.5 * MB);
    }

    #[test]
    fn is_not_deceived_by_what_comes_at_once() {
        let mut test = Test::new();
        // It had come before anybody could look.
        test.catches_up(1, 0.4 * MB).flows(1, MB, 0.5).has_room_for(MB);
        // Nothing gets through for a while, and then all of it.
        test.waits(1.0).catches_up(4, MB).has_room_for(MB);
        test.flows(4, MB, 1.0).has_room_for(MB);
    }

    #[test]
    fn does_not_blame_the_line_for_a_break() {
        let mut test = Test::new();
        test.flows(4, MB, 0.5);
        // The server stands still, and goes on as before.
        test.waits(1.0).flows(4, MB, 0.5).has_room_for(MB);
        // There was nothing to do.
        test.waits(1.0).brings(1000, 0, 0);
        test.flows(4, 2.0 * MB, 0.5).has_room_for(2.0 * MB);
    }

    #[test]
    fn does_not_take_one_for_all() {
        let mut test = Test::new();
        test.line.is_full(true, test.now);
        // One has the line to itself, as long as the others connect, and three
        // of them divide it.
        test.flows(1, MB, 0.5).promises(MB);
        test.flows(3, MB, 0.5).promises(MB);
        test.flows(4, MB, 0.5).promises(MB);
    }

    #[test]
    fn promises_what_all_connections_bring() {
        let mut test = Test::new();
        test.line.is_full(true, test.now);
        // The server gives each of them so much. The best of a while says less:
        // some of it was before they all brought something.
        test.flows(1, 0.5 * MB, 0.4);
        test.flows(4, 2.0 * MB, 0.3).promises(2.0 * MB);
    }
}
