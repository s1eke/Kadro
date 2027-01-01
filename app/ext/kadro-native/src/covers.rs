//! Covers: pictures of the films in folders and on servers, for lists.
//!
//! Each is there once, whichever lists show it: it goes by where the film is,
//! and for a copy of the same file by where that one is. They can be taken
//! again, so they are where the system may delete them.

use std::{
    collections::{HashMap, HashSet},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, OnceLock},
    time::{Duration, SystemTime},
};

use crate::{
    stills::{has_picture, size_in, size_of, write_to_stay},
    values::{Place, PlaceKind},
};

/// The most room they take, in bytes. A few thousand of them do on a phone.
const MOST: u64 = if cfg!(any(target_os = "android", target_os = "ios")) { 200_000_000 } else { 500_000_000 };
/// When they were looked at is only remembered to the day.
const DAY: Duration = Duration::from_secs(24 * 3600);

/// The covers there are.
pub struct Covers {
    folder: Option<PathBuf>,
    /// What is in the folder. It is read once.
    kept: OnceLock<Mutex<Kept>>,
}

#[derive(Default)]
struct Kept {
    covers: HashMap<Name, Kind>,
    bytes: u64,
}

/// Which film a cover is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Name {
    /// The server's number, or one of those below.
    shelf: i64,
    folder: u64,
    film: u64,
}

const DEVICE: i64 = 0;
const ADDRESSES: i64 = -1;

/// What is known about a cover beyond that.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kind {
    /// The state of the file it was taken from. 0: nobody told.
    version: u64,
    /// How long the film plays, in milliseconds. 0: it does not say.
    length: u64,
    bytes: u64,
    used: SystemTime,
}

/// A cover that is there.
#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    pub path: String,
    /// In seconds.
    pub length: Option<f64>,
    /// Width and height of the picture. Nothing is cut off it: that is the film's shape.
    pub size: Option<(u32, u32)>,
}

/// The state a file is in: another size or time is another film.
pub fn version(size: Option<u64>, modified: Option<u64>) -> Option<u64> {
    if size.is_none() && modified.is_none() {
        return None;
    }
    Some(hash(&(size, modified)).max(1))
}

fn hash(what: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    what.hash(&mut hasher);
    hasher.finish()
}

impl Name {
    fn of(place: &Place) -> Self {
        let (folder, film) = match place.kind {
            PlaceKind::File => place.path.rsplit_once(std::path::is_separator),
            PlaceKind::Url | PlaceKind::Server => place.path.rsplit_once('/'),
        }
        .unwrap_or(("", &place.path));
        Name { shelf: shelf_of(place), folder: hash(&folder), film: hash(&film) }
    }
}

fn shelf_of(place: &Place) -> i64 {
    match place.kind {
        PlaceKind::File => DEVICE,
        PlaceKind::Url => ADDRESSES,
        PlaceKind::Server => place.source.unwrap_or(ADDRESSES),
    }
}

/// The folder for the films of a server, or of others.
fn shelf_name(shelf: i64) -> String {
    match shelf {
        DEVICE => "device".to_owned(),
        ADDRESSES => "addresses".to_owned(),
        server => server.to_string(),
    }
}

fn file_name(name: Name, kind: Kind) -> String {
    let (folder, film, Kind { version, length, .. }) = (name.folder, name.film, kind);
    format!("{folder:016x}{film:016x}-{version:x}-{length:x}.jpg")
}

/// What [`file_name`] wrote.
fn read_name(shelf: i64, file: &str) -> Option<(Name, u64, u64)> {
    let number = |text| u64::from_str_radix(text, 16).ok();
    let mut parts = file.strip_suffix(".jpg")?.split('-');
    let (film, version, length) = (parts.next()?, parts.next()?, parts.next()?);
    let (folder, film) = film.split_at_checked(16)?;
    let name = Name { shelf, folder: number(folder)?, film: number(film)? };
    Some((name, number(version)?, number(length)?))
}

impl Covers {
    pub fn new(cache: Option<&Path>) -> Self {
        Covers { folder: cache.map(|cache| cache.join("stills")), kept: OnceLock::new() }
    }

    fn path(&self, name: Name, kind: Kind) -> Option<PathBuf> {
        Some(self.folder.as_ref()?.join(shelf_name(name.shelf)).join(file_name(name, kind)))
    }

    /// What there is, read from the disk the first time.
    fn kept(&self) -> MutexGuard<'_, Kept> {
        let read = || Mutex::new(self.folder.as_deref().map(read).unwrap_or_default());
        self.kept.get_or_init(read).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The cover of a film, if there is one of the file as it is now.
    pub fn find(&self, place: &Place, version: Option<u64>) -> Option<Cover> {
        let mut kept = self.kept();
        let name = Name::of(place);
        self.own(&mut kept, name, version).or_else(|| self.twin(&mut kept, name, version))
    }

    /// The cover of the same file somewhere else: a copy of it, or what another way to it leads
    /// to. It has the same name, size and time there.
    fn twin(&self, kept: &mut Kept, name: Name, version: Option<u64>) -> Option<Cover> {
        let version = version?;
        let same = |(other, kind): &(&Name, &Kind)| other.film == name.film && kind.version == version;
        let other = *kept.covers.iter().find(same)?.0;
        self.own(kept, other, Some(version))
    }

    /// The cover that was taken of this one.
    fn own(&self, kept: &mut Kept, name: Name, version: Option<u64>) -> Option<Cover> {
        let kind = *kept.covers.get(&name)?;
        let mut now = kind;
        if let Some(version) = version.filter(|version| *version != kind.version) {
            if kind.version != 0 {
                self.delete(kept, name);
                return None;
            }
            // It was taken where nobody could tell.
            now.version = version;
        }
        let path = self.path(name, now)?;
        if now.version != kind.version {
            let _ = fs::rename(self.path(name, kind)?, &path);
        }
        // The system may have emptied the folder, or a power cut the file.
        let file = fs::File::options().read(true).append(true).open(&path);
        let Some(file) = file.ok().filter(has_picture) else {
            self.delete(kept, name);
            return None;
        };
        let today = SystemTime::now();
        if today.duration_since(kind.used).is_ok_and(|since| since > DAY) && file.set_modified(today).is_ok()
        {
            now.used = today;
        }
        kept.covers.insert(name, now);
        cover(&path, now.length, size_in(&file))
    }

    /// Keeps the cover of a film, in place of the one before. If there is one of the same file
    /// by now, that one does.
    pub fn keep(
        &self,
        place: &Place,
        version: Option<u64>,
        length: Option<f64>,
        jpeg: &[u8],
    ) -> Option<Cover> {
        let mut kept = self.kept();
        let name = Name::of(place);
        self.delete(&mut kept, name);
        if let Some(cover) = self.twin(&mut kept, name, version) {
            return Some(cover);
        }
        let kind = Kind {
            version: version.unwrap_or(0),
            length: length.map_or(0, |length| (length * 1000.0) as u64),
            bytes: jpeg.len() as u64,
            used: SystemTime::now(),
        };
        let path = self.path(name, kind)?;
        write_to_stay(path.clone(), jpeg)?;
        kept.covers.insert(name, kind);
        kept.bytes += kind.bytes;
        self.make_room(&mut kept, MOST);
        cover(&path, kind.length, size_of(jpeg))
    }

    /// These are the films in some folders: covers of others there are of no use.
    pub fn only<'a>(&self, folders: &[Place], films: impl IntoIterator<Item = &'a Place>) {
        let inside = |folder: &Place| {
            let path = format!("{}/", folder.path.trim_end_matches(['/', '\\']));
            let name = Name::of(&Place { path, ..folder.clone() });
            (name.shelf, name.folder)
        };
        let folders: HashSet<(i64, u64)> = folders.iter().map(inside).collect();
        let there: HashSet<Name> = films.into_iter().map(Name::of).collect();
        let mut kept = self.kept();
        let covers = kept.covers.keys().filter(|name| folders.contains(&(name.shelf, name.folder)));
        let gone: Vec<Name> = covers.filter(|name| !there.contains(name)).copied().collect();
        gone.into_iter().for_each(|name| self.delete(&mut kept, name));
    }

    /// The user removed a server.
    pub fn forget(&self, server: i64) {
        let mut kept = self.kept();
        let names: Vec<Name> = kept.covers.keys().filter(|name| name.shelf == server).copied().collect();
        names.into_iter().for_each(|name| self.delete(&mut kept, name));
        if let Some(folder) = &self.folder {
            let _ = fs::remove_dir(folder.join(shelf_name(server)));
        }
    }

    /// How much room they take, in bytes.
    pub fn used(&self) -> u64 {
        self.kept().bytes
    }

    /// Deletes all of them.
    pub fn clear(&self) {
        let mut kept = self.kept();
        if let Some(folder) = &self.folder {
            let _ = fs::remove_dir_all(folder);
        }
        *kept = Kept::default();
    }

    fn delete(&self, kept: &mut Kept, name: Name) {
        if let Some(kind) = kept.covers.remove(&name) {
            kept.bytes -= kind.bytes;
            if let Some(path) = self.path(name, kind) {
                let _ = fs::remove_file(path);
            }
        }
    }

    /// Those that nobody looked at for longest go first.
    fn make_room(&self, kept: &mut Kept, most: u64) {
        if kept.bytes <= most {
            return;
        }
        let mut names: Vec<_> = kept.covers.iter().map(|(name, kind)| (kind.used, *name)).collect();
        names.sort_by_key(|(used, _)| *used);
        for (_, name) in names {
            // With some to spare, or each new one would begin this again.
            if kept.bytes <= most / 10 * 9 {
                break;
            }
            self.delete(kept, name);
        }
    }
}

fn cover(path: &Path, length: u64, size: Option<(u32, u32)>) -> Option<Cover> {
    let length = (length > 0).then_some(length as f64 / 1000.0);
    Some(Cover { path: path.to_str()?.to_owned(), length, size })
}

fn read(folder: &Path) -> Kept {
    let mut kept = Kept::default();
    for shelf in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = shelf.file_name();
        let number = match name.to_str().unwrap_or_default() {
            "device" => Some(DEVICE),
            "addresses" => Some(ADDRESSES),
            server => server.parse().ok(),
        };
        let Some(number) = number else {
            // From before each had a shelf.
            let _ = fs::remove_file(shelf.path());
            continue;
        };
        for file in fs::read_dir(shelf.path()).into_iter().flatten().flatten() {
            let found = file.file_name().to_str().and_then(|name| read_name(number, name));
            let (Some((name, version, length)), Ok(data)) = (found, file.metadata()) else {
                let _ = fs::remove_file(file.path());
                continue;
            };
            let used = data.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let kind = Kind { version, length, bytes: data.len(), used };
            kept.bytes += kind.bytes;
            kept.covers.insert(name, kind);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("kadro-covers-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            Folder(folder)
        }

        fn covers(&self) -> Covers {
            Covers::new(Some(&self.0))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn film(path: &str) -> Place {
        Place::server(3, path)
    }

    /// As much of one as is looked at.
    const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0];

    #[test]
    fn finds_a_cover_by_where_the_film_is() {
        let folder = Folder::new("find");
        let covers = folder.covers();
        let place = film("/films/a.mkv");
        assert_eq!(covers.find(&place, None), None);
        let now = version(Some(10), Some(20));
        let kept = covers.keep(&place, now, Some(61.5), JPEG).unwrap();
        assert_eq!(fs::read(&kept.path).unwrap(), JPEG);
        assert_eq!(kept.length, Some(61.5));
        // Also by a list that knows nothing but the place, and the next time.
        for covers in [covers, folder.covers()] {
            assert_eq!(covers.find(&place, now).as_ref(), Some(&kept));
            assert_eq!(covers.find(&place, None).as_ref(), Some(&kept));
            assert_eq!(covers.used(), 4);
            for other in [Place::server(4, "/films/a.mkv"), Place::file("/films/a.mkv"), film("/a.mkv")] {
                assert_eq!(covers.find(&other, None), None);
            }
        }
    }

    #[test]
    fn tells_how_large_the_picture_is() {
        let folder = Folder::new("size");
        let covers = folder.covers();
        let place = film("/a.mkv");
        let kept = covers.keep(&place, None, None, include_bytes!("light/thirds.jpg")).unwrap();
        assert_eq!(kept.size, Some((48, 32)));
        assert_eq!(covers.find(&place, None), Some(kept));
    }

    #[test]
    fn a_file_that_changed_is_another_film() {
        let folder = Folder::new("change");
        let covers = folder.covers();
        let place = film("/a.mkv");
        // Whoever took it did not know the file's state. The first who does tells.
        let first = covers.keep(&place, None, None, JPEG).unwrap();
        let known = covers.find(&place, version(Some(1), None)).unwrap();
        assert_ne!(first, known);
        assert!(!Path::new(&first.path).exists() && Path::new(&known.path).exists());
        assert_eq!(folder.covers().find(&place, version(Some(1), None)), Some(known.clone()));
        assert_eq!(covers.find(&place, version(Some(2), None)), None);
        assert!(!Path::new(&known.path).exists());
        assert_eq!(covers.used(), 0);
    }

    #[test]
    fn one_file_has_one_cover_wherever_it_is() {
        let folder = Folder::new("twin");
        let covers = folder.covers();
        let [here, copy] = ["/a/film.mkv", "/b/film.mkv"].map(Place::file);
        let now = version(Some(10), Some(20));
        let kept = covers.keep(&here, now, Some(61.5), JPEG);
        assert!(kept.is_some());
        // Found for the copy, and not kept again when both were taken at the same time.
        assert_eq!(covers.find(&copy, now), kept);
        assert_eq!(covers.keep(&copy, now, Some(61.5), JPEG), kept);
        assert_eq!(covers.used(), 4);
        // Another file of that name, or nobody can tell.
        assert_eq!(covers.find(&copy, version(Some(11), Some(20))), None);
        assert_eq!(covers.find(&copy, None), None);
        assert_eq!(covers.find(&Place::file("/b/other.mkv"), now), None);
        // It goes with the film it was taken of. The copy gets one of its own then.
        covers.only(&[Place::file("/a")], []);
        assert_eq!(covers.find(&copy, now), None);
        let own = covers.keep(&copy, now, None, JPEG);
        assert_eq!(covers.find(&here, now), own);
    }

    #[test]
    fn covers_go_with_their_films() {
        let folder = Folder::new("gone");
        let covers = folder.covers();
        let places = ["/f/a.mkv", "/f/b.mkv", "/f/below/c.mkv", "/d.mkv"].map(film);
        for place in &places {
            covers.keep(place, None, None, JPEG);
        }
        covers.only(&[film("/f/")], &places[1..2]);
        let left = |covers: &Covers| places.clone().map(|place| covers.find(&place, None).is_some());
        assert_eq!(left(&covers), [false, true, true, true]);
        covers.only(&[film("/")], []);
        assert_eq!(left(&covers), [false, true, true, false]);
        assert_eq!(covers.used(), 8);
        covers.only(&["/", "/f/", "/f/below"].map(film), &places[2..3]);
        assert_eq!(left(&covers), [false, false, true, false]);
        covers.forget(3);
        assert_eq!((left(&covers), covers.used()), ([false; 4], 0));

        // And with the folder, which the system may empty at any time.
        let kept = covers.keep(&places[0], None, None, JPEG).unwrap();
        fs::remove_file(kept.path).unwrap();
        assert_eq!(covers.find(&places[0], None), None);
        covers.keep(&places[0], None, None, JPEG).unwrap();
        covers.clear();
        assert_eq!((left(&covers), covers.used()), ([false; 4], 0));
        assert!(covers.keep(&places[0], None, None, JPEG).is_some());
    }

    #[test]
    fn one_that_a_power_cut_emptied_is_taken_again() {
        let folder = Folder::new("cut");
        let place = film("/a.mkv");
        for left in [&b""[..], &[0; 4096]] {
            let kept = folder.covers().keep(&place, None, None, JPEG).unwrap();
            fs::write(&kept.path, left).unwrap();
            // The next time.
            let covers = folder.covers();
            assert_eq!(covers.find(&place, None), None);
            assert!(!Path::new(&kept.path).exists());
            assert_eq!(covers.used(), 0);
            let again = covers.keep(&place, None, None, JPEG);
            assert_eq!(covers.find(&place, None), again);
        }
    }

    #[test]
    fn makes_room_for_new_ones() {
        let folder = Folder::new("room");
        let covers = folder.covers();
        let places: Vec<_> = (0..20).map(|number| film(&format!("/{number}.mkv"))).collect();
        for place in &places {
            covers.keep(place, None, None, b"\xff\xd8\xff3456789");
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut kept = covers.kept();
        covers.make_room(&mut kept, 100);
        drop(kept);
        assert_eq!(covers.used(), 90);
        assert!(covers.find(&places[10], None).is_none() && covers.find(&places[11], None).is_some());
    }

    #[test]
    fn windows_paths_have_folders_too() {
        if cfg!(windows) {
            let covers = [r"C:\Films\a.mkv", r"C:\Films\b.mkv"].map(|path| Name::of(&Place::file(path)));
            assert_eq!(covers[0].folder, covers[1].folder);
        }
        let covers = ["/films/a.mkv", "/films/b.mkv"].map(|path| Name::of(&Place::file(path)));
        assert_eq!(covers[0].folder, covers[1].folder);
        assert_ne!(covers[0].film, covers[1].film);
    }
}
