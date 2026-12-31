//! What Android's chooser calls the files on the device: by the storage or the
//! card they are on, and their path there.

use std::path::{Path, PathBuf};

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

/// Whose files they are, in their addresses.
pub const OWNER: &str = "com.android.externalstorage.documents";

/// The device's own storage. Cards go by their names.
const PRIMARY: &str = "primary";

/// The folder the cards are in.
const CARDS: &str = "/storage";

/// The path of `primary:Movies/Film.mkv`. The device's own storage is at
/// `storage`.
pub fn path_of(id: &str, storage: &Path) -> Option<PathBuf> {
    let (drive, path) = id.split_once(':')?;
    let drive = if drive == PRIMARY { storage.to_owned() } else { Path::new(CARDS).join(drive) };
    Some(drive.join(path))
}

/// The address of the file at a path. `None` for those that are neither in
/// `storage` nor on a card.
pub fn address_of(path: &Path, storage: &Path) -> Option<String> {
    let (drive, path) = match path.strip_prefix(storage) {
        Ok(path) => (PRIMARY, path),
        Err(_) => {
            let path = path.strip_prefix(CARDS).ok()?;
            let card = path.iter().next()?;
            (card.to_str()?, path.strip_prefix(card).ok()?)
        }
    };
    let id = format!("{drive}:{}", path.to_str()?);
    Some(format!("content://{OWNER}/document/{}", utf8_percent_encode(&id, NON_ALPHANUMERIC)))
}

#[cfg(test)]
mod tests {
    use percent_encoding::percent_decode_str;

    use super::*;

    #[test]
    fn a_file_has_an_address_that_leads_back_to_it() {
        let storage = Path::new("/storage/emulated/0");
        for (path, id) in [
            ("/storage/emulated/0/Movies/Film.mkv", "primary:Movies/Film.mkv"),
            ("/storage/emulated/0/第 1 集 #2 100%: a.mkv", "primary:第 1 集 #2 100%: a.mkv"),
            ("/storage/1A2B-3C4D/DCIM/Film.mp4", "1A2B-3C4D:DCIM/Film.mp4"),
        ] {
            let address = address_of(Path::new(path), storage).unwrap();
            let last = address.strip_prefix("content://com.android.externalstorage.documents/document/");
            let last = last.unwrap();
            assert!(!last.contains(['/', ':', '#', ' ']), "{last}");
            assert_eq!(percent_decode_str(last).decode_utf8().unwrap(), id);
            assert_eq!(path_of(id, storage).unwrap(), Path::new(path));
        }
        assert_eq!(address_of(Path::new("/data/Film.mkv"), storage), None);
        assert_eq!(path_of("Film.mkv", storage), None);
    }
}
