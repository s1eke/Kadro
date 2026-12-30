//! Taking the texts of a track out of Matroska's clusters.

use std::sync::Arc;

use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;

use super::{BLOCK, BLOCK_DURATION, BLOCK_GROUP, CLUSTER, Head, SIMPLE_BLOCK, TIMESTAMP, find, number};
use crate::index::{
    Cursor, Point, Source,
    texts::{LONGEST, Listed, Missing, Text},
};

/// Read at once: the heads of a few small blocks.
const PIECE: u64 = 8 * 1024;
/// The longest head of an element, and of a block.
const HEAD: u64 = 12;

/// What the blocks of a track have in common.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::index) struct Blocks {
    pub packing: Packing,
    /// Seconds in a tick.
    pub tick: f64,
    /// Where the first cluster is.
    pub first: u64,
}

/// What has to be done to a block before what is in it can be read.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Packing {
    #[default]
    None,
    Zlib,
    /// All begin with these bytes, which are left out.
    Stripped(Arc<[u8]>),
    /// Something nobody uses for texts.
    Unknown,
}

impl Packing {
    pub fn open(&self, data: &[u8]) -> Option<Vec<u8>> {
        match self {
            Packing::None => Some(data.to_vec()),
            Packing::Zlib => decompress_to_vec_zlib_with_limit(data, LONGEST as usize).ok(),
            Packing::Stripped(start) => Some([start, data].concat()),
            Packing::Unknown => None,
        }
    }
}

impl Blocks {
    /// Reads the text at a place the file names. It is `None` when there is
    /// none after all.
    pub async fn pick(
        &self,
        source: &Source,
        listed: &Listed,
        cluster: u64,
        within: u64,
    ) -> Result<Option<Text>, Missing> {
        let mut near = Near::new(source);
        let Some(head) = Head::read(near.bytes(cluster, HEAD).await?) else {
            return Ok(None);
        };
        let pos = cluster.saturating_add(head.header).saturating_add(within);
        let Some(head) = Head::read(near.bytes(pos, HEAD).await?) else {
            return Ok(None);
        };
        let Some(len) = head.len.filter(|len| *len <= LONGEST) else {
            return Ok(None);
        };
        let data = near.bytes(pos + head.header, len).await?;
        let (block, lasts) = match head.id {
            SIMPLE_BLOCK => (data, None),
            BLOCK_GROUP => match find(data, BLOCK) {
                Some(block) => (block, find(data, BLOCK_DURATION).map(number)),
                None => return Ok(None),
            },
            _ => return Ok(None),
        };
        let text = split(block).and_then(|(_, _, data)| self.packing.open(data));
        let lasts = lasts.map(|ticks| listed.time + ticks as f64 * self.tick);
        Ok(text.map(|data| Text { start: listed.time, end: lasts.or(listed.end), data }))
    }
}

/// The way through a stretch of the file, block by block. It goes on where it
/// had to stop.
pub(in crate::index) struct Walk {
    pos: u64,
    end: u64,
    /// The moment of the cluster it is in, in ticks.
    cluster: u64,
    /// How long the block of the group it is in lasts, and whether that was
    /// one of the texts.
    lasts: Option<u64>,
    ours: bool,
    /// The latest moment it met.
    pub time: f64,
    pub texts: Vec<Text>,
    pub done: bool,
}

impl Walk {
    /// From the cluster at `mark` to the byte `end`.
    pub fn new(mark: Point, end: u64) -> Self {
        Walk {
            pos: mark.pos,
            end,
            cluster: 0,
            lasts: None,
            ours: false,
            time: mark.time,
            texts: Vec::new(),
            done: false,
        }
    }

    /// Goes on up to the moment `until`, or to what is not here yet.
    pub async fn on(&mut self, source: &Source, blocks: &Blocks, track: u32, until: f64) {
        let mut near = Near::new(source);
        while !self.done && self.time <= until {
            if self.pos >= self.end {
                self.done = true;
            } else if self.step(&mut near, blocks, track).await.is_err() {
                return;
            }
        }
    }

    /// Takes in one element.
    async fn step(&mut self, near: &mut Near<'_>, blocks: &Blocks, track: u32) -> Result<(), Missing> {
        let Some(head) = Head::read(near.bytes(self.pos, HEAD).await?) else {
            // Damaged: the next stretch begins with something sound.
            self.done = true;
            return Ok(());
        };
        let data = self.pos + head.header;
        match head.id {
            // What is in them comes next.
            CLUSTER | BLOCK_GROUP => {
                (self.lasts, self.ours) = (None, false);
                self.pos = data;
                return Ok(());
            }
            TIMESTAMP => {
                let len = head.len.unwrap_or(0).min(8);
                self.cluster = number(near.bytes(data, len).await?);
                self.time = self.time.max(self.cluster as f64 * blocks.tick);
            }
            BLOCK | SIMPLE_BLOCK => {
                let len = head.len.unwrap_or(0);
                if head.id == SIMPLE_BLOCK {
                    (self.lasts, self.ours) = (None, false);
                }
                let begins = split(near.bytes(data, len.min(HEAD)).await?);
                let begins = begins.map(|(number, ticks, _)| (number, ticks));
                if let Some((number, ticks)) = begins {
                    let start = (self.cluster as f64 + f64::from(ticks)) * blocks.tick;
                    if number == u64::from(track) && len <= LONGEST {
                        let block = near.bytes(data, len).await?;
                        let text = split(block).and_then(|(_, _, data)| blocks.packing.open(data));
                        self.ours = text.is_some();
                        self.texts.extend(text.map(|data| Text {
                            start,
                            end: self.lasts.map(|ticks| start + ticks as f64 * blocks.tick),
                            data,
                        }));
                    }
                    self.time = self.time.max(start);
                }
            }
            BLOCK_DURATION => {
                let ticks = number(near.bytes(data, head.len.unwrap_or(0).min(8)).await?);
                self.lasts = Some(ticks);
                // It stands behind the block, as a rule.
                if let Some(text) = self.texts.last_mut().filter(|_| self.ours) {
                    text.end = Some(text.start + ticks as f64 * blocks.tick);
                }
            }
            _ => {}
        }
        match head.len {
            Some(len) => self.pos = data.saturating_add(len),
            None => self.done = true,
        }
        Ok(())
    }
}

/// What a block begins with: the track it belongs to, its moment within the cluster, and
/// its flags. Behind that is what it holds.
pub(crate) fn begin(block: &[u8]) -> Option<(u64, i16, u8, &[u8])> {
    let first = *block.first()?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return None;
    }
    let mut cursor = Cursor(block);
    let track = cursor.number(len)? & ((1 << (7 * len)) - 1);
    let ticks = cursor.number(2)? as u16 as i16;
    let flags = cursor.number(1)? as u8;
    Some((track, ticks, flags, cursor.0))
}

/// The track a block belongs to, its moment within the cluster, and what is in
/// it. `None` for several frames in one: no text comes like that, and no picture.
pub fn split(block: &[u8]) -> Option<(u64, i16, &[u8])> {
    let (track, ticks, flags, data) = begin(block)?;
    (flags & 0x06 == 0).then_some((track, ticks, data))
}

/// The bytes of a file around one place.
struct Near<'a> {
    source: &'a Source,
    start: u64,
    data: Vec<u8>,
}

impl<'a> Near<'a> {
    fn new(source: &'a Source) -> Self {
        Near { source, start: 0, data: Vec::new() }
    }

    /// `len` bytes from `pos` on, fewer at the end of the file.
    async fn bytes(&mut self, pos: u64, len: u64) -> Result<&[u8], Missing> {
        let len = len.min(self.source.size().saturating_sub(pos));
        let holds = |start: u64, data: &[u8]| pos >= start && pos + len <= start + data.len() as u64;
        if !holds(self.start, &self.data) {
            self.data = self.source.at_hand(pos, len.max(PIECE)).await;
            self.start = pos;
            if !holds(self.start, &self.data) {
                return Err(Missing);
            }
        }
        let from = (pos - self.start) as usize;
        Ok(&self.data[from..from + len as usize])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks_what_is_packed() {
        let zlib = miniz_oxide::deflate::compress_to_vec_zlib(b"text", 6);
        assert_eq!(Packing::Zlib.open(&zlib).unwrap(), b"text");
        assert_eq!(Packing::Zlib.open(b"text"), None);
        assert_eq!(Packing::Stripped(b"te"[..].into()).open(b"xt").unwrap(), b"text");
        assert_eq!(Packing::None.open(b"text").unwrap(), b"text");
    }

    #[test]
    fn splits_blocks() {
        assert_eq!(split(&[0x82, 0xff, 0xfe, 0x80, 7]), Some((2, -2, &[7][..])));
        assert_eq!(split(&[0x41, 0x00, 0, 1, 0]), Some((256, 1, &[][..])));
        assert_eq!(split(&[0x82, 0, 0, 0x02, 7]), None, "several frames");
        for len in 0..4 {
            assert_eq!(split(&[0x82, 0, 0, 0][..len]), None);
        }
        assert_eq!(split(&[0; 12]), None);
    }
}
