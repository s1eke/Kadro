//! The streams the app has open.

use std::{
    collections::{HashMap, hash_map::Entry},
    fs::File,
    io,
    ops::Range,
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
    },
    time::Duration,
};

use tokio::{
    runtime::Handle,
    select,
    sync::SetOnce,
    task::AbortHandle,
    time::{sleep, timeout},
};

use crate::{
    Config, Contents, Descriptor, Disk, Error, Goal, Index, Opening, Pace, Result, Role, Session,
    descriptor::{Appetite, start},
    index::{
        Source, is_matroska, mkv,
        texts::{Reading, Said, Subtitle},
    },
    remux::{self, Can, Place, Remux, front::Front, packets::Packets},
    server::{Address, Server},
    source::RemoteFile,
};

/// The seconds after the place aimed at that are fetched with it: enough for
/// a player to start on.
const AIM: f64 = 2.0;
/// The seconds of film that tell how much it uses up a second.
const AHEAD: f64 = 30.0;
/// How many seconds after a keyframe a player can begin and still have
/// picture and sound together.
const CLOSE: f64 = 1.0;
/// How far into a keyframe a player is sent to begin with it, in seconds. On
/// its edge, rounding leads to the one before.
const EDGE: f64 = 0.005;
/// A wait nobody minds.
const SHORT: Duration = Duration::from_millis(300);
/// How many seconds of film a viewer who comes back sees again, at the most.
const AGAIN: f64 = 12.0;
/// How often to look again how much a player needs that waits.
const JUDGED_EVERY: Duration = Duration::from_millis(100);
/// How long the index is waited for before a film goes on without it.
const INDEX_FOR: Duration = Duration::from_secs(3);
/// How long a film goes on coming in after it was closed, when its server gives it from
/// its beginning only: for who opens it again right away.
const LINGERS: Duration = Duration::from_secs(2);
/// The lowest playback speed.
const SLOWEST: f64 = 0.25;

/// Every open stream, the server players read them from, and the cache they
/// share.
///
/// Its methods may be called on any thread; work runs on the Tokio runtime it
/// was made on.
pub struct Streams {
    runtime: Handle,
    server: Server,
    disk: Option<Arc<Disk>>,
    open: Mutex<HashMap<u32, Arc<Stream>>>,
    next: Mutex<u32>,
    /// What was closed a moment ago, and still comes in.
    parting: Arc<Mutex<Vec<Session>>>,
}

struct Stream {
    address: Option<Address>,
    session: Option<Session>,
    /// A film on this device that pictures are cut out of.
    file: Option<Arc<File>>,
    /// The film in another wrapping, if a player that takes files gets it in
    /// one.
    film: OnceLock<Arc<Remux>>,
    /// What looks for the place the user aims at in that, and what sees to it
    /// that the player goes on where it was sent.
    looking: Mutex<Option<AbortHandle>>,
    going: Mutex<Option<AbortHandle>>,
    /// How often the player was sent somewhere.
    turns: AtomicU32,
    /// The player has it open: it told where it is.
    begun: AtomicBool,
    /// How fast it is played.
    rate: Mutex<f64>,
    /// Which of its sounds is heard.
    sound: AtomicUsize,
    /// What the file says of itself, once that was read.
    contents: SetOnce<Contents>,
    /// The same without its index, when that has to be waited for.
    beginning: SetOnce<Contents>,
    /// Made up from the length the player tells, while there is no other.
    even: Mutex<Option<Index>>,
    /// The subtitles inside it that were asked for, by their number, and whether
    /// the index was known then.
    readings: tokio::sync::Mutex<HashMap<(u32, bool), Reading>>,
}

/// A stream as a file: as it is, or in another wrapping.
pub enum StreamFile {
    Plain(Box<Descriptor>),
    Remuxed(Box<remux::Reader>),
}

impl StreamFile {
    pub fn size(&self) -> u64 {
        match self {
            StreamFile::Plain(file) => file.size(),
            StreamFile::Remuxed(file) => file.size(),
        }
    }

    /// Fills `into` with the bytes from `pos` on, as soon as they are here.
    /// Tells how many: fewer only at the end of the file.
    pub async fn read(&mut self, pos: u64, into: &mut [u8]) -> Result<usize> {
        match self {
            StreamFile::Plain(file) => file.read(pos, into).await,
            StreamFile::Remuxed(file) => file.read(pos, into).await,
        }
    }
}

/// A stream ready to be played.
#[derive(Clone, Debug, PartialEq)]
pub struct Ready {
    pub id: u32,
    /// What to give the player.
    pub url: String,
    pub name: Option<String>,
    pub size: Option<u64>,
    /// Kadro fetches it, ahead of the player. When not, the player is on its
    /// own (a live stream, a playlist of segments).
    pub cached: bool,
    /// The player can be sent to any place in it. A stream that has to be taken as
    /// it comes does not survive that.
    pub jumps: bool,
}

/// How a stream is doing, in the terms of the player's clock.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    /// The playing time that is here, in seconds.
    pub buffered: Vec<Range<f64>>,
    /// Bytes a second coming in.
    pub speed: f64,
    /// The playback speed the connection can keep up with here, once that is
    /// known.
    pub fastest: Option<f64>,
    /// Playback stands still for want of data.
    pub waiting: bool,
    /// The seconds until it goes on, when the server gives the file from its beginning
    /// only, and that is a while off.
    pub wait: Option<f64>,
    /// The connection is broken and being mended: why, and the attempts.
    pub trouble: Option<(Error, u32)>,
    /// The stream failed for good.
    pub failed: Option<Error>,
}

/// Where the player is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playing {
    pub time: f64,
    pub rate: f64,
    pub duration: f64,
}

impl Streams {
    /// Starts the server. What was played is kept in `cache`, up to `budget`
    /// bytes; without a folder, in memory only.
    pub async fn start(cache: Option<PathBuf>, budget: u64) -> io::Result<Self> {
        let disk = match cache {
            Some(folder) => {
                let opened = tokio::task::spawn_blocking(move || Disk::open(folder, budget));
                match opened.await.map_err(io::Error::other)? {
                    Ok(disk) => Some(Arc::new(disk)),
                    Err(error) => {
                        log::warn!("no cache on disk: {error}");
                        None
                    }
                }
            }
            None => None,
        };
        Ok(Streams {
            runtime: Handle::current(),
            server: Server::start().await?,
            disk,
            open: Mutex::default(),
            next: Mutex::new(1),
            parting: Arc::default(),
        })
    }

    pub fn disk(&self) -> Option<&Arc<Disk>> {
        self.disk.as_ref()
    }

    /// Makes addresses good again after the system suspended the app.
    pub async fn revive(&self) -> io::Result<()> {
        self.server.revive().await
    }

    /// Opens a file for playing.
    pub async fn open(&self, file: impl RemoteFile, name: Option<String>, config: Config) -> Result<Ready> {
        let file: Arc<dyn RemoteFile> = Arc::new(file);
        let tells_size = config.tells_size;
        let opening = match self.under_way(&*file, &config) {
            Some(session) => Opening::Seekable(session),
            None => {
                let disk = self.disk.clone().filter(|_| config.kept);
                Session::open(file.clone(), disk, config).await?
            }
        };
        let info = match &opening {
            Opening::Seekable(session) => session.info().clone(),
            Opening::Sequential(info) => info.clone(),
        };
        let name = name.or_else(|| info.name.clone());
        let shown = name.clone().unwrap_or_else(|| "video".into());
        let kind = info.content_type.as_deref().unwrap_or_default();
        let ready = |id, url, cached, jumps| Ready { id, url, name, size: info.size, cached, jumps };
        let playlist = is_playlist(&shown, kind);
        if playlist || kind.starts_with("text/html") {
            if let Opening::Seekable(session) = &opening {
                session.close();
            }
            // The segments of a playlist have addresses of their own.
            let address = file.address().filter(|_| playlist).ok_or(Error::NotMedia)?;
            return Ok(ready(self.add(Stream::new(None, None)), address, false, true));
        }
        Ok(match opening {
            Opening::Seekable(session) => {
                let address = self.server.serve(session.clone(), &shown);
                let url = address.url.clone();
                let id = self.add(Stream::new(Some(address), Some(session)));
                self.read_contents(id);
                ready(id, url, true, true)
            }
            Opening::Sequential(info) => {
                let address = self.server.serve_sequential(file, &info, &shown, tells_size);
                let url = address.url.clone();
                ready(self.add(Stream::new(Some(address), None)), url, false, false)
            }
        })
    }

    /// What is coming in of a file already, when its server would begin anew if it were
    /// asked again.
    fn under_way(&self, file: &dyn RemoteFile, config: &Config) -> Option<Session> {
        let (open, parting) = (self.open.lock().unwrap(), self.parting.lock().unwrap());
        let sessions = open.values().filter_map(|stream| stream.session.as_ref()).chain(&*parting);
        let mut sessions = sessions.filter(|session| session.comes_in_order());
        sessions.find(|session| session.is_for(file, config))?.again()
    }

    /// Makes a stream ready for a player that reads from its address, and jumps in a Matroska by
    /// nothing but an index: one that has none at hand gets one in [front](Front). That is to
    /// wait for this. Whether the player can jump in it now. It cannot where a film does not
    /// say how long it is, and its end is a while off.
    pub async fn list(&self, id: u32) -> bool {
        let Some((stream, session)) = self.coming(id) else {
            return false;
        };
        let Some(film) = matroska(&session, Can::PLAY).await else {
            return jumps(&session).await;
        };
        let Some((address, front)) = stream.address.as_ref().zip(Front::of(film).await.ok().flatten()) else {
            return jumps(&session).await;
        };
        if stream.film.set(front.film().clone()).is_ok() {
            self.server.list(address, front);
        }
        true
    }

    /// The same for a player that takes the [`packets`](Self::packets) of a film, whether that
    /// has an index or not. Those of some films are not to be had.
    pub async fn unpack(&self, id: u32) -> bool {
        let Some((stream, session)) = self.coming(id) else {
            return false;
        };
        let Some(film) = open_remux(Place::Stream(session.clone()), Can::PACKETS).await else {
            return jumps(&session).await;
        };
        let _ = stream.film.set(film);
        true
    }

    /// The same for a film on this device, unless its player gets along with that as it is: with
    /// a Matroska that has an index. It is there for nothing else, until it is closed.
    pub async fn unpack_file(&self, file: File) -> Option<u32> {
        let film = open_remux(Place::File(Arc::new(file)), Can::PACKETS).await?;
        if film.is_listed() {
            return None;
        }
        let stream = Stream::new(None, None);
        stream.film.set(film).ok()?;
        Some(self.add(stream))
    }

    /// If the packets of a film are to be had, a Matroska that says the same of itself and of its
    /// tracks, and has nothing else in it.
    pub fn about(&self, id: u32) -> Option<Vec<u8>> {
        self.stream(id)?.film.get()?.about().map(<[u8]>::to_vec)
    }

    /// The packets of a film from the last keyframe before `time` on, in seconds. It waits until
    /// that is found.
    pub async fn packets(&self, id: u32, time: f64, role: Role) -> Result<Packets> {
        let stream = self.stream(id).ok_or(Error::Closed)?;
        let film = stream.film.get().filter(|film| film.about().is_some()).ok_or(Error::Closed)?;
        Packets::of(film.clone(), time, role).await
    }

    /// Gives a stream another wrapping, where a player that takes files and `can` do so much
    /// does not get along with the one it has, or with its sounds ([`remux`](crate::remux)).
    /// Whether it has one now.
    pub async fn remux(&self, id: u32, can: Can) -> bool {
        let Some(stream) = self.stream(id) else {
            return false;
        };
        let Some(session) = &stream.session else {
            return false;
        };
        let film = open_remux(Place::Stream(session.clone()), can).await;
        film.is_some_and(|film| stream.film.set(film).is_ok())
    }

    /// The same for a file on this device. It is only there to be read as a
    /// file, see [`descriptor`](Self::descriptor), until it is closed.
    pub async fn remux_file(&self, file: File, can: Can) -> Option<u32> {
        let file = Arc::new(file);
        let film = open_remux(Place::File(file.clone()), can).await?;
        let mut stream = Stream::new(None, None);
        stream.film.set(film).ok()?;
        let source = Source::open(file.clone()).ok()?;
        if is_matroska(&source).await.ok()? {
            // Pictures are cut out of the film as it is.
            stream.contents.set(Contents::from(&source).await.ok()?).ok()?;
            stream.file = Some(file);
        }
        Some(self.add(stream))
    }

    /// Of a film that has another wrapping: whether each of its sounds is in that as well.
    pub fn along(&self, id: u32) -> Option<Vec<bool>> {
        let stream = self.stream(id)?;
        Some(stream.film.get()?.sounds().map(|(_, comes)| comes).collect())
    }

    /// Opens a film on this device for [`keyframe`](Self::keyframe) alone, if
    /// that has any use for it, until it is closed.
    pub async fn cut_file(&self, file: File) -> Option<u32> {
        let file = Arc::new(file);
        let source = Source::open(file.clone()).ok()?;
        if !is_matroska(&source).await.ok()? {
            return None;
        }
        let stream = Stream::new(None, None);
        let contents = Contents::from(&source).await.ok()?;
        if contents.cuts().is_none()
            && let Some(film) = open_remux(Place::File(file.clone()), Can::SEE).await
        {
            // It has no index.
            stream.film.set(film).ok()?;
        }
        stream.contents.set(contents).ok()?;
        let file = Some(file);
        Some(self.add(Stream { file, ..stream }))
    }

    /// Gives a stream its number.
    fn add(&self, stream: Stream) -> u32 {
        let id = {
            let mut next = self.next.lock().unwrap();
            *next += 1;
            *next - 1
        };
        self.open.lock().unwrap().insert(id, Arc::new(stream));
        id
    }

    /// Reads what the file says of itself next to the player, who needs the
    /// same bytes.
    fn read_contents(&self, id: u32) {
        let Some(stream) = self.stream(id) else {
            return;
        };
        self.runtime.spawn(async move {
            let Some(session) = &stream.session else {
                return;
            };
            if session.comes_in_order()
                && let Ok(Some(beginning)) = Contents::before_index(session).await
            {
                let _ = stream.beginning.set(beginning);
            }
            let contents = Contents::read(session).await.unwrap_or_else(|error| {
                if error != Error::Closed {
                    log::debug!("the index was not read: {error}");
                }
                Contents::default()
            });
            let _ = stream.contents.set(contents);
        });
    }

    fn stream(&self, id: u32) -> Option<Arc<Stream>> {
        self.open.lock().unwrap().get(&id).cloned()
    }

    /// One that comes from the network, and what fetches it.
    fn coming(&self, id: u32) -> Option<(Arc<Stream>, Session)> {
        let stream = self.stream(id)?;
        let session = stream.session.clone()?;
        Some((stream, session))
    }

    /// Tells where the player is and how fast it plays, which says how much
    /// to fetch ahead. Once a second is plenty, and at every change of speed.
    pub fn playing(&self, id: u32, playing: Playing) {
        let Some(stream) = self.stream(id) else {
            return;
        };
        let Some(session) = &stream.session else {
            return;
        };
        // It tells of itself as soon as it has opened the file, on its way still.
        if !session.awaits() {
            stream.begun.store(true, Ordering::Relaxed);
        }
        stream.lasts(playing.duration);
        *stream.rate.lock().unwrap() = playing.rate.max(SLOWEST);
        if let Some(pace) = stream.with_index(|index| stream.pace(index, playing.time)) {
            session.set_pace(pace);
        }
        // A guess would be worse than what it reads.
        if let Some(place) = stream.exact().and_then(|index| index.whereabouts(playing.time)) {
            session.is_at(place);
        }
    }

    /// The player plays the sound with this number among those in the file: how
    /// much it takes in at a time depends on it. The first, until this is told.
    pub fn hears(&self, id: u32, sound: usize) {
        if let Some(stream) = self.stream(id) {
            stream.sound.store(sound, Ordering::Relaxed);
        }
    }

    /// The user holds the seek bar at `time`: what the player will ask for
    /// there is fetched now. `None` when they left it.
    pub fn aim(&self, id: u32, time: Option<f64>) {
        let Some(stream) = self.stream(id) else {
            return;
        };
        let Some(session) = stream.session.clone() else {
            return;
        };
        session.aim(time.and_then(|time| stream.needed_at(time, AIM)));
        let Some(film) = stream.film.get().cloned() else {
            return;
        };
        // That was only about the place.
        let mut looking = stream.looking.lock().unwrap();
        if let Some(before) = looking.take() {
            before.abort();
        }
        let Some(time) = time.filter(|time| !film.index().knows(*time)) else {
            return;
        };
        let turn = stream.turns.load(Ordering::Relaxed);
        let looks = self.runtime.spawn({
            let stream = stream.clone();
            async move {
                let aim = || {
                    // They may have let go meanwhile.
                    if stream.turns.load(Ordering::Relaxed) == turn {
                        session.aim(stream.needed_at(time, AIM));
                    }
                };
                // About where it is shows long before the keyframe is found.
                if film.approach(time, Role::Lookup).await.is_ok() {
                    aim();
                }
                if film.find(time, Role::Lookup).await.is_ok() {
                    aim();
                }
            }
        });
        *looking = Some(looks.abort_handle());
    }

    /// The file plays for `duration` seconds, as far as is known: it may not
    /// say so itself.
    pub fn lasts(&self, id: u32, duration: f64) {
        if let Some(stream) = self.stream(id) {
            stream.lasts(duration);
        }
    }

    /// The player is sent to `time`, to play at the speed `rate` from there:
    /// what it needs for that comes first, and where it was, nothing is
    /// fetched any more. Its [`session`](Self::session) tells when that is here.
    pub fn go(&self, id: u32, time: f64, rate: f64) {
        let Some(stream) = self.stream(id) else {
            return;
        };
        *stream.rate.lock().unwrap() = rate.max(SLOWEST);
        let turn = stream.turns.fetch_add(1, Ordering::Relaxed) + 1;
        let Some(session) = stream.session.clone() else {
            return;
        };
        session.finds(stream.goal(time).is_none());
        stream.go(time);
        let going = stream.clone();
        let task = self.runtime.spawn(async move {
            let still = || stream.turns.load(Ordering::Relaxed) == turn;
            if stream.contents.get().is_none() && stream.sought().is_none() {
                // Only its index tells where in the file it goes.
                stream.contents.wait().await;
                if still() {
                    stream.go(time);
                }
            }
            if let Some(film) = stream.film.get()
                && !film.index().knows(time)
            {
                // It has none, and the player finds the place as it reads. About
                // where that is shows earlier, and with it most of what is needed
                // there. What tells the keyframe is asked for before the rest.
                let role = session.guide();
                let about = film.approach(time, role).await.is_ok() && film.index().nears(time);
                let go = async {
                    if about && still() {
                        stream.go(time);
                    }
                };
                let (found, ()) = tokio::join!(biased; film.find(time, role), go);
                if let Err(error) = found {
                    log::debug!("the place was not found: {error}");
                }
                if still() {
                    stream.go(time);
                }
            }
            if still() {
                session.finds(false);
            }
            if !session.awaits() {
                return;
            }
            // How much it needs depends on the line, which shows what it can
            // do in the meantime.
            session.known().await;
            let mut awaited: Option<Goal> = None;
            while still() && session.awaits() {
                if let Some(goal) = stream.goal(time)
                    && awaited.as_ref().is_none_or(|awaited| goal.matters(awaited))
                {
                    session.revise(goal.clone());
                    awaited = Some(goal);
                }
                sleep(JUDGED_EVERY).await;
            }
        });
        // What is looked for at the place before comes to nothing.
        let before = going.going.lock().unwrap().replace(task.abort_handle());
        if let Some(before) = before {
            before.abort();
        }
    }

    /// Where to go when the user drags to `time`, if up to `slack` seconds
    /// off is as good.
    ///
    /// To show a moment, a player needs everything from the keyframe before
    /// it, up to ten seconds of film. Where that takes long to come it goes to
    /// the nearest keyframe itself, which is also what the picture over the
    /// seek bar shows.
    pub fn landing(&self, id: u32, time: f64, slack: f64) -> f64 {
        let landing = || {
            let stream = self.stream(id)?;
            let (session, index) = stream.session.as_ref().zip(stream.exact())?;
            if !index.knows(time) {
                return None;
            }
            let nearest = index.nearest(time).time + EDGE;
            let way = index.stretch(time, 0.0);
            let worth = (nearest - time).abs() <= slack && session.takes(way)? > SHORT;
            worth.then_some(nearest)
        };
        landing().unwrap_or(time)
    }

    /// Where a film that was left at `time` goes on: there, or at the keyframe
    /// before, where all from that one on would take long to come. It waits
    /// for the index, which the player needs as well.
    pub async fn resume(&self, id: u32, time: f64) -> f64 {
        let Some(stream) = self.stream(id) else {
            return time;
        };
        let _ = timeout(INDEX_FOR, async {
            if stream.sought().is_none() {
                stream.contents.wait().await;
            }
            if let Some((film, session)) = stream.film.get().zip(stream.session.as_ref()) {
                let _ = film.find(time, session.guide()).await;
            }
        })
        .await;
        let Some((session, index)) = stream.session.as_ref().zip(stream.exact()) else {
            return time;
        };
        let before = index.point(time).time + EDGE;
        let far = session.may_take(index.stretch(time, 0.0)) > SHORT;
        match far && index.knows(time) && before < time && time - before <= AGAIN {
            true => before,
            false => time,
        }
    }

    /// The player is about to end: it is not to wait for anything any more.
    pub fn let_go(&self, id: u32) {
        if let Some(session) = self.stream(id).and_then(|stream| stream.session.clone()) {
            session.let_go();
        }
    }

    /// Its file, for what that knows of the player of [`descriptor`](Self::descriptor):
    /// whether it had better pause until there is enough to go on, as
    /// [`held`](Session::held) tells, or had better not be sent there yet, as
    /// [`is_far`](Session::is_far) does.
    pub fn session(&self, id: u32) -> Option<Session> {
        self.stream(id)?.session.clone()
    }

    /// The stream as a file, if it can be read in any order: for the player,
    /// or for taking pictures out of it next to that. There is none for that of a film on
    /// this device which had better be read itself.
    pub fn descriptor(&self, id: u32, role: Role) -> Option<StreamFile> {
        let stream = self.stream(id)?;
        if let Some(film) = stream.film.get().filter(|film| role == Role::Player || film.is_for_looks()) {
            return film.read(role).ok().map(Box::new).map(StreamFile::Remuxed);
        }
        let session = stream.session.clone()?;
        Some(StreamFile::Plain(Box::new(Descriptor::new(session, role))))
    }

    /// How long a film plays, if it is one of those that pictures had better be
    /// taken out of with [`keyframe`](Self::keyframe). It waits until that is
    /// known.
    pub async fn cuts(&self, id: u32) -> Option<f64> {
        let stream = self.stream(id)?;
        stream.place()?;
        match stream.sought() {
            Some(film) => Some(film.index().duration),
            None => Some(stream.soon().await?.cuts()?.duration),
        }
    }

    /// The keyframe a player starts from to show `time`, as a film of nothing
    /// else. To take a picture out of a Matroska, Android reads much more of it
    /// than that.
    pub async fn keyframe(&self, id: u32, time: f64, role: Role) -> Result<Option<Vec<u8>>> {
        let stream = self.stream(id).ok_or(Error::Closed)?;
        let Some(place) = stream.place() else {
            return Ok(None);
        };
        let source = place.source(role)?;
        if let Some(film) = stream.sought() {
            film.find(time, role).await?;
            return stream.told().await.cut(&source, film.index().point(time)).await;
        }
        stream.soon().await.ok_or(Error::Timeout)?.keyframe(&source, time).await
    }

    pub fn progress(&self, id: u32, time: f64) -> Option<Progress> {
        let stream = self.stream(id)?;
        let Some(session) = &stream.session else {
            return Some(Progress::default());
        };
        let status = session.status();
        let bitrate = stream.with_index(|index| index.bitrate(time, AHEAD));
        Some(Progress {
            buffered: stream.with_index(|index| index.times(&status.buffered)).unwrap_or_default(),
            speed: status.speed,
            fastest: bitrate
                .zip(status.capacity)
                .filter(|(bitrate, _)| *bitrate > 0.0)
                .map(|(bitrate, capacity)| capacity / bitrate),
            waiting: status.waiting,
            wait: status.wait.map(|wait| wait.as_secs_f64()),
            trouble: status.trouble,
            failed: status.failed,
        })
    }

    /// In how many seconds a player that is sent to `time` can go on there, when the
    /// server gives the file from its beginning only: everything before that has to come
    /// first. `None` for others, which are asked for any place.
    pub fn comes(&self, id: u32, time: f64) -> Option<f64> {
        let stream = self.stream(id)?;
        let session = stream.session.as_ref().filter(|session| session.comes_in_order())?;
        // No player finds a place in it without its index, which may be the last to come.
        let needed = stream.exact().map(|index| index.stretch(time, AIM));
        Some(session.may_take(needed.unwrap_or(0..session.size())).as_secs_f64())
    }

    /// An address of the stream for taking pictures out of it next to the
    /// player, if it can be read in any order.
    pub fn look(&self, id: u32) -> Option<String> {
        let stream = self.stream(id)?;
        stream.session.as_ref()?;
        Some(stream.address.as_ref()?.look())
    }

    /// What the file says of itself. It waits until that was read. `None` for
    /// a stream that cannot be read next to its player.
    pub async fn contents(&self, id: u32) -> Option<Contents> {
        let stream = self.stream(id)?;
        stream.session.as_ref()?;
        // Closing the stream ends the reading, too.
        Some(stream.told().await.clone())
    }

    /// What the subtitles inside the file with the number `track` say around
    /// `time`, as far as that is here, and what they are. `None` when there are
    /// no such subtitles.
    pub async fn texts(&self, id: u32, track: u32, time: f64) -> Option<(Subtitle, Said)> {
        let stream = self.stream(id)?;
        let session = stream.session.as_ref()?;
        let contents = stream.told().await;
        let mut readings = stream.readings.lock().await;
        // With its index it is known where they are.
        let known = stream.contents.get().is_some_and(|all| std::ptr::eq(all, contents));
        readings.retain(|(_, with), _| *with == known);
        let reading = match readings.entry((track, known)) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(Reading::new(contents, track)?),
        };
        let said = reading.around(time, session).await;
        Some((reading.track().clone(), said))
    }

    /// Ends a stream. What it fetched stays in the cache.
    pub fn close(&self, id: u32) {
        let stream = self.open.lock().unwrap().remove(&id);
        if let Some(stream) = stream {
            if let Some(address) = &stream.address {
                self.server.remove(address);
            }
            if let Some(session) = &stream.session {
                if session.comes_in_order() {
                    self.linger(session);
                }
                session.close();
            }
        }
    }

    /// Leaves a session open for a moment longer.
    fn linger(&self, session: &Session) {
        let Some(session) = session.again() else {
            return;
        };
        self.parting.lock().unwrap().push(session);
        let parting = self.parting.clone();
        self.runtime.spawn(async move {
            sleep(LINGERS).await;
            // All of them stay for as long, so that this one is the first.
            let session = parting.lock().unwrap().remove(0);
            session.close();
        });
    }
}

/// The film of a stream, if it is a Matroska, and one that a player who `can` do so much gets
/// in another way than it is.
async fn matroska(session: &Session, can: Can) -> Option<Arc<Remux>> {
    let place = Place::Stream(session.clone());
    let source = place.source(session.guide()).ok()?;
    is_matroska(&source).await.ok().filter(|is| *is)?;
    open_remux(place, can).await
}

/// Whether a player can jump in another film as it is.
async fn jumps(session: &Session) -> bool {
    let Ok(source) = Place::Stream(session.clone()).source(session.guide()) else {
        return true;
    };
    if !matches!(is_matroska(&source).await, Ok(true)) {
        return true;
    }
    let beginning = mkv::Beginning::read_until(&source, mkv::Beginning::has_index).await;
    beginning.ok().flatten().is_some_and(|beginning| beginning.has_index())
}

/// Opens a film for another wrapping, if it needs one.
async fn open_remux(place: Place, can: Can) -> Option<Arc<Remux>> {
    match Remux::open(place, can).await {
        Ok(film) => film.map(Arc::new),
        Err(error) => {
            log::debug!("no other wrapping: {error}");
            None
        }
    }
}

impl Stream {
    fn new(address: Option<Address>, session: Option<Session>) -> Self {
        Stream {
            address,
            session,
            file: None,
            film: OnceLock::new(),
            looking: Mutex::default(),
            going: Mutex::default(),
            turns: AtomicU32::new(0),
            begun: AtomicBool::new(false),
            rate: Mutex::new(1.0),
            sound: AtomicUsize::new(0),
            contents: SetOnce::new(),
            beginning: SetOnce::new(),
            even: Mutex::default(),
            readings: Default::default(),
        }
    }

    /// Where it is, if it can be read in any order.
    fn place(&self) -> Option<Place> {
        let stream = self.session.clone().map(Place::Stream);
        stream.or_else(|| self.file.clone().map(Place::File))
    }

    /// The film in another wrapping, if where its moments are is looked for as long as
    /// its own index is not here: it may never be.
    fn sought(&self) -> Option<&Arc<Remux>> {
        self.film.get().filter(|film| film.is_sought())
    }

    /// What the file says of itself, once that is known: without its index, if
    /// that has to be waited for.
    async fn told(&self) -> &Contents {
        select! {
            biased;
            contents = self.contents.wait() => contents,
            beginning = self.beginning.wait() => beginning,
        }
    }

    /// All it says, for who takes pictures. They are not worth waiting until the whole
    /// file is here.
    async fn soon(&self) -> Option<&Contents> {
        let known = self.contents.wait();
        match self.session.as_ref().is_some_and(Session::comes_in_order) {
            true => timeout(INDEX_FOR, known).await.ok(),
            false => Some(known.await),
        }
    }

    /// The index the file itself has, or what was found out where it has none.
    fn exact(&self) -> Option<Arc<Index>> {
        match self.film.get() {
            Some(film) => Some(film.index()),
            None => self.contents.get()?.index.clone(),
        }
    }

    fn lasts(&self, duration: f64) {
        if let Some(session) = &self.session
            && duration > 0.0
            && self.exact().is_none()
        {
            *self.even.lock().unwrap() = Some(Index::even(duration, session.size()));
        }
    }

    fn go(&self, time: f64) {
        let place = self.session.as_ref().zip(self.needed_at(time, AIM));
        let Some((session, range)) = place else {
            return;
        };
        session.go(range, self.goal(time));
        if let Some(pace) = self.with_index(|index| self.pace(index, time)) {
            session.set_pace(pace);
        }
    }

    /// How fast the player uses the file up at `time`.
    fn pace(&self, index: &Index, time: f64) -> Pace {
        let sound = self.sound.load(Ordering::Relaxed);
        let decoded = self.film.get().is_some_and(|film| film.decodes(sound));
        let contents = self.contents.get().or(self.beginning.get());
        let appetite = match self.session.as_ref().and_then(Session::steady) {
            Some(player) => Some(Appetite::steady(player.needs())),
            None => contents.map(|contents| contents.appetite(sound, decoded)),
        };
        Pace {
            bitrate: index.bitrate(time, AHEAD),
            rate: *self.rate.lock().unwrap(),
            appetite: appetite.unwrap_or_default(),
        }
    }

    /// What has to be here before the player goes on at `time`, on a line as
    /// it has shown itself so far.
    fn goal(&self, time: f64) -> Option<Goal> {
        let (session, index) = self.session.as_ref().zip(self.exact())?;
        if self.film.get().is_some() && !index.nears(time) {
            return None;
        }
        let mut pace = self.pace(&index, time);
        // What comes in the next seconds is all that matters here.
        pace.bitrate = index.bitrate(time, pace.appetite.soon());
        let start = start(session, pace);
        // At a keyframe it waits for what it needs by itself. Further on it
        // would begin with the sound, and skip the picture until that has
        // caught up.
        let far = time - index.point(time).time > CLOSE;
        let needed = index.stretch(time, start.film);
        let beyond = pace.appetite.beyond();
        let needed = needed.start..needed.end + beyond;
        // While it opens the file it takes in the beginning, wherever it is sent. It is not to
        // start before it can: Android's answers nobody until it gets there.
        let first = index.stretch(0.0, pace.appetite.opens());
        let opens = !self.begun.load(Ordering::Relaxed) && needed.start > first.start;
        let first = opens.then(|| first.start..first.end + 2 * beyond);
        let ranges = first.into_iter().chain([needed]).collect();
        Some(Goal { ranges, place: index.stretch(time, 0.0).end, pause: far || opens || start.pause })
    }

    /// What a player asks for to begin at `time`, and to play on for `more`
    /// seconds.
    fn needed_at(&self, time: f64, more: f64) -> Option<Range<u64>> {
        self.with_index(|index| index.stretch(time, more))
    }

    fn with_index<T>(&self, f: impl FnOnce(&Index) -> T) -> Option<T> {
        match self.exact() {
            Some(index) => Some(f(&index)),
            None => self.even.lock().unwrap().as_ref().map(f),
        }
    }
}

/// HLS and DASH, which players fetch themselves.
fn is_playlist(name: &str, kind: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let kind = kind.to_ascii_lowercase();
    name.ends_with(".m3u8") || name.ends_with(".mpd") || kind.contains("mpegurl") || kind.contains("dash+xml")
}

#[cfg(test)]
mod tests {
    use kadro_origin::{Conditions, Files, Origin};
    use tempfile::tempdir;

    use super::*;
    use crate::{Access, Http, HttpFile, index::texts::tests::film};

    #[tokio::test(flavor = "multi_thread")]
    async fn gives_the_subtitles_inside_a_stream() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("film.mkv"), film(true)).unwrap();
        let folder = Files::Folder(dir.path().to_owned());
        let origin = Origin::start(folder, Conditions::default()).await;
        let streams = Streams::start(None, 0).await.unwrap();
        let url = origin.url("/film.mkv").parse().unwrap();
        let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
        let id = streams.open(file, None, Config::default()).await.unwrap().id;
        // Its picture, and one it does not have.
        assert_eq!(streams.texts(id, 1, 0.0).await, None);
        assert_eq!(streams.texts(id, 9, 0.0).await, None);
        // They are there once the film is.
        let all = timeout(Duration::from_secs(5), async {
            loop {
                let (track, said) = streams.texts(id, 2, 49.0).await.unwrap();
                if said.until.is_infinite() {
                    return (track.number, said.texts);
                }
                sleep(Duration::from_millis(10)).await;
            }
        });
        let (number, texts) = all.await.unwrap();
        let words: Vec<_> = texts.iter().map(|text| str::from_utf8(&text.data).unwrap()).collect();
        assert_eq!((number, words), (2, vec!["long", "three", "four"]));
        streams.close(id);
        assert_eq!(streams.texts(id, 2, 49.0).await, None);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn tells_what_is_known_before_the_index_comes() {
        let dir = tempdir().unwrap();
        let all = film(true);
        std::fs::write(dir.path().join("film.mkv"), &all).unwrap();
        // Two seconds for all of it. The index is the last to come.
        let size = all.len() as u64;
        let line = Conditions { no_ranges: true, total: Some(size / 2), ..Conditions::default() };
        let origin = Origin::start(Files::Folder(dir.path().to_owned()), line).await;
        let streams = Streams::start(None, 0).await.unwrap();
        let url = origin.url("/film.mkv").parse().unwrap();
        let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
        let ready = streams.open(file, None, Config::default()).await.unwrap();
        assert!(ready.cached && ready.jumps);
        let id = ready.id;
        let told = streams.contents(id).await.unwrap();
        assert_eq!((told.tracks.len(), told.index), (3, None));
        assert!(streams.comes(id, 0.0).unwrap() > 0.0);
        // The index is waited for. Whoever plays the film from its beginning goes without.
        let mut player = streams.descriptor(id, Role::Player).unwrap();
        assert_eq!(player.read(0, &mut [0; 1000]).await, Ok(1000));
        sleep(Duration::from_millis(50)).await;
        assert_eq!(streams.progress(id, 0.0).unwrap().wait, None);
        // Not so who is after what comes last.
        let last = tokio::spawn(async move { player.read(size - 10, &mut [0; 10]).await });
        sleep(Duration::from_millis(50)).await;
        assert!(streams.progress(id, 0.0).unwrap().wait.is_some());
        let words = async |time: f64| {
            let (_, said) = streams.texts(id, 2, time).await.unwrap();
            let words = said.texts.iter().map(|text| str::from_utf8(&text.data).unwrap().to_owned());
            (words.collect::<Vec<_>>(), said.until.is_infinite())
        };
        assert!(!words(0.0).await.1);

        let stream = streams.stream(id).unwrap();
        timeout(Duration::from_secs(10), stream.contents.wait()).await.unwrap();
        assert!(streams.contents(id).await.unwrap().index.is_some());
        assert_eq!(streams.comes(id, 49.0), Some(0.0));
        let after = ["long", "three", "four"].map(str::to_owned).to_vec();
        assert_eq!(words(49.0).await, (after, true));
        assert_eq!(last.await.unwrap(), Ok(10));
        assert_eq!(origin.sent(), size);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cuts_keyframes_out_of_a_film() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("film.mkv");
        std::fs::write(&path, film(true)).unwrap();
        let folder = Files::Folder(dir.path().to_owned());
        let origin = Origin::start(folder, Conditions::default()).await;
        let streams = Streams::start(None, 0).await.unwrap();
        let url = origin.url("/film.mkv").parse().unwrap();
        let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
        let remote = streams.open(file, None, Config::default()).await.unwrap().id;
        let here = streams.cut_file(File::open(&path).unwrap()).await.unwrap();
        for id in [remote, here] {
            assert_eq!(streams.cuts(id).await, Some(60.0));
            let still = streams.keyframe(id, 12.0, Role::Glimpse).await.unwrap().unwrap();
            // The picture is most of it.
            assert!((9000..9500).contains(&still.len()), "{}", still.len());
            streams.close(id);
            assert_eq!(streams.keyframe(id, 12.0, Role::Glimpse).await, Err(Error::Closed));
        }
        // Others are not for that.
        std::fs::write(&path, b"this is no film, whatever its name says").unwrap();
        assert_eq!(streams.cut_file(File::open(&path).unwrap()).await, None);
    }

    #[test]
    fn tells_playlists_from_files() {
        assert!(is_playlist("live.M3U8", ""));
        assert!(is_playlist("x", "application/vnd.apple.mpegurl"));
        assert!(is_playlist("x", "application/x-mpegURL; charset=utf-8"));
        assert!(is_playlist("manifest.mpd", ""));
        assert!(!is_playlist("film.mp4", "video/mp4"));
    }
}
