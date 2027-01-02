//! Folders, on this device and on servers.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use kadro_files::{Usual, is_litter, is_video};
use kadro_library as library;
use kadro_stream::index::length_of;
use nsh_core::prelude::*;
use percent_encoding::percent_decode_str;

use crate::{
    core::{Core, Spot, core, is_share, spot},
    system::joined,
    values::{Entry, Failure, Media, Place, PlaceKind},
};

/// A step on the way to a folder.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Crumb {
    pub name: String,
    pub place: Place,
}

/// What is in a folder.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Listing {
    /// From the top down to the folder itself.
    pub way: Vec<Crumb>,
    /// Folders first, then videos, each in the order people count. Other
    /// files are left out.
    pub entries: Vec<Entry>,
}

/// What a usual folder is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PropEnum)]
pub enum FolderUse {
    Videos,
    Downloads,
    /// The app's own folder, which the user reaches with the Files app (iOS).
    Documents,
    /// All the user's files on a phone (Android).
    Storage,
    /// A card or drive in it (Android).
    Card,
}

/// A folder the user may keep videos in.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct UsualFolder {
    pub usage: FolderUse,
    pub place: Place,
}

/// Whether to ask the user for leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PropEnum)]
pub enum Asking {
    Never,
    /// When there is none yet.
    Needed,
    /// Also when they let Kadro see some of what there is.
    Again,
}

/// The videos on a phone.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct DeviceVideos {
    /// The newest first.
    pub entries: Vec<Entry>,
    /// These are only those the user lets Kadro see.
    pub partly: bool,
}

/// Folders, on this device and on the servers the user added.
#[module]
pub struct Browser;

#[module]
impl Browser {
    /// What is in the folder at `place`. A path `"/"` on a server stands for
    /// where its address points.
    pub async fn list(place: Place) -> Result<Listing, JsError> {
        Ok(list(place).await?)
    }

    /// All the videos in a folder on this device, those in the folders below it
    /// too: first its own, then those of one folder after the other. Rejects for
    /// one on a server, which would have to be asked about every folder there.
    pub async fn all(place: Place) -> Result<Listing, JsError> {
        if place.kind != PlaceKind::File {
            return Err(Failure::new("unavailable", "it is not on this device").into());
        }
        Ok(joined(blocking(move || list_files(&place, true)).await)?)
    }

    /// The videos in the folder a video is in, in order, itself included: to
    /// play on with the next one.
    pub async fn siblings(place: Place) -> Result<Vec<Entry>, JsError> {
        let Some(folder) = parent(&place) else {
            return Ok(Vec::new());
        };
        let mut entries = list(folder).await?.entries;
        entries.retain(|entry| !entry.folder);
        Ok(entries)
    }

    /// The videos among files and folders the user opened or dropped, folders
    /// looked through. Rejects if there is none and one of them is gone.
    pub async fn videos(paths: Vec<String>) -> Result<Vec<Entry>, JsError> {
        found(paths, kadro_files::videos_in).await
    }

    /// The newest of the videos in these folders and in those below them, no more than `count`.
    /// Rejects if there is none and one of the folders is gone.
    pub async fn newest(folders: Vec<String>, count: u32) -> Result<Vec<Entry>, JsError> {
        let newest = move |paths: &[PathBuf]| {
            let walk = kadro_files::among(paths);
            kadro_files::finish(&walk);
            kadro_files::newest(&walk, count as usize)
        };
        found(folders, newest).await
    }

    /// Which of these paths are folders.
    pub async fn folders(paths: Vec<String>) -> Vec<String> {
        let folders = blocking(move || {
            let paths = paths.into_iter();
            paths.filter(|path| Path::new(path).is_dir()).collect()
        });
        folders.await.unwrap_or_default()
    }

    /// How long a file on this device plays, in seconds, when it says so near
    /// its start. For lists: `null` for what has to be decoded first, and for
    /// files on servers.
    pub async fn length(place: Place) -> Option<f64> {
        if place.kind != PlaceKind::File {
            return None;
        }
        blocking(move || length_of(fs::File::open(&place.path).ok()?)).await.ok()?
    }

    /// The folders this system has for videos.
    pub async fn usual_folders() -> Vec<UsualFolder> {
        let folders = blocking(|| {
            let usual = kadro_files::usual_folders().into_iter();
            let folders = usual.filter_map(|(usual, path)| {
                Some(UsualFolder {
                    usage: match usual {
                        Usual::Videos => FolderUse::Videos,
                        Usual::Downloads => FolderUse::Downloads,
                    },
                    place: Place::file(path.to_str()?),
                })
            });
            folders.chain(own_folders()).collect()
        });
        folders.await.unwrap_or_default()
    }

    /// The videos the system knows of (Android). Rejects with `denied` when
    /// the user does not let Kadro see any, and with `unavailable` on systems
    /// without such a list.
    pub async fn device_videos(asking: Asking) -> Result<DeviceVideos, JsError> {
        #[cfg(target_os = "android")]
        return Ok(crate::android::videos(asking).await?);
        #[cfg(not(target_os = "android"))]
        {
            let _ = asking;
            Err(Failure::new("unavailable", "this system has no list of videos").into())
        }
    }

    /// Whether Kadro may look into every folder (Android). `null` where there
    /// is nothing to ask for.
    pub fn all_files() -> Option<bool> {
        #[cfg(target_os = "android")]
        return Some(crate::android::all_files());
        #[cfg(not(target_os = "android"))]
        None
    }

    /// Leads the user to where they allow that. Tells whether they did.
    pub async fn ask_all_files() -> Result<bool, JsError> {
        #[cfg(target_os = "android")]
        return Ok(crate::android::ask_all_files().await?);
        #[cfg(not(target_os = "android"))]
        Ok(true)
    }

    /// Lets the user choose videos with the system's own chooser (Android).
    /// None when they went back.
    pub async fn choose() -> Result<Vec<Entry>, JsError> {
        #[cfg(target_os = "android")]
        return Ok(crate::android::choose().await?);
        #[cfg(not(target_os = "android"))]
        Err(Failure::new("unavailable", "NSH has a dialog for this system").into())
    }

    /// Where the desktop has an address open, if it has (Linux, GNOME): its
    /// file manager calls what is on a network drive by its address, and has
    /// the login to it.
    pub async fn mounted(address: String) -> Option<String> {
        #[cfg(target_os = "linux")]
        {
            use gtk::{gio, prelude::FileExt};
            let path = blocking(move || {
                let path = gio::File::for_uri(&address).path()?;
                path.exists().then(|| path.to_str().map(str::to_owned))?
            });
            path.await.ok()?
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = address;
            None
        }
    }

    /// Whether other apps opened something with Kadro that `handedOver` has yet to
    /// tell (Android). The library need not be open for this.
    pub fn is_handed_over() -> bool {
        #[cfg(target_os = "android")]
        return crate::android::is_handed_over();
        #[cfg(not(target_os = "android"))]
        false
    }

    /// What other apps opened with Kadro since the last call (Android; elsewhere NSH
    /// tells of it): the videos of it. `null` if there was nothing.
    pub async fn handed_over() -> Result<Option<Vec<Entry>>, JsError> {
        #[cfg(target_os = "android")]
        return Ok(joined(blocking(crate::android::handed_over).await)?);
        #[cfg(not(target_os = "android"))]
        Ok(None)
    }
}

/// What a `search` finds among these paths. If that is nothing, one of them may be gone.
async fn found(
    paths: Vec<String>,
    search: impl FnOnce(&[PathBuf]) -> Vec<kadro_files::Entry> + Send + 'static,
) -> Result<Vec<Entry>, JsError> {
    let found = blocking(move || {
        let core = core()?;
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        let videos = search(&paths);
        if videos.is_empty() {
            paths.iter().try_for_each(|path| path.metadata().map(drop))?;
        }
        known(&core, videos.into_iter().map(entry_of_file).collect())
    });
    Ok(joined(found.await)?)
}

/// iOS shows the app's Documents folder in Files and in the Finder.
#[cfg(target_os = "ios")]
fn own_folders() -> Vec<UsualFolder> {
    let folder = std::env::var_os("HOME").map(|home| Path::new(&home).join("Documents"));
    let folder = folder.and_then(|folder| {
        Some(UsualFolder { usage: FolderUse::Documents, place: Place::file(folder.to_str()?) })
    });
    folder.into_iter().collect()
}

#[cfg(target_os = "android")]
fn own_folders() -> Vec<UsualFolder> {
    crate::android::folders()
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn own_folders() -> Vec<UsualFolder> {
    Vec::new()
}

/// The folder something is in.
pub fn parent(place: &Place) -> Option<Place> {
    let path = match place.kind {
        PlaceKind::File => Path::new(&place.path).parent()?.to_str()?.to_owned(),
        PlaceKind::Url if !is_share(&place.path) => return None,
        PlaceKind::Url | PlaceKind::Server => {
            let (folder, _) = place.path.trim_end_matches('/').rsplit_once('/')?;
            format!("{folder}/")
        }
    };
    Some(Place { path, ..place.clone() })
}

async fn list(place: Place) -> Result<Listing, Failure> {
    if place.kind == PlaceKind::File {
        return joined(blocking(move || list_files(&place, false)).await);
    }
    match spot(&place).await? {
        Some(folder) => list_server(folder, place.source).await,
        None => Err(Failure::new("address", "this is no folder")),
    }
}

/// What is in a folder on this device: folders and videos, or `all` the videos in it and below it.
fn list_files(place: &Place, all: bool) -> Result<Listing, Failure> {
    let core = core()?;
    let folder = Path::new(&place.path);
    let (files, folders) = match all {
        true => {
            let walk = kadro_files::below(&place.path)?;
            kadro_files::finish(&walk);
            walk.videos()
        }
        false => (kadro_files::browse(folder)?, vec![place.path.clone()]),
    };
    let shown = files.into_iter().filter(|file| file.folder || is_video(&file.name));
    let entries: Vec<Entry> = shown.map(entry_of_file).collect();
    let folders: Vec<Place> = folders.into_iter().map(Place::file).collect();
    core.covers.only(&folders, entries.iter().map(|entry| &entry.place));
    Ok(Listing { way: way_to(folder), entries: known(&core, entries)? })
}

/// What is in a folder on a server, `source` if the user added it.
async fn list_server(folder: Spot, source: Option<i64>) -> Result<Listing, Failure> {
    let core = core()?;
    let root = source.map_or("/", |_| folder.drive.root()).to_owned();
    let path = if folder.path == "/" { root.clone() } else { folder.path.clone() };
    let listed = {
        let (drive, path) = (folder.drive.clone(), path.clone());
        core.runtime.spawn(async move { drive.list(&path).await })
    };
    let listed = listed.await.map_err(|error| Failure::new("closed", error))??;
    let sorted = blocking(move || {
        let name = source.map(|source| core.library.source(source)).transpose()?;
        let mut entries: Vec<Entry> = listed
            .into_iter()
            .filter(|entry| !is_litter(&entry.name) && (entry.folder || is_video(&entry.name)))
            .map(|entry| Entry {
                place: folder.place(&entry.path),
                name: entry.name,
                folder: entry.folder,
                size: entry.size.map(|size| size as f64),
                modified: entry.modified.map(|time| time as f64),
                duration: None,
                media: None,
            })
            .collect();
        entries.sort_by(|a, b| kadro_files::in_order((&a.name, a.folder), (&b.name, b.folder)));
        core.covers.only(&[folder.place(&path)], entries.iter().map(|entry| &entry.place));
        let name = name.flatten().map(|source| source.name);
        let name = name.or_else(|| folder.drive.address().host_str().map(str::to_owned));
        Ok(Listing {
            way: way_on_server(name.unwrap_or_default(), &root, &path, |path| folder.place(path)),
            entries: known(&core, entries)?,
        })
    });
    joined(sorted.await)
}

/// The steps down to a folder on a server, from where its address points.
fn way_on_server(name: String, root: &str, path: &str, place: impl Fn(&str) -> Place) -> Vec<Crumb> {
    let mut at = root.to_owned();
    let mut way = vec![Crumb { name, place: place(&at) }];
    let below = path.strip_prefix(root).unwrap_or_default();
    for part in below.split('/').filter(|part| !part.is_empty()) {
        at = format!("{at}{part}/");
        let name = percent_decode_str(part).decode_utf8_lossy().into_owned();
        way.push(Crumb { name, place: place(&at) });
    }
    way
}

/// The steps down to a folder here, from the user's own folder where it is
/// below that.
fn way_to(folder: &Path) -> Vec<Crumb> {
    #[cfg(target_os = "android")]
    let home = crate::android::top_of(folder);
    #[cfg(not(target_os = "android"))]
    let home = kadro_files::home().filter(|home| folder.starts_with(home));
    // The user's own folder is a step only when it is the last one: people do
    // not know it by its name.
    let steps = folder
        .ancestors()
        .enumerate()
        .take_while(|(index, step)| *index == 0 || Some(*step) != home.as_deref())
        .take(if home.as_deref() == Some(folder) { 1 } else { usize::MAX })
        .map(|(_, step)| step);
    let crumbs = steps.filter_map(|step| {
        let path = step.to_str()?;
        let name = step.file_name().map_or(path, |name| name.to_str().unwrap_or(path));
        Some(Crumb { name: name.to_owned(), place: Place::file(path) })
    });
    let mut way: Vec<Crumb> = crumbs.collect();
    way.reverse();
    way
}

pub fn entry_of_file(file: kadro_files::Entry) -> Entry {
    Entry {
        name: file.name,
        place: Place::file(file.path),
        folder: file.folder,
        size: file.size.map(|size| size as f64),
        modified: file.modified.map(|time| time as f64),
        duration: None,
        media: None,
    }
}

/// Adds what Kadro remembers of the videos among `entries`.
pub fn known(core: &Core, mut entries: Vec<Entry>) -> Result<Vec<Entry>, Failure> {
    let videos = entries.iter().filter(|entry| !entry.folder);
    let places = videos.map(|entry| entry.place.clone().try_into());
    let places = places.collect::<Result<Vec<library::Place>, Failure>>()?;
    let known = core.library.known(&places)?;
    let mut by_path: HashMap<String, Media> =
        known.into_iter().map(|media| (media.place.path().to_owned(), media.into())).collect();
    for entry in &mut entries {
        entry.media = by_path.remove(&entry.place.path);
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(way: &[Crumb]) -> Vec<(&str, &str)> {
        let steps = way.iter();
        steps.map(|step| (step.name.as_str(), step.place.path.as_str())).collect()
    }

    #[test]
    fn shows_the_way_on_a_server() {
        let way = |name: &str, root, path| {
            way_on_server(name.to_owned(), root, path, |path| Place::server(1, path))
        };
        let below = way("家里", "/dav/", "/dav/%E7%94%B5%E5%BD%B1/A%20B/");
        assert_eq!(
            names(&below),
            [
                ("家里", "/dav/"),
                ("电影", "/dav/%E7%94%B5%E5%BD%B1/"),
                ("A B", "/dav/%E7%94%B5%E5%BD%B1/A%20B/")
            ]
        );
        assert_eq!(names(&way("x", "/", "/")), [("x", "/")]);
    }

    #[cfg(unix)]
    #[test]
    fn shows_the_way_on_this_device() {
        assert_eq!(
            names(&way_to(Path::new("/mnt/films"))),
            [("/", "/"), ("mnt", "/mnt"), ("films", "/mnt/films")]
        );
        if let Some(home) = kadro_files::home() {
            let folder = home.join("Videos/2024");
            assert_eq!(way_to(&folder).len(), 2);
            assert_eq!(way_to(&home).len(), 1);
        }
    }

    #[test]
    fn finds_the_folder_of_a_video() {
        let server = |path: &str| Place::server(1, path);
        assert_eq!(parent(&server("/dav/a/b.mkv")), Some(server("/dav/a/")));
        assert_eq!(parent(&server("/b.mkv")), Some(server("/")));
        let address = |path: &str| Place::address(path);
        assert_eq!(parent(&address("smb://nas/films/b.mkv")), Some(address("smb://nas/films/")));
        assert_eq!(parent(&address("https://nas/films/b.mkv")), None);
        #[cfg(unix)]
        assert_eq!(parent(&Place::file("/a/b.mkv")), Some(Place::file("/a")));
    }
}
