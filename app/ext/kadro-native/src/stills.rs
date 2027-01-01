//! Pictures out of videos, and where those are kept that go with a video.
//! Covers for lists have a [place](crate::covers) of their own.

use std::{
    collections::HashSet,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::{disk, values::Failure};

#[cfg(target_os = "android")]
pub use crate::android::{
    shown::Shown,
    stills::{NoStill, Stills},
};
#[cfg(target_os = "linux")]
pub use kadro_gst::{StillError as NoStill, Stills};
#[cfg(windows)]
pub use kadro_mf::{StillError as NoStill, Stills};

/// Whether pictures can be taken out of videos on this system. Where no way to do
/// that is built yet, lists show a drawing instead.
pub const POSSIBLE: bool = cfg!(any(target_os = "linux", target_os = "android", windows));

#[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
pub struct Stills(std::convert::Infallible);

#[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
type NoStill = &'static str;

#[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
impl Stills {
    pub fn open(_uri: &str, _width: Option<u32>) -> Result<Self, NoStill> {
        Err("not on this system")
    }

    pub fn at(&self, _time: f64, _exact: bool) -> Result<Vec<u8>, NoStill> {
        match self.0 {}
    }

    pub fn telling(&self, _is_empty: impl Fn(&[u8]) -> bool) -> Result<Vec<u8>, NoStill> {
        match self.0 {}
    }

    pub fn stopper(&self) -> Self {
        match self.0 {}
    }

    pub fn stop(&self) {
        match self.0 {}
    }
}

/// The picture a video shows right now. Elsewhere than on Android it is taken out
/// of the video anew: that gives the same one.
#[cfg(not(target_os = "android"))]
pub struct Shown(std::convert::Infallible);

#[cfg(not(target_os = "android"))]
impl Shown {
    pub fn of(_sources: &[String], _width: Option<u32>) -> Option<Self> {
        None
    }

    pub fn jpeg(self) -> Option<Vec<u8>> {
        match self.0 {}
    }
}

/// The most a picture of a film is wide. The first page shows one over its whole
/// width. Lists show the same, much smaller: that costs them a few milliseconds
/// each, and no memory, since what they keep is shrunk.
pub const WIDTH: u32 = 1280;
/// The width of a picture over the seek bar.
const PREVIEW_WIDTH: u32 = 400;

/// A picture as old as that is not one that is about to be remembered.
const AN_HOUR: Duration = Duration::from_secs(3600);

/// Opens the video at an address for the pictures over the seek bar: small ones,
/// from near the moments asked for.
pub fn glimpses(address: &str) -> Result<Stills, NoStill> {
    #[cfg(target_os = "android")]
    let address = &crate::android::films::near(address);
    #[cfg(windows)]
    let address = &crate::films::near(address);
    Stills::open(address, Some(PREVIEW_WIDTH))
}

/// Whether a JPEG is a black or white frame, or nearly.
pub fn is_empty(jpeg: &[u8]) -> bool {
    // A larger picture of the same scene takes more bytes, but fewer for each pixel.
    // This tells the same scenes at 640 and at 1280 wide.
    let least = |pixels: usize| 0.88 * (pixels as f64).powf(0.75);
    pixels(jpeg).is_some_and(|pixels| (jpeg.len() as f64) < least(pixels))
}

/// How many pixels a JPEG has, by its header.
fn pixels(jpeg: &[u8]) -> Option<usize> {
    let mut rest = jpeg.strip_prefix(&[0xff, 0xd8])?;
    loop {
        let [0xff, kind, high, low, ..] = *rest else {
            return None;
        };
        let part = rest.get(2..2 + usize::from(u16::from_be_bytes([high, low])))?;
        // The start of a frame, of any of the ways to code one.
        if matches!(kind, 0xc0..=0xcf) && !matches!(kind, 0xc4 | 0xc8 | 0xcc) {
            let side =
                |at: usize| Some(usize::from(u16::from_be_bytes([*part.get(at)?, *part.get(at + 1)?])));
            return Some(side(3)? * side(5)?);
        }
        rest = &rest[2 + part.len()..];
    }
}

/// The folders pictures are kept in.
pub struct Pictures {
    /// Where videos were left. They cannot be made again without the video.
    left: Option<PathBuf>,
    /// Of videos that are open, as long as they are.
    open: Option<PathBuf>,
}

impl Pictures {
    pub fn new(data: Option<&Path>, cache: Option<&Path>) -> Self {
        let made = |parent: Option<&Path>, name: &str| {
            let folder = parent?.join(name);
            match fs::create_dir_all(&folder) {
                Ok(()) => Some(folder),
                Err(error) => {
                    log::warn!("no pictures in {}: {error}", folder.display());
                    None
                }
            }
        };
        if let Some(cache) = cache {
            // Of the last run, if it ended early.
            let _ = fs::remove_dir_all(cache.join("open"));
        }
        Pictures { left: made(data, "stills"), open: made(cache, "open") }
    }

    /// Keeps the picture of where a video was left.
    pub fn keep_left(&self, media: i64, picture: &[u8]) -> Option<String> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
        // A name of its own: what shows the old one must notice.
        let name = format!("{media}-{}.jpg", now.as_millis());
        write_to_stay(self.left.as_ref()?.join(name), picture)
    }

    /// Deletes pictures of where videos were left.
    pub fn delete(&self, pictures: impl IntoIterator<Item = String>) {
        let Some(left) = &self.left else {
            return;
        };
        for picture in pictures {
            if Path::new(&picture).starts_with(left) {
                let _ = fs::remove_file(picture);
            }
        }
    }

    /// How much room those of where videos were left take, in bytes.
    pub fn used(&self) -> u64 {
        self.all_left().map(|(_, data)| data.len()).sum()
    }

    fn all_left(&self) -> impl Iterator<Item = (PathBuf, fs::Metadata)> {
        let files = self.left.as_ref().and_then(|left| fs::read_dir(left).ok());
        files.into_iter().flatten().flatten().filter_map(|file| Some((file.path(), file.metadata().ok()?)))
    }

    /// Deletes pictures of where videos were left that are not among `known`: of
    /// one that ended in between, for one.
    pub fn tidy(&self, known: &HashSet<String>) {
        let old = |data: &fs::Metadata| {
            data.modified().is_ok_and(|time| time.elapsed().is_ok_and(|since| since > AN_HOUR))
        };
        for (path, data) in self.all_left() {
            if old(&data) && path.to_str().is_some_and(|path| !known.contains(path)) {
                let _ = fs::remove_file(path);
            }
        }
    }

    /// Where pictures go that are there as long as what is open as `id`: over
    /// the seek bar, for one.
    pub fn folder(&self, id: u32) -> Option<PathBuf> {
        let folder = self.open.as_ref()?.join(id.to_string());
        fs::create_dir_all(&folder).ok()?;
        Some(folder)
    }
}

/// Writes a picture for as long as the app runs, and gives its path.
pub fn write(path: PathBuf, picture: &[u8]) -> Option<String> {
    let written = disk::write(&path, picture);
    path_of(path, written)
}

/// The same for one that is there to stay.
pub fn write_to_stay(path: PathBuf, picture: &[u8]) -> Option<String> {
    let written = disk::write_to_stay(&path, picture);
    path_of(path, written)
}

/// Where a picture is, if it was written. Without it something else is shown.
fn path_of(path: PathBuf, written: io::Result<()>) -> Option<String> {
    if let Err(error) = written {
        log::warn!("a picture was not kept: {error}");
        return None;
    }
    Some(path.to_str()?.to_owned())
}

/// Whether a file begins as our pictures do. After a power cut there may be
/// nothing in it, or nothing but zeros.
pub fn has_picture(mut file: &fs::File) -> bool {
    let mut head = [0; 3];
    file.read_exact(&mut head).is_ok() && head == [0xff, 0xd8, 0xff]
}

/// Whether there is a picture at a path.
pub fn is_there(path: &str) -> bool {
    fs::File::open(path).is_ok_and(|file| has_picture(&file))
}

/// The file at a path, to read out of it.
pub fn file_at(path: &Path) -> io::Result<fs::File> {
    let file = fs::File::open(path);
    // On Android 10 no path opens a video, but its address in the system's list does.
    #[cfg(target_os = "android")]
    let file = file.or_else(|error| {
        let address = crate::android::address_of(path);
        address.and_then(|address| crate::android::films::open_file(&address)).ok_or(error)
    });
    file
}

/// The address players open a file by.
pub fn address_of(path: &Path) -> Result<String, Failure> {
    if let Err(error) = fs::File::open(path) {
        #[cfg(target_os = "android")]
        if let Some(address) = crate::android::address_of(path) {
            return Ok(address);
        }
        return Err(error.into());
    }
    // Of an address, Windows' player reads English letters alone. `Video` makes
    // one of the path in which the others stand as they are.
    let address = if cfg!(windows) {
        path.to_str().map(str::to_owned)
    } else {
        url::Url::from_file_path(path).ok().map(String::from)
    };
    address.ok_or_else(|| Failure::new("address", "no such path"))
}

#[cfg(test)]
mod tests {
    use kadro_library::{Details, Library, Place};

    use super::*;
    use crate::values::Media;

    /// The head of a JPEG of 640 × 360 pixels, and `bytes` of picture.
    fn jpeg(bytes: usize) -> Vec<u8> {
        jpeg_of(640, 360, bytes)
    }

    fn jpeg_of(width: u16, height: u16, bytes: usize) -> Vec<u8> {
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc0, 0, 11, 8];
        jpeg.extend([height.to_be_bytes(), width.to_be_bytes()].concat());
        jpeg.extend([1, 1, 0x11, 0]);
        jpeg.resize(jpeg.len() + bytes, 0x55);
        jpeg
    }

    #[test]
    fn tells_black_from_a_picture() {
        assert_eq!(pixels(&jpeg(0)), Some(640 * 360));
        // What black takes at each size, and a dark scene of a film.
        for (width, height, black, dark) in [
            (192, 108, 963, 1_900),
            (640, 360, 4_307, 11_000),
            (1280, 720, 15_027, 30_000),
            (1280, 2276, 46_387, 75_000),
        ] {
            assert!(is_empty(&jpeg_of(width, height, black)), "{width}");
            assert!(!is_empty(&jpeg_of(width, height, dark)), "{width}");
        }
        // What is no JPEG, or only half of one, is left to who shows it.
        assert!(!is_empty(b"RIFF"));
        assert!(!is_empty(&jpeg(0)[..12]));
    }

    #[test]
    fn players_are_told_where_a_file_is() {
        let folder = std::env::temp_dir().join(format!("kadro-address-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let film = folder.join("第 1 集 #2 100%.mkv");
        assert!(address_of(&film).is_err());
        fs::write(&film, "").unwrap();
        let address = address_of(&film).unwrap();
        match cfg!(windows) {
            true => assert_eq!(Path::new(&address), film),
            false => assert_eq!(url::Url::parse(&address).unwrap().to_file_path(), Ok(film)),
        }
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn pictures_that_nobody_knows_are_deleted() {
        let folder = std::env::temp_dir().join(format!("kadro-left-{}", std::process::id()));
        let pictures = Pictures::new(Some(&folder), None);
        let [known, gone, new] = [1, 2, 3].map(|media| pictures.keep_left(media, b"jpeg").unwrap());
        for path in [&known, &gone] {
            let file = fs::File::options().append(true).open(path).unwrap();
            file.set_modified(SystemTime::now() - 2 * AN_HOUR).unwrap();
        }
        assert_eq!(pictures.used(), 12);
        pictures.tidy(&HashSet::from([known.clone()]));
        assert_eq!([&known, &gone, &new].map(|path| Path::new(path).exists()), [true, false, true]);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_a_power_cut_left_is_no_picture() {
        let folder = std::env::temp_dir().join(format!("kadro-cut-{}", std::process::id()));
        let library = Library::in_memory().unwrap();
        let film = library.media_at(&Place::File("/a.mkv".into()), &Details::default()).unwrap();
        let still = |data: &[u8]| {
            let path = write_to_stay(folder.join("one.jpg"), data).unwrap();
            library.save_still(film.id, &path).unwrap();
            assert_eq!(fs::read(&path).unwrap(), data);
            let film = library.media_at(&film.place, &Details::default()).unwrap();
            Media::from(film).still.is_some()
        };
        assert!(still(&jpeg(10)));
        assert!(!still(b""));
        assert!(!still(&[0; 4096]));
        fs::remove_dir_all(&folder).unwrap();
        let film = library.media_at(&film.place, &Details::default()).unwrap();
        assert!(film.still.is_some() && Media::from(film).still.is_none());
    }

    #[test]
    fn writes_though_the_system_deleted_the_folder() {
        let folder = std::env::temp_dir().join(format!("kadro-stills-{}", std::process::id()));
        for _ in 0..2 {
            assert!(write(folder.join("one.jpg"), &jpeg(10)).is_some());
            fs::remove_dir_all(&folder).unwrap();
        }
    }
}
