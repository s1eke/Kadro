//! Folders, on this device and on servers.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use kadro_files::{Usual, is_litter, is_video};
use kadro_library as library;
use kadro_stream::{Drive, index::length_of};
use nsh_core::prelude::*;
use percent_encoding::percent_decode_str;

use crate::{
    core::{Core, Spot, core, is_share},
    system::joined,
    values::{Entry, Failure, Media, Place, PlaceKind},
    whole::{self, Hears},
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
    /// Others are still being looked for. They come after these.
    pub more: bool,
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

    /// All the videos in a folder, those in the folders below it too: first its
    /// own, then those of one folder after the other. Where that takes a while
    /// `hears` gets those that are there already, and before all that the ones
    /// that were there the last time. It is called with `null` too: what it
    /// gives says whether the rest is still waited for. When a server is lost
    /// on the way, `hears` gets what there is, and then it rejects.
    pub async fn all(place: Place, #[args(listing)] hears: Hears<Listing>) -> Result<Listing, JsError> {
        Ok(whole::all(place, hears).await?)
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
        let found = blocking(move || {
            let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            let videos = kadro_files::videos_in(&paths);
            if videos.is_empty() {
                paths.iter().try_for_each(|path| path.metadata().map(drop))?;
            }
            known(&*core()?, videos.into_iter().map(entry_of_file).collect())
        });
        Ok(joined(found.await)?)
    }

    /// The newest of the videos in these folders and in those below them, no more than `count`.
    /// Rejects if there is none and one of the folders is gone. `hears` gets those that were it
    /// the last time, at once, and says whether the others are still waited for, as in `all`.
    pub async fn newest(
        folders: Vec<String>,
        count: u32,
        #[args(entries)] hears: Hears<Vec<Entry>>,
    ) -> Result<Vec<Entry>, JsError> {
        Ok(whole::newest(folders, count as usize, hears).await?)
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
    let core = core()?;
    if place.kind == PlaceKind::File {
        return joined(blocking(move || list_files(&core, &place)).await);
    }
    let folder = on_server(&place).await?;
    let listed = folder.list(&core).await?;
    let listing = blocking(move || {
        let entries: Vec<Entry> = shown_of(listed).into_iter().map(|entry| folder.entry(entry)).collect();
        core.covers.only(&[folder.place(&folder.path)], entries.iter().map(|entry| &entry.place));
        Ok(Listing { way: folder.way(), entries: known(&core, entries)?, more: false })
    });
    joined(listing.await)
}

/// What is in a folder on this device.
fn list_files(core: &Core, place: &Place) -> Result<Listing, Failure> {
    let folder = Path::new(&place.path);
    let files = kadro_files::browse(folder)?.into_iter();
    let shown = files.filter(|file| file.folder || is_video(&file.name));
    let entries: Vec<Entry> = shown.map(entry_of_file).collect();
    core.covers.only(std::slice::from_ref(place), entries.iter().map(|entry| &entry.place));
    Ok(Listing { way: way_to(folder), entries: known(core, entries)?, more: false })
}

/// A folder on a server.
pub struct OnServer {
    spot: Spot,
    /// What the server is called.
    name: String,
    /// Where its address points.
    root: String,
    pub path: String,
}

/// The folder at `place`, which is not on this device. Its server is not asked yet.
pub async fn on_server(place: &Place) -> Result<OnServer, Failure> {
    let (core, place) = (core()?, place.clone());
    let folder = blocking(move || {
        let spot = core.spot(&place)?;
        let spot = spot.ok_or_else(|| Failure::new("address", "this is no folder"))?;
        let source = place.source.map(|source| core.library.source(source)).transpose()?.flatten();
        let name = source.map(|source| source.name);
        let name = name.or_else(|| spot.drive.address().host_str().map(str::to_owned));
        let root = place.source.map_or("/", |_| spot.drive.root()).to_owned();
        let path = if spot.path == "/" { root.clone() } else { spot.path.clone() };
        Ok(OnServer { spot, name: name.unwrap_or_default(), root, path })
    });
    joined(folder.await)
}

impl OnServer {
    pub fn drive(&self) -> &Drive {
        &self.spot.drive
    }

    /// Something else on that server.
    pub fn place(&self, path: &str) -> Place {
        self.spot.place(path)
    }

    pub fn entry(&self, entry: kadro_files::Entry) -> Entry {
        entry_at(self.place(&entry.path), entry)
    }

    pub fn way(&self) -> Vec<Crumb> {
        way_on_server(self.name.clone(), &self.root, &self.path, |path| self.place(path))
    }

    /// What its server tells of it.
    pub async fn list(&self, core: &Arc<Core>) -> Result<Vec<kadro_stream::Entry>, Failure> {
        let (drive, path) = (self.drive().clone(), self.path.clone());
        let listed = core.runtime.spawn(async move { drive.list(&path).await });
        Ok(listed.await.map_err(|error| Failure::new("closed", error))??)
    }
}

/// The folders and videos in what a server tells of a folder, in order.
pub fn shown_of(listed: Vec<kadro_stream::Entry>) -> Vec<kadro_files::Entry> {
    let shown = listed
        .into_iter()
        .filter(|entry| !is_litter(&entry.name) && (entry.folder || is_video(&entry.name)))
        .map(|kadro_stream::Entry { name, path, folder, size, modified }| kadro_files::Entry {
            name,
            path,
            folder,
            size,
            modified,
        });
    let mut shown: Vec<_> = shown.collect();
    shown.sort_by(|a, b| kadro_files::in_order((&a.name, a.folder), (&b.name, b.folder)));
    shown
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
pub fn way_to(folder: &Path) -> Vec<Crumb> {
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
    entry_at(Place::file(file.path.as_str()), file)
}

fn entry_at(place: Place, entry: kadro_files::Entry) -> Entry {
    Entry {
        name: entry.name,
        place,
        folder: entry.folder,
        size: entry.size.map(|size| size as f64),
        modified: entry.modified.map(|time| time as f64),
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
