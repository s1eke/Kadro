//! The way through folders and those below them, several at a time.
//!
//! What is on the network takes as long for a folder with nothing in it as for a full one: nearly
//! all of that goes into waiting for its answers. Asked about many at once it gives them all in the
//! time of one.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    thread,
};

use crate::{Entry, is_video};

/// Something in a folder.
#[derive(Clone, Debug)]
pub struct Found {
    pub entry: Entry,
    /// Where it is, whichever links lead there, as far as that can be told.
    pub at: PathBuf,
}

impl Found {
    /// Whether it is a video, or may have some in it.
    fn is_sought(&self) -> bool {
        self.entry.folder || is_video(&self.entry.name)
    }

    fn is_like(&self, other: &Found) -> bool {
        let about = |entry: &Entry| (entry.folder, entry.size, entry.modified);
        self.entry.name == other.entry.name && about(&self.entry) == about(&other.entry)
    }
}

/// A folder to look into.
#[derive(Clone, Debug)]
pub struct Look {
    pub path: String,
    pub at: PathBuf,
    /// The one it is in.
    above: Option<PathBuf>,
    /// How many others it is below.
    depth: usize,
}

impl Look {
    /// Whether the walk began with it.
    pub fn is_first(&self) -> bool {
        self.depth == 0
    }
}

/// What is in a folder: its videos, and then the folders in it.
struct List {
    /// What the folder was called when it was looked into.
    path: String,
    above: Option<PathBuf>,
    found: Vec<Found>,
}

/// A walk through files and folders and all that is below them, for videos. It tells [where to look
/// next](Walk::where_next), and has to be [told](Walk::tell) what is there: folders here and those
/// on a server are not asked alike. Many may do that at once.
pub struct Walk {
    so_far: Mutex<SoFar>,
    /// There is something to do for those who wait, or nothing any more.
    told: Condvar,
}

struct SoFar {
    /// So many folders deep.
    deepest: usize,
    /// So many videos are enough.
    most: usize,
    /// Where it begins.
    begins: Vec<Found>,
    /// What is in the folders that were looked into, by where they are. Nothing for those that let
    /// nobody in.
    lists: HashMap<PathBuf, Option<List>>,
    /// Those and the ones to look into. A link may lead back to one above it.
    known: HashSet<PathBuf>,
    /// Those to look into, the next one last.
    left: Vec<Look>,
    /// So many are being looked into.
    looking: usize,
    /// So many threads wait for one.
    idle: usize,
    videos: usize,
    /// Nobody waits for the rest.
    stopped: bool,
}

impl Walk {
    /// One through all there is.
    pub fn through(begins: impl IntoIterator<Item = Found>) -> Self {
        Walk::within(usize::MAX, usize::MAX, begins)
    }

    /// One that goes no more than so many folders deep, and ends once it has so many videos.
    pub fn within(deepest: usize, most: usize, begins: impl IntoIterator<Item = Found>) -> Self {
        let begins: Vec<_> = begins.into_iter().filter(Found::is_sought).collect();
        let mut so_far = SoFar {
            deepest,
            most,
            begins: Vec::new(),
            lists: HashMap::new(),
            known: HashSet::new(),
            left: Vec::new(),
            looking: 0,
            idle: 0,
            videos: begins.iter().filter(|found| !found.entry.folder).count(),
            stopped: false,
        };
        so_far.add(&begins, None, 0);
        so_far.begins = begins;
        Walk { so_far: Mutex::new(so_far), told: Condvar::new() }
    }

    fn so_far(&self) -> MutexGuard<'_, SoFar> {
        self.so_far.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A folder to look into. What comes of it has to be told. If there is none now, those that are
    /// being looked into may bring some.
    pub fn where_next(&self) -> Option<Look> {
        self.so_far().where_next()
    }

    /// Takes what is in a folder, in order. Nothing if it is closed to the user, or gone.
    pub fn tell(&self, look: Look, found: Option<Vec<Found>>) {
        let mut so_far = self.so_far();
        so_far.tell(look, found);
        if so_far.is_over() {
            self.told.notify_all();
        }
        for _ in 0..so_far.left.len().min(so_far.idle) {
            self.told.notify_one();
        }
    }

    /// Ends it where it is: what is being looked into now makes no difference any more.
    pub fn stop(&self) {
        let mut so_far = self.so_far();
        so_far.left.clear();
        so_far.stopped = true;
        self.told.notify_all();
    }

    /// Goes to its end, with so many threads at the most. `look` tells what is in a folder.
    pub fn go(&self, at_once: usize, look: impl Fn(&Look) -> Option<Vec<Found>> + Sync) {
        // For one folder after the other it takes nobody else.
        while self.so_far().left.len() == 1
            && let Some(next) = self.where_next()
        {
            let found = look(&next);
            self.tell(next, found);
        }
        if self.so_far().is_over() {
            return;
        }
        let go_on = || {
            while let Some(next) = self.wait() {
                let found = look(&next);
                self.tell(next, found);
            }
        };
        thread::scope(|scope| {
            for _ in 1..at_once {
                scope.spawn(go_on);
            }
            go_on();
        });
    }

    /// The next folder, as soon as there is one. None once all is done.
    fn wait(&self) -> Option<Look> {
        let mut so_far = self.so_far();
        so_far.idle += 1;
        let waits = |so_far: &mut SoFar| so_far.left.is_empty() && !so_far.is_over();
        let mut so_far = self.told.wait_while(so_far, waits).unwrap_or_else(PoisonError::into_inner);
        so_far.idle -= 1;
        so_far.where_next()
    }

    /// The videos it has, each once: first those of a folder itself, then those of one folder in it
    /// after the other. As long as it goes on they are the ones that no others will come before.
    /// With them come the folders they were looked for in.
    pub fn videos(&self) -> (Vec<Entry>, Vec<String>) {
        self.so_far().videos()
    }
}

impl SoFar {
    fn is_over(&self) -> bool {
        self.stopped || (self.left.is_empty() && self.looking == 0)
    }

    fn where_next(&mut self) -> Option<Look> {
        let look = self.left.pop()?;
        self.looking += 1;
        Some(look)
    }

    /// Has the folders among these looked into, the first of them next.
    fn add(&mut self, found: &[Found], above: Option<&Path>, depth: usize) {
        if depth >= self.deepest {
            return;
        }
        for folder in found.iter().rev().filter(|found| found.entry.folder) {
            if self.known.insert(folder.at.clone()) {
                let (path, at) = (folder.entry.path.clone(), folder.at.clone());
                self.left.push(Look { path, at, above: above.map(Path::to_owned), depth });
            }
        }
    }

    fn tell(&mut self, look: Look, found: Option<Vec<Found>>) {
        self.looking -= 1;
        if self.stopped {
            return;
        }
        let found = found.map(|mut found| {
            found.retain(Found::is_sought);
            // A season's episodes before its extras.
            found.sort_by_key(|found| found.entry.folder);
            found
        });
        let found = found.filter(|found| !self.leads_back(&look, found));
        if let Some(found) = &found {
            self.videos += found.iter().filter(|found| !found.entry.folder).count();
            if self.videos >= self.most {
                self.left.clear();
            } else {
                self.add(found, Some(&look.at), look.depth + 1);
            }
        }
        let list = found.map(|found| List { path: look.path, above: look.above, found });
        self.lists.insert(look.at, list);
    }

    /// Whether a folder is one of those above it: a link leads back there. Servers do not tell of
    /// links, so it is known by what is in it. If that is one thing only it says too little. But
    /// where there is a video on the way round, something beside it leads on.
    fn leads_back(&self, look: &Look, found: &[Found]) -> bool {
        let says = |found: &Found| found.entry.size.is_some() || found.entry.modified.is_some();
        if found.len() < 2 || !found.iter().any(says) {
            return false;
        }
        let list_of = |at: &PathBuf| self.lists.get(at)?.as_ref();
        let mut above = look.above.as_ref().and_then(list_of);
        while let Some(list) = above {
            if list.found.len() == found.len() && list.found.iter().zip(found).all(|(a, b)| a.is_like(b)) {
                return true;
            }
            above = list.above.as_ref().and_then(list_of);
        }
        false
    }

    fn videos(&self) -> (Vec<Entry>, Vec<String>) {
        let (mut videos, mut folders) = (Vec::new(), Vec::new());
        let mut seen = HashSet::new();
        let mut left: Vec<(String, &Found)> =
            self.begins.iter().rev().map(|found| (found.entry.path.clone(), found)).collect();
        while let Some((path, found)) = left.pop() {
            if !seen.insert(&found.at) {
                continue;
            }
            if !found.entry.folder {
                videos.push(Entry { path, ..found.entry.clone() });
                continue;
            }
            let list = match self.lists.get(&found.at) {
                Some(Some(list)) => list,
                // What is in it comes before all the rest.
                None if !self.is_over() && self.known.contains(&found.at) => break,
                _ => continue,
            };
            // Who came by another way had other names for what is in it.
            let as_told = list.path == path;
            left.extend(list.found.iter().rev().filter_map(|found| {
                let path = match as_told {
                    true => found.entry.path.clone(),
                    false => Path::new(&path).join(&found.entry.name).to_str()?.to_owned(),
                };
                Some((path, found))
            }));
            folders.push(path);
        }
        videos.truncate(self.most);
        (videos, folders)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::{Duration, Instant},
    };

    use super::*;

    /// What a server tells of something: nothing but its path says where it is.
    fn told(path: &str, modified: u64) -> Found {
        let folder = path.ends_with('/');
        let name = path.trim_end_matches('/').rsplit('/').next().unwrap();
        let entry = Entry {
            name: name.to_owned(),
            path: path.to_owned(),
            folder,
            size: (!folder).then_some(1000),
            modified: Some(modified),
        };
        Found { entry, at: path.into() }
    }

    fn all(folder: &str, names: &[&str]) -> Option<Vec<Found>> {
        Some(names.iter().zip(1..).map(|(name, at)| told(&format!("{folder}{name}"), at)).collect())
    }

    fn paths(walk: &Walk) -> Vec<String> {
        walk.videos().0.into_iter().map(|video| video.path).collect()
    }

    #[test]
    fn tells_what_it_has_while_it_goes_on() {
        let walk = Walk::through([told("/", 0)]);
        let top = walk.where_next().unwrap();
        assert!(top.is_first() && walk.where_next().is_none());
        walk.tell(top, all("/", &["b/", "c/", "a.mkv", "d/"]));
        assert_eq!(paths(&walk), ["/a.mkv"]);
        let (b, c) = (walk.where_next().unwrap(), walk.where_next().unwrap());
        assert_eq!((&*b.path, &*c.path, c.is_first()), ("/b/", "/c/", false));
        // What comes before it is not known yet.
        walk.tell(c, all("/c/", &["1.mkv"]));
        assert_eq!(paths(&walk), ["/a.mkv"]);
        walk.tell(b, all("/b/", &["2.mkv", "notes.txt"]));
        assert_eq!(paths(&walk), ["/a.mkv", "/b/2.mkv", "/c/1.mkv"]);
        // A folder that lets nobody in holds nothing up.
        walk.tell(walk.where_next().unwrap(), None);
        assert!(walk.where_next().is_none());
        assert_eq!(walk.videos().1, ["/", "/b/", "/c/"]);
    }

    #[test]
    fn looks_into_many_folders_at_once() {
        let walk = Walk::through([told("/", 0)]);
        let (now, most, began) = (AtomicUsize::new(0), AtomicUsize::new(0), Instant::now());
        // The first two have many more in them.
        walk.go(8, |look| match look.path.len() {
            1 => all("/", &["a/", "b/"]),
            3 => all(&look.path, &["1/", "2/", "3/", "4/", "5/", "6/"]),
            _ => {
                most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                while most.load(Ordering::SeqCst) < 8 && began.elapsed() < Duration::from_secs(10) {
                    thread::sleep(Duration::from_millis(1));
                }
                now.fetch_sub(1, Ordering::SeqCst);
                all(&look.path, &["film.mkv"])
            }
        });
        assert_eq!((paths(&walk).len(), most.into_inner()), (12, 8));
    }

    #[test]
    fn ends_once_nobody_waits_for_it() {
        let walk = Walk::through([told("/", 0)]);
        let looks = AtomicUsize::new(0);
        walk.go(4, |look| {
            let number = looks.fetch_add(1, Ordering::Relaxed);
            if number == 20 {
                walk.stop();
            }
            // There is no end to these.
            all(&look.path, &[&format!("{number} a/"), &format!("{number} b/")])
        });
        assert!((21..30).contains(&looks.into_inner()));
    }

    #[test]
    fn has_all_it_found_when_it_is_stopped() {
        let walk = Walk::through([told("/", 0)]);
        walk.tell(walk.where_next().unwrap(), all("/", &["a/", "b/", "c/"]));
        let (a, b) = (walk.where_next().unwrap(), walk.where_next().unwrap());
        walk.tell(b, all("/b/", &["1.mkv", "more/"]));
        assert!(paths(&walk).is_empty());
        // The server is gone: nothing comes of the first one.
        walk.stop();
        assert_eq!(paths(&walk), ["/b/1.mkv"]);
        walk.tell(a, all("/a/", &["2.mkv"]));
        assert!(walk.where_next().is_none());
        assert_eq!(paths(&walk), ["/b/1.mkv"]);
    }

    #[test]
    fn knows_a_folder_that_leads_back_to_one_above_it() {
        let walk = Walk::within(50, usize::MAX, [told("/", 0)]);
        walk.go(4, |look| match look.path.rsplit('/').nth(1).unwrap() {
            "" | "up" => all(&look.path, &["show/", "films/"]),
            "show" => all(&look.path, &["up/", "1.mkv"]),
            _ => all(&look.path, &["2.mkv", "again/"]),
        });
        assert_eq!(paths(&walk), ["/show/1.mkv", "/films/2.mkv"]);
    }

    #[test]
    fn takes_no_folder_for_another_of_its_name() {
        let walk = Walk::through([told("/", 0)]);
        walk.go(1, |look| match look.path.as_str() {
            "/" | "/Show/" => all(&look.path, &["Show/"]),
            _ => all(&look.path, &["1.mkv"]),
        });
        assert_eq!(paths(&walk), ["/Show/Show/1.mkv"]);
    }

    #[test]
    fn goes_no_deeper_than_it_may() {
        let walk = Walk::within(3, usize::MAX, [told("/", 0)]);
        walk.go(2, |look| all(&look.path, &["1.mkv", &format!("{}/", look.path.len())]));
        assert_eq!(paths(&walk), ["/1.mkv", "/1/1.mkv", "/1/3/1.mkv"]);
    }
}
