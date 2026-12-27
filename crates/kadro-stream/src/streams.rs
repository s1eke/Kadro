//! The streams the app has open.

use std::{
    collections::HashMap,
    io,
    ops::Range,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use tokio::{runtime::Handle, sync::watch};

use crate::{
    Config, Descriptor, Disk, Error, Goal, HttpFile, Index, Opening, Pace, Result, Role, Session,
    descriptor::{GULP, enough},
    server::{Address, Server},
    source::{FileInfo, RemoteFile},
};

/// The seconds after the place aimed at that are fetched with it: enough for
/// a player to start on.
const AIM: f64 = 2.0;
/// How much faster than it is played a film has to come for a player to begin
/// with the least it can.
const FAST: f64 = 2.0;
/// How many seconds after a keyframe a player can begin and still have
/// picture and sound together.
const CLOSE: f64 = 1.0;
/// A wait nobody minds.
const SHORT: Duration = Duration::from_millis(300);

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
}

struct Stream {
    address: Option<Address>,
    session: Option<Session>,
    /// Where the player was sent before the index was read.
    sent: Mutex<Option<f64>>,
    /// How fast it is played.
    rate: Mutex<f64>,
    /// From the file itself.
    /// `None` in it: the file has none.
    index: OnceLock<Option<Index>>,
    /// Made up from the length the player tells, while there is no other.
    even: Mutex<Option<Index>>,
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
    pub async fn open(
        &self,
        file: HttpFile,
        name: Option<String>,
        config: Config,
    ) -> Result<Ready> {
        let direct = file.url().to_string();
        let file: Arc<dyn RemoteFile> = Arc::new(file);
        let opening = Session::open(file.clone(), self.disk.clone(), config).await?;
        let info = match &opening {
            Opening::Seekable(session) => session.info().clone(),
            Opening::Sequential(info) => info.clone(),
        };
        let name = name.or_else(|| info.name.clone());
        let shown = name.clone().unwrap_or_else(|| "video".into());
        let kind = info.content_type.as_deref().unwrap_or_default();
        if kind.starts_with("text/html") {
            return Err(Error::NotMedia);
        }
        if is_playlist(&shown, kind) {
            // Its segments have addresses of their own.
            return Ok(self.add(None, None, direct, name, &info));
        }
        Ok(match opening {
            Opening::Seekable(session) => {
                let address = self.server.serve(session.clone(), &shown);
                let url = address.url.clone();
                let ready = self.add(Some(address), Some(session), url, name, &info);
                self.read_index(ready.id);
                ready
            }
            Opening::Sequential(info) => {
                let address = self.server.serve_sequential(file, &info, &shown);
                let url = address.url.clone();
                self.add(Some(address), None, url, name, &info)
            }
        })
    }

    fn add(
        &self,
        address: Option<Address>,
        session: Option<Session>,
        url: String,
        name: Option<String>,
        info: &FileInfo,
    ) -> Ready {
        let id = {
            let mut next = self.next.lock().unwrap();
            *next += 1;
            *next - 1
        };
        let ready = Ready {
            id,
            url,
            name,
            size: info.size,
            cached: session.is_some(),
        };
        let stream = Stream {
            address,
            session,
            sent: Mutex::default(),
            rate: Mutex::new(1.0),
            index: OnceLock::new(),
            even: Mutex::default(),
        };
        self.open.lock().unwrap().insert(id, Arc::new(stream));
        ready
    }

    /// Reads the file's index next to the player, who needs the same bytes.
    fn read_index(&self, id: u32) {
        let Some(stream) = self.stream(id) else {
            return;
        };
        self.runtime.spawn(async move {
            let Some(session) = &stream.session else {
                return;
            };
            let index = Index::read(session).await.unwrap_or_else(|error| {
                if error != Error::Closed {
                    log::debug!("the index was not read: {error}");
                }
                None
            });
            let _ = stream.index.set(index);
            let sent = stream.sent.lock().unwrap().take();
            if let Some(time) = sent {
                stream.go(time);
            }
        });
    }

    fn stream(&self, id: u32) -> Option<Arc<Stream>> {
        self.open.lock().unwrap().get(&id).cloned()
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
        if playing.duration > 0.0 && stream.exact().is_none() {
            *stream.even.lock().unwrap() = Some(Index::even(playing.duration, session.size()));
        }
        let rate = playing.rate.max(0.25);
        *stream.rate.lock().unwrap() = rate;
        let bitrate = stream.with_index(|index| index.bitrate(playing.time));
        if let Some(bitrate) = bitrate {
            session.set_pace(Pace { bitrate, rate });
        }
    }

    /// The user holds the seek bar at `time`: what the player will ask for
    /// there is fetched now. `None` when they left it.
    pub fn aim(&self, id: u32, time: Option<f64>) {
        let Some(stream) = self.stream(id) else {
            return;
        };
        if let Some(session) = &stream.session {
            session.aim(time.and_then(|time| stream.needed_at(time, AIM)));
        }
    }

    /// The player is sent to `time`: what it needs there comes first, and
    /// where it was, nothing is fetched any more.
    pub fn go(&self, id: u32, time: f64) {
        if let Some(stream) = self.stream(id) {
            stream.go(time);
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
            // Not on its edge, where rounding leads to the one before.
            let nearest = index.nearest(time).time + 0.005;
            let way = index.stretch(time, 0.0);
            let worth = (nearest - time).abs() <= slack && session.takes(way)? > SHORT;
            worth.then_some(nearest)
        };
        landing().unwrap_or(time)
    }

    /// The player is about to end: it is not to wait for anything any more.
    pub fn let_go(&self, id: u32) {
        if let Some(session) = self.stream(id).and_then(|stream| stream.session.clone()) {
            session.let_go();
        }
    }

    /// Whether the player of [`descriptor`](Self::descriptor) had better
    /// pause until there is enough to go on, as it changes.
    pub fn held(&self, id: u32) -> Option<watch::Receiver<bool>> {
        Some(self.stream(id)?.session.as_ref()?.held())
    }

    /// The stream as a file, if it can be read in any order: for the player,
    /// or for taking pictures out of it next to that.
    pub fn descriptor(&self, id: u32, role: Role) -> Option<Descriptor> {
        let session = self.stream(id)?.session.clone()?;
        Some(Descriptor::new(session, role))
    }

    pub fn progress(&self, id: u32, time: f64) -> Option<Progress> {
        let stream = self.stream(id)?;
        let Some(session) = &stream.session else {
            return Some(Progress::default());
        };
        let status = session.status();
        let bitrate = stream.with_index(|index| index.bitrate(time));
        Some(Progress {
            buffered: stream
                .with_index(|index| index.times(&status.buffered))
                .unwrap_or_default(),
            speed: status.speed,
            fastest: bitrate
                .zip(status.capacity)
                .filter(|(bitrate, _)| *bitrate > 0.0)
                .map(|(bitrate, capacity)| capacity / bitrate),
            waiting: status.waiting,
            trouble: status.trouble,
            failed: status.failed,
        })
    }

    /// An address of the stream for taking pictures out of it next to the
    /// player, if it can be read in any order.
    pub fn look(&self, id: u32) -> Option<String> {
        let stream = self.stream(id)?;
        stream.session.as_ref()?;
        Some(stream.address.as_ref()?.look())
    }

    /// Frames a second, when the file's index says so. It waits until the
    /// index was read.
    pub async fn frame_rate(&self, id: u32) -> Option<f64> {
        for _ in 0..100 {
            let stream = self.stream(id)?;
            stream.session.as_ref()?;
            if let Some(index) = stream.index.get() {
                return index.as_ref()?.frame_rate;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        None
    }

    /// Ends a stream. What it fetched stays in the cache.
    pub fn close(&self, id: u32) {
        let stream = self.open.lock().unwrap().remove(&id);
        if let Some(stream) = stream {
            if let Some(address) = &stream.address {
                self.server.remove(address);
            }
            if let Some(session) = &stream.session {
                session.close();
            }
        }
    }
}

impl Stream {
    /// The index the file itself has.
    fn exact(&self) -> Option<&Index> {
        self.index.get()?.as_ref()
    }

    fn go(&self, time: f64) {
        let Some(session) = &self.session else {
            return;
        };
        {
            let mut sent = self.sent.lock().unwrap();
            // Without the index, it is looked up as soon as that is read.
            *sent = self.index.get().is_none().then_some(time);
        }
        let Some(range) = self.needed_at(time, AIM) else {
            return;
        };
        let goal = self.exact().map(|index| {
            let rate = *self.rate.lock().unwrap();
            let slow = session.headroom().is_some_and(|headroom| headroom < FAST);
            // At a keyframe it waits for what it needs by itself. Further on
            // it would begin with the sound, and skip the picture until that
            // has caught up.
            let far = time - index.point(time).time > CLOSE;
            Goal {
                range: index.stretch(time, if slow { enough(rate) } else { GULP }),
                pause: far || slow,
            }
        });
        session.go(range, goal);
    }

    /// What a player asks for to begin at `time`, and to play on for `more`
    /// seconds.
    fn needed_at(&self, time: f64, more: f64) -> Option<Range<u64>> {
        self.with_index(|index| index.stretch(time, more))
    }

    fn with_index<T>(&self, f: impl FnOnce(&Index) -> T) -> Option<T> {
        match self.exact() {
            Some(index) => Some(f(index)),
            None => self.even.lock().unwrap().as_ref().map(f),
        }
    }
}

/// HLS and DASH, which players fetch themselves.
fn is_playlist(name: &str, kind: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let kind = kind.to_ascii_lowercase();
    name.ends_with(".m3u8")
        || name.ends_with(".mpd")
        || kind.contains("mpegurl")
        || kind.contains("dash+xml")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_playlists_from_files() {
        assert!(is_playlist("live.M3U8", ""));
        assert!(is_playlist("x", "application/vnd.apple.mpegurl"));
        assert!(is_playlist("x", "application/x-mpegURL; charset=utf-8"));
        assert!(is_playlist("manifest.mpd", ""));
        assert!(!is_playlist("film.mp4", "video/mp4"));
    }
}
