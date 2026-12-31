//! One remote file, open for playing.
//!
//! A session knows which blocks of the file are here, where its readers are
//! and what the user is about to look at. Whenever one of those changes it
//! [pumps](Inner::pump): stops requests nobody needs any more and starts the
//! ones [`plan`](crate::plan) finds most pressing. There is no scheduler task
//! to wake up: a seek has its requests on the way before the call returns.

mod whole;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ops::Range,
    pin::pin,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use bytes::Bytes;
use futures_util::{StreamExt, stream::BoxStream};
use tokio::{
    runtime::Handle,
    sync::{Notify, watch},
    task::AbortHandle,
};

use crate::{
    Error, Result,
    bits::Bits,
    descriptor::{Appetite, Steady},
    disk::{Disk, FileKey, Hold},
    line::{Line, SPEED_OVER},
    plan::{self, BLOCK, Link, Need, Stock, Window},
    source::{FileInfo, Opened, RemoteFile},
};

/// Blocks in a part, the unit kept on disk: 1 MiB.
const PART: u32 = 8;
/// What the first request asks for. It also tells the file's size.
const FIRST: u64 = PART as u64 * BLOCK;
/// The consumption assumed until the bitrate is known: a good 1080p stream.
const USUAL_DEMAND: f64 = 1.25e6;
/// How long the place a player left stays wanted.
const LEFT_FOR: Duration = Duration::from_secs(2);
/// How long a place the user aims at stays wanted.
const AIM_FOR: Duration = Duration::from_secs(4);
/// How long a player may take to notice that it is sent elsewhere, and how
/// long once it got what it waited for.
const LEAVING_FOR: Duration = Duration::from_millis(1500);
const NOTICES: Duration = Duration::from_millis(300);
/// How long a player plays on without reading, unless it has the film from
/// elsewhere.
const IDLE: Duration = Duration::from_secs(10);
/// How long it may be on its way: one that opens a file reads the beginning
/// first.
const BOUND_FOR: Duration = Duration::from_secs(10);
/// How many seconds a player that is sent somewhere can be left alone with waiting for
/// what it needs there.
const MOMENT: f64 = 1.0;
/// The seconds of film right in front of a player that come before the rest,
/// until it is known how much it takes in at a time.
const SOON: f64 = 3.0;
/// Blocks after a goal that a player may ask for before it is reached, only to
/// be ahead: 4 MiB.
const GOAL_NEAR: u32 = 32;
/// Who looked at something, and has not read on for so long, is through with it.
const THROUGH: Duration = Duration::from_millis(150);
/// The time after which what a reader took counts for half as much.
const TAKEN_OVER: Duration = Duration::from_secs(2);
/// How many round trips a request has to go on for, at the least, before
/// others take over some of it.
const WORTH_A_CUT: f64 = 8.0;
const TICK: Duration = Duration::from_millis(500);

/// How much to use of the network and of the machine.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Requests to the server at once.
    pub connections: usize,
    /// Memory for blocks, in bytes.
    pub memory: u64,
    /// How much playing time to have in hand.
    pub ahead: Duration,
    /// Bounds of the read-ahead, in bytes, whatever the bitrate.
    pub ahead_bytes: Range<u64>,
    /// How long to go on trying while nothing at all gets through. As long as
    /// a player has something to play, it goes on longer.
    pub patience: Duration,
    /// Whether what comes is kept on the disk, for the next time.
    pub kept: bool,
    /// Whether a player that can only get a film [from its beginning on](Opening::Sequential) is
    /// always told how many bytes that has. Windows' looks at the end first then, and does not
    /// begin until all has come. Otherwise it is told where it cannot do without.
    pub tells_size: bool,
}

const MIB: u64 = 1024 * 1024;

impl Default for Config {
    fn default() -> Self {
        Config {
            connections: 4,
            memory: 96 * MIB,
            ahead: Duration::from_secs(90),
            ahead_bytes: 16 * MIB..256 * MIB,
            patience: Duration::from_secs(60),
            kept: true,
            tells_size: true,
        }
    }
}

impl Config {
    /// For a picture out of a file that nobody plays: it leaves nothing behind,
    /// and does not wait for long.
    pub fn for_a_look() -> Self {
        Config {
            connections: 2,
            memory: 24 * MIB,
            patience: Duration::from_secs(10),
            kept: false,
            ..Config::default()
        }
    }
}

/// What came of opening a file.
pub enum Opening {
    /// It can be read in any order: seeking, caching and read-ahead work.
    Seekable(Session),
    /// It has to be taken as it comes. The server does not say how long it is, as for a
    /// live stream, or gives it from its beginning only and there is no room for it here.
    Sequential(FileInfo),
}

/// A remote file open for playing. Clones are the same session. The number tells who
/// has it open, see [`Session::again`].
#[derive(Clone)]
pub struct Session(Arc<Inner>, u64);

struct Inner {
    file: Arc<dyn RemoteFile>,
    info: FileInfo,
    size: u64,
    disk: Option<(Arc<Disk>, FileKey)>,
    /// The server gives it from its beginning only: see [`whole`].
    in_order: bool,
    config: Config,
    runtime: Handle,
    state: Mutex<State>,
    /// Told whenever something a reader may wait for has changed.
    changed: Notify,
    /// Whether the player had better pause, see [`Session::hold`].
    held: watch::Sender<bool>,
    /// See [`Session::asks`].
    steady: Mutex<Option<Arc<dyn Steady>>>,
}

struct State {
    /// What is in memory.
    blocks: HashMap<u32, Block>,
    /// Blocks that are complete, in memory or on disk.
    have: Bits,
    /// Blocks a request is bringing.
    busy: Bits,
    /// Parts that are on disk, and those on their way there or back.
    stored: Bits,
    storing: HashSet<u32>,
    loading: HashSet<u32>,
    /// The disk took nothing the last time: what memory lets go of is gone.
    unkept: bool,
    /// Nothing of the file may go from the disk while this is there.
    hold: Option<Hold>,
    /// Of a file that comes in order: how many new bytes the request under way has
    /// brought, and how many before it brought hardly any, one after the other.
    fresh: u64,
    vain: u32,
    /// Why the rest of it never comes. What is here can be played.
    over: Option<Error>,
    readers: BTreeMap<u64, Cursor>,
    left: Vec<(u64, Instant)>,
    aim: Option<Aim>,
    /// How many connections work for that, if there is something to do.
    aimed: usize,
    /// Where the player was last sent, and until when it may be on its way
    /// there. `None` once it reads there.
    heading: Option<Range<u64>>,
    bound: Option<Instant>,
    /// Where it goes on there, see [`Goal::place`].
    place: Option<u64>,
    /// Where it plays by its own account. What it reads may tell less: the
    /// system keeps some of the file, and does not ask for that again.
    at: Option<u64>,
    /// Only the player knows where exactly that is, and has not read there yet.
    unsure: bool,
    /// What has to be here before the player goes on, and when the last such
    /// goal was reached.
    goal: Option<Goal>,
    reached: Option<Instant>,
    /// It ran dry before that, and was not sent anywhere.
    dry: bool,
    /// Since when it is wanted, and how long that takes.
    since: Instant,
    wait: Wait,
    /// Where the player goes is being looked for.
    finding: bool,
    /// Since when the player had better pause, for any of that.
    held: Option<Instant>,
    /// Who has it open. There may be somebody who takes over from another one.
    open: BTreeSet<u64>,
    /// Those of them nobody watches any more: their players get nothing, nor does
    /// what looks for something on their behalf.
    let_go: HashSet<u64>,
    jobs: Vec<Job>,
    next_id: u64,
    /// Requests allowed at once, at best. A server that refuses some gets
    /// fewer, see [`Link::connections`].
    most_connections: usize,
    /// Told once it plays.
    pace: Option<Pace>,
    line: Line,
    trouble: Option<Trouble>,
    closed: Option<Error>,
}

/// How long the player waits for what it needs where it was sent.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Wait {
    /// It goes there at once, and the rest comes in a moment.
    Short,
    /// It is on its way there, and had better pause until all of it is here.
    Long,
    /// It had better stay where it is until the rest comes in a moment.
    Far,
}

/// Where the player goes next.
struct Aim {
    range: Range<u64>,
    until: Instant,
    /// The user holds the seek bar there, and may still let go elsewhere. If not,
    /// the player was sent there.
    held: bool,
}

enum Block {
    /// The start of the block, as far as it came.
    Partial(Vec<u8>),
    Full(Bytes),
}

/// Where a reader is.
struct Cursor {
    /// Who of those that have the file open.
    of: u64,
    pos: u64,
    /// Where it stops, if it does not hang up before.
    end: u64,
    /// Where it began to read on from.
    begun: u64,
    /// All up to its end is wanted now, whatever it took by now.
    whole: bool,
    role: Role,
    /// Since when it stands still.
    waiting: Option<Instant>,
    /// It is sent elsewhere, and will have noticed by then: when it still
    /// reads here, it stayed.
    leaving: Option<Instant>,
    /// Bytes it took of late, up to that moment.
    taken: (f64, Instant),
}

impl Cursor {
    fn plays(&self) -> bool {
        self.role == Role::Player && self.leaving.is_none()
    }

    /// How many blocks to have in hand for one who looks. Most are after little,
    /// as the picture of a keyframe: the more it read, the more it gets.
    fn soon(&self) -> u32 {
        match block_of(self.pos) - block_of(self.begun) {
            0 => 2,
            read => read.min(4),
        }
    }

    /// Bytes it took of late. What was a while ago counts for less.
    fn taken(&self, now: Instant) -> f64 {
        let (bytes, then) = self.taken;
        bytes * 0.5f64.powf((now - then).as_secs_f64() / TAKEN_OVER.as_secs_f64())
    }
}

/// How a player uses the file up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    /// Bytes a second of film.
    pub bitrate: f64,
    /// The playback speed.
    pub rate: f64,
    /// How much of it the player takes in at a time.
    pub appetite: Appetite,
}

impl Pace {
    /// That of a film like most.
    pub fn new(bitrate: f64, rate: f64) -> Self {
        Pace { bitrate, rate, appetite: Appetite::default() }
    }

    /// Bytes a second.
    pub(crate) fn demand(&self) -> f64 {
        // Up to 4K at three times the speed, and never next to nothing.
        (self.bitrate * self.rate).clamp(64e3, 100e6)
    }
}

/// What a player needs before it goes on. Nothing else is fetched until all
/// of it is here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goal {
    /// In the order it needs them.
    pub ranges: Vec<Range<u64>>,
    /// Where it goes on. What is before that, from the keyframe on, it takes in
    /// all at once.
    pub place: u64,
    /// It had better pause until then, see [`Session::held`]: it would not
    /// wait for it by itself.
    pub pause: bool,
}

impl Goal {
    /// Whether it is less than another one, or a good deal more. What a line
    /// shows of itself goes up and down, and what is needed on it with that:
    /// nobody is to wait longer for this alone.
    pub(crate) fn matters(&self, other: &Goal) -> bool {
        let len = |goal: &Goal| goal.ranges.last().map_or(0, |range| range.end - range.start);
        let (new, old) = (len(self), len(other));
        new < old || new > old + old / 4
    }
}

/// Who reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A player, who will go on from here.
    Player,
    /// Kadro itself, after the container's index. No player can begin without
    /// that either, so it comes before everything else.
    Index,
    /// Kadro itself, after something small, as a picture.
    Lookup,
    /// The same, for the seek bar: a picture near the moment will do.
    Glimpse,
}

impl Role {
    /// Whether it is after something small, next to the player.
    pub(crate) fn looks(self) -> bool {
        matches!(self, Role::Lookup | Role::Glimpse)
    }
}

/// A request under way.
struct Job {
    id: u64,
    /// The next byte it brings.
    next: u64,
    /// Where it stops: the end of a block, or of the file.
    end: u64,
    asked: Instant,
    /// When the first bytes came, and how many since.
    first: Option<Instant>,
    got: u64,
    /// When it last gave a sign of life.
    alive: Instant,
    abort: AbortHandle,
}

impl Job {
    /// Bytes a second. Right after the first of them that says nothing.
    fn speed(&self, now: Instant) -> Option<f64> {
        let took = now - self.first?;
        (took > Duration::from_millis(100)).then_some(self.got as f64 / took.as_secs_f64())
    }

    fn works_on(&self, window: &Window) -> bool {
        window.blocks.start < blocks_to(self.end) && block_of(self.next) < window.blocks.end
    }
}

/// The server does not answer as it should.
#[derive(Clone, Debug)]
struct Trouble {
    error: Error,
    /// How often it was tried in vain, and when that showed the last time.
    attempts: u32,
    last: Instant,
    since: Instant,
    /// When to try again.
    until: Instant,
}

/// How a session is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// The parts of the file that are here, in order.
    pub buffered: Vec<Range<u64>>,
    /// Bytes a second coming in.
    pub speed: f64,
    /// Bytes a second the connection has room for, once it was put to the
    /// test.
    pub capacity: Option<f64>,
    /// A player has been standing still.
    pub waiting: bool,
    /// How long it is until it goes on, when the file [comes in
    /// order](Session::comes_in_order).
    pub wait: Option<Duration>,
    /// The connection is broken and being mended: why, and for how many
    /// attempts.
    pub trouble: Option<(Error, u32)>,
    /// The stream failed for good.
    pub failed: Option<Error>,
}

impl Session {
    /// Opens `file`. The request that finds out about it also brings its
    /// beginning, so nothing is asked twice.
    pub async fn open(file: Arc<dyn RemoteFile>, disk: Option<Arc<Disk>>, config: Config) -> Result<Opening> {
        let asked = Instant::now();
        let opened = file.open(0..FIRST).await?;
        // It had a connection to make as well.
        let delay = asked.elapsed() / 2;
        let info = opened.info.clone();
        let in_order = !info.ranges;
        let Some(size) = info.size.filter(|size| !in_order || *size < whole::ENDLESS) else {
            return Ok(Opening::Sequential(info));
        };
        if size == 0 {
            return Err(Error::Protocol("the file is empty".into()));
        }
        if opened.start != 0 {
            return Err(Error::Protocol("the answer starts elsewhere".into()));
        }

        let count = u32::try_from(size.div_ceil(BLOCK))
            .map_err(|_| Error::Protocol(format!("a size of {size} bytes")))?;
        let mut have = Bits::new(count);
        let mut stored = Bits::new(count.div_ceil(PART));
        let mut disk = disk.map(|disk| {
            let key = FileKey::new(&file.key(), size, info.tag.as_deref());
            (disk, key)
        });
        let mut hold = None;
        if in_order {
            hold = disk.as_ref().and_then(|(disk, key)| disk.hold(*key, size));
            // Without the disk, all of it has to be in memory.
            disk = disk.filter(|_| hold.is_some());
            if disk.is_none() && size > config.memory {
                return Ok(Opening::Sequential(info));
            }
        }
        if let Some((disk, key)) = &disk {
            for part in disk.parts(*key) {
                if part < stored.len() {
                    stored.insert(part);
                    have.insert_range(part * PART..(part + 1) * PART);
                }
            }
        }
        let connections = if in_order { 1 } else { config.connections.max(1) };
        // Nothing is asked for in between when it comes in order.
        let delay = if in_order { Duration::ZERO } else { delay };
        let state = State {
            blocks: HashMap::new(),
            busy: Bits::new(count),
            have,
            stored,
            storing: HashSet::new(),
            loading: HashSet::new(),
            unkept: false,
            hold,
            fresh: 0,
            vain: 0,
            over: None,
            readers: BTreeMap::new(),
            left: Vec::new(),
            // Every player begins there.
            aim: Some(Aim { range: 0..FIRST.min(size), until: asked + AIM_FOR, held: false }),
            aimed: 1,
            heading: None,
            bound: None,
            place: None,
            at: None,
            unsure: false,
            goal: None,
            reached: None,
            dry: false,
            since: asked,
            wait: Wait::Short,
            finding: false,
            held: None,
            open: BTreeSet::from([0]),
            let_go: HashSet::new(),
            jobs: Vec::new(),
            next_id: 0,
            most_connections: connections,
            pace: None,
            line: Line::new(Link { delay, connections, ..Link::default() }),
            trouble: None,
            closed: None,
        };
        let inner = Arc::new(Inner {
            file,
            info,
            size,
            disk,
            in_order,
            config,
            runtime: Handle::current(),
            state: Mutex::new(state),
            changed: Notify::new(),
            held: watch::Sender::new(false),
            steady: Mutex::default(),
        });
        {
            let mut state = inner.lock();
            let body = opened.body;
            if in_order {
                inner.begin_whole(&mut state, body);
            } else if !state.have.contains(0) {
                let end = FIRST.min(size);
                state.busy.insert_range(0..blocks_to(end));
                inner.spawn(&mut state, 0..end, move |inner, id| async move { inner.drain(id, body).await });
            }
        }
        // Notices what no event tells: a request gone quiet, a wait over.
        let weak = Arc::downgrade(&inner);
        inner.runtime.spawn(async move {
            loop {
                tokio::time::sleep(TICK).await;
                let Some(inner) = weak.upgrade() else { break };
                let mut state = inner.lock();
                if state.closed.is_some() {
                    break;
                }
                state.line.measure(Instant::now());
                inner.judge(&mut state);
                inner.pump(&mut state);
            }
        });
        Ok(Opening::Seekable(Session(inner, 0)))
    }

    /// The same for somebody else who opens the file: what comes, comes for both.
    /// Everybody [closes](Self::close) their own. `None` when it is over.
    pub fn again(&self) -> Option<Session> {
        let mut state = self.0.lock();
        if state.closed.is_some() || state.over.is_some() {
            return None;
        }
        let number = state.id();
        state.open.insert(number);
        Some(Session(self.0.clone(), number))
    }

    /// Whether this is what a file is opened for. By its address alone: nothing else is
    /// known of that before it is asked for.
    pub(crate) fn is_for(&self, file: &dyn RemoteFile, config: &Config) -> bool {
        let address = file.address();
        address.is_some() && address == self.0.file.address() && *config == self.0.config
    }

    pub fn info(&self) -> &FileInfo {
        &self.0.info
    }

    pub fn size(&self) -> u64 {
        self.0.size
    }

    /// Whether the server gives the file from its beginning only: then what is further
    /// on [takes a while](Self::takes), and cannot be asked for before the rest.
    pub fn comes_in_order(&self) -> bool {
        self.0.in_order
    }

    /// Reads the bytes in `range` (cut at the file's end), in order.
    pub fn read(&self, range: Range<u64>, role: Role) -> Reader {
        self.reader(range, role, false)
    }

    /// The same for one that needs all of them, and as soon as can be.
    pub(crate) fn read_whole(&self, range: Range<u64>, role: Role) -> Reader {
        self.reader(range, role, true)
    }

    fn reader(&self, range: Range<u64>, role: Role, whole: bool) -> Reader {
        let end = range.end.min(self.0.size);
        let pos = range.start.min(end);
        let mut state = self.0.lock();
        log::trace!("a reader at {pos}, {role:?}");
        let id = state.id();
        let cursor = Cursor {
            of: self.1,
            pos,
            end,
            begun: pos,
            whole,
            role,
            waiting: (pos < end && !state.has(pos)).then(Instant::now),
            leaving: None,
            taken: (0.0, Instant::now()),
        };
        state.readers.insert(id, cursor);
        self.0.pump(&mut state);
        drop(state);
        Reader { inner: self.0.clone(), id, pos, end }
    }

    /// Reads all of `range` at once.
    pub async fn read_all(&self, range: Range<u64>, role: Role) -> Result<Vec<u8>> {
        let mut reader = self.read_whole(range, role);
        let mut data = Vec::with_capacity((reader.end - reader.pos) as usize);
        while let Some(bytes) = reader.next().await? {
            data.extend_from_slice(&bytes);
        }
        Ok(data)
    }

    /// What is here of `range`, up to its end or to the first byte that is
    /// not. Nothing is fetched for it, and nothing kept longer.
    pub async fn at_hand(&self, range: Range<u64>) -> Vec<u8> {
        enum Piece {
            Here(Bytes),
            /// Bytes of a part on the disk.
            Stored(u32, Range<u64>),
        }
        let mut pieces = Vec::new();
        {
            let state = self.0.lock();
            let end = range.end.min(self.0.size);
            let mut pos = range.start;
            while pos < end {
                let block = block_of(pos);
                let next = start_of(block + 1).min(end);
                let inside = |from: u64| (pos - from) as usize..(next - from) as usize;
                match state.blocks.get(&block) {
                    Some(Block::Full(data)) => {
                        pieces.push(Piece::Here(data.slice(inside(start_of(block)))));
                    }
                    Some(Block::Partial(data)) => {
                        let wanted = inside(start_of(block));
                        let here = data.get(wanted.start..wanted.end.min(data.len()));
                        pieces.extend(here.map(|data| Piece::Here(Bytes::copy_from_slice(data))));
                        break;
                    }
                    None if state.have.contains(block) => {
                        let part = block / PART;
                        let start = start_of(part * PART);
                        pieces.push(Piece::Stored(part, pos - start..next - start));
                    }
                    None => break,
                }
                pos = next;
            }
        }
        let mut data = Vec::new();
        for piece in pieces {
            match (piece, &self.0.disk) {
                (Piece::Here(bytes), _) => data.extend_from_slice(&bytes),
                (Piece::Stored(part, range), Some((disk, key))) => {
                    let (disk, key) = (disk.clone(), *key);
                    let read = move || disk.read_some(key, part, range);
                    match self.0.runtime.spawn_blocking(read).await {
                        Ok(Ok(bytes)) => data.extend_from_slice(&bytes),
                        // The system may have cleaned up.
                        _ => break,
                    }
                }
                _ => break,
            }
        }
        data
    }

    /// Says how fast the player uses the file up.
    pub fn set_pace(&self, pace: Pace) {
        let demand = pace.bitrate * pace.rate;
        if !demand.is_finite() || demand <= 0.0 {
            return;
        }
        let mut state = self.0.lock();
        state.pace = Some(pace);
        self.0.pump(&mut state);
    }

    /// The player is at `pos`, whether it reads there or not.
    pub fn is_at(&self, pos: u64) {
        let mut state = self.0.lock();
        if state.at.replace(pos) != Some(pos) {
            self.0.pump(&mut state);
        }
    }

    /// How fast the player uses the file up, once it was told.
    pub fn pace(&self) -> Option<Pace> {
        self.0.lock().pace
    }

    /// Starts to fetch what the player will need when the user lets the seek
    /// bar go, while they still hold it. `None` when they changed their mind.
    pub fn aim(&self, range: Option<Range<u64>>) {
        let mut state = self.0.lock();
        state.aim = range.filter(|range| range.start < self.0.size).map(|range| Aim {
            range,
            until: Instant::now() + AIM_FOR,
            held: true,
        });
        self.0.pump(&mut state);
    }

    /// The player is sent to what is in `range`: that comes first, and `goal`
    /// before the rest. Without one, `range` is only about right, see
    /// [`Reader::begins`]. Where it is now it gets what the read under way
    /// takes, no more.
    pub fn go(&self, range: Range<u64>, goal: Option<Goal>) {
        if range.start >= self.0.size {
            return;
        }
        let now = Instant::now();
        let mut state = self.0.lock();
        state.depart(now, |pos| holds(&range, pos));
        state.left.clear();
        state.heading = Some(range.clone());
        state.bound = goal.is_some().then(|| now + BOUND_FOR);
        state.place = goal.as_ref().map(|goal| goal.place);
        state.at = goal.is_some().then_some(range.start);
        state.aim = Some(Aim { range, until: now + AIM_FOR, held: false });
        state.unsure = goal.is_none();
        // Whatever it needed before, it was at the place it leaves.
        state.goal = goal;
        state.dry = false;
        state.since = now;
        let far = state.finding || self.0.away(&state) > MOMENT;
        state.wait = if far { Wait::Far } else { Wait::Short };
        self.0.judge(&mut state);
        self.0.pump(&mut state);
    }

    /// What the player still waits for has turned out to be `goal`. Does
    /// nothing when it has what it needed.
    pub fn revise(&self, goal: Goal) {
        let mut state = self.0.lock();
        if state.goal.as_ref().is_some_and(|awaited| *awaited != goal) {
            state.place = Some(goal.place);
            state.goal = Some(goal);
            self.0.judge(&mut state);
            self.0.pump(&mut state);
        }
    }

    /// Where exactly the player was sent is being looked for, or no longer. What it needs
    /// there is known only then: until that is so, it had better pause as well.
    pub fn finds(&self, finding: bool) {
        let mut state = self.0.lock();
        state.finding = finding;
        if finding {
            state.wait = Wait::Far;
        }
        self.0.judge(&mut state);
        self.0.changed.notify_waiters();
    }

    /// Whether the player had better pause, as it changes. It is for players
    /// that would play on in fits and starts.
    pub fn held(&self) -> watch::Receiver<bool> {
        self.0.held.subscribe()
    }

    /// Whether that is because it runs dry where it is, and not for what it needs where it
    /// was sent.
    pub fn is_dry(&self) -> bool {
        self.0.lock().dry
    }

    /// Its player says by itself when it runs dry.
    pub fn asks(&self, player: Arc<dyn Steady>) {
        *self.0.steady.lock().unwrap_or_else(|e| e.into_inner()) = Some(player);
    }

    pub(crate) fn steady(&self) -> Option<Arc<dyn Steady>> {
        self.0.steady.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Whether what the player needs where it is sent takes more than a moment to come.
    /// Android's answers nobody while it waits for that by itself: it had better go there
    /// only once the place [`nears`](Self::nears).
    pub fn is_far(&self) -> bool {
        self.0.lock().wait == Wait::Far
    }

    /// Waits until what is missing there comes in a moment.
    pub async fn nears(&self) {
        self.until(|state| state.wait != Wait::Far).await;
    }

    /// Waits until the player has all it needs to go on.
    pub async fn arrives(&self) {
        self.until(|state| !state.awaits()).await;
    }

    /// The part of who looks around in the file for its player. Where nothing can be asked
    /// for before the rest, it is the player who waits.
    pub(crate) fn guide(&self) -> Role {
        if self.comes_in_order() { Role::Player } else { Role::Index }
    }

    /// The player is about to end. What it still waits for would only hold it
    /// up, so its reads fail from now on. Looks go on.
    pub fn let_go(&self) {
        self.0.lock().let_go.insert(self.1);
        self.0.changed.notify_waiters();
    }

    /// Bytes a second the connection has room for, as far as it has shown.
    /// `None` while that is not known.
    pub fn room(&self) -> Option<f64> {
        self.0.lock().line.room()
    }

    /// The same, once as many requests as it takes were seen being answered
    /// together: what those bring.
    pub fn promise(&self) -> Option<f64> {
        self.0.lock().line.promise()
    }

    /// Waits until [`room`](Self::room) is known, or the session is closed.
    pub async fn known(&self) {
        self.until(|state| state.closed.is_some() || state.line.room().is_some()).await;
    }

    /// Waits until something is `so`, or whoever has the file open closes it.
    async fn until(&self, so: impl Fn(&State) -> bool) {
        let is_over = || {
            let state = self.0.lock();
            state.closed == Some(Error::Closed) || !state.open.contains(&self.1) || so(&state)
        };
        loop {
            let mut changed = pin!(self.0.changed.notified());
            changed.as_mut().enable();
            if is_over() {
                return;
            }
            changed.await;
        }
    }

    /// Whether what the player needs to go on is still on its way, or looked for.
    pub fn awaits(&self) -> bool {
        self.0.lock().awaits()
    }

    /// How long what is missing in `range` takes to come, at the speed the
    /// connection has shown. `None` while that is not known.
    pub fn takes(&self, range: Range<u64>) -> Option<Duration> {
        Some(self.takes_at(self.room()?, range))
    }

    /// The same, right after opening too: until the line was put to the test,
    /// as if it had room for one request at a time.
    pub fn may_take(&self, range: Range<u64>) -> Duration {
        let alone = self.link().alone;
        self.takes(range.clone()).unwrap_or_else(|| self.takes_at(alone, range))
    }

    fn takes_at(&self, speed: f64, range: Range<u64>) -> Duration {
        let missing = self.0.missing(&self.0.lock(), range);
        if missing == 0 {
            return Duration::ZERO;
        }
        Duration::try_from_secs_f64(missing as f64 / speed).unwrap_or(Duration::MAX)
    }

    pub fn status(&self) -> Status {
        // Such a player goes on taking in the film while it stands still.
        let steady = self.steady().is_some();
        let state = self.0.lock();
        let now = Instant::now();
        // A moment's wait is not worth a word.
        let long = |since: Instant| now - since > Duration::from_millis(200);
        Status {
            buffered: state
                .have
                .runs()
                .into_iter()
                .map(|run| start_of(run.start)..start_of(run.end).min(self.0.size))
                .collect(),
            speed: state.line.speed(now, SPEED_OVER),
            capacity: state.line.capacity(),
            waiting: steady && state.held.is_some_and(long)
                || state
                    .readers
                    .values()
                    .any(|cursor| cursor.role == Role::Player && cursor.waiting.is_some_and(long)),
            wait: self.0.wait(&state),
            trouble: state
                .trouble
                .as_ref()
                .filter(|trouble| trouble.attempts > 1)
                .map(|trouble| (trouble.error.clone(), trouble.attempts)),
            failed: state.closed.clone().filter(|error| *error != Error::Closed),
        }
    }

    /// What one connection to the server brings, and the time it takes to
    /// answer.
    pub fn link(&self) -> Link {
        self.0.lock().line.link
    }

    /// Stops everything, unless somebody else has it open. The readers of this one fail
    /// with [`Error::Closed`].
    pub fn close(&self) {
        let mut state = self.0.lock();
        state.open.remove(&self.1);
        if state.open.is_empty() {
            self.0.close(&mut state, Error::Closed);
        } else {
            self.0.changed.notify_waiters();
        }
    }
}

/// Reads a session's file from one place on.
pub struct Reader {
    inner: Arc<Inner>,
    id: u64,
    pos: u64,
    end: u64,
}

impl Reader {
    pub fn pos(&self) -> u64 {
        self.pos
    }

    /// The next bytes, as soon as there are any. `None` at the end.
    pub async fn next(&mut self) -> Result<Option<Bytes>> {
        if self.pos >= self.end {
            return Ok(None);
        }
        let inner = self.inner.clone();
        loop {
            // Listens before it looks, so that nothing slips in between.
            let mut changed = pin!(inner.changed.notified());
            changed.as_mut().enable();
            if let Some(data) = self.take()? {
                return Ok(Some(data));
            }
            changed.await;
        }
    }

    /// Goes on with another part of the file, as one who reads a file on the
    /// disk may.
    pub fn turn_to(&mut self, range: Range<u64>) {
        let inner = &self.inner;
        self.end = range.end.min(inner.size);
        let pos = range.start.min(self.end);
        let moved = block_of(pos) != block_of(self.pos);
        let goes_on = pos == self.pos;
        self.pos = pos;
        let mut state = inner.lock();
        let arrived = state.heading.as_ref().is_some_and(|heading| holds(heading, pos));
        let waits = pos < self.end && !state.has(pos);
        let cursor = state.readers.get_mut(&self.id).expect("a reader has a cursor until it is dropped");
        cursor.pos = pos;
        cursor.end = self.end;
        if !goes_on {
            cursor.begun = pos;
        }
        cursor.waiting = waits.then(Instant::now);
        let stays = arrived && cursor.leaving.take().is_some();
        if moved || stays || waits {
            inner.pump(&mut state);
            inner.load_ahead(&mut state, pos);
        }
    }

    /// Its player begins to read here. When that is where it was sent, it
    /// needs so many seconds of `film` to go on, and has to `pause` until then
    /// if it would not wait by itself.
    pub fn begins(&self, film: f64, pause: bool) {
        let mut state = self.inner.lock();
        if !state.finding && std::mem::take(&mut state.unsure) {
            self.inner.aspire(&mut state, self.id, film, pause);
        }
    }

    /// Its player runs dry, and had better pause until so many seconds of
    /// `film` are here. Not when it just got what it asked for: then it only
    /// takes in more, and has not begun to use that up.
    pub fn hold(&self, film: f64) {
        let mut state = self.inner.lock();
        let lasts = |pace: Pace| pace.appetite.lasts() / pace.rate.max(1.0);
        let lasts = state.pace.map_or(0.0, lasts);
        if state.reached.is_none_or(|reached| reached.elapsed().as_secs_f64() > lasts) {
            state.dry = state.goal.is_none() && !state.finding;
            self.inner.aspire(&mut state, self.id, film, true);
        }
    }

    /// See [`Session::link`].
    pub fn link(&self) -> Link {
        self.inner.lock().line.link
    }

    /// Bytes a second that came in the last one, for anybody.
    pub fn speed(&self) -> f64 {
        self.inner.lock().line.speed(Instant::now(), Duration::from_secs(1))
    }

    /// How many seconds of film there are from a place on to where it reads.
    pub fn lasts(&self, since: u64) -> f64 {
        let state = self.inner.lock();
        let share = state.readers.get(&self.id).map_or(1.0, |cursor| state.share(cursor, Instant::now()));
        let bytes = self.pos.saturating_sub(since) as f64;
        state.pace.map_or(0.0, |pace| bytes / (pace.bitrate * share))
    }

    /// Whether its player is sent elsewhere.
    pub fn is_leaving(&self) -> bool {
        let state = self.inner.lock();
        state.readers.get(&self.id).is_some_and(|cursor| cursor.leaving.is_some())
    }

    /// Whether its player does not play on here: it leaves, or reads this on its
    /// way to where it was sent.
    pub fn is_passed(&self) -> bool {
        let state = self.inner.lock();
        state.readers.get(&self.id).is_some_and(|cursor| {
            let arrives = || holds(&self.inner.arrival(&state), cursor.pos);
            cursor.leaving.is_some() || state.bound.is_some() && !arrives()
        })
    }

    fn take(&mut self) -> Result<Option<Bytes>> {
        let inner = &self.inner;
        let mut state = inner.lock();
        state.refuses(self.id, inner.config.patience)?;
        inner.puts_off(&state, self.id)?;
        let block = block_of(self.pos);
        let offset = (self.pos - start_of(block)) as usize;
        let most = (self.end - self.pos).min(BLOCK) as usize;
        let data = match state.blocks.get(&block) {
            Some(Block::Full(data)) => Some(data.slice(offset..data.len().min(offset + most))),
            Some(Block::Partial(data)) if data.len() > offset => {
                let end = data.len().min(offset + most);
                Some(Bytes::copy_from_slice(&data[offset..end]))
            }
            _ => None,
        };
        // It comes from the disk, not from the network.
        let stored = data.is_none() && state.have.contains(block);
        if stored {
            inner.load(&mut state, block / PART);
        } else if data.is_none()
            && let Some(error) = state.over.clone()
        {
            if state.readers.get(&self.id).is_some_and(|cursor| cursor.role == Role::Player) {
                inner.close(&mut state, error.clone());
            }
            return Err(error);
        }
        let cursor = state.readers.get_mut(&self.id).expect("a reader has a cursor until it is dropped");
        let Some(data) = data else {
            let first = cursor.waiting.is_none() && !stored;
            if first {
                cursor.waiting = Some(Instant::now());
                inner.pump(&mut state);
            }
            return Ok(None);
        };
        self.pos += data.len() as u64;
        cursor.pos = self.pos;
        let now = Instant::now();
        cursor.taken = (cursor.taken(now) + data.len() as f64, now);
        let waited = cursor.waiting.take().is_some();
        let stays = match (&mut cursor.leaving, waited) {
            (Some(until), true) => {
                *until = (*until).max(now + NOTICES);
                false
            }
            (leaving, _) => leaving.take_if(|until| now >= *until).is_some(),
        };
        // Its windows move on by whole blocks.
        if waited || stays || block_of(self.pos) != block {
            inner.pump(&mut state);
            inner.load_ahead(&mut state, self.pos);
        }
        Ok(Some(data))
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let mut state = self.inner.lock();
        let cursor = state.readers.remove(&self.id);
        if let Some(cursor) = cursor
            && cursor.role == Role::Player
            && cursor.leaving.is_none()
            && self.pos < self.inner.size
        {
            state.left.push((self.pos, Instant::now() + LEFT_FOR));
        }
        self.inner.pump(&mut state);
    }
}

impl State {
    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// The player leaves every place but those where it `stays`.
    fn depart(&mut self, now: Instant, stays: impl Fn(u64) -> bool) {
        for cursor in self.readers.values_mut() {
            if cursor.role == Role::Player && !stays(cursor.pos) {
                cursor.leaving = Some(now + LEAVING_FOR);
                cursor.taken = (0.0, now);
            }
        }
    }

    /// Whether a reader can begin at `pos`. The first bytes of a block are
    /// not enough: it would wait right after them.
    fn has(&self, pos: u64) -> bool {
        self.have.contains(block_of(pos))
    }

    /// Whether nothing has come through for longer than `patience`, and a
    /// reader in `role` stands still for want of it.
    fn is_cut_off(&self, role: Role, patience: Duration) -> bool {
        let Some(trouble) = &self.trouble else {
            return false;
        };
        let stands = |cursor: &Cursor| {
            let since = cursor.waiting.filter(|_| cursor.role == role);
            since.is_some_and(|since| since.elapsed() > patience / 4)
        };
        // One that was told to pause does so without reading.
        let paused = role == Role::Player && self.goal.is_some();
        trouble.since.elapsed() > patience && (paused || self.readers.values().any(stands))
    }

    /// Fails when a reader gets nothing any more.
    fn refuses(&self, reader: u64, patience: Duration) -> Result<()> {
        if let Some(error) = &self.closed {
            return Err(error.clone());
        }
        let Some(Cursor { of, role, .. }) = self.readers.get(&reader) else {
            return Ok(());
        };
        if !self.open.contains(of) || self.let_go.contains(of) && !role.looks() {
            return Err(Error::Closed);
        }
        match (*role, &self.trouble) {
            (Role::Player, _) => Ok(()),
            // A picture is not worth waiting for as long as the film.
            (role, Some(trouble)) if self.is_cut_off(role, patience) => Err(trouble.error.clone()),
            _ => Ok(()),
        }
    }

    /// How much of the film comes from where this player is: all of it, unless
    /// picture and sound are stored far apart.
    fn share(&self, cursor: &Cursor, now: Instant) -> f64 {
        // Until they took something, one is as good as the other.
        let taken = |cursor: &Cursor| cursor.taken(now) + 1.0;
        let players = self.readers.values().filter(|cursor| cursor.plays());
        (taken(cursor) / players.map(taken).sum::<f64>()).min(1.0)
    }

    /// Where a player that reads at `pos` begins to use up what it takes in:
    /// further on, as long as it is on its way to where it was sent.
    fn uses_from(&self, pos: u64) -> u64 {
        let start = self.heading.as_ref().map_or(0, |heading| heading.start);
        let place = self.place.filter(|place| (start..*place).contains(&pos));
        place.unwrap_or(pos)
    }

    /// The disk does not have a part any more.
    fn lose(&mut self, part: u32) {
        self.stored.remove(part);
        for block in part * PART..((part + 1) * PART).min(self.have.len()) {
            if !matches!(self.blocks.get(&block), Some(Block::Full(_))) {
                self.have.remove(block);
            }
        }
    }

    /// What to fetch next.
    fn next(&self, windows: &[Window]) -> Option<Window> {
        let coming: Vec<_> = self.jobs.iter().map(|job| job.next..job.end).collect();
        let stock = Stock { have: &self.have, busy: &self.busy, coming: &coming };
        plan::next(windows, &stock, &self.line.link)
    }

    /// Bytes a second the player uses up.
    fn demand(&self) -> f64 {
        self.pace.map_or(USUAL_DEMAND, |pace| pace.demand())
    }

    /// Bytes a second to count on. As long as nothing is known, the line may have
    /// room for one request.
    fn speed(&self) -> f64 {
        self.line.room().unwrap_or(self.line.link.alone)
    }

    /// Whether the player still waits for something it needs to go on.
    fn awaits(&self) -> bool {
        self.finding || self.goal.is_some()
    }

    /// Has a request end at `end`, and leaves the blocks after it to others.
    fn cut(&mut self, index: usize, end: u64) {
        let job = &mut self.jobs[index];
        let before = std::mem::replace(&mut job.end, end);
        self.busy.remove_range(block_of(end)..blocks_to(before));
    }

    /// Ends a request and gives back the blocks it had not brought.
    fn stop(&mut self, index: usize) {
        let job = self.jobs.swap_remove(index);
        job.abort.abort();
        self.busy.remove_range(block_of(job.next)..blocks_to(job.end));
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The bytes of a block: all are full but the file's last.
    fn block_len(&self, block: u32) -> usize {
        (self.size - start_of(block)).min(BLOCK) as usize
    }

    // --- What is wanted ---------------------------------------------------

    fn windows(&self, state: &mut State, now: Instant) -> Vec<Window> {
        state.left.retain(|(_, until)| now < *until);
        state.aim.take_if(|aim| now >= aim.until);
        if let Some(until) = state.bound {
            let arrival = self.arrival(state);
            let there = |pos: u64| holds(&arrival, pos);
            if state.readers.values().any(|cursor| cursor.plays() && there(cursor.pos)) {
                // Wherever else it read on its way, it does not go on there.
                state.depart(now, there);
                state.bound = None;
            } else if now >= until {
                state.bound = None;
            }
        }

        let demand = state.demand();
        let seconds = |seconds: f64| (demand * seconds / BLOCK as f64).ceil() as u32;
        let soon = state.pace.map_or(SOON, |pace| pace.appetite.soon());
        // All windows together fit into what can be kept. Otherwise the ends
        // of them would be fetched and let go of, again and again.
        let memory = (self.config.memory / BLOCK) as u32;
        let ahead = self.read_ahead(state) as f64 / BLOCK as f64;
        let mut windows = Vec::new();
        let mut want = |need, pos: u64, blocks: u32| {
            if pos < self.size {
                let start = block_of(pos);
                windows.push(Window { need, blocks: start..start.saturating_add(blocks) });
            }
        };
        // Who got a part of a block waits for the rest in a moment. The request
        // that brings it is not to end in between.
        let waits = |cursor: &Cursor| {
            cursor.waiting.is_some() || !cursor.pos.is_multiple_of(BLOCK) && !state.has(cursor.pos)
        };
        for cursor in state.readers.values() {
            // One that leaves notices once it got through with what it reads.
            if cursor.leaving.is_some() && waits(cursor) {
                want(Need::Waiting, cursor.pos, 1);
            }
        }
        let goals = self.goals(state);
        let awaits = self.awaits(state);
        for goal in &goals {
            if let Some(missing) = state.have.next_clear(goal.clone()) {
                want(Need::Goal, start_of(missing), goal.end - missing);
            }
        }
        // A look never comes before a player that stands still, or soon will.
        let mut starved = !goals.is_empty();
        // Where a player reads, and how much of the film comes from there.
        let mut places = Vec::new();
        let mut seen = false;
        for cursor in state.readers.values().filter(|cursor| cursor.plays()) {
            let share = state.share(cursor, now);
            let second = seconds(share);
            if waits(cursor) {
                let block = block_of(cursor.pos);
                let near = |goal: &Range<u32>| (goal.start..goal.end + GOAL_NEAR).contains(&block);
                if goals.is_empty() {
                    let blocks = if state.bound.is_some() { 4 } else { second.clamp(4, 64) };
                    want(Need::Waiting, cursor.pos, blocks);
                } else if !goals.iter().any(near) {
                    // What it needs to go on here is the goal, no less and no
                    // more. It may need something else as well, as the sound
                    // where that is stored elsewhere.
                    want(Need::Waiting, cursor.pos, 1);
                }
            }
            if state.bound.is_some() {
                // It will not stay here.
                continue;
            }
            let behind = state.at.is_some_and(|at| cursor.pos < at);
            if behind && cursor.waiting.is_none() && now - cursor.taken.1 > IDLE {
                // It went on, though it did not have to read for that.
                continue;
            }
            seen |= !behind;
            places.push((cursor.pos, share));
            let block = block_of(cursor.pos);
            let second = block..(block + second).min(state.have.len());
            starved |= cursor.waiting.is_some() || !state.have.contains_range(second);
        }
        // As if it read there.
        places.extend(state.at.filter(|_| !seen).map(|at| (at, 1.0)));
        for (pos, share) in places {
            let from = state.uses_from(pos);
            let way = block_of(from) - block_of(pos);
            let ahead = (ahead * share).ceil() as u32;
            want(Need::Soon, pos, (way + seconds(soon * share).max(8)).min(ahead));
            want(Need::Ahead, from, ahead.saturating_sub(way));
        }
        let aim = state.aim.as_ref().map(|aim| {
            let blocks = blocks_to(aim.range.end).saturating_sub(block_of(aim.range.start));
            (aim.range.start, blocks.clamp(8, (memory / 4).max(8)))
        });
        // Who holds the seek bar looks at the picture over it. Once they let go,
        // that comes after what the player needs there.
        let held = state.aim.as_ref().is_some_and(|aim| aim.held);
        let aimed = if held && !starved { state.line.link.connections / 2 } else { 1 };
        if let Some((start, blocks)) = aim.filter(|_| !held) {
            want(Need::Aim, start, blocks);
        }
        let looks = state.readers.values().filter(|cursor| cursor.role.looks() && !awaits);
        let mut looks: Vec<_> = looks.collect();
        looks.sort_by_key(|cursor| cursor.role != Role::Glimpse);
        for cursor in looks {
            let waits = cursor.waiting.is_some() || cursor.whole;
            let need = if !waits && now - cursor.taken.1 > THROUGH {
                Need::Left
            } else if starved {
                Need::Soon
            } else if state.aim.is_some() {
                // The place the user aims at counts as much as its picture, and
                // more than one of a place they passed.
                Need::Aim
            } else if waits {
                Need::Waiting
            } else {
                Need::Soon
            };
            let all = block_of(cursor.pos)..blocks_to(cursor.end);
            if !cursor.whole {
                want(need, cursor.pos, cursor.soon());
            } else if let Some(missing) = state.have.next_clear(all.clone()) {
                want(need, start_of(missing), all.end - missing);
            }
        }
        if let Some((start, blocks)) = aim.filter(|_| held) {
            want(Need::Aim, start, blocks);
        }
        for (pos, _) in &state.left {
            want(Need::Left, *pos, seconds(4.0).max(8).min(memory / 16));
        }
        if awaits {
            // Nothing is asked for but the goal, see `ask`. What was begun for the
            // moment after it goes on, though: it may be there for a goal that has
            // turned out to be less, and the player needs it right then.
            windows.retain(|window| window.need <= Need::Soon);
        }
        windows.sort_by_key(|window| window.need);
        state.aimed = aimed;
        windows
    }

    /// Where a player that was sent somewhere begins to read. That may be further
    /// on, see [`Session::is_at`].
    fn arrival(&self, state: &State) -> Range<u64> {
        let heading = state.heading.clone().unwrap_or_default();
        heading.start..heading.end.max(state.at.unwrap_or(0)) + self.read_ahead(state)
    }

    /// The blocks that come before all others, in this order: the index, then
    /// what the player needs to go on.
    fn goals(&self, state: &State) -> Vec<Range<u32>> {
        let index = state.readers.values().filter(|cursor| cursor.role == Role::Index);
        let index = index.map(|cursor| block_of(cursor.pos)..blocks_to(cursor.end));
        index.chain(self.awaited(state)).collect()
    }

    /// What the player needs to go on, as far as there is room to keep it until
    /// then: for more it would wait for ever.
    fn awaited(&self, state: &State) -> Vec<Range<u32>> {
        let mut room = self.room(state);
        let ranges = state.goal.iter().flat_map(|goal| &goal.ranges);
        let ranges = ranges.map(|range| {
            let end = range.end.min(self.size).min(range.start.saturating_add(room));
            room -= end.saturating_sub(range.start);
            block_of(range.start)..blocks_to(end)
        });
        ranges.collect()
    }

    /// Whether what comes before all others is still a while off.
    fn awaits(&self, state: &State) -> bool {
        self.goals(state).into_iter().any(|goal| !self.nearly_here(state, goal))
    }

    /// Whether what is missing of `blocks` comes sooner than the answer to a
    /// new request would. What follows is asked for by then: the line is not
    /// to stand idle for a round trip.
    fn nearly_here(&self, state: &State, blocks: Range<u32>) -> bool {
        let end = blocks.end.min(state.have.len());
        let missing: u64 = (blocks.start..end)
            .filter(|block| !state.have.contains(*block))
            .map(|block| {
                let begun = match state.blocks.get(&block) {
                    Some(Block::Partial(data)) => data.len(),
                    _ => 0,
                };
                (self.block_len(block) - begun) as u64
            })
            .sum();
        missing as f64 <= state.speed() * state.line.link.delay.as_secs_f64()
    }

    /// Bytes to have in hand in front of a player.
    fn read_ahead(&self, state: &State) -> u64 {
        let wanted = (state.demand() * self.config.ahead.as_secs_f64()) as u64;
        let bounds = &self.config.ahead_bytes;
        wanted.clamp(bounds.start, bounds.end).min(self.room(state))
    }

    /// How many bytes have to come until all of `range` is here.
    fn missing(&self, state: &State, range: Range<u64>) -> u64 {
        let blocks = block_of(range.start)..blocks_to(range.end.min(self.size));
        let mut missing = blocks.filter(|block| !state.have.contains(*block));
        match self.in_order {
            true => missing.next_back().map_or(0, |last| self.up_to(state, last)),
            false => missing.count() as u64 * BLOCK,
        }
    }

    /// The most bytes there may be in front of a player. More than half of what
    /// can be kept would push out what is about to be played.
    fn room(&self, state: &State) -> u64 {
        if self.in_order {
            // All of it is kept.
            return self.size;
        }
        let disk = match &self.disk {
            Some((disk, _)) if !state.unkept => disk.limit(),
            _ => 0,
        };
        (disk.max(self.config.memory) / 2).max(BLOCK)
    }

    /// Has a player get so many seconds of `film` before anything else, and
    /// `pause` until then. Not when there is a goal it has not reached yet, or one
    /// that is looked for: it was not sent there so far.
    fn aspire(self: &Arc<Self>, state: &mut State, reader: u64, film: f64, pause: bool) {
        let Some(pace) = state.pace.filter(|_| state.goal.is_none() && !state.finding) else {
            return;
        };
        let cursor = &state.readers[&reader];
        let bytes = pace.bitrate * film * state.share(cursor, Instant::now());
        let range = cursor.pos..cursor.pos + bytes as u64 + pace.appetite.beyond();
        state.goal = Some(Goal { place: range.start, ranges: vec![range], pause });
        (state.since, state.wait) = (Instant::now(), Wait::Short);
        self.judge(state);
        self.pump(state);
    }

    /// Tells the player to pause, or to go on, when that has changed.
    fn judge(&self, state: &mut State) {
        let mut awaited = self.awaited(state).into_iter();
        let reached = state.goal.is_some() && awaited.all(|blocks| state.have.contains_range(blocks));
        if reached {
            state.goal = None;
            state.reached = Some(Instant::now());
        }
        let wait = match state.wait {
            Wait::Far if state.finding || self.away(state) > MOMENT => Wait::Far,
            Wait::Short if state.since.elapsed().as_secs_f64() <= MOMENT => Wait::Short,
            _ => Wait::Long,
        };
        if std::mem::replace(&mut state.wait, wait) != wait || reached {
            self.changed.notify_waiters();
        }
        let pauses = |goal: &Goal| goal.pause || wait != Wait::Short;
        let held = state.finding || state.goal.as_ref().is_some_and(pauses);
        state.held = held.then(|| state.held.unwrap_or_else(Instant::now));
        self.held.send_if_modified(|was| std::mem::replace(was, held) != held);
    }

    /// How many seconds it takes until all is here that the player needs to go on.
    fn away(&self, state: &State) -> f64 {
        let goals = self.awaited(state).into_iter();
        let missing = goals.map(|blocks| self.missing(state, start_of(blocks.start)..start_of(blocks.end)));
        let missing = if self.in_order { missing.max().unwrap_or_default() } else { missing.sum() };
        missing as f64 / state.speed()
    }

    // --- Requests ---------------------------------------------------------

    /// Brings the requests under way in line with what is wanted now.
    fn pump(self: &Arc<Self>, state: &mut State) {
        if state.closed.is_some() {
            return;
        }
        let now = Instant::now();
        state.line.link.demand = state.demand();
        let windows = self.windows(state, now);
        if self.in_order {
            self.go_on(state, now);
            state.line.is_full(!state.jobs.is_empty(), now);
            return;
        }
        self.drop_unwanted(state, &windows);
        self.help_waiting(state, now);
        if state.closed.is_some() {
            return;
        }
        self.share_out(state, &windows, now);
        if !state.trouble.as_ref().is_some_and(|t| now < t.until) {
            self.ask(state, &windows);
            self.level(state, &windows, now);
        }
        state.line.is_full(state.jobs.len() >= state.line.link.connections, now);
    }

    /// Asks for the most pressing of what is wanted and not under way, with as
    /// many requests as the server takes.
    fn ask(self: &Arc<Self>, state: &mut State, mut windows: &[Window]) {
        self.serve_aim(state, windows);
        // What a player needs to go on has the line to itself until it is nearly
        // here, and so has what it reaches in a moment. What was begun for later
        // goes on: it comes to an end. When a request has gone quiet, the others
        // show whether the line has.
        let quiet = (state.line.link.delay * 3).max(Duration::from_millis(300));
        if state.jobs.iter().all(|job| job.alive.elapsed() < quiet) {
            let mut soon = windows.iter().filter(|window| window.need == Need::Soon);
            let later = if self.awaits(state) {
                Some(Need::Soon)
            } else if soon.any(|window| !self.nearly_here(state, window.blocks.clone())) {
                Some(Need::Ahead)
            } else {
                None
            };
            if let Some(later) = later {
                windows = &windows[..windows.partition_point(|window| window.need < later)];
            }
        }
        while let Some(next) = state.next(windows) {
            if state.jobs.len() >= state.line.link.connections && !self.make_way(state, windows, next.need) {
                break;
            }
            self.fetch(state, next.blocks);
        }
    }

    /// While the user holds the seek bar, one connection works for the place
    /// they hold it at, even if a player stands still for want of data: they
    /// are about to take it there. The same goes for where it was sent. As long
    /// as the player has enough, those that become free do so too, up to half.
    fn serve_aim(self: &Arc<Self>, state: &mut State, windows: &[Window]) {
        let Some(aim) = windows.iter().find(|window| window.need == Need::Aim) else {
            return;
        };
        let connections = state.line.link.connections;
        if connections < 2 {
            return;
        }
        let aimed = state.jobs.iter().filter(|job| job.works_on(aim)).count();
        for number in aimed..state.aimed {
            let Some(next) = state.next(std::slice::from_ref(aim)) else {
                return;
            };
            if state.jobs.len() >= connections {
                if number > 0 {
                    return;
                }
                self.end_least_pressing(state, windows, |_| true);
            }
            self.fetch(state, next.blocks);
        }
    }

    /// Stops requests for places nobody wants any more, as after a seek.
    fn drop_unwanted(&self, state: &mut State, windows: &[Window]) {
        for index in (0..state.jobs.len()).rev() {
            let job = &state.jobs[index];
            let wanted = windows.iter().any(|window| job.works_on(window));
            // One about to finish leaves a connection that can be used again.
            let finishing = job.first.is_some() && job.end - job.next <= BLOCK / 2;
            if !wanted && !finishing {
                state.stop(index);
            }
        }
    }

    /// Sees to it that what a player needs before it goes on, or a reader
    /// waits for, is really on its way.
    fn help_waiting(&self, state: &mut State, now: Instant) {
        let link = state.line.link;
        let readers = state.readers.values();
        let mut waiting: Vec<u64> =
            readers.filter(|cursor| cursor.waiting.is_some()).map(|cursor| cursor.pos).collect();
        for goal in state.goal.iter().flat_map(|goal| &goal.ranges) {
            let jobs = state.jobs.iter();
            let jobs = jobs.filter(|job| job.next < goal.end && goal.start < job.end);
            waiting.extend(jobs.map(|job| job.next.max(goal.start)));
        }
        // Where others go on, the line is not what is slow.
        let silent = state.jobs.iter().all(|job| now - job.alive > TICK);
        if silent && !waiting.is_empty() {
            self.probe(state, now);
        }
        for pos in waiting {
            let start = start_of(block_of(pos));
            let Some(index) = state.jobs.iter().position(|job| job.next <= pos && start < job.end) else {
                continue;
            };
            let patience = (link.delay * 6).max(Duration::from_secs(1));
            let job = &state.jobs[index];
            if !silent && now - job.alive > patience {
                // The connection has gone quiet: another may do better.
                log::debug!("a request gave nothing for {patience:?}: asking again");
                state.stop(index);
            } else if start.saturating_sub(job.next) > link.catch_up(link.speed) {
                // It would get here, but asking for this place is faster.
                state.cut(index, start);
            }
        }
    }

    /// Nothing comes on any connection. They may be dead, as after a change of
    /// networks: then a new one gets through at once. Or the server takes its
    /// time, as one that fetches the film from elsewhere first: then whoever asks
    /// again has to wait anew. So one request is made again, for what is needed
    /// last, and the others stay. One that is alone gets longer every time.
    fn probe(&self, state: &mut State, now: Instant) {
        let most = if state.jobs.len() == 1 { 3 } else { 1 };
        let tries = state.trouble.as_ref().map_or(0, |trouble| trouble.attempts.min(most));
        let patience = (state.line.link.delay * 6).max(Duration::from_secs(2)) * (1 << tries);
        let latest = state.jobs.iter().enumerate().max_by_key(|(_, job)| (job.alive, job.next));
        if let Some((index, _)) = latest.filter(|(_, job)| now - job.alive > patience) {
            log::debug!("nothing came for {patience:?}: asking again");
            let asked = state.jobs[index].asked;
            state.stop(index);
            self.count(state, asked, Error::Timeout, now);
        }
    }

    /// Has every connection help with what a player stands still for. A long
    /// stretch right in front of it, begun when there was time, would come on
    /// one, and the others take the line from it with what is less pressing.
    fn share_out(&self, state: &mut State, windows: &[Window], now: Instant) {
        // A goal is waited for as a whole, see `level`.
        let goal = windows.iter().any(|window| window.need == Need::Goal);
        if goal || state.line.link.connections < 2 {
            return;
        }
        for window in windows.iter().filter(|window| window.need == Need::Waiting) {
            let Some(first) = state.have.next_clear(window.blocks.clone()) else {
                continue;
            };
            let brings = |job: &Job| block_of(job.next) <= first && first < blocks_to(job.end);
            let Some(index) = state.jobs.iter().position(brings) else {
                continue;
            };
            let job = &state.jobs[index];
            let Some(own) = job.speed(now) else {
                continue;
            };
            let cut = start_of(first) + state.line.link.stretch() as u64;
            let end = job.end.min(start_of(window.blocks.end));
            // The rest of it has to be worth another round trip.
            if end >= cut + state.line.link.catch_up(state.line.link.speed.max(own)) {
                state.cut(index, cut);
            }
        }
    }

    /// All of a goal is under way, but one request has much more of it to bring
    /// than the others, as one that was begun before there was a goal. Those
    /// that have nothing left to do take their share of that: they come to an
    /// end at the same time. It costs the connection of a request that is cut
    /// short, so it is not done for little.
    fn level(self: &Arc<Self>, state: &mut State, windows: &[Window], now: Instant) {
        let goals = windows.iter().filter(|window| window.need == Need::Goal);
        let goals: Vec<Range<u64>> =
            goals.map(|goal| start_of(goal.blocks.start)..start_of(goal.blocks.end)).collect();
        loop {
            let free = state.line.link.connections.saturating_sub(state.jobs.len()) as f64;
            if goals.is_empty() || free < 1.0 {
                return;
            }
            let rest = |job: &Job| {
                let goal = goals.iter().find(|goal| goal.contains(&job.next));
                goal.map_or(0, |goal| job.end.min(goal.end) - job.next)
            };
            let Some((index, own)) = (0..state.jobs.len())
                .filter_map(|index| Some((index, state.jobs[index].speed(now)?)))
                .max_by_key(|(index, _)| rest(&state.jobs[*index]))
            else {
                return;
            };
            let (next, left) = (state.jobs[index].next, rest(&state.jobs[index]) as f64);
            // As the last one it may have the whole line, and be done before
            // the others have got anywhere.
            let delay = state.line.link.delay.as_secs_f64();
            let alone = state.line.room().map_or(own, |_| state.line.link.alone.max(own));
            if left < alone * delay * WORTH_A_CUT {
                return;
            }
            // It goes on while they ask.
            let part = (left - own * delay) / (free + 1.0) / BLOCK as f64;
            let end = blocks_to(next + left as u64);
            let cut = end - (part.round() as u32).max(1);
            if cut <= block_of(next) {
                return;
            }
            state.cut(index, start_of(cut));
            self.fetch(state, cut..end);
        }
    }

    /// Ends the least pressing request to make way for `need`. `false` when
    /// all of them matter as much.
    fn make_way(&self, state: &mut State, windows: &[Window], need: Need) -> bool {
        self.end_least_pressing(state, windows, |work| plan::gives_way(work, need))
    }

    /// Ends the least pressing of the requests that `may` end, by what they
    /// are for. `false` when there is none.
    fn end_least_pressing(
        &self,
        state: &mut State,
        windows: &[Window],
        may: impl Fn(Option<Need>) -> bool,
    ) -> bool {
        // The last one that works for the seek bar stays, see `serve_aim`.
        let aim = windows.iter().find(|window| window.need == Need::Aim);
        let mut aimed =
            (0..state.jobs.len()).filter(|index| aim.is_some_and(|aim| state.jobs[*index].works_on(aim)));
        let last_aimed = match (aimed.next(), aimed.next()) {
            (Some(index), None) if state.line.link.connections > 1 => Some(index),
            _ => None,
        };
        let victim = state
            .jobs
            .iter()
            .enumerate()
            .filter(|(index, _)| Some(*index) != last_aimed)
            .map(|(index, job)| (plan::need_for(windows, block_of(job.next)), job, index))
            .filter(|(work, _, _)| may(*work))
            // What nobody wants goes first, then what has most to go.
            .max_by_key(|(work, job, _)| (work.map_or(u8::MAX, |work| work as u8), job.end - job.next))
            .map(|(_, _, index)| index);
        if let Some(index) = victim {
            state.stop(index);
        }
        victim.is_some()
    }

    /// Asks for `blocks`, going on where an earlier request left the first.
    fn fetch(self: &Arc<Self>, state: &mut State, blocks: Range<u32>) {
        let begun = match state.blocks.get(&blocks.start) {
            Some(Block::Partial(data)) => data.len() as u64,
            _ => 0,
        };
        let range = start_of(blocks.start) + begun..start_of(blocks.end).min(self.size);
        // Other blocks someone began are brought anew: one request, one piece.
        for block in blocks.start + 1..blocks.end {
            state.blocks.remove(&block);
        }
        log::trace!("asks for {} KiB at {}", (range.end - range.start) / 1024, range.start);
        state.busy.insert_range(blocks);
        self.spawn(state, range.clone(), move |inner, id| async move {
            let asked = Instant::now();
            let opened = inner.file.open(range.clone()).await?;
            inner.check(&opened, range.start)?;
            {
                let mut state = inner.lock();
                state.line.answered(asked.elapsed());
            }
            inner.drain(id, opened.body).await
        });
    }

    fn spawn<F>(
        self: &Arc<Self>,
        state: &mut State,
        range: Range<u64>,
        work: impl FnOnce(Arc<Inner>, u64) -> F,
    ) where
        F: Future<Output = Result<()>> + Send + 'static,
    {
        let id = state.id();
        let now = Instant::now();
        let work = work(self.clone(), id);
        let inner = self.clone();
        let task = self.runtime.spawn(async move {
            let result = work.await;
            inner.finish(id, result);
        });
        state.jobs.push(Job {
            id,
            next: range.start,
            end: range.end,
            asked: now,
            first: None,
            got: 0,
            alive: now,
            abort: task.abort_handle(),
        });
    }

    fn check(&self, opened: &Opened, start: u64) -> Result<()> {
        if opened.info.size.is_some_and(|size| size != self.size)
            || opened.info.tag.is_some() && opened.info.tag != self.info.tag
        {
            return Err(Error::Changed);
        }
        if opened.start != start {
            return Err(Error::Protocol("the answer starts elsewhere".into()));
        }
        Ok(())
    }

    async fn drain(self: &Arc<Self>, id: u64, mut body: BoxStream<'static, Result<Bytes>>) -> Result<()> {
        while let Some(data) = body.next().await {
            if !self.receive(id, &data?) {
                break;
            }
            if self.in_order {
                self.rest().await;
            }
        }
        Ok(())
    }

    /// Takes in what a request brought. `false` when it need not go on.
    fn receive(self: &Arc<Self>, id: u64, data: &[u8]) -> bool {
        let mut guard = self.lock();
        let state = &mut *guard;
        let stuck = state.line.stuck();
        let begun = state.jobs.iter().filter(|job| job.first.is_some());
        let flowing = begun.clone().filter(|job| job.alive.elapsed() < stuck).count() as u32;
        let begun = begun.count() as u32;
        let Some(job) = state.jobs.iter_mut().find(|job| job.id == id) else {
            return false;
        };
        let now = Instant::now();
        let len = (data.len() as u64).min(job.end - job.next);
        let mut data = &data[..len as usize];
        let mut pos = job.next;
        job.first.get_or_insert(now);
        job.alive = now;
        job.next += len;
        job.got += len;
        let goes_on = job.next < job.end;
        state.line.brought(now, len, flowing, begun);
        // The server answers: whatever was wrong is over.
        state.trouble = None;

        while !data.is_empty() {
            let block = block_of(pos);
            let full = self.block_len(block);
            let begins = (pos - start_of(block)) as usize;
            let (now, rest) = data.split_at(data.len().min(full - begins));
            pos += now.len() as u64;
            data = rest;
            if self.in_order && state.have.contains(block) {
                // It came once already.
                continue;
            }
            let held = state.blocks.entry(block).or_insert_with(|| Block::Partial(Vec::with_capacity(full)));
            let Block::Partial(bytes) = held else {
                unreachable!("a request brings blocks that are missing");
            };
            debug_assert!(self.in_order || begins == bytes.len());
            // As much of it as did not come before either.
            let new = bytes.len().checked_sub(begins).and_then(|known| now.get(known..));
            let Some(new) = new.filter(|new| !new.is_empty()) else {
                continue;
            };
            bytes.extend_from_slice(new);
            state.fresh += new.len() as u64;
            if bytes.len() == full {
                *held = Block::Full(Bytes::from(std::mem::take(bytes)));
                state.have.insert(block);
                state.busy.remove(block);
                self.keep(state, block / PART);
                state.line.expect();
            }
        }
        self.judge(state);
        if state.jobs.len() < state.line.link.connections {
            // What follows a goal is asked for in time: the line would stand
            // idle until the answer comes.
            if !self.goals(state).is_empty() && !self.awaits(state) {
                self.pump(state);
            }
        }
        self.trim(state);
        drop(guard);
        self.changed.notify_waiters();
        goes_on
    }

    fn finish(self: &Arc<Self>, id: u64, result: Result<()>) {
        let mut state = self.lock();
        let Some(index) = state.jobs.iter().position(|job| job.id == id) else {
            // It was stopped meanwhile.
            return;
        };
        let now = Instant::now();
        let Job { asked, alive, first, got, next, end, .. } = state.jobs[index];
        let complete = next >= end;
        if let Some(first) = first.filter(|_| got >= BLOCK / 2) {
            state.line.finished(first, now, got);
        }
        state.line.expect();
        state.stop(index);
        match result {
            Ok(()) if complete => {
                state.vain = 0;
                let most = state.most_connections;
                let link = &mut state.line.link;
                link.connections = (link.connections + 1).min(most);
            }
            result => {
                let error = result.err().unwrap_or(Error::Protocol("cut short".into()));
                if self.in_order && got > 0 && state.gets_nowhere() {
                    log::debug!("the rest of the file does not come: {error}");
                    state.over = Some(error);
                } else {
                    self.failed(&mut state, asked, now - alive, error, now);
                }
            }
        }
        self.pump(&mut state);
        drop(state);
        self.changed.notify_waiters();
    }

    /// A request made at `asked` came to nothing, after it was `silent` for so
    /// long.
    fn failed(
        self: &Arc<Self>,
        state: &mut State,
        asked: Instant,
        silent: Duration,
        error: Error,
        now: Instant,
    ) {
        log::debug!("a request failed: {error}");
        if !error.is_transient() {
            self.close(state, error);
            return;
        }
        if error == Error::Busy {
            // It said so: this server takes fewer requests at once.
            state.most_connections = (state.most_connections / 2).max(1);
        }
        let link = &mut state.line.link;
        // It may have been one too many. When more of them fail and nothing comes
        // in between, it is not that.
        if state.trouble.is_none() && !state.jobs.is_empty() {
            link.connections = (link.connections - 1).max(1);
        }
        link.connections = link.connections.min(state.most_connections);
        self.count(state, asked, error, now);
        let Some(trouble) = state.trouble.as_mut().filter(|_| state.closed.is_none()) else {
            return;
        };
        // One that was silent for long has done its waiting.
        let wait = Duration::from_millis(250 << (trouble.attempts - 1).min(4));
        trouble.until = trouble.until.max(now + wait.saturating_sub(silent));
        let (inner, until) = (self.clone(), trouble.until);
        self.runtime.spawn(async move {
            tokio::time::sleep_until(until.into()).await;
            inner.pump(&mut inner.lock());
        });
    }

    /// An attempt made at `asked` came to nothing. All that were under way when
    /// the one before did, are one with it. After too long it ends.
    fn count(&self, state: &mut State, asked: Instant, error: Error, now: Instant) {
        let trouble = state.trouble.get_or_insert_with(|| Trouble {
            error: error.clone(),
            attempts: 0,
            last: asked,
            since: now,
            until: now,
        });
        if asked >= trouble.last {
            trouble.attempts += 1;
            trouble.last = now;
        }
        trouble.error = error.clone();
        let since = trouble.since;
        // Whoever has something to play may see the line come back.
        let patience = self.config.patience;
        let plays = state.readers.values().any(|cursor| cursor.role == Role::Player);
        if now - since > patience && (!plays || state.is_cut_off(Role::Player, patience)) {
            self.close(state, error);
        }
    }

    fn close(&self, state: &mut State, error: Error) {
        while !state.jobs.is_empty() {
            state.stop(0);
        }
        state.blocks.clear();
        state.goal = None;
        if let Some(hold) = state.hold.take() {
            // The disk may have thousands of parts to drop.
            self.runtime.spawn_blocking(move || drop(hold));
        }
        if error == Error::Closed {
            state.finding = false;
            self.judge(state);
        }
        // Otherwise a player that pauses until there is enough stays as it is:
        // there never will be, and whoever shows it can tell.
        state.closed.get_or_insert(error);
        self.changed.notify_waiters();
    }

    // --- Memory and disk --------------------------------------------------

    /// Puts a part on the disk once all of it is here.
    fn keep(self: &Arc<Self>, state: &mut State, part: u32) {
        let Some((disk, key)) = &self.disk else {
            return;
        };
        if state.stored.contains(part) || state.storing.contains(&part) {
            return;
        }
        let blocks = part * PART..((part + 1) * PART).min(state.have.len());
        let mut data = Vec::with_capacity(blocks.len());
        for block in blocks {
            match state.blocks.get(&block) {
                Some(Block::Full(bytes)) => data.push(bytes.clone()),
                _ => return,
            }
        }
        state.storing.insert(part);
        let (disk, key) = (disk.clone(), *key);
        let inner = self.clone();
        self.runtime.spawn_blocking(move || {
            let written = disk.write(key, part, &data.concat());
            let mut state = inner.lock();
            state.storing.remove(&part);
            state.unkept = written.is_err();
            match written {
                Ok(()) => state.stored.insert(part),
                Err(error) if inner.in_order => {
                    log::warn!("a film that has to be kept was not: {error}");
                    inner.close(&mut state, Error::Storage);
                }
                Err(error) => log::debug!("a part was not kept: {error}"),
            }
            inner.trim(&mut state);
            drop(state);
            inner.changed.notify_waiters();
        });
    }

    /// Reads a part back from the disk.
    fn load(self: &Arc<Self>, state: &mut State, part: u32) {
        let Some((disk, key)) = &self.disk else {
            return;
        };
        if !state.stored.contains(part) || !state.loading.insert(part) {
            return;
        }
        let blocks = part * PART..((part + 1) * PART).min(state.have.len());
        let start = start_of(blocks.start);
        let len = start_of(blocks.end).min(self.size) - start;
        let (disk, key) = (disk.clone(), *key);
        let inner = self.clone();
        self.runtime.spawn_blocking(move || {
            let read = disk.read(key, part, len).map(Bytes::from);
            let gone = read.as_ref().err().map(|error| {
                // The system cleaned up: it has to come over the network.
                log::debug!("a part is gone from the cache: {error}");
                let mut stored = inner.lock().stored.clone();
                disk.check(key).into_iter().for_each(|part| stored.remove(part));
                stored
            });
            let mut state = inner.lock();
            state.loading.remove(&part);
            if state.closed.is_some() {
                return;
            }
            match read {
                Ok(data) => {
                    for block in blocks {
                        let from = (start_of(block) - start) as usize;
                        let to = from + inner.block_len(block);
                        state.blocks.insert(block, Block::Full(data.slice(from..to)));
                    }
                    inner.trim(&mut state);
                }
                Err(_) => {
                    for part in gone.iter().flat_map(Bits::runs).flatten() {
                        state.lose(part);
                    }
                    inner.pump(&mut state);
                }
            }
            drop(state);
            inner.changed.notify_waiters();
        });
    }

    /// Has the next stored part in memory by the time a reader gets there.
    fn load_ahead(self: &Arc<Self>, state: &mut State, pos: u64) {
        let next = (block_of(pos) / PART + 1) * PART;
        if next < state.have.len() && !state.blocks.contains_key(&next) {
            self.load(state, next / PART);
        }
    }

    /// Lets go of blocks beyond the memory allowed: first what the disk has as
    /// well, then what is far behind the readers, at last what is far ahead.
    fn trim(&self, state: &mut State) {
        let most = (self.config.memory / BLOCK).max(PART as u64 * 2) as usize;
        if state.blocks.len() <= most {
            return;
        }
        // Where the player is or is about to be sent, nobody may be reading.
        let aim = state.aim.iter().map(|aim| aim.range.start);
        let goal = state.goal.iter().flat_map(|goal| &goal.ranges);
        let goal = goal.map(|range| range.start);
        let places: Vec<u32> = state
            .readers
            .values()
            .map(|cursor| cursor.pos)
            .chain(state.left.iter().map(|(pos, _)| *pos))
            .chain(aim.chain(goal).chain(state.at))
            .map(block_of)
            .collect();
        let distance = |block: u32| {
            let from = |place: &u32| match block.checked_sub(*place) {
                Some(ahead) => ahead,
                // What was played may be wanted again, but not as likely.
                None => (*place - block).saturating_mul(4),
            };
            places.iter().map(from).min().unwrap_or(0)
        };
        let part = |block: &u32| *block / PART;
        let mut blocks: Vec<(bool, u32, u32)> = state
            .blocks
            .keys()
            .filter(|block| !state.busy.contains(**block))
            // On its way to the disk, letting go of it would free nothing.
            .filter(|block| !state.storing.contains(&part(block)))
            // What comes in order does not come again so soon.
            .filter(|block| !self.in_order || state.stored.contains(part(block)))
            .map(|block| {
                let distance = distance(*block);
                // Within the next part it would only be read back at once.
                let spare = state.stored.contains(part(block)) && distance >= PART * 2;
                (spare, distance, *block)
            })
            .collect();
        blocks.sort_unstable_by(|a, b| b.cmp(a));
        let excess = state.blocks.len() - most * 9 / 10;
        for (_, _, block) in blocks.into_iter().take(excess) {
            state.blocks.remove(&block);
            if !state.stored.contains(block / PART) {
                state.have.remove(block);
            }
        }
    }
}

fn block_of(pos: u64) -> u32 {
    (pos / BLOCK) as u32
}

/// The number of blocks up to `end`.
fn blocks_to(end: u64) -> u32 {
    end.div_ceil(BLOCK) as u32
}

fn start_of(block: u32) -> u64 {
    u64::from(block) * BLOCK
}

/// Whether the block of `pos` is one of those `range` touches.
fn holds(range: &Range<u64>, pos: u64) -> bool {
    (block_of(range.start)..blocks_to(range.end)).contains(&block_of(pos))
}
