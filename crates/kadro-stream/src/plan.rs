//! Which part of the file to fetch next.
//!
//! The decision is a pure function of what is wanted, what is there and how
//! fast the server has been, so it is tested without a network.
//!
//! The file is divided into blocks. While a player waits, every connection
//! works on the stripes right in front of it: the gap closes at the speed of
//! all of them together, whether the server limits each connection or the
//! line is what is slow. Further ahead, longer stripes waste less time on
//! round trips.

use std::{ops::Range, time::Duration};

use crate::bits::Bits;

/// The unit of downloading, 128 KiB: small enough that several connections
/// can share the work right in front of a waiting player.
pub const BLOCK: u64 = 128 * 1024;

/// Why a part of the file is wanted, the most pressing first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Need {
    /// A player stands still until it comes.
    Waiting,
    /// All of it has to be here before a player goes on.
    Goal,
    /// A player reaches it in a moment.
    Soon,
    /// The user holds the seek bar there and may let go. It comes before
    /// read-ahead: that is for a place they are about to leave.
    Aim,
    /// Read-ahead.
    Ahead,
    /// Where a player was a moment ago: some reconnect at the same place.
    Left,
}

/// Blocks someone wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    pub need: Need,
    pub blocks: Range<u32>,
}

/// What the connection to the server has been like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    /// From asking to the first byte.
    pub delay: Duration,
    /// Bytes a second, on one connection.
    pub speed: f64,
    /// Requests it takes at once.
    pub connections: usize,
}

impl Default for Link {
    /// A guess to start from: an average home line, a server not far away.
    fn default() -> Self {
        Link {
            delay: Duration::from_millis(150),
            speed: 1.5e6,
            connections: 4,
        }
    }
}

/// The longest stretch asked for in one request.
const LONGEST: f64 = 16.0 * 1024.0 * 1024.0;

impl Link {
    /// Blocks to ask for at once: `seconds` of what a connection brings, or
    /// more where that would hardly be worth the round trip.
    fn stripe(&self, seconds: f64) -> u32 {
        let seconds = seconds.max(self.delay.as_secs_f64() * 2.5);
        let bytes = (self.speed * seconds).min(LONGEST);
        ((bytes / BLOCK as f64) as u32).max(1)
    }

    /// How far a connection may be behind a waiting player before a new
    /// request gets there first.
    pub fn catch_up(&self) -> u64 {
        let bytes = self.speed * self.delay.as_secs_f64() * 2.0;
        (bytes as u64).max(BLOCK)
    }
}

/// The next stretch to fetch, and why. `None` when everything wanted is there
/// or on its way.
pub fn next(windows: &[Window], have: &Bits, busy: &Bits, link: &Link) -> Option<Window> {
    windows
        .iter()
        .find_map(|window| next_in(window, have, busy, link))
}

/// The most blocks of a window that one connection is to bring.
pub fn share(window: &Window, link: &Link) -> u32 {
    match window.need {
        // Several requests are answered side by side, but read in order: the
        // shorter they are, the sooner there is no gap at the front.
        Need::Waiting | Need::Soon => link.stripe(0.25),
        // The picture moves on when all of it is there: divided evenly, that
        // takes one round trip.
        Need::Goal | Need::Aim => window.blocks.len().div_ceil(link.connections) as u32,
        Need::Ahead | Need::Left => link.stripe(1.5),
    }
}

fn next_in(window: &Window, have: &Bits, busy: &Bits, link: &Link) -> Option<Window> {
    let end = window.blocks.end.min(have.len());
    let longest = share(window, link).max(1);
    let shortest = match window.need {
        // The window moves on by a block at a time: wait until a request is
        // worth its round trip.
        Need::Ahead | Need::Left => link.stripe(0.5).clamp(1, 16),
        _ => 1,
    };
    let mut at = window.blocks.start;
    while let Some(start) = have.next_clear_in_both(busy, at..end) {
        let gap_end = have.next_set_in_either(busy, start..end).unwrap_or(end);
        let closed = gap_end < end || end == have.len();
        if closed || gap_end - start >= shortest {
            return Some(Window {
                need: window.need,
                blocks: start..gap_end.min(start + longest),
            });
        }
        at = gap_end;
    }
    None
}

/// Whether work for `need` takes the place of work under way, and of which:
/// what is less pressing, but never what a player reaches in a moment.
pub fn gives_way(work: Option<Need>, need: Need) -> bool {
    match (need, work) {
        (Need::Waiting, Some(Need::Goal)) => true,
        (Need::Waiting | Need::Goal | Need::Aim, Some(work)) => work > need.max(Need::Soon),
        (Need::Waiting | Need::Goal | Need::Aim, None) => true,
        (Need::Soon | Need::Ahead | Need::Left, _) => false,
    }
}

/// The most pressing need for a block, if anyone wants it.
pub fn need_for(windows: &[Window], block: u32) -> Option<Need> {
    windows
        .iter()
        .filter(|window| window.blocks.contains(&block))
        .map(|window| window.need)
        .min()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: Link = Link {
        delay: Duration::from_millis(100),
        speed: 4.0 * BLOCK as f64,
        connections: 4,
    };

    fn window(need: Need, blocks: Range<u32>) -> Window {
        Window { need, blocks }
    }

    #[test]
    fn stripes_what_a_player_waits_for() {
        let windows = [window(Need::Waiting, 10..18), window(Need::Ahead, 18..200)];
        let (have, mut busy) = (Bits::new(1000), Bits::new(1000));
        let mut stripes = Vec::new();
        for _ in 0..4 {
            let next = next(&windows, &have, &busy, &LINK).unwrap();
            busy.insert_range(next.blocks.clone());
            stripes.push((next.need, next.blocks));
        }
        // A quarter of a second each, side by side.
        assert_eq!(
            stripes,
            [
                (Need::Waiting, 10..11),
                (Need::Waiting, 11..12),
                (Need::Waiting, 12..13),
                (Need::Waiting, 13..14)
            ]
        );
    }

    #[test]
    fn reads_ahead_in_long_stretches() {
        let windows = [window(Need::Ahead, 0..200)];
        let (mut have, busy) = (Bits::new(1000), Bits::new(1000));
        assert_eq!(
            next(&windows, &have, &busy, &LINK).unwrap().blocks,
            0..6,
            "a second and a half"
        );
        // One block at the end of the window is not worth a request yet …
        have.insert_range(0..199);
        assert_eq!(next(&windows, &have, &busy, &LINK), None);
        // … two are.
        have.remove(198);
        assert_eq!(next(&windows, &have, &busy, &LINK).unwrap().blocks, 198..200);
    }

    #[test]
    fn fills_small_holes_and_the_end_of_the_file() {
        let (mut have, busy) = (Bits::new(100), Bits::new(100));
        have.insert_range(0..100);
        have.remove(50);
        let windows = [window(Need::Ahead, 0..100)];
        assert_eq!(next(&windows, &have, &busy, &LINK).unwrap().blocks, 50..51);
        have.insert(50);
        have.remove(99);
        assert_eq!(next(&windows, &have, &busy, &LINK).unwrap().blocks, 99..100);
    }

    #[test]
    fn leaves_alone_what_is_there_or_coming() {
        let (mut have, mut busy) = (Bits::new(100), Bits::new(100));
        have.insert_range(0..10);
        busy.insert_range(10..20);
        let windows = [window(Need::Soon, 0..21)];
        assert_eq!(next(&windows, &have, &busy, &LINK).unwrap().blocks, 20..21);
        busy.insert(20);
        assert_eq!(next(&windows, &have, &busy, &LINK), None);
    }

    #[test]
    fn never_asks_past_the_end() {
        let windows = [window(Need::Ahead, 90..500)];
        let (have, busy) = (Bits::new(95), Bits::new(95));
        let fast = Link {
            speed: 1e9,
            ..LINK
        };
        assert_eq!(next(&windows, &have, &busy, &fast).unwrap().blocks, 90..95);
    }

    #[test]
    fn asks_for_more_at_once_on_a_faster_line() {
        let (have, busy) = (Bits::new(100_000), Bits::new(100_000));
        let length = |speed| {
            let link = Link { speed, ..LINK };
            let windows = [window(Need::Ahead, 0..100_000)];
            next(&windows, &have, &busy, &link).unwrap().blocks.len()
        };
        assert!(length(1e5) == 1);
        assert!(length(5e6) > 40);
        assert_eq!(length(1e10), 128, "16 MiB at most");
    }

    #[test]
    fn divides_what_is_needed_as_a_whole() {
        let windows = [window(Need::Goal, 20..50)];
        let (have, mut busy) = (Bits::new(1000), Bits::new(1000));
        let mut parts = Vec::new();
        while let Some(next) = next(&windows, &have, &busy, &LINK) {
            busy.insert_range(next.blocks.clone());
            parts.push(next.blocks);
        }
        assert_eq!(parts, [20..28, 28..36, 36..44, 44..50]);
    }

    #[test]
    fn makes_way_for_waiting_and_for_aiming_only() {
        assert!(gives_way(Some(Need::Ahead), Need::Waiting));
        assert!(gives_way(Some(Need::Aim), Need::Waiting));
        assert!(gives_way(None, Need::Waiting), "nobody wants it");
        assert!(!gives_way(Some(Need::Soon), Need::Waiting));
        assert!(gives_way(Some(Need::Goal), Need::Waiting), "a goal is a lot");
        assert!(gives_way(Some(Need::Aim), Need::Goal));
        assert!(!gives_way(Some(Need::Goal), Need::Goal));
        assert!(gives_way(Some(Need::Ahead), Need::Aim));
        assert!(!gives_way(Some(Need::Aim), Need::Aim));
        assert!(!gives_way(Some(Need::Soon), Need::Aim));
        assert!(!gives_way(Some(Need::Left), Need::Ahead));
        assert!(!gives_way(Some(Need::Ahead), Need::Soon));
    }

    #[test]
    fn knows_the_most_pressing_need() {
        let windows = [
            window(Need::Waiting, 5..8),
            window(Need::Ahead, 0..100),
            window(Need::Soon, 5..20),
        ];
        assert_eq!(need_for(&windows, 6), Some(Need::Waiting));
        assert_eq!(need_for(&windows, 10), Some(Need::Soon));
        assert_eq!(need_for(&windows, 50), Some(Need::Ahead));
        assert_eq!(need_for(&windows, 100), None);
    }
}
