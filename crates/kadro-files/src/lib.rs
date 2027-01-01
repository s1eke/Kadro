//! Folders of videos on this device, in the order people expect.

mod natural;

use std::{
    cmp::{Ordering, Reverse},
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

pub use natural::compare;

/// What a video's name ends in.
const VIDEOS: &[&str] = &[
    "3g2", "3gp", "asf", "avi", "divx", "f4v", "flv", "m2ts", "m2v", "m4v", "mkv", "mov", "mp4", "mpeg",
    "mpg", "mts", "mxf", "ogm", "ogv", "rm", "rmvb", "ts", "vob", "webm", "wmv",
];

/// How deep a folder that is opened whole is looked through.
const DEEPEST: usize = 6;

/// The most videos taken from folders opened whole.
const MOST: usize = 5000;

/// A file or folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub folder: bool,
    pub size: Option<u64>,
    /// Milliseconds since 1970.
    pub modified: Option<u64>,
}

/// Whether a file of this name is a video.
pub fn is_video(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, kind)| {
        !stem.is_empty() && VIDEOS.iter().any(|video| kind.eq_ignore_ascii_case(video))
    })
}

/// Folders first, then by name.
pub fn in_order(a: (&str, bool), b: (&str, bool)) -> Ordering {
    b.1.cmp(&a.1).then_with(|| compare(a.0, b.0))
}

/// Whether a name is one of those that systems and servers give to what they
/// keep for themselves: hidden files, bins, pictures of other files.
pub fn is_litter(name: &str) -> bool {
    const KNOWN: &[&str] =
        &["@eaDir", "#recycle", "#snapshot", "$RECYCLE.BIN", "System Volume Information", "lost+found"];
    name.starts_with('.') || KNOWN.iter().any(|known| known.eq_ignore_ascii_case(name))
}

/// Windows marks what it does not show.
fn is_hidden(entry: &fs::DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN: u32 = 0x2;
        entry.metadata().is_ok_and(|data| data.file_attributes() & HIDDEN != 0)
    }
    #[cfg(not(windows))]
    {
        let _ = entry;
        false
    }
}

/// What is in a folder, but for what is not meant to be seen.
pub fn browse(folder: &Path) -> io::Result<Vec<Entry>> {
    Ok(listed(folder)?.into_iter().map(|(entry, _)| entry).collect())
}

/// The same, and whether each is a link to something that is elsewhere.
fn listed(folder: &Path) -> io::Result<Vec<(Entry, bool)>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(folder)? {
        // One that went away meanwhile, or has a name that is no text.
        let Some(entry) = entry.ok().filter(|entry| !is_hidden(entry)).and_then(|entry| told(&entry)) else {
            continue;
        };
        if !is_litter(&entry.0.name) {
            entries.push(entry);
        }
    }
    entries.sort_by(|(a, _), (b, _)| in_order((&a.name, a.folder), (&b.name, b.folder)));
    Ok(entries)
}

/// What the list of a folder tells of something in it. Windows has all of that at hand there, while
/// to open each file for it takes long, above all on a drive of the network. Of a link it tells of
/// the link itself.
fn told(entry: &fs::DirEntry) -> Option<(Entry, bool)> {
    let data = entry.metadata().ok()?;
    match data.is_symlink() {
        true => Some((read(&entry.path())?, true)),
        false => Some((entry_of(&entry.path(), &data)?, false)),
    }
}

/// The videos among files and folders the user opened or dropped, folders
/// looked through, each video once.
pub fn videos_in(paths: &[PathBuf]) -> Vec<Entry> {
    Search { deepest: DEEPEST, most: MOST, ..Search::default() }.through(paths)
}

/// The newest `count` of all the videos among them, the newest first.
pub fn newest_in(paths: &[PathBuf], count: usize) -> Vec<Entry> {
    let mut videos = Search { deepest: DEEPEST, most: usize::MAX, ..Search::default() }.through(paths);
    videos.sort_by_key(|video| Reverse(video.modified));
    videos.truncate(count);
    videos
}

/// All the videos in a folder and in those below it, each once: first its own, then those of one
/// folder after the other. With them come the folders that were looked into.
pub fn videos_below(folder: &Path) -> io::Result<(Vec<Entry>, Vec<PathBuf>)> {
    // Only this one has to let Kadro in.
    fs::read_dir(folder)?;
    let mut search = Search { deepest: usize::MAX, most: usize::MAX, ..Search::default() };
    search.look_into(folder, real(folder), 0);
    Ok((search.videos, search.folders))
}

/// Where something is, whichever links lead there.
fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

/// A walk through folders.
#[derive(Default)]
struct Search {
    deepest: usize,
    most: usize,
    videos: Vec<Entry>,
    folders: Vec<PathBuf>,
    /// Where all of that is. A link may lead back to a folder above it.
    seen: HashSet<PathBuf>,
}

impl Search {
    /// The videos among these files and folders.
    fn through(mut self, paths: &[PathBuf]) -> Vec<Entry> {
        for path in paths {
            if let Some(entry) = read(path) {
                self.take(entry, real(path), 0);
            }
        }
        self.videos
    }

    /// Takes in a file or folder that is at `real`.
    fn take(&mut self, entry: Entry, real: PathBuf, depth: usize) {
        if entry.folder {
            self.look_into(Path::new(&entry.path), real, depth);
        } else if is_video(&entry.name) && self.videos.len() < self.most && self.seen.insert(real) {
            self.videos.push(entry);
        }
    }

    fn look_into(&mut self, folder: &Path, at: PathBuf, depth: usize) {
        if depth >= self.deepest || self.videos.len() >= self.most || !self.seen.insert(at.clone()) {
            return;
        }
        // It may be closed to the user, or on a drive that is gone. Nobody knows what is in it then.
        let Ok(mut entries) = listed(folder) else { return };
        self.folders.push(folder.to_owned());
        // A season's episodes before its extras.
        entries.sort_by_key(|(entry, _)| entry.folder);
        for (entry, is_link) in entries {
            // What is no link is where its folder is: that takes no look at the disk.
            let at = if is_link { real(Path::new(&entry.path)) } else { at.join(&entry.name) };
            self.take(entry, at, depth + 1);
        }
    }
}

/// The file or folder at `path`.
pub fn read(path: &Path) -> Option<Entry> {
    entry_of(path, &fs::metadata(path).ok()?)
}

fn entry_of(path: &Path, data: &fs::Metadata) -> Option<Entry> {
    let modified = data.modified().ok();
    let modified = modified.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    Some(Entry {
        // A whole drive has no name but its path.
        name: path.file_name().unwrap_or(path.as_os_str()).to_str()?.to_owned(),
        path: path.to_str()?.to_owned(),
        folder: data.is_dir(),
        size: data.is_file().then_some(data.len()),
        modified: modified.map(|since| since.as_millis() as u64),
    })
}

/// What a folder every user has is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Usual {
    Videos,
    Downloads,
}

/// The user's own folder.
pub fn home() -> Option<PathBuf> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    return dirs::home_dir();
    #[cfg(any(target_os = "android", target_os = "ios"))]
    None
}

/// Where the user's pictures are.
pub fn pictures() -> Option<PathBuf> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    return dirs::picture_dir().or_else(dirs::home_dir);
    #[cfg(any(target_os = "android", target_os = "ios"))]
    None
}

/// The folders people keep videos in, where the system has them.
pub fn usual_folders() -> Vec<(Usual, PathBuf)> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let folders = [(Usual::Videos, dirs::video_dir()), (Usual::Downloads, dirs::download_dir())];
    // Phones give an app no such folders.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let folders: [(Usual, Option<PathBuf>); 0] = [];
    let folders = folders.into_iter();
    let there = folders.filter_map(|(usual, path)| Some((usual, path.filter(|path| path.is_dir())?)));
    there.collect()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use tempfile::{TempDir, tempdir};

    use super::*;

    fn folder(files: &[&str]) -> TempDir {
        let folder = tempdir().unwrap();
        for file in files {
            let file = folder.path().join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, b"x").unwrap();
        }
        folder
    }

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.name.as_str()).collect()
    }

    #[test]
    fn knows_videos_by_their_names() {
        for name in ["a.mkv", "A.MP4", "第 1 集.rmvb", "a.b.ts"] {
            assert!(is_video(name), "{name}");
        }
        for name in ["a.srt", "mkv", ".mkv", "a.mkv.part", "a."] {
            assert!(!is_video(name), "{name}");
        }
    }

    #[test]
    fn lists_a_folder() {
        let files = [
            "ep10.mkv",
            "ep2.mkv",
            "ep2.srt",
            ".hidden.mkv",
            "Season 2/a.mkv",
            "b/c",
            "$RECYCLE.BIN/old.mkv",
            "@eaDir/ep2.mkv/thumb.jpg",
        ];
        let folder = folder(&files);
        let entries = browse(folder.path()).unwrap();
        assert_eq!(names(&entries), ["b", "Season 2", "ep2.mkv", "ep2.srt", "ep10.mkv"]);
        assert!(entries[0].folder && entries[0].size.is_none());
        assert_eq!(entries[2].size, Some(1));
        assert!(entries[2].modified.unwrap() > 1_700_000_000_000);
        assert!(browse(&folder.path().join("nothing")).is_err());
    }

    #[test]
    fn finds_the_videos_in_what_was_dropped() {
        let files = ["2.mkv", "1.mkv", "readme.txt", "extras/x.mp4", "film.mov"];
        let folder = folder(&files);
        let at = |name: &str| folder.path().join(name);
        let dropped = [at("film.mov"), at("readme.txt"), folder.path().to_owned(), at("gone.mkv")];
        assert_eq!(names(&videos_in(&dropped)), ["film.mov", "1.mkv", "2.mkv", "x.mp4"]);
    }

    #[test]
    fn finds_the_newest_videos() {
        let folder = folder(&["a.mkv", "b/b.mkv", "b/c/c.mkv", "d.mkv", "e.txt"]);
        for (name, age) in [("a.mkv", 30), ("b/b.mkv", 10), ("b/c/c.mkv", 20), ("d.mkv", 10), ("e.txt", 0)] {
            let file = fs::File::options().write(true).open(folder.path().join(name)).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
        }
        let newest = |count| newest_in(&[folder.path().to_owned()], count);
        assert_eq!(names(&newest(3)), ["d.mkv", "b.mkv", "c.mkv"]);
        assert_eq!(newest(9).len(), 4);
    }

    #[test]
    fn looks_through_a_whole_drive() {
        let root = if cfg!(windows) { r"C:\" } else { "/" };
        let root = read(Path::new(root)).unwrap();
        assert_eq!((&root.name, root.folder), (&root.path, true));
    }

    #[test]
    fn finds_all_videos_below_a_folder() {
        let deep = "1/2/3/4/5/6/7/8/deep.mkv";
        let files = ["b.mkv", "a.mkv", "notes.txt", "Show/E10.mkv", "Show/E2.mkv", ".hidden/c.mkv", deep];
        let folder = folder(&files);
        let (videos, folders) = videos_below(folder.path()).unwrap();
        assert_eq!(names(&videos), ["a.mkv", "b.mkv", "deep.mkv", "E2.mkv", "E10.mkv"]);
        assert_eq!((videos[0].size, videos[0].folder), (Some(1), false));
        assert_eq!(Path::new(&videos[2].path), folder.path().join(deep));
        // The folder itself, eight for the deep one, and the show.
        assert_eq!((folders.len(), &*folders[0]), (10, folder.path()));
        let gone = folder.path().join("nothing");
        assert!(videos_below(&gone).is_err());
        let mut search = Search { deepest: 1, most: 1, ..Search::default() };
        search.look_into(&gone, gone.clone(), 0);
        assert!(search.folders.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn does_not_go_round_in_circles() {
        let folder = folder(&["a/1.mkv"]);
        std::os::unix::fs::symlink(folder.path(), folder.path().join("a/up")).unwrap();
        assert_eq!(names(&videos_in(&[folder.path().to_owned()])), ["1.mkv"]);
        assert_eq!(names(&videos_below(folder.path()).unwrap().0), ["1.mkv"]);
    }

    #[cfg(unix)]
    #[test]
    fn finds_what_links_lead_to_once() {
        let (folder, other) = (folder(&["a.mkv"]), folder(&["b.mkv"]));
        let link = |to: &Path, name: &str| std::os::unix::fs::symlink(to, folder.path().join(name)).unwrap();
        link(other.path(), "other");
        link(other.path(), "other again");
        link(&folder.path().join("a.mkv"), "same.mkv");
        let (videos, _) = videos_below(folder.path()).unwrap();
        assert_eq!(names(&videos), ["a.mkv", "b.mkv"]);
        assert_eq!(videos[1].size, Some(1));
        // Nor does it matter in which order they are found.
        let both = [other.path().join("b.mkv"), folder.path().to_owned()];
        assert_eq!(names(&videos_in(&both)), ["b.mkv", "a.mkv"]);
    }
}
