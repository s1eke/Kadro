//! What the list of a folder tells of each thing in it.

use std::{ffi::OsString, io, path::Path};

/// Something in a folder.
pub struct Told {
    pub name: OsString,
    /// It leads to something else, of which the list says nothing.
    pub link: bool,
    /// The system does not show it.
    pub hidden: bool,
    pub folder: bool,
    /// That of a file.
    pub size: Option<u64>,
    /// Milliseconds since 1970.
    pub modified: Option<u64>,
}

/// All that is in a folder, in no order.
#[cfg(not(windows))]
pub fn list(folder: &Path) -> io::Result<Vec<Told>> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        // It may have gone away meanwhile.
        let Ok(data) = entry.metadata() else { continue };
        all.push(Told {
            name: entry.file_name(),
            link: data.is_symlink(),
            hidden: false,
            folder: data.is_dir(),
            size: data.is_file().then_some(data.len()),
            modified: crate::modified(&data),
        });
    }
    Ok(all)
}

/// The same. Windows has all of that in the list, while to open each file for it takes long on a
/// drive of the network. `read_dir` would ask for some twenty files at a time there: this asks for
/// some hundreds.
#[cfg(windows)]
pub fn list(folder: &Path) -> io::Result<Vec<Told>> {
    use windows::{
        Win32::{
            Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, HANDLE},
            Storage::FileSystem::{
                FIND_FIRST_EX_LARGE_FETCH, FindClose, FindExInfoBasic, FindExSearchNameMatch,
                FindFirstFileExW, FindNextFileW, WIN32_FIND_DATAW,
            },
        },
        core::{Error, HSTRING},
    };

    struct Search(HANDLE);
    impl Drop for Search {
        fn drop(&mut self) {
            // SAFETY: it is open, and nobody else has it.
            let _ = unsafe { FindClose(self.0) };
        }
    }
    // Windows' own errors are in the lower half of such a code.
    let failed = |error: Error| io::Error::from_raw_os_error(error.code().0 & 0xffff);

    let all = HSTRING::from(all_in(folder)?.as_os_str());
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: the place is one for what that level of detail gives, and lives as long as the call.
    let search = unsafe {
        let (place, flags) = ((&raw mut data).cast(), FIND_FIRST_EX_LARGE_FETCH);
        FindFirstFileExW(&all, FindExInfoBasic, place, FindExSearchNameMatch, None, flags)
    };
    let search = match search {
        Ok(search) => Search(search),
        // An empty drive does not even have itself in it, as an empty folder has.
        Err(error) if error.code() == ERROR_FILE_NOT_FOUND.into() => return Ok(Vec::new()),
        Err(error) => return Err(failed(error)),
    };
    let mut found = Vec::new();
    loop {
        found.extend(told(&data));
        // SAFETY: the search is open, and the place lives as long as the call.
        match unsafe { FindNextFileW(search.0, &mut data) } {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_NO_MORE_FILES.into() => return Ok(found),
            Err(error) => return Err(failed(error)),
        }
    }
}

#[cfg(windows)]
fn told(data: &windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW) -> Option<Told> {
    use std::os::windows::ffi::OsStringExt;
    const HIDDEN: u32 = 0x2;
    const FOLDER: u32 = 0x10;
    const SPECIAL: u32 = 0x400;
    /// Of what is special, it stands for something else. Files that are only on the web so far are
    /// special too.
    const LEADS_ELSEWHERE: u32 = 0x2000_0000;
    /// From 1601 to 1970, in parts of 100 ns.
    const BEFORE: u64 = 116_444_736_000_000_000;

    let name = data.cFileName.split(|letter| *letter == 0).next().unwrap_or_default();
    let name = OsString::from_wide(name);
    if name == "." || name == ".." {
        return None;
    }
    let is = |what: u32| data.dwFileAttributes & what != 0;
    let both = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
    let time = both(data.ftLastWriteTime.dwHighDateTime, data.ftLastWriteTime.dwLowDateTime);
    Some(Told {
        name,
        link: is(SPECIAL) && data.dwReserved0 & LEADS_ELSEWHERE != 0,
        hidden: is(HIDDEN),
        folder: is(FOLDER),
        size: (!is(FOLDER)).then(|| both(data.nFileSizeHigh, data.nFileSizeLow)),
        modified: time.checked_sub(BEFORE).map(|time| time / 10_000),
    })
}

/// What stands for all that is in a folder. Windows takes no more than 260 characters unless it is
/// told that the path is written out.
#[cfg(windows)]
fn all_in(folder: &Path) -> io::Result<std::path::PathBuf> {
    use std::os::windows::ffi::OsStrExt;
    let all = std::path::absolute(folder)?.join("*");
    if all.as_os_str().encode_wide().count() < 248 {
        return Ok(all);
    }
    let Some(text) = all.to_str().filter(|text| !text.starts_with(r"\\?\")) else { return Ok(all) };
    Ok(match text.strip_prefix(r"\\") {
        Some(share) => format!(r"\\?\UNC\{share}"),
        None => format!(r"\\?\{text}"),
    }
    .into())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn tells_what_each_file_tells_itself() {
        let folder = tempfile::tempdir().unwrap();
        assert!(list(folder.path()).unwrap().is_empty());
        fs::create_dir(folder.path().join("第 1 季")).unwrap();
        for number in 0..500 {
            fs::write(folder.path().join(format!("Film {number}.mkv")), vec![0; number]).unwrap();
        }
        let all = list(folder.path()).unwrap();
        assert_eq!(all.len(), 501);
        for told in all {
            let data = fs::metadata(folder.path().join(&told.name)).unwrap();
            assert!(!told.link && !told.hidden);
            assert_eq!((told.folder, told.size), (data.is_dir(), data.is_file().then_some(data.len())));
            assert_eq!(told.modified, crate::modified(&data));
        }
        assert!(list(&folder.path().join("Film 1.mkv")).is_err());
        let gone = list(&folder.path().join("gone")).err().unwrap();
        assert_eq!(gone.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn looks_into_folders_with_long_ways_to_them() {
        let folder = tempfile::tempdir().unwrap();
        let mut deep = folder.path().to_owned();
        for _ in 0..8 {
            deep.push("a folder with a name that is quite long");
        }
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("film.mkv"), b"x").unwrap();
        let all = list(&deep).unwrap();
        assert_eq!((all.len(), &*all[0].name), (1, std::ffi::OsStr::new("film.mkv")));
    }
}
