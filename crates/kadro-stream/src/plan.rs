//! Which part of the file to fetch next.
//!
//! The decision is a pure function of what is wanted, what is there and how
//! fast the server has been, so it is tested without a network.
//!
//! The file is divided into blocks. While a player waits, every connection
//! works on the stripes right in front of it: the gap closes at the speed of
//! all of them together, whether the server limits each connection or the
//! line is what is slow. The further ahead of it, the longer are the stripes:
//! they waste less time on round trips, and there is time until all of one is
//! needed.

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
    /// Bytes a second, on one connection while the others are at work too, and
    /// while they are not. Where the line is what is slow, that is much more.
    pub speed: f64,
    pub alone: f64,
    /// Requests it takes at once.
    pub connections: usize,
    /// Bytes a second the player uses up.
    pub demand: f64,
}

impl Default for Link {
    /// A guess to start from: an average home line, a server not far away.
    fn default() -> Self {
        Link {
            delay: Duration::from_millis(150),
            speed: 1.5e6,
            alone: 1.5e6,
            connections: 4,
            demand: 1.25e6,
        }
    }
}

/// The seconds one connection works for a stretch right in front of a player.
/// It has to have all of them in time, and one that has just lost a packet
/// brings a fifth of what it did for a while: the less there is in each, the
/// sooner it is here all the same.
const SIDE_BY_SIDE: f64 = 0.14;
/// The longest stretch asked for in one request.
const LONGEST: f64 = 16.0 * 1024.0 * 1024.0;
/// So much of a block more than what can be divided evenly is not worth another
/// block for every connection.
const SLIGHT: f64 = 0.2;
/// How much of its even share a connection gets at first of what a player needs
/// as a whole, and the round trips the last stretches are worth.
const AT_FIRST: f64 = 2.0 / 3.0;
const AT_LAST: f64 = 5.0;

impl Link {
    /// Blocks to ask for at once: `seconds` of what a connection brings, or
    /// more where that would hardly be worth the round trip.
    fn stripe(&self, seconds: f64) -> u32 {
        let seconds = seconds.max(self.delay.as_secs_f64() * 2.5);
        let bytes = (self.speed * seconds).min(LONGEST);
        ((bytes / BLOCK as f64) as u32).max(1)
    }

    /// The bytes in one of the stretches right in front of a player, of which
    /// every connection brings one.
    pub fn stretch(&self) -> f64 {
        f64::from(self.stripe(SIDE_BY_SIDE)) * BLOCK as f64
    }

    /// How far a connection of that `speed` may be behind a waiting player
    /// before a new request gets there first.
    pub fn catch_up(&self, speed: f64) -> u64 {
        let bytes = speed * self.delay.as_secs_f64() * 2.0;
        (bytes as u64).max(BLOCK)
    }
}

/// What is here of the file, and what requests under way bring.
pub struct Stock<'a> {
    pub have: &'a Bits,
    pub busy: &'a Bits,
    /// The bytes each of the requests still has to bring.
    pub coming: &'a [Range<u64>],
}

impl Stock<'_> {
    /// How many of these blocks still have to come. One that is nearly here
    /// counts for little.
    fn missing(&self, blocks: &Range<u32>) -> f64 {
        let open = blocks.clone().filter(|block| !self.have.contains(*block) && !self.busy.contains(*block));
        let bytes = u64::from(blocks.start) * BLOCK..u64::from(blocks.end) * BLOCK;
        let inside = |range: &Range<u64>| range.end.min(bytes.end).saturating_sub(range.start.max(bytes.start));
        open.count() as f64 + self.coming.iter().map(inside).sum::<u64>() as f64 / BLOCK as f64
    }
}

/// The next stretch to fetch, and why. `None` when everything wanted is there
/// or on its way.
pub fn next(windows: &[Window], stock: &Stock<'_>, link: &Link) -> Option<Window> {
    windows.iter().find_map(|window| next_in(window, stock, link))
}

/// The most blocks of a window that one connection is to bring from `start`
/// on.
fn share(window: &Window, start: u32, stock: &Stock<'_>, link: &Link) -> u32 {
    match window.need {
        // Several requests are answered side by side, but read in order: the
        // shorter they are, the sooner there is no gap at the front. A player
        // that has just begun takes in the next seconds all at once.
        Need::Waiting | Need::Soon => link.stripe(SIDE_BY_SIDE),
        // The picture moves on when all of it is there, and which connection
        // is slow shows on the way. So most of it is divided evenly, then most
        // of the rest, and so on: they all come to an end at about the same
        // time. Nobody has to end a request to help another, and with it a
        // connection that has got going.
        Need::Goal | Need::Aim => {
            let blocks = window.blocks.start..window.blocks.end.min(stock.have.len());
            let even = stock.missing(&blocks) / link.connections as f64;
            let least = f64::from(link.stripe(link.delay.as_secs_f64() * AT_LAST));
            ((even * AT_FIRST).max(least).min(even) - SLIGHT).ceil() as u32
        }
        // It has come long before the player is there, even if the connection
        // turns out to be a quarter as fast.
        Need::Ahead => {
            let bytes = u64::from(start - window.blocks.start) * BLOCK;
            link.stripe((bytes as f64 / link.demand / 4.0).max(0.5))
        }
        Need::Left => link.stripe(1.5),
    }
}

fn next_in(window: &Window, stock: &Stock<'_>, link: &Link) -> Option<Window> {
    let Stock { have, busy, .. } = stock;
    let end = window.blocks.end.min(have.len());
    let shortest = match window.need {
        // The window moves on by a block at a time: wait until a request is
        // worth its round trip, and lets a phone's radio rest in between.
        Need::Ahead | Need::Left => (window.blocks.len() as u32 / 8).clamp(1, 16),
        _ => 1,
    };
    let mut at = window.blocks.start;
    while let Some(start) = have.next_clear_in_both(busy, at..end) {
        let gap_end = have.next_set_in_either(busy, start..end).unwrap_or(end);
        let closed = gap_end < end || end == have.len();
        if closed || gap_end - start >= shortest {
            return Some(Window {
                need: window.need,
                blocks: start..gap_end.min(start + share(window, start, stock, link).max(1)),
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
        alone: 4.0 * BLOCK as f64,
        connections: 4,
        demand: 2.0 * BLOCK as f64,
    };

    fn window(need: Need, blocks: Range<u32>) -> Window {
        Window { need, blocks }
    }

    /// What to fetch next while whole blocks are on their way.
    fn next(windows: &[Window], have: &Bits, busy: &Bits, link: &Link) -> Option<Window> {
        let bytes = |run: Range<u32>| u64::from(run.start) * BLOCK..u64::from(run.end) * BLOCK;
        let coming: Vec<_> = busy.runs().into_iter().map(bytes).collect();
        super::next(windows, &Stock { have, busy, coming: &coming }, link)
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
        // One block each, side by side.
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
    fn reads_ahead_in_longer_and_longer_stretches() {
        let windows = [window(Need::Ahead, 0..400)];
        let (mut have, mut busy) = (Bits::new(1000), Bits::new(1000));
        let mut stretches = Vec::new();
        while let Some(next) = next(&windows, &have, &busy, &LINK) {
            busy.insert_range(next.blocks.clone());
            stretches.push(next.blocks);
        }
        // Each lasts a quarter of the time until the player is there.
        assert_eq!(stretches[..3], [0..2, 2..4, 4..6]);
        assert!(stretches.contains(&(9..13)), "{stretches:?}");
        let longest = stretches.iter().map(|stretch| stretch.len()).max();
        assert!(longest > Some(100), "{stretches:?}");
        for stretch in &stretches {
            let lasts = stretch.len() as f64 / 4.0;
            let until = f64::from(stretch.start) / 2.0;
            assert!(lasts <= (until / 4.0).max(0.5), "{stretch:?}");
        }
        // A few blocks at the end of the window are not worth a request yet …
        busy = Bits::new(1000);
        have.insert_range(0..385);
        assert_eq!(next(&windows, &have, &busy, &LINK), None);
        // … an eighth of it is, or two megabytes.
        have.remove(384);
        assert_eq!(next(&windows, &have, &busy, &LINK).unwrap().blocks, 384..400);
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
        let (mut have, busy) = (Bits::new(100_000), Bits::new(100_000));
        // Six seconds of film are here.
        have.insert_range(0..60);
        let length = |speed| {
            let link = Link {
                speed,
                demand: 10.0 * BLOCK as f64,
                ..LINK
            };
            let windows = [window(Need::Ahead, 0..100_000)];
            next(&windows, &have, &busy, &link).unwrap().blocks.len()
        };
        assert_eq!(length(5e4), 1);
        assert!(length(5e6) > 40);
        assert_eq!(length(1e10), 128, "16 MiB at most");
    }

    #[test]
    fn divides_what_is_needed_as_a_whole() {
        let windows = [window(Need::Goal, 20..84)];
        let (mut have, mut busy) = (Bits::new(1000), Bits::new(1000));
        let mut rounds = Vec::new();
        // All connections are as fast as each other.
        while next(&windows, &have, &busy, &LINK).is_some() {
            let mut parts = Vec::new();
            for _ in 0..LINK.connections {
                let Some(next) = next(&windows, &have, &busy, &LINK) else {
                    break;
                };
                busy.insert_range(next.blocks.clone());
                parts.push(next.blocks);
            }
            for part in &parts {
                busy.remove_range(part.clone());
                have.insert_range(part.clone());
            }
            rounds.push(parts);
        }
        // Two thirds of it, two thirds of the rest, and what is left.
        assert_eq!(rounds[0], [20..31, 31..42, 42..53, 53..64]);
        assert_eq!(rounds[1], [64..68, 68..72, 72..76, 76..80]);
        assert_eq!(rounds[2..], [[80..81, 81..82, 82..83, 83..84]]);
    }

    #[test]
    fn divides_what_is_still_to_come() {
        let windows = [window(Need::Goal, 20..41)];
        let (mut have, mut busy) = (Bits::new(1000), Bits::new(1000));
        have.insert(20);
        // The next one is all but here, and nineteen are left.
        busy.insert(21);
        let mut coming: Vec<_> = std::iter::once(22 * BLOCK - 9000..22 * BLOCK).collect();
        let mut parts = Vec::new();
        while let Some(next) = super::next(&windows, &Stock { have: &have, busy: &busy, coming: &coming }, &LINK) {
            busy.insert_range(next.blocks.clone());
            coming.push(u64::from(next.blocks.start) * BLOCK..u64::from(next.blocks.end) * BLOCK);
            parts.push(next.blocks);
        }
        assert_eq!(parts[..4], [22..25, 25..28, 28..31, 31..34]);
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
