//! Files that Kadro writes: whole, or not at all.

use std::{
    fs,
    io::{self, Write},
    path::Path,
};

/// Writes a file that is needed for as long as the app runs.
pub fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    write_by(path, |part| fs::write(part, data))
}

/// Writes one that is there to stay. It waits for the disk, which may write the
/// name first: a power cut in between would leave an empty file.
pub fn write_to_stay(path: &Path, data: &[u8]) -> io::Result<()> {
    write_by(path, |part| {
        let mut file = fs::File::create(part)?;
        file.write_all(data)?;
        file.sync_all()
    })
}

fn write_by(path: &Path, write: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    let part = path.with_extension("part");
    // The folder was there when the app began. A phone short of room deletes it.
    path.parent().map_or(Ok(()), fs::create_dir_all)?;
    write(&part).and_then(|()| fs::rename(&part, path)).inspect_err(|_| {
        // Half of it is of no use, and the disk may be full.
        let _ = fs::remove_file(&part);
    })
}
