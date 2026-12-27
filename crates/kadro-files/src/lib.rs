//! Folders of videos on this device, in the order people expect.

mod natural;

use std::{
    cmp::Ordering,
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

pub use natural::compare;

/// What a video's name ends in.
const VIDEOS: &[&str] = &[
    "3g2", "3gp", "asf", "avi", "divx", "f4v", "flv", "m2ts", "m2v", "m4v", "mkv", "mov", "mp4",
    "mpeg", "mpg", "mts", "mxf", "ogm", "ogv", "rm", "rmvb", "ts", "vob", "webm", "wmv",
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

/// What is in a folder, hidden files left out.
pub fn browse(folder: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(folder)? {
        // One that went away meanwhile, or has a name that is no text.
        let Some(entry) = entry.ok().and_then(|entry| read(&entry.path())) else {
            continue;
        };
        if !entry.name.starts_with('.') {
            entries.push(entry);
        }
    }
    entries.sort_by(|a, b| in_order((&a.name, a.folder), (&b.name, b.folder)));
    Ok(entries)
}

/// The videos among files and folders the user opened or dropped, folders
/// looked through, each video once.
pub fn videos_in(paths: &[PathBuf]) -> Vec<Entry> {
    let mut videos = Vec::new();
    let mut seen = HashSet::new();
    for path in paths {
        collect(path, 0, &mut videos, &mut seen);
    }
    videos
}

fn collect(path: &Path, depth: usize, videos: &mut Vec<Entry>, seen: &mut HashSet<PathBuf>) {
    // A link may lead back to a folder above it.
    let real = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    if videos.len() >= MOST || !seen.insert(real) {
        return;
    }
    let Some(entry) = read(path) else {
        return;
    };
    if entry.folder {
        if depth < DEEPEST {
            let mut entries = browse(path).unwrap_or_default();
            // A season's episodes before its extras.
            entries.sort_by_key(|entry| entry.folder);
            for entry in entries {
                collect(Path::new(&entry.path), depth + 1, videos, seen);
            }
        }
    } else if is_video(&entry.name) {
        videos.push(entry);
    }
}

/// The file or folder at `path`.
pub fn read(path: &Path) -> Option<Entry> {
    let data = fs::metadata(path).ok()?;
    let modified = data.modified().ok();
    let modified = modified.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    Some(Entry {
        name: path.file_name()?.to_str()?.to_owned(),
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
    let folders = [
        (Usual::Videos, dirs::video_dir()),
        (Usual::Downloads, dirs::download_dir()),
    ];
    // Phones give an app no such folders.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    let folders: [(Usual, Option<PathBuf>); 0] = [];
    let folders = folders.into_iter();
    let there = folders.filter_map(|(usual, path)| Some((usual, path.filter(|path| path.is_dir())?)));
    there.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str, files: &[&str]) -> Self {
            let path = std::env::temp_dir().join(format!("kadro-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            for file in files {
                let file = path.join(file);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, b"x").unwrap();
            }
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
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
        let files = ["ep10.mkv", "ep2.mkv", "ep2.srt", ".hidden.mkv", "Season 2/a.mkv", "b/c"];
        let folder = Folder::new("browse", &files);
        let entries = browse(&folder.0).unwrap();
        assert_eq!(names(&entries), ["b", "Season 2", "ep2.mkv", "ep2.srt", "ep10.mkv"]);
        assert!(entries[0].folder && entries[0].size.is_none());
        assert_eq!(entries[2].size, Some(1));
        assert!(entries[2].modified.unwrap() > 1_700_000_000_000);
        assert!(browse(&folder.0.join("nothing")).is_err());
    }

    #[test]
    fn finds_the_videos_in_what_was_dropped() {
        let files = ["2.mkv", "1.mkv", "readme.txt", "extras/x.mp4", "film.mov"];
        let folder = Folder::new("dropped", &files);
        let at = |name: &str| folder.0.join(name);
        let dropped = [at("film.mov"), at("readme.txt"), folder.0.clone(), at("gone.mkv")];
        assert_eq!(names(&videos_in(&dropped)), ["film.mov", "1.mkv", "2.mkv", "x.mp4"]);
    }

    #[cfg(unix)]
    #[test]
    fn does_not_go_round_in_circles() {
        let folder = Folder::new("circle", &["a/1.mkv"]);
        std::os::unix::fs::symlink(&folder.0, folder.0.join("a/up")).unwrap();
        assert_eq!(names(&videos_in(std::slice::from_ref(&folder.0))), ["1.mkv"]);
    }
}
