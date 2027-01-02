//! All the videos in a folder and in those below it, here or on a server.
//!
//! On a network that takes its time. So the app is told meanwhile of those that are there already,
//! and at once of those that were there the last time.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use kadro_files::walk::{Found, Walk};
use kadro_stream::{Drive, Error};
use nsh_core::prelude::*;
use tokio::{
    sync::Semaphore,
    task::{JoinHandle, JoinSet},
    time::sleep,
};

use crate::{
    browser::{Listing, OnServer, entry_of_file, known, on_server, shown_of, way_to},
    core::{Core, core},
    system::joined,
    values::{Entry, Failure, Place, PlaceKind},
};

/// How often the app is asked whether it still waits.
const OFTEN: Duration = Duration::from_millis(300);

/// How deep folders on a server are looked through. There may be a link in them that leads round in
/// a circle, and not all of those can be told.
const DEEPEST: usize = 16;

/// So many folders a file server is asked about at a time. They go over one connection.
const AT_ONCE: usize = 16;

/// How long a server is asked again for a folder that it did not give.
const PATIENCE: Duration = Duration::from_secs(5);

/// The most walks of which is kept what they found.
const KEPT: usize = 4;

/// Hears what there is by now, or nothing new. It says whether the rest is still waited for.
pub type Hears<T> = Callback<Option<T>, bool>;

/// What was found in the folders that were looked through last, the latest at the end: nothing of
/// what Kadro remembers of the videos, which changes.
#[derive(Default)]
pub struct Walks(Mutex<Vec<(String, Arc<Vec<Entry>>)>>);

impl Walks {
    fn find(&self, folders: &str) -> Option<Arc<Vec<Entry>>> {
        let kept = self.0.lock().unwrap();
        kept.iter().find(|(name, _)| name == folders).map(|(_, found)| found.clone())
    }

    fn keep(&self, folders: String, found: Arc<Vec<Entry>>) {
        let mut kept = self.0.lock().unwrap();
        kept.retain(|(name, _)| *name != folders);
        if kept.len() == KEPT {
            kept.remove(0);
        }
        kept.push((folders, found));
    }

    /// A server is another one now, or gone.
    pub fn forget(&self) {
        self.0.lock().unwrap().clear();
    }
}

/// A folder that is shown whole.
enum Folder {
    Here(String),
    There(Box<OnServer>),
}

impl Folder {
    async fn at(place: Place) -> Result<Self, Failure> {
        match place.kind {
            PlaceKind::File => Ok(Folder::Here(place.path)),
            _ => Ok(Folder::There(Box::new(on_server(&place).await?))),
        }
    }

    fn place(&self, path: &str) -> Place {
        match self {
            Folder::Here(_) => Place::file(path),
            Folder::There(folder) => folder.place(path),
        }
    }

    /// What it goes by. A server's own folder has two paths.
    fn name(&self) -> String {
        match self {
            Folder::Here(path) => path.clone(),
            Folder::There(folder) => {
                let Place { source, path, .. } = folder.place(&folder.path);
                format!("{}:{path}", source.unwrap_or_default())
            }
        }
    }

    fn listing(&self, core: &Core, videos: Vec<Entry>, more: bool) -> Result<Listing, Failure> {
        let way = match self {
            Folder::Here(path) => way_to(Path::new(path)),
            Folder::There(folder) => folder.way(),
        };
        Ok(Listing { way, entries: known(core, videos)?, more })
    }

    /// The videos that a walk through it found so far, and where it looked for them.
    fn videos(&self, walk: &Walk) -> (Vec<Entry>, Vec<Place>) {
        let (videos, folders) = walk.videos();
        let videos = videos.into_iter().map(|video| match self {
            Folder::Here(_) => entry_of_file(video),
            Folder::There(folder) => folder.entry(video),
        });
        (videos.collect(), folders.iter().map(|path| self.place(path)).collect())
    }

    /// Looks into the folder itself. Whether that can be done is all there is to say of it if not.
    async fn begin(&self, core: &Arc<Core>) -> Result<Walk, Failure> {
        match self {
            Folder::Here(path) => {
                let path = path.clone();
                joined(blocking(move || Ok(kadro_files::below(&path)?)).await)
            }
            Folder::There(folder) => {
                let listed = folder.list(core).await?;
                let entry = kadro_files::Entry {
                    name: String::new(),
                    path: folder.path.clone(),
                    folder: true,
                    size: None,
                    modified: None,
                };
                let walk = Walk::within(DEEPEST, usize::MAX, [found(entry)]);
                if let Some(look) = walk.where_next() {
                    walk.tell(look, Some(shown_of(listed).into_iter().map(found).collect()));
                }
                Ok(walk)
            }
        }
    }

    /// Goes through all that is below it.
    fn go_on(&self, core: &Arc<Core>, walk: Arc<Walk>) -> JoinHandle<Result<(), Failure>> {
        match self {
            Folder::Here(_) => finish(walk),
            Folder::There(folder) => {
                let (core, drive) = (core.clone(), folder.drive().clone());
                core.runtime.spawn(async move { Ok(go_through(&core, &drive, &walk).await?) })
            }
        }
    }
}

/// Goes through what is left of a walk on this device.
fn finish(walk: Arc<Walk>) -> JoinHandle<Result<(), Failure>> {
    blocking(move || {
        kadro_files::finish(&walk);
        Ok(())
    })
}

/// Something in a folder on a server. Nothing but its path tells where it is.
fn found(entry: kadro_files::Entry) -> Found {
    Found { at: PathBuf::from(&entry.path), entry }
}

/// Goes through what is left of a walk on a server. What is closed to the user is left out. If the
/// server is gone the walk ends.
async fn go_through(core: &Arc<Core>, drive: &Drive, walk: &Walk) -> Result<(), Error> {
    let most = match drive {
        // Each takes a connection.
        Drive::Dav(_) => core.connections().unwrap_or(4),
        Drive::Smb(_) | Drive::Nfs(_) => AT_ONCE,
    };
    let asks = Arc::new(Asks { most: Mutex::new(most), turns: Semaphore::new(most) });
    let mut looks = JoinSet::new();
    loop {
        while looks.len() < most
            && let Some(look) = walk.where_next()
        {
            let (core, drive, asks) = (core.clone(), drive.clone(), asks.clone());
            looks.spawn(async move {
                let listed = asks.list(&core, &drive, &look.path).await;
                (look, listed.map(|listed| shown_of(listed).into_iter().map(found).collect()))
            });
        }
        let Some(looked) = looks.join_next().await else {
            return Ok(());
        };
        match looked {
            Ok((look, Ok(found))) => walk.tell(look, Some(found)),
            Ok((_, Err(error))) if is_lost(&error) => {
                walk.stop();
                return Err(error);
            }
            Ok((look, Err(error))) => {
                log::debug!("a folder is left out: {error}");
                walk.tell(look, None);
            }
            Err(error) => {
                log::error!("a folder was not looked into: {error}");
                walk.stop();
                return Err(Error::Closed);
            }
        }
    }
}

/// What a server is asked at the same time.
struct Asks {
    /// So much, and less each time it says that this is too much.
    most: Mutex<usize>,
    turns: Semaphore,
}

impl Asks {
    /// What is in a folder. It is asked for again where that may help.
    async fn list(&self, core: &Core, drive: &Drive, path: &str) -> Result<Vec<kadro_stream::Entry>, Error> {
        let (mut spent, mut pause) = (Duration::ZERO, Duration::from_millis(500));
        loop {
            let turn = self.turns.acquire().await.map_err(|_| Error::Closed)?;
            // A film that plays has the line for itself.
            while core.plays() {
                sleep(OFTEN).await;
            }
            let began = Instant::now();
            let listed = drive.list(path).await;
            spent += began.elapsed() + pause;
            match listed {
                Err(error) if error.is_transient() && spent < PATIENCE => {
                    log::debug!("a folder is asked for again: {error}");
                    if error == Error::Busy && self.takes_less() {
                        turn.forget();
                    }
                }
                listed => return listed,
            }
            sleep(pause).await;
            pause *= 2;
        }
    }

    /// Whether there is anything to take away: one at a time it has to bear.
    fn takes_less(&self) -> bool {
        let mut most = self.most.lock().unwrap();
        let less = *most > 1;
        *most -= usize::from(less);
        less
    }
}

/// Whether a server will not tell of any other folder either.
fn is_lost(error: &Error) -> bool {
    // With 502 another one in front of it says that it is gone.
    matches!(error, Error::Unreachable(_) | Error::Timeout | Error::Busy | Error::Closed | Error::Status(502))
}

/// Tells the app something. It fails if nobody waits any more.
async fn tell<T: JsValue + 'static>(hears: &Hears<T>, news: Option<T>) -> Result<(), Failure> {
    match hears.call_async(news).await {
        Ok(true) => Ok(()),
        _ => Err(Failure::new("closed", "nobody waits for the videos any more")),
    }
}

/// Waits until a walk has gone to its `end`, as long as somebody else does. Now and then it asks
/// for `news` to tell.
async fn attend<T: JsValue + 'static>(
    walk: &Walk,
    mut end: JoinHandle<Result<(), Failure>>,
    hears: &Hears<T>,
    mut news: impl AsyncFnMut() -> Result<Option<T>, Failure>,
) -> Result<(), Failure> {
    loop {
        tokio::select! {
            ended = &mut end => return joined(ended),
            () = timer(OFTEN) => {}
        }
        let told = match news().await {
            Ok(news) => tell(hears, news).await,
            Err(error) => Err(error),
        };
        if told.is_err() {
            walk.stop();
            return told;
        }
    }
}

/// All the videos in the folder at `place` and in those below it. `hears` is told of them as they
/// are found, or of those that were there the last time.
pub async fn all(place: Place, hears: Hears<Listing>) -> Result<Listing, Failure> {
    let (core, folder) = (core()?, Arc::new(Folder::at(place).await?));
    let listed = |videos: Vec<Entry>, more: bool| {
        let (core, folder) = (core.clone(), folder.clone());
        async move { joined(blocking(move || folder.listing(&core, videos, more)).await) }
    };
    let before = core.walks.find(&folder.name());
    if let Some(before) = &before {
        tell(&hears, Some(listed(before.to_vec(), false).await?)).await?;
    }
    let began = Instant::now();
    let walk = Arc::new(folder.begin(&core).await?);
    let so_far = || {
        let (folder, walk) = (folder.clone(), walk.clone());
        async move { blocking(move || folder.videos(&walk).0).await.unwrap_or_default() }
    };
    // The app goes through the whole list whenever it gets one: that is more and more seldom.
    let mut next = OFTEN;
    let ended = attend(&walk, folder.go_on(&core, walk.clone()), &hears, async || {
        if before.is_some() || began.elapsed() < next {
            return Ok(None);
        }
        let videos = so_far().await;
        if videos.is_empty() {
            return Ok(None);
        }
        next = began.elapsed() * 2;
        listed(videos, true).await.map(Some)
    });
    if let Err(error) = ended.await {
        // What was found does not go with the server.
        let videos = if before.is_none() { so_far().await } else { Vec::new() };
        if !videos.is_empty() {
            tell(&hears, Some(listed(videos, true).await?)).await?;
        }
        return Err(error);
    }
    let listing = blocking(move || {
        let (videos, folders) = folder.videos(&walk);
        core.covers.only(&folders, videos.iter().map(|video| &video.place));
        core.walks.keep(folder.name(), Arc::new(videos.clone()));
        folder.listing(&core, videos, false)
    });
    joined(listing.await)
}

/// The newest `count` videos in these folders on this device and in those below them. `hears` is
/// told at once of those that were it the last time.
pub async fn newest(
    folders: Vec<String>,
    count: usize,
    hears: Hears<Vec<Entry>>,
) -> Result<Vec<Entry>, Failure> {
    let core = core()?;
    let name = format!("newest {count}\n{}", folders.join("\n"));
    if let Some(before) = core.walks.find(&name) {
        let core = core.clone();
        let before = joined(blocking(move || known(&core, before.to_vec())).await)?;
        tell(&hears, Some(before)).await?;
    }
    let paths: Vec<PathBuf> = folders.into_iter().map(PathBuf::from).collect();
    let (paths, walk) = joined(
        blocking(move || {
            let walk = kadro_files::among(&paths);
            Ok((paths, Arc::new(walk)))
        })
        .await,
    )?;
    attend(&walk, finish(walk.clone()), &hears, async || Ok(None)).await?;
    let found = blocking(move || {
        let videos = kadro_files::newest(&walk, count);
        if videos.is_empty() {
            paths.iter().try_for_each(|path| path.metadata().map(drop))?;
        }
        let videos: Vec<Entry> = videos.into_iter().map(entry_of_file).collect();
        core.walks.keep(name, Arc::new(videos.clone()));
        known(&core, videos)
    });
    joined(found.await)
}

#[cfg(test)]
mod tests {
    use kadro_origin::{Conditions, Files, Origin};
    use kadro_stream::Access;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpStream,
    };

    use super::*;
    use crate::core::start;

    /// A server with 30 folders, each with a film and a folder that has another one.
    async fn server(conditions: Conditions) -> Origin {
        let films = (10..40).flat_map(|n| [format!("/{n}/1.mkv"), format!("/{n}/Extras/2.mkv")]);
        Origin::start(Files::Made(films.map(|film| (film, 1000)).collect()), conditions).await
    }

    /// Goes through such a server, while `meanwhile` happens to it.
    fn walked<T>(
        conditions: Conditions,
        meanwhile: impl AsyncFnOnce(&Origin) -> T,
    ) -> (Result<(), Error>, Vec<String>, Origin) {
        let core = start(None, None).unwrap();
        core.runtime.block_on(async {
            let origin = server(conditions).await;
            let drive = Drive::new(core.http.clone(), &origin.url("/"), Access::default()).unwrap();
            let top = drive.list("/").await.unwrap();
            let walk = Walk::within(DEEPEST, usize::MAX, shown_of(top).into_iter().map(found));
            let (ended, _) = tokio::join!(go_through(&core, &drive, &walk), meanwhile(&origin));
            (ended, walk.videos().0.into_iter().map(|video| video.path).collect(), origin)
        })
    }

    #[test]
    fn finds_all_there_is_on_a_server() {
        let conditions = Conditions { delay: Duration::from_millis(5), ..Conditions::default() };
        let (ended, videos, origin) = walked(conditions, async |_| {});
        assert_eq!(ended, Ok(()));
        assert_eq!(videos.len(), 60);
        assert_eq!(videos[..3], ["/10/1.mkv", "/10/Extras/2.mkv", "/11/1.mkv"]);
        // No more connections than for a film.
        assert_eq!((origin.most_active(), origin.connections() <= 4), (4, true));
    }

    #[test]
    fn leaves_out_a_folder_that_a_server_does_not_give() {
        let conditions = Conditions { delay: Duration::from_millis(20), ..Conditions::default() };
        let (ended, videos, _) = walked(conditions, async |origin| {
            // It was there when what it is in was looked into.
            let mut line = TcpStream::connect(origin.address).await.unwrap();
            line.write_all(b"DELETE /39/ HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").await.unwrap();
            line.read_to_end(&mut Vec::new()).await.unwrap();
        });
        assert_eq!((ended, videos.len()), (Ok(()), 58));
    }

    #[test]
    fn asks_no_more_at_a_time_than_a_server_bears() {
        let conditions =
            Conditions { delay: Duration::from_millis(5), most_requests: Some(1), ..Conditions::default() };
        let (ended, videos, origin) = walked(conditions, async |_| {});
        assert_eq!((ended, videos.len()), (Ok(()), 60));
        // It learns that soon.
        let refused = origin.served().iter().filter(|served| served.status == 503).count();
        assert!((1..10).contains(&refused), "{refused} were too many");
    }

    #[test]
    fn keeps_what_it_found_when_the_server_goes_down() {
        let conditions = Conditions { delay: Duration::from_millis(5), ..Conditions::default() };
        let (ended, videos, _) = walked(conditions, async |origin| {
            while origin.served().len() < 30 {
                sleep(Duration::from_millis(1)).await;
            }
            origin.change(|conditions| conditions.down = true);
        });
        assert_eq!(ended, Err(Error::Status(502)));
        assert!((20..40).contains(&videos.len()), "{} videos", videos.len());
    }
}
