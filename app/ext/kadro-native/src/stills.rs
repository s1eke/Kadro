//! Pictures out of videos, and where they are kept.

use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::values::Failure;

#[cfg(target_os = "android")]
pub use crate::android::Stills;
#[cfg(target_os = "linux")]
pub use kadro_gst::Stills;

/// Where no way to take pictures is built yet, there are none: lists show a
/// drawing instead.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub struct Stills(std::convert::Infallible);

#[cfg(not(any(target_os = "linux", target_os = "android")))]
impl Stills {
    pub fn open(_uri: &str, _width: Option<u32>) -> Result<Self, &'static str> {
        Err("not on this system")
    }

    pub fn at(&self, _time: f64, _exact: bool) -> Result<Vec<u8>, &'static str> {
        match self.0 {}
    }

    pub fn telling(&self) -> Result<Vec<u8>, &'static str> {
        match self.0 {}
    }
}

/// The width of a picture for a list, on a display of twice the density.
pub const WIDTH: u32 = 640;
/// The width of a picture over the seek bar.
pub const PREVIEW_WIDTH: u32 = 400;

/// The folders pictures are kept in.
pub struct Pictures {
    /// Where videos were left. They cannot be made again without the video.
    left: Option<PathBuf>,
    /// Of files in folders.
    files: Option<PathBuf>,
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
        Pictures {
            left: made(data, "stills"),
            files: made(cache, "stills"),
            open: made(cache, "open"),
        }
    }

    /// Keeps the picture of where a video was left.
    pub fn keep_left(&self, media: i64, picture: &[u8]) -> Option<String> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
        // A name of its own: what shows the old one must notice.
        let name = format!("{media}-{}.jpg", now.as_millis());
        write(self.left.as_ref()?.join(name), picture)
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

    /// The picture of a file in a folder, taken the first time.
    pub fn of_file(&self, path: &str) -> Option<String> {
        let data = fs::metadata(path).ok()?;
        let mut hasher = DefaultHasher::new();
        (path, data.len(), data.modified().ok()).hash(&mut hasher);
        let name = format!("{:016x}", hasher.finish());
        let folder = self.files.as_ref()?;
        let picture = folder.join(&name).with_extension("jpg");
        if picture.is_file() {
            return Some(picture.to_str()?.to_owned());
        }
        // One that could not be decoded is not tried at every look.
        let failed = folder.join(&name).with_extension("none");
        if failed.exists() {
            return None;
        }
        let uri = address_of(Path::new(path)).ok()?;
        match Stills::open(&uri, Some(WIDTH)).and_then(|stills| stills.telling()) {
            Ok(taken) => write(picture, &taken),
            Err(error) => {
                log::debug!("no picture of {path}: {error}");
                let _ = fs::write(failed, []);
                None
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

/// Writes a file whole or not at all, and gives its path.
pub fn write(path: PathBuf, data: &[u8]) -> Option<String> {
    let part = path.with_extension("part");
    let written = fs::write(&part, data).and_then(|()| fs::rename(&part, &path));
    if let Err(error) = written {
        log::warn!("a picture was not kept: {error}");
        return None;
    }
    Some(path.to_str()?.to_owned())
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
    let address = url::Url::from_file_path(path);
    address.map(String::from).map_err(|()| Failure::new("address", "no such path"))
}
