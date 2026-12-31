//! Going through a stretch of a Matroska, element by element, as the bytes come.

use std::ops::Range;

use super::{EBML, HEAD, KEY, LACED, LARGEST, OTHERS, REFERENCE_BLOCK};
use crate::{
    index::mkv::{
        BLOCK, BLOCK_DURATION, BLOCK_GROUP, CLUSTER, Head, SEGMENT, SIMPLE_BLOCK, TIMESTAMP, blocks::begin,
        find, number,
    },
    remux::{Mark, PIECE},
};

/// A block, as it stands in the film.
pub struct Block<'a> {
    /// The number of its track.
    pub track: u64,
    /// Where it is, or the group that it is in, and the time that those in its cluster count
    /// from.
    pub mark: Mark,
    /// When it is shown or heard, and how long, if that is said. Both are in ticks.
    pub ticks: i64,
    pub lasts: Option<u64>,
    /// Whether one can begin with it.
    pub key: bool,
    /// Whether, and in which way, there are several packets in it.
    pub laced: u8,
    pub data: &'a [u8],
}

/// Who takes them in.
pub trait Takes {
    /// Whether it has a use for those of a track.
    fn has(&self, track: u64) -> bool;
    fn take(&mut self, block: Block);
    /// It takes no more for now.
    fn is_full(&self) -> bool;
    /// There are no more.
    fn end(&mut self);
}

pub struct Walk {
    /// Where the element is that comes next, and what is here from there on.
    pos: u64,
    held: Vec<u8>,
    /// The time that the blocks of its cluster count from, in ticks.
    base: i64,
    /// Something is damaged: it goes on with the next cluster.
    lost: bool,
}

impl Walk {
    pub fn new(mark: Mark) -> Self {
        Walk { pos: mark.pos, held: Vec::new(), base: mark.base, lost: false }
    }

    /// The bytes it needs next.
    pub fn wants(&self) -> Range<u64> {
        let next = self.pos + self.held.len() as u64;
        next..next + PIECE
    }

    /// Takes them in, as many as there are. There are none at the end of the film.
    pub fn feed(&mut self, bytes: &[u8], to: &mut impl Takes) {
        if bytes.is_empty() {
            to.end();
            return;
        }
        let mut held = std::mem::take(&mut self.held);
        held.extend_from_slice(bytes);
        let mut done = 0;
        while !to.is_full()
            && let Some(rest) = held.get(done as usize..).filter(|rest| !rest.is_empty())
            && let Some(len) = self.step(self.pos + done, rest, to)
        {
            done += len;
        }
        self.pos += done;
        held.drain(..held.len().min(done as usize));
        self.held = held;
    }

    /// Takes in the element at `pos`, or its head if there are others in it. Tells where
    /// the next one is from there. `None` if there is more of this one to come.
    fn step(&mut self, pos: u64, data: &[u8], to: &mut impl Takes) -> Option<u64> {
        if self.lost {
            let mark = CLUSTER.to_be_bytes();
            let next = data.windows(mark.len()).position(|bytes| bytes == mark);
            self.lost = next.is_none();
            return next
                .or(data.len().checked_sub(mark.len() - 1))
                .filter(|len| *len > 0 || !self.lost)
                .map(|len| len as u64);
        }
        let Some(head) = Head::read(data) else {
            if data.len() < HEAD {
                return None;
            }
            self.lost = true;
            return Some(1);
        };
        let whole = head.len.map(|len| head.header.saturating_add(len));
        let inside = || data.get(head.header as usize..usize::try_from(whole?).ok()?);
        match (head.id, whole) {
            (CLUSTER, _) => return Some(head.header),
            // Another film is behind this one.
            (EBML | SEGMENT, _) => to.end(),
            (TIMESTAMP, Some(len)) if len <= HEAD as u64 => self.base = number(inside()?) as i64,
            (SIMPLE_BLOCK, Some(len)) if len <= LARGEST => {
                // Whose it is shows at its beginning.
                let block = &data[head.header as usize..];
                if block.len() < HEAD && data.len() < len as usize {
                    return None;
                }
                if begin(block).is_some_and(|(track, ..)| to.has(track)) {
                    self.take(pos, inside()?, None, None, to);
                }
            }
            (BLOCK_GROUP, Some(len)) if len <= LARGEST => {
                let group = inside()?;
                let key = find(group, REFERENCE_BLOCK).is_none();
                if let Some(block) = find(group, BLOCK) {
                    self.take(pos, block, Some(key), find(group, BLOCK_DURATION).map(number), to);
                }
            }
            (SIMPLE_BLOCK | BLOCK_GROUP, Some(_)) => {}
            (other, Some(_)) if OTHERS.contains(&other) => {}
            _ => {
                self.lost = true;
                return Some(1);
            }
        }
        whole
    }

    /// Hands on a block, on its own or out of a group at `pos`: only that knows then whether
    /// it is a `key`, and how long it `lasts`.
    fn take(&self, pos: u64, block: &[u8], key: Option<bool>, lasts: Option<u64>, to: &mut impl Takes) {
        if let Some((track, after, flags, data)) = begin(block).filter(|(track, ..)| to.has(*track)) {
            to.take(Block {
                track,
                mark: Mark { pos, base: self.base },
                ticks: self.base.saturating_add(i64::from(after)),
                lasts,
                key: key.unwrap_or(flags & KEY != 0),
                laced: flags & LACED,
                data,
            });
        }
    }
}
