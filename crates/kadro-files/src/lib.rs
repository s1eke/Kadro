//! Folders of videos on this device, in the order people expect.

mod list;
mod natural;
pub mod walk;

use std::{
    cmp::{Ordering, Reverse},
    fs, io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use list::list;
pub use natural::compare;
use walk::{Found, Walk};

/// What a video's name ends in.
const VIDEOS: &[&str] = &[
    "3g2", "3gp", "asf", "avi", "divx", "f4v", "flv", "m2ts", "m2v", "m4v", "mkv", "mov", "mp4", "mpeg",
    "mpg", "mts", "mxf", "ogm", "ogv", "rm", "rmvb", "ts", "vob", "webm", "wmv",
];

/// How deep a folder that is opened whole is looked through.
const DEEPEST: usize = 6;

/// The most videos taken from folders opened whole.
const MOST: usize = 5000;

/// How many folders are looked into at a time. It may be a drive of the network.
const AT_ONCE: usize = 32;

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

/// What is in a folder, but for what is not meant to be seen.
pub fn browse(folder: &Path) -> io::Result<Vec<Entry>> {
    let found = listed(folder, folder)?;
    Ok(found.into_iter().map(|found| found.entry).collect())
}

/// The same, with where each is. The folder itself is `at` a place that no links lead to.
fn listed(folder: &Path, at: &Path) -> io::Result<Vec<Found>> {
    let shown = list(folder)?.into_iter().filter_map(|told| {
        let path = folder.join(&told.name);
        let name = told.name.to_str().filter(|name| !told.hidden && !is_litter(name))?;
        if told.link {
            return found(&path);
        }
        let entry = Entry {
            name: name.to_owned(),
            path: path.to_str()?.to_owned(),
            folder: told.folder,
            size: told.size,
            modified: told.modified,
        };
        // What is no link is where its folder is: that takes no look at the disk.
        Some(Found { entry, at: at.join(name) })
    });
    let mut found: Vec<Found> = shown.collect();
    found.sort_by(|a, b| in_order((&a.entry.name, a.entry.folder), (&b.entry.name, b.entry.folder)));
    Ok(found)
}

/// The file or folder at a path that links may lead to.
fn found(path: &Path) -> Option<Found> {
    Some(Found { entry: read(path)?, at: place_of(path) })
}

fn place_of(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

/// The videos among files and folders the user opened or dropped, folders
/// looked through, each video once.
pub fn videos_in(paths: &[PathBuf]) -> Vec<Entry> {
    let walk = Walk::within(DEEPEST, MOST, paths.iter().filter_map(|path| found(path)));
    finish(&walk);
    walk.videos().0
}

/// A walk through folders that the user has on a list, for all the videos in them. It is for who
/// [finishes](finish) it.
pub fn among(paths: &[PathBuf]) -> Walk {
    Walk::within(DEEPEST, usize::MAX, paths.iter().filter_map(|path| found(path)))
}

/// The newest `count` of the videos that a walk found, the newest first.
pub fn newest(walk: &Walk, count: usize) -> Vec<Entry> {
    let (mut videos, _) = walk.videos();
    videos.sort_by_key(|video| Reverse(video.modified));
    videos.truncate(count);
    videos
}

/// A walk through a folder and those below it, for all the videos there. It has looked into the
/// folder itself, which has to let Kadro in. The rest is for who [finishes](finish) it.
pub fn below(folder: &str) -> io::Result<Walk> {
    let (path, at) = (folder.to_owned(), place_of(Path::new(folder)));
    let entry = Entry { name: String::new(), path, folder: true, size: None, modified: None };
    let walk = Walk::through([Found { entry, at }]);
    if let Some(look) = walk.where_next() {
        let found = listed(Path::new(folder), &look.at)?;
        walk.tell(look, Some(found));
    }
    Ok(walk)
}

/// Goes through what is left of a walk through folders on this device.
pub fn finish(walk: &Walk) {
    walk.go(AT_ONCE, |look| listed(Path::new(&look.path), &look.at).ok());
}

/// The file or folder at `path`.
pub fn read(path: &Path) -> Option<Entry> {
    let data = fs::metadata(path).ok()?;
    Some(Entry {
        // A whole drive has no name but its path.
        name: path.file_name().unwrap_or(path.as_os_str()).to_str()?.to_owned(),
        path: path.to_str()?.to_owned(),
        folder: data.is_dir(),
        size: data.is_file().then_some(data.len()),
        modified: modified(&data),
    })
}

/// When a file was written last, in milliseconds since 1970.
fn modified(data: &fs::Metadata) -> Option<u64> {
    let since = data.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(since.as_millis() as u64)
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

    fn videos_below(folder: &Path) -> io::Result<(Vec<Entry>, Vec<String>)> {
        let walk = below(folder.to_str().unwrap())?;
        finish(&walk);
        Ok(walk.videos())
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
        let walk = among(&[folder.path().to_owned()]);
        finish(&walk);
        assert_eq!(names(&newest(&walk, 3)), ["d.mkv", "b.mkv", "c.mkv"]);
        assert_eq!(newest(&walk, 9).len(), 4);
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
        assert_eq!((folders.len(), Path::new(&folders[0])), (10, folder.path()));
        assert!(videos_below(&folder.path().join("nothing")).is_err());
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
