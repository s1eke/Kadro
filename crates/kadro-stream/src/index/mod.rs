//! Which byte a moment of the video is at.
//!
//! A player goes to a moment by the container's own index: the sample tables
//! of an MP4, the cues of a Matroska file. Reading the same index tells which
//! bytes it will ask for when the user lets the seek bar go, how much playing
//! time a buffered stretch holds, and how fast playback uses the file up.
//!
//! For other containers, bytes and time are taken to go hand in hand.
//!
//! The same readers tell what a file is made of ([`tracks`]), take the subtitles
//! out of it ([`texts`]), and tell how long the files of a folder are, without a
//! decoder: [`length_of`].

mod avi;
pub(crate) mod mkv;
pub(crate) mod mp4;
pub mod texts;
pub mod tracks;
pub(crate) mod ts;

use std::{
    collections::HashMap,
    fs::File,
    io,
    ops::Range,
    path::Path,
    pin::pin,
    sync::Arc,
    task::{Context, Poll, Waker},
    time::Duration,
};

use self::{mkv::keys::Keys, ts::packets::Layout};
use crate::{Appetite, Error, Result, Role, Session, session::Reader};
pub use tracks::Track;

/// What a file says of itself, near its start or its end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contents {
    /// `None` when it has none that is any good.
    pub index: Option<Arc<Index>>,
    /// Frames a second.
    pub frame_rate: Option<f64>,
    pub tracks: Vec<Track>,
    /// What it takes to cut keyframes out of it, where that is of use.
    keys: Option<Arc<Keys>>,
}

/// Moments a player can start from, and where they are in the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Index {
    /// In seconds.
    pub duration: f64,
    pub size: u64,
    /// Moments, and where they are. Both rise from one to the next.
    points: Vec<Point>,
    keyframes: Keyframes,
    /// How far the sound of a moment lies behind its picture, in seconds of film.
    /// It is only known where that is much.
    behind: f64,
}

/// What is known of the moments a player can start from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Keyframes {
    /// They are the points.
    All,
    /// A player of this file asks for one of `count` moments, `every` so many
    /// seconds, and starts from the keyframe before that. Here are those that
    /// were looked for. The others are about so many seconds `apart`.
    Found { every: f64, count: u64, starts: HashMap<u64, Point>, apart: f64 },
}

/// A keyframe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub time: f64,
    pub pos: u64,
}

/// What a container's reader found.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Found {
    pub duration: Option<f64>,
    frame_rate: Option<f64>,
    pub points: Vec<Point>,
    tracks: Vec<Track>,
    keys: Option<Keys>,
}

/// Moments so many seconds apart tell where one between them is.
const CLOSE: f64 = 2.0;
/// What takes longer to come than this is not waited for if there is another way.
const SOON: Duration = Duration::from_secs(1);
/// An index larger than this is not worth reading ahead of the player.
const LARGEST: u64 = 64 * 1024 * 1024;

impl Contents {
    /// How much a player takes in at a time when this is what it plays, with
    /// the sound that has the number `sound` among those in it. One that is
    /// `decoded` for it comes in packets of the usual length.
    pub fn appetite(&self, sound: usize, decoded: bool) -> Appetite {
        let mut sounds = self.tracks.iter().filter_map(|track| match track.kind {
            tracks::Kind::Sound(sound) => Some(sound),
            _ => None,
        });
        let packet = sounds.nth(sound).and_then(|sound| sound.packet).filter(|_| !decoded);
        Appetite::new(packet, self.frame_rate)
    }

    /// Reads what the file `session` has open says. It is nothing when the
    /// container is none Kadro understands.
    pub async fn read(session: &Session) -> Result<Self> {
        Contents::from(&Source::Stream(session.clone(), Role::Index)).await
    }

    /// What it says at its beginning, for one that has its index elsewhere: a
    /// Matroska.
    pub(crate) async fn before_index(session: &Session) -> Result<Option<Self>> {
        let source = Source::Stream(session.clone(), Role::Index);
        let found = match Container::of(&source).await? {
            Some(Container::Mkv) => mkv::before_index(&source).await?,
            _ => None,
        };
        Ok(found.map(|found| Contents::new(found, source.size())))
    }

    /// The same of a file on this device.
    pub fn of_file(path: &Path) -> io::Result<Self> {
        at_once(Contents::from(&Source::file(path)?)).map_err(io::Error::other)
    }

    pub(crate) async fn from(source: &Source) -> Result<Self> {
        let found = match Container::of(source).await? {
            Some(Container::Mp4) => mp4::read(source).await?,
            Some(Container::Mkv) => mkv::read(source).await?,
            Some(Container::Ts) => ts::read(source).await?,
            _ => None,
        };
        Ok(Contents::new(found.unwrap_or_default(), source.size()))
    }

    fn new(found: Found, size: u64) -> Self {
        Contents {
            index: Index::new(found.duration, found.points, size).map(Arc::new),
            frame_rate: found.frame_rate.filter(|rate| (1.0..1000.0).contains(rate)),
            tracks: found.tracks,
            keys: found.keys.map(Arc::new),
        }
    }

    /// The index of a film out of which [`keyframe`](Self::keyframe) can cut. That is
    /// for a Matroska: there is no need of it for others.
    pub(crate) fn cuts(&self) -> Option<&Index> {
        self.keys.as_ref()?;
        self.index.as_deref()
    }

    /// The keyframe a player starts from to show `time`, out of the film that
    /// `source` reads, as a film of nothing else.
    pub(crate) async fn keyframe(&self, source: &Source, time: f64) -> Result<Option<Vec<u8>>> {
        let Some(index) = &self.index else {
            return Ok(None);
        };
        let after = index.points.partition_point(|point| point.time <= time);
        self.cut(source, index.points[after.saturating_sub(1)]).await
    }

    /// The one that is at a point.
    pub(crate) async fn cut(&self, source: &Source, point: Point) -> Result<Option<Vec<u8>>> {
        match &self.keys {
            Some(keys) => keys.cut(source, point).await,
            None => Ok(None),
        }
    }
}

impl Index {
    pub(crate) fn new(duration: Option<f64>, found: Vec<Point>, size: u64) -> Option<Self> {
        let duration = duration.filter(|d| d.is_finite() && *d > 0.0)?;
        let mut points: Vec<Point> = Vec::with_capacity(found.len());
        for point in found {
            // What goes backwards, or lies outside, is not to be relied on.
            let rises = points.last().is_none_or(|last| point.time > last.time && point.pos > last.pos);
            if rises && point.pos < size && point.time >= 0.0 && point.time <= duration {
                points.push(point);
            }
        }
        (!points.is_empty()).then_some(Index {
            duration,
            size,
            points,
            keyframes: Keyframes::All,
            behind: 0.0,
        })
    }

    /// The index of a file that has none, as far as somebody looked into it.
    /// `points` are any moments, at least one.
    pub(crate) fn found(
        duration: f64,
        size: u64,
        points: Vec<Point>,
        keyframes: Keyframes,
        behind: f64,
    ) -> Self {
        Index { duration, size, points, keyframes, behind }
    }

    /// The index of a file about which only its length is known: every second
    /// takes as many bytes.
    pub fn even(duration: f64, size: u64) -> Self {
        Index {
            duration: duration.max(0.001),
            size,
            points: vec![Point { time: 0.0, pos: 0 }],
            keyframes: Keyframes::All,
            behind: 0.0,
        }
    }

    /// Whether all keyframes are in it, as the file itself lists them.
    pub fn is_exact(&self) -> bool {
        self.points.len() > 1 && self.keyframes == Keyframes::All
    }

    /// Whether it is known where a player starts from to show `time`.
    pub fn knows(&self, time: f64) -> bool {
        match self.keyframes {
            Keyframes::All => self.is_exact(),
            Keyframes::Found { .. } => self.start(time).is_some(),
        }
    }

    /// Whether it is known at least about where that is.
    pub(crate) fn nears(&self, time: f64) -> bool {
        self.knows(time) || {
            let from = self.point(time).time;
            let after = self.points.partition_point(|point| point.time <= from);
            let before = after.checked_sub(1).map(|at| self.points[at].time);
            before.is_some_and(|before| from - before < CLOSE)
        }
    }

    /// The keyframe that was found for `time`, where the file does not list them.
    fn start(&self, time: f64) -> Option<Point> {
        match &self.keyframes {
            Keyframes::All => None,
            Keyframes::Found { every, count, starts, .. } => {
                starts.get(&((time / every) as u64).min(count - 1)).copied()
            }
        }
    }

    /// The place of a player that shows `time`, as far as that is known.
    pub fn whereabouts(&self, time: f64) -> Option<u64> {
        match &self.keyframes {
            Keyframes::All => Some(self.point(time).pos),
            Keyframes::Found { .. } => {
                let after = self.points.partition_point(|point| point.time <= time);
                let (before, after) = (self.points.get(after.checked_sub(1)?)?, self.points.get(after)?);
                (after.time - before.time < CLOSE).then(|| self.place_of(time))
            }
        }
    }

    /// The keyframe a player starts from to show `time`.
    pub fn point(&self, time: f64) -> Point {
        if let Keyframes::Found { apart, .. } = self.keyframes {
            return self.start(time).unwrap_or_else(|| {
                // It is as far before that as not, see `Remux::looks_from`.
                let time = (time.min(self.duration) - apart / 2.0).max(0.0);
                Point { time, pos: self.place_of(time) }
            });
        }
        let after = self.points.partition_point(|point| point.time <= time);
        let point = self.points[after.saturating_sub(1)];
        if self.is_exact() {
            return point;
        }
        let share = (time / self.duration).clamp(0.0, 1.0);
        Point { time, pos: (self.size as f64 * share) as u64 }
    }

    /// The keyframe nearest to `time`, before or after it.
    pub fn nearest(&self, time: f64) -> Point {
        let before = self.point(time);
        let after = self.points.partition_point(|point| point.time <= time);
        let after = self.points.get(after).filter(|_| self.is_exact());
        match after {
            Some(after) if after.time - time < time - before.time => *after,
            _ => before,
        }
    }

    /// The moment that `pos` belongs to.
    pub fn time_at(&self, pos: u64) -> f64 {
        let after = self.points.partition_point(|point| point.pos <= pos);
        let Some(before) = after.checked_sub(1).map(|i| self.points[i]) else {
            return 0.0;
        };
        let next = self.points.get(after).copied().unwrap_or(Point { time: self.duration, pos: self.size });
        let span = next.pos.saturating_sub(before.pos).max(1) as f64;
        let share = ((pos - before.pos) as f64 / span).clamp(0.0, 1.0);
        before.time + (next.time - before.time) * share
    }

    /// The place of the frame shown at `time`, about: the way of
    /// [`time_at`](Self::time_at) back.
    fn place_of(&self, time: f64) -> u64 {
        let after = self.points.partition_point(|point| point.time <= time);
        let before = self.points[after.saturating_sub(1)];
        let next = self.points.get(after).copied().unwrap_or(Point { time: self.duration, pos: self.size });
        let share = (time - before.time) / (next.time - before.time).max(1e-3);
        let span = next.pos.saturating_sub(before.pos) as f64;
        before.pos + (span * share.clamp(0.0, 1.0)) as u64
    }

    /// What a player needs to go on playing at `time`: everything from the
    /// keyframe before it, and `more` seconds after it to start with.
    pub fn stretch(&self, time: f64, more: f64) -> Range<u64> {
        let start = self.point(time).pos;
        start..self.place_of(time + more + self.behind).max(start + 1)
    }

    /// The playing time that stretches of the file hold.
    pub fn times(&self, bytes: &[Range<u64>]) -> Vec<Range<f64>> {
        bytes
            .iter()
            .map(|range| self.time_at(range.start)..self.time_at(range.end))
            .filter(|range| range.end - range.start > 0.05)
            .collect()
    }

    /// Bytes a second of playing time, over so many `seconds` from `time` on:
    /// an action scene takes several times what a quiet one does.
    pub fn bitrate(&self, time: f64, seconds: f64) -> f64 {
        let average = self.size as f64 / self.duration;
        if self.points.len() < 2 {
            return average;
        }
        let from = self.point(time);
        let end = (time + seconds).min(self.duration);
        if end - from.time <= seconds / 6.0 {
            return average;
        }
        (self.place_of(end) - from.pos) as f64 / (end - from.time)
    }

    pub fn points(&self) -> &[Point] {
        &self.points
    }
}

/// How long a file on this device plays, in seconds, when its container says
/// so near its start. It costs a few short reads: enough for every row of a
/// list.
pub fn length_of(path: &Path) -> Option<f64> {
    let source = Source::file(path).ok()?;
    let length = at_once(async {
        match Container::of(&source).await? {
            Some(Container::Mp4) => mp4::length(&source).await,
            Some(Container::Mkv) => mkv::length(&source).await,
            Some(Container::Avi) => avi::length(&source).await,
            Some(Container::Ts) => ts::length(&source).await,
            None => Ok(None),
        }
    });
    length.ok()?.filter(|length| length.is_finite() && *length > 0.0)
}

/// Whether a file is a Matroska, out of which keyframes can be cut.
pub(crate) async fn is_matroska(source: &Source) -> Result<bool> {
    Ok(matches!(Container::of(source).await?, Some(Container::Mkv)))
}

#[derive(Clone, Copy)]
pub(crate) enum Container {
    Mp4,
    Mkv,
    /// Only its length is read: its index is one of the frames after it.
    Avi,
    Ts,
}

impl Container {
    pub async fn of(source: &Source) -> Result<Option<Self>> {
        if let Some(container) = Container::marked(&source.bytes(0, 16).await?) {
            return Ok(Some(container));
        }
        let packets = Layout::of(&source.bytes(0, Layout::HEAD).await?);
        Ok(packets.map(|_| Container::Ts))
    }

    /// By the mark that most have at their beginning.
    fn marked(head: &[u8]) -> Option<Self> {
        let mark = head.get(4..8).unwrap_or_default();
        if matches!(mark, b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip") {
            Some(Container::Mp4)
        } else if head.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
            Some(Container::Mkv)
        } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"AVI ") {
            Some(Container::Avi)
        } else {
            None
        }
    }
}

/// Whether a player has to know how many bytes a film has, by its beginning: an MP4 that does
/// not have its index in front, and an AVI, have it at their end. A WAV goes by that as well.
pub(crate) fn needs_its_size(beginning: &[u8]) -> bool {
    match Container::marked(beginning) {
        Some(Container::Mp4) => !mp4::has_index(beginning),
        _ => beginning.starts_with(b"RIFF"),
    }
}

/// The file, as the containers' readers see it.
pub(crate) enum Source {
    /// One from the network, and who reads it.
    Stream(Session, Role),
    /// One here, and its size.
    File(Arc<File>, u64),
}

impl Source {
    fn file(path: &Path) -> io::Result<Self> {
        Source::open(Arc::new(File::open(path)?))
    }

    pub fn open(file: Arc<File>) -> io::Result<Self> {
        let size = file.metadata()?.len();
        Ok(Source::File(file, size))
    }

    pub fn size(&self) -> u64 {
        match self {
            Source::Stream(session, _) => session.size(),
            Source::File(_, size) => *size,
        }
    }

    /// The bytes from `pos` on, fewer at the end of the file.
    pub async fn bytes(&self, pos: u64, len: u64) -> Result<Vec<u8>> {
        if len > LARGEST {
            return Err(Error::Protocol(format!("an index of {len} bytes")));
        }
        match self {
            Source::Stream(session, role) => session.read_all(pos..pos + len, *role).await,
            Source::File(file, size) => {
                let mut bytes = vec![0; len.min(size.saturating_sub(pos)) as usize];
                let read = read_at(file, pos, &mut bytes);
                let read = read.map_err(|error| Error::Protocol(error.to_string()))?;
                bytes.truncate(read);
                Ok(bytes)
            }
        }
    }
}

impl Source {
    /// Whether what is at `pos` can be read right away. Where the server gives the file
    /// from its beginning only, everything before that has to come first. What a file that
    /// was cut short has lost never comes.
    pub fn comes_soon(&self, pos: u64) -> bool {
        pos < self.size()
            && match self {
                Source::Stream(session, _) => {
                    !session.comes_in_order() || session.may_take(pos..pos + 1) < SOON
                }
                Source::File(..) => true,
            }
    }

    /// Has a stretch fetched that is going to be read bit by bit, for as long as
    /// what this gives is kept.
    pub fn ahead(&self, stretch: Range<u64>) -> Option<Reader> {
        match self {
            Source::Stream(session, role) => Some(session.read_whole(stretch, *role)),
            Source::File(..) => None,
        }
    }

    /// What is here of `len` bytes from `pos` on, without waiting for more.
    async fn at_hand(&self, pos: u64, len: u64) -> Vec<u8> {
        match self {
            Source::Stream(session, _) => session.at_hand(pos..pos.saturating_add(len)).await,
            Source::File(..) => self.bytes(pos, len).await.unwrap_or_default(),
        }
    }
}

/// Fills `into` with the bytes from `pos` on, but at the end of the file. Tells
/// how many. Others may read the same file meanwhile.
fn read_at(file: &File, pos: u64, into: &mut [u8]) -> io::Result<usize> {
    #[cfg(unix)]
    use std::os::unix::fs::FileExt;
    #[cfg(windows)]
    use std::os::windows::fs::FileExt;
    let mut filled = 0;
    while filled < into.len() {
        let (pos, rest) = (pos + filled as u64, &mut into[filled..]);
        #[cfg(unix)]
        let read = file.read_at(rest, pos);
        #[cfg(windows)]
        let read = file.seek_read(rest, pos);
        match read {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

/// The outcome of what has nothing to wait for: a file here is read at once.
fn at_once<T>(work: impl Future<Output = Result<T>>) -> Result<T> {
    match pin!(work).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(outcome) => outcome,
        Poll::Pending => Err(Error::Closed),
    }
}

/// Big-endian numbers out of a slice, `None` past its end.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn number(&mut self, len: usize) -> Option<u64> {
        let bytes = self.take(len)?;
        Some(bytes.iter().fold(0, |n, byte| n << 8 | u64::from(*byte)))
    }

    fn u32(&mut self) -> Option<u32> {
        self.number(4).map(|n| n as u32)
    }

    fn u64(&mut self) -> Option<u64> {
        self.number(8)
    }
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    fn index() -> Index {
        let point = |time, pos| Point { time, pos };
        let found = vec![
            point(0.0, 100),
            point(10.0, 1100),
            // Two that make no sense.
            point(9.0, 1200),
            point(12.0, 900),
            point(20.0, 5100),
            point(60.0, 6100),
        ];
        Index::new(Some(100.0), found, 10_100).unwrap()
    }

    #[test]
    fn finds_where_a_player_starts_reading() {
        let index = index();
        assert_eq!(index.points().len(), 4);
        assert_eq!(index.point(0.0).pos, 100);
        assert_eq!(index.point(9.99).pos, 100);
        assert_eq!(index.point(10.0).pos, 1100);
        assert_eq!(index.point(59.0), Point { time: 20.0, pos: 5100 });
        assert_eq!(index.point(1e9).pos, 6100);
    }

    #[test]
    fn finds_the_nearest_keyframe() {
        let index = index();
        for (time, nearest) in
            [(0.0, 0.0), (4.0, 0.0), (6.0, 10.0), (10.0, 10.0), (14.0, 10.0), (16.0, 20.0), (99.0, 60.0)]
        {
            assert_eq!(index.nearest(time).time, nearest, "to {time}");
        }
        assert_eq!(Index::even(100.0, 1000).nearest(50.0).time, 50.0);
    }

    #[test]
    fn tells_the_playing_time_of_bytes() {
        let index = index();
        assert_eq!(index.time_at(0), 0.0);
        assert_eq!(index.time_at(100), 0.0);
        assert_eq!(index.time_at(600), 5.0);
        assert_eq!(index.time_at(3100), 15.0);
        assert_eq!(index.time_at(10_100), 100.0);
        assert_eq!(index.times(&[0..600, 3100..5100, 7..8]), [0.0..5.0, 15.0..20.0]);
    }

    #[test]
    fn knows_what_a_seek_needs() {
        let index = index();
        // From the keyframe at 10 s to the bytes shown at 17 s.
        assert_eq!(index.stretch(15.0, 2.0), 1100..3900);
        assert_eq!(index.stretch(0.0, 0.0), 100..101);
        assert_eq!(index.stretch(99.0, 9.0), 6100..10_100);
        let even = Index::even(100.0, 1000);
        assert_eq!(even.stretch(50.0, 2.0), 500..520);
    }

    #[test]
    fn knows_the_bitrate_of_a_scene() {
        let index = index();
        // 1000 bytes in the first 10 seconds, 4000 in the next, then 1000 in
        // 40.
        assert_eq!(index.bitrate(0.0, 5.0), 100.0);
        assert_eq!(index.bitrate(0.0, 20.0), 250.0);
        assert_eq!(index.bitrate(35.0, 20.0), 25.0);
        // It ends there.
        assert_eq!(index.bitrate(98.0, 20.0), 100.0);
        // Too short to tell: the average.
        assert_eq!(index.bitrate(20.0, 0.0), 101.0);
    }

    #[test]
    fn makes_do_without_an_index() {
        let index = Index::even(100.0, 1000);
        assert!(!index.is_exact());
        assert_eq!(index.point(25.0).pos, 250);
        assert_eq!(index.point(500.0).pos, 1000);
        assert_eq!(index.time_at(500), 50.0);
        assert_eq!(index.bitrate(50.0, 20.0), 10.0);
    }

    /// An MP4 box, or an AVI chunk without its padding.
    fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
        let data = parts.concat();
        let mut made = (data.len() as u32 + 8).to_be_bytes().to_vec();
        made.extend(kind);
        made.extend(data);
        made
    }

    #[test]
    fn tells_how_long_a_file_plays() {
        let dir = tempdir().unwrap();
        let length = |name: &str, data: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, data).unwrap();
            length_of(&path)
        };
        let mut times = vec![0; 12];
        times.extend(600u32.to_be_bytes());
        times.extend(75_300u32.to_be_bytes());
        let moov = boxed(b"moov", &[&boxed(b"mvhd", &[&times]), &[0; 9000]]);
        let media = boxed(b"mdat", &[&[7; 5000]]);
        let kind = boxed(b"ftyp", &[b"isom\0\0\0\0"]);
        assert_eq!(length("front.mp4", &[&kind[..], &moov, &media].concat()), Some(125.5));
        assert_eq!(length("back.mov", &[&media[..], &moov].concat()), Some(125.5));

        let mkv = [
            &[0x1a, 0x45, 0xdf, 0xa3, 0x80][..],
            // A segment of unknown length: `Void`, then `Info` with a tick of
            // a millisecond and 90 500 of them.
            &[0x18, 0x53, 0x80, 0x67, 0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
            &[0xec, 0x82, 0, 0],
            &[0x15, 0x49, 0xa9, 0x66, 0x8e, 0x2a, 0xd7, 0xb1, 0x83, 0x0f, 0x42, 0x40],
            &[0x44, 0x89, 0x84],
            &90_500f32.to_be_bytes(),
        ];
        assert_eq!(length("film.mkv", &mkv.concat()), Some(90.5));

        let mut avi = b"RIFF\0\0\0\0AVI LIST\0\0\0\0hdrlavih\x38\0\0\0".to_vec();
        avi.extend(40_000u32.to_le_bytes());
        avi.extend([0; 12]);
        avi.extend(1500u32.to_le_bytes());
        avi.extend([0; 40]);
        assert_eq!(length("old.avi", &avi), Some(60.0));

        assert_eq!(length("text.mp4", b"this is no video, whatever its name says"), None);
        assert_eq!(length("empty.mkv", b""), None);
        assert_eq!(length("cut.mp4", &moov[..30]), None);
        assert_eq!(length_of(&dir.path().join("missing.mp4")), None);
    }
}
