//! Parts of files kept on the disk, so what was seen once plays at once.
//!
//! Each file has a folder, each megabyte of it a file there. Nothing else is
//! written: which parts exist is what the folder lists, a part appears whole
//! (it is renamed into place), and the system may delete any of them at any
//! time, as phones do with caches.

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Read, Seek, SeekFrom},
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::SystemTime,
};

use sha2::{Digest, Sha256};

/// What is left free on the disk for everybody else. What is kept only to have it at
/// hand another time makes way for them.
const LEFT_FREE: u64 = 500_000_000;
/// The same for what goes beyond the budget.
const SPARED: u64 = 2_000_000_000;

/// The parts of remote files on this machine's disk.
pub struct Disk {
    root: PathBuf,
    state: Mutex<State>,
    /// Tells how many bytes are free where a folder is.
    free: fn(&Path) -> io::Result<u64>,
}

#[derive(Default)]
struct State {
    budget: u64,
    /// The same, or less where the disk is nearly full.
    limit: u64,
    used: u64,
    parts: HashMap<(FileKey, u32), Part>,
    /// Counts uses: the part used longest ago goes first.
    clock: u64,
    /// Files of which nothing goes for now, and how many hold them.
    held: HashMap<FileKey, usize>,
}

struct Part {
    len: u64,
    used: u64,
}

/// A file's folder: the start of a hash, in hexadecimal.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct FileKey([u8; 16]);

impl FileKey {
    /// The key of a file by what tells it apart: where it is, its size, and
    /// the tag that changes with its content.
    pub fn new(place: &str, size: u64, tag: Option<&str>) -> Self {
        let text = format!("{place}\n{size}\n{}", tag.unwrap_or_default());
        let hash = Sha256::digest(text);
        FileKey(hash[..16].try_into().expect("a hash has 32 bytes"))
    }

    fn folder(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn parse(folder: &str) -> Option<Self> {
        if folder.len() != 32 || !folder.is_ascii() {
            return None;
        }
        let mut key = [0; 16];
        for (i, byte) in key.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&folder[i * 2..i * 2 + 2], 16).ok()?;
        }
        Some(FileKey(key))
    }
}

impl State {
    /// See [`Disk::limit`], with so many bytes `free` on the disk, if that can be told.
    fn limit(&self, free: Option<u64>) -> u64 {
        let there = free.map_or(u64::MAX, |free| (self.used + free).saturating_sub(LEFT_FREE));
        self.budget.min(there)
    }
}

impl Disk {
    /// Opens the cache in `root`, keeping at most `budget` bytes.
    pub fn open(root: impl Into<PathBuf>, budget: u64) -> io::Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        let mut found: Vec<((FileKey, u32), u64, SystemTime)> = Vec::new();
        for folder in fs::read_dir(&root)?.flatten() {
            let Some(key) = folder.file_name().to_str().and_then(FileKey::parse) else {
                continue;
            };
            let Ok(parts) = fs::read_dir(folder.path()) else {
                continue;
            };
            for part in parts.flatten() {
                let name = part.file_name();
                let number = name.to_str().and_then(|name| name.parse().ok());
                let (Some(number), Ok(about)) = (number, part.metadata()) else {
                    // Left half-written by a crash.
                    let _ = fs::remove_file(part.path());
                    continue;
                };
                let written = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                found.push(((key, number), about.len(), written));
            }
        }
        found.sort_by_key(|(_, _, written)| *written);
        let mut state = State { budget, ..State::default() };
        for (id, len, _) in found {
            state.clock += 1;
            state.used += len;
            let used = state.clock;
            state.parts.insert(id, Part { len, used });
        }
        let disk = Disk { root, state: Mutex::new(state), free: |folder| fs4::available_space(folder) };
        disk.make_room(0);
        Ok(disk)
    }

    /// The parts of a file that are here.
    pub fn parts(&self, key: FileKey) -> Vec<u32> {
        let state = self.state.lock().unwrap();
        let parts = state.parts.keys().filter(|(file, _)| *file == key);
        parts.map(|(_, number)| *number).collect()
    }

    /// Reads a part. One that is gone, or not `len` long, is forgotten.
    pub fn read(&self, key: FileKey, number: u32, len: u64) -> io::Result<Vec<u8>> {
        let data = fs::read(self.path(key, number)).and_then(|data| {
            if data.len() as u64 == len { Ok(data) } else { Err(io::ErrorKind::UnexpectedEof.into()) }
        });
        let mut state = self.state.lock().unwrap();
        match data {
            Ok(data) => {
                state.clock += 1;
                let used = state.clock;
                if let Some(part) = state.parts.get_mut(&(key, number)) {
                    part.used = used;
                }
                Ok(data)
            }
            Err(error) => {
                if let Some(part) = state.parts.remove(&(key, number)) {
                    state.used -= part.len;
                }
                drop(state);
                let _ = fs::remove_file(self.path(key, number));
                Err(error)
            }
        }
    }

    /// Looks which parts of a file are really here still, after one was not: where
    /// the system cleans up, it takes more than one.
    pub fn check(&self, key: FileKey) -> HashSet<u32> {
        // Whoever writes one now tells of it after this.
        let mut state = self.state.lock().unwrap();
        let folder = fs::read_dir(self.root.join(key.folder())).into_iter().flatten().flatten();
        let names = folder.map(|part| part.file_name());
        let here: HashSet<u32> = names.filter_map(|name| name.to_str()?.parse().ok()).collect();
        let gone = state.parts.extract_if(|(file, number), _| *file == key && !here.contains(number));
        let gone: u64 = gone.map(|(_, part)| part.len).sum();
        state.used -= gone;
        here
    }

    /// Reads some bytes of a part, for one who is after no more.
    pub fn read_some(&self, key: FileKey, number: u32, range: Range<u64>) -> io::Result<Vec<u8>> {
        let mut file = fs::File::open(self.path(key, number))?;
        file.seek(SeekFrom::Start(range.start))?;
        let mut data = vec![0; (range.end - range.start) as usize];
        file.read_exact(&mut data)?;
        Ok(data)
    }

    /// Keeps a part, making room for it first.
    pub fn write(&self, key: FileKey, number: u32, data: &[u8]) -> io::Result<()> {
        let len = data.len() as u64;
        self.make_room(len);
        let after = self.used() + len;
        if after > self.limit() && !(self.is_held(key) && after <= self.room()) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        let path = self.path(key, number);
        let write = || {
            let folder = path.parent().expect("a part is in its file's folder");
            fs::create_dir_all(folder)?;
            let unfinished = path.with_extension("tmp");
            let written = fs::write(&unfinished, data).and_then(|()| fs::rename(&unfinished, &path));
            written.inspect_err(|_| _ = fs::remove_file(&unfinished))
        };
        write().or_else(|error| match error.kind() {
            // The folder was cleared in that very moment.
            io::ErrorKind::NotFound => write(),
            _ => Err(error),
        })?;
        let mut state = self.state.lock().unwrap();
        state.clock += 1;
        let used = state.clock;
        state.used += len;
        if let Some(old) = state.parts.insert((key, number), Part { len, used }) {
            state.used -= old.len;
        }
        Ok(())
    }

    /// Keeps all there is of a file that has `size` bytes, even if that is more than
    /// the budget, for as long as what this gives is there. It is `None` when the disk
    /// has no room for that.
    pub fn hold(self: &Arc<Self>, key: FileKey, size: u64) -> Option<Hold> {
        if size > self.room() {
            return None;
        }
        *self.state.lock().unwrap().held.entry(key).or_default() += 1;
        Some(Hold { disk: self.clone(), key })
    }

    fn is_held(&self, key: FileKey) -> bool {
        self.state.lock().unwrap().held.contains_key(&key)
    }

    /// The most bytes there may be of files that are held. All others make way for
    /// them.
    fn room(&self) -> u64 {
        let free = (self.free)(&self.root).ok();
        let state = self.state.lock().unwrap();
        let beyond = free.map_or(0, |free| (state.used + free).saturating_sub(SPARED));
        state.limit(free).max(beyond)
    }

    /// Whether the part is still here.
    pub fn has(&self, key: FileKey, number: u32) -> bool {
        self.state.lock().unwrap().parts.contains_key(&(key, number))
    }

    /// Bytes in use.
    pub fn used(&self) -> u64 {
        self.state.lock().unwrap().used
    }

    pub fn budget(&self) -> u64 {
        self.state.lock().unwrap().budget
    }

    /// How much can be kept: the budget, or less where the disk is nearly full.
    pub fn limit(&self) -> u64 {
        self.state.lock().unwrap().limit
    }

    /// Changes how much may be kept, and drops what is over it.
    pub fn set_budget(&self, budget: u64) {
        self.state.lock().unwrap().budget = budget;
        self.make_room(0);
    }

    /// Forgets everything.
    pub fn clear(&self) {
        let mut state = self.state.lock().unwrap();
        state.parts.clear();
        state.used = 0;
        for folder in fs::read_dir(&self.root).into_iter().flatten().flatten() {
            let name = folder.file_name();
            if name.to_str().and_then(FileKey::parse).is_some() {
                let _ = fs::remove_dir_all(folder.path());
            }
        }
    }

    /// Drops the parts used longest ago until `len` more bytes fit.
    fn make_room(&self, len: u64) {
        let free = (self.free)(&self.root).ok();
        let mut state = self.state.lock().unwrap();
        state.limit = state.limit(free);
        if state.used + len <= state.limit {
            return;
        }
        // A little more than asked, so that not every write has to.
        let target = state.limit.saturating_sub(len + state.limit / 20);
        let parts = state.parts.iter().filter(|((file, _), _)| !state.held.contains_key(file));
        let mut oldest: Vec<_> = parts.map(|(id, part)| (part.used, *id)).collect();
        oldest.sort_unstable_by_key(|(used, _)| *used);
        for (_, id) in oldest {
            if state.used <= target {
                break;
            }
            if let Some(part) = state.parts.remove(&id) {
                state.used -= part.len;
            }
            let path = self.path(id.0, id.1);
            let _ = fs::remove_file(&path);
            // Succeeds for the last part only.
            let _ = fs::remove_dir(path.parent().unwrap_or(Path::new("")));
        }
    }

    fn path(&self, key: FileKey, number: u32) -> PathBuf {
        self.root.join(key.folder()).join(number.to_string())
    }
}

/// As long as this is there, nothing of its file goes. After that the budget
/// counts again.
pub struct Hold {
    disk: Arc<Disk>,
    key: FileKey,
}

impl Drop for Hold {
    fn drop(&mut self) {
        {
            let held = &mut self.disk.state.lock().unwrap().held;
            let left = held.get(&self.key).map_or(0, |holders| holders - 1);
            match left {
                0 => held.remove(&self.key),
                left => held.insert(self.key, left),
            };
        }
        self.disk.make_room(0);
    }
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn keeps_parts_from_one_run_to_the_next() {
        let dir = tempdir().unwrap();
        let key = FileKey::new("http:host/a.mkv", 3000, Some("v1"));
        let disk = Disk::open(dir.path(), 1 << 20).unwrap();
        disk.write(key, 0, &[1; 1000]).unwrap();
        disk.write(key, 2, &[2; 1000]).unwrap();
        // A part written again counts once.
        disk.write(key, 2, &[3; 1000]).unwrap();
        assert_eq!(disk.used(), 2000);

        fs::write(dir.path().join(key.folder()).join("7.tmp"), "half").unwrap();
        let disk = Disk::open(dir.path(), 1 << 20).unwrap();
        let mut parts = disk.parts(key);
        parts.sort();
        assert_eq!(parts, [0, 2]);
        assert_eq!(disk.used(), 2000);
        assert_eq!(disk.read(key, 2, 1000).unwrap(), [3; 1000]);
        assert!(!dir.path().join(key.folder()).join("7.tmp").exists());
        // Another version of the file has none of them.
        let newer = FileKey::new("http:host/a.mkv", 3000, Some("v2"));
        assert!(disk.parts(newer).is_empty());
    }

    #[test]
    fn drops_what_was_used_longest_ago() {
        let dir = tempdir().unwrap();
        let key = FileKey::new("a", 1, None);
        let disk = Disk::open(dir.path(), 10_000).unwrap();
        for number in 0..10 {
            disk.write(key, number, &[0; 1000]).unwrap();
        }
        disk.read(key, 0, 1000).unwrap();
        disk.write(key, 10, &[0; 1000]).unwrap();
        assert!(disk.has(key, 0), "just used");
        assert!(!disk.has(key, 1), "the oldest");
        assert!(disk.used() <= 10_000);
        disk.set_budget(3000);
        assert!(disk.used() <= 3000);
        disk.clear();
        assert_eq!(disk.used(), 0);
        assert!(disk.parts(key).is_empty());
    }

    #[test]
    fn copes_with_parts_the_system_deleted() {
        let dir = tempdir().unwrap();
        let key = FileKey::new("a", 1, None);
        let disk = Disk::open(dir.path(), 1 << 20).unwrap();
        disk.write(key, 4, &[9; 500]).unwrap();
        fs::remove_file(dir.path().join(key.folder()).join("4")).unwrap();
        assert!(disk.read(key, 4, 500).is_err());
        assert!(!disk.has(key, 4));
        assert_eq!(disk.used(), 0);
        // One cut short is no better.
        disk.write(key, 5, &[9; 500]).unwrap();
        assert!(disk.read(key, 5, 600).is_err());
        assert!(!disk.has(key, 5));
    }

    #[test]
    fn keeps_a_whole_file_as_long_as_it_is_held() {
        let dir = tempdir().unwrap();
        let (film, other) = (FileKey::new("film", 1, None), FileKey::new("other", 1, None));
        let mut disk = Disk::open(dir.path(), 5000).unwrap();
        disk.free = |_| Ok(SPARED + 12_000);
        let disk = Arc::new(disk);
        disk.write(other, 0, &[0; 1000]).unwrap();
        // What the others take may be had as well, but not what is spared.
        assert!(disk.hold(film, 13_001).is_none());
        let (hold, again) = (disk.hold(film, 13_000).unwrap(), disk.hold(film, 9000).unwrap());
        for number in 0..9 {
            disk.write(film, number, &[0; 1000]).unwrap();
        }
        assert_eq!((disk.used(), disk.has(other, 0)), (9000, false));
        // Others do not take what is there of it, nor go beyond the budget.
        assert!(disk.write(other, 1, &[0; 1000]).is_err());
        drop(again);
        assert_eq!(disk.parts(film).len(), 9);
        drop(hold);
        assert!(disk.used() <= 5000);
        assert!(disk.has(film, 8) && !disk.has(film, 0));
        disk.write(other, 1, &[0; 1000]).unwrap();
    }

    #[test]
    fn stops_before_the_disk_is_full() {
        let dir = tempdir().unwrap();
        let film = FileKey::new("film", 1, None);
        let mut disk = Disk::open(dir.path(), 1500).unwrap();
        // Somebody else needed the room meanwhile.
        disk.free = |_| Ok(SPARED - 1);
        let disk = Arc::new(disk);
        assert!(disk.hold(film, 1501).is_none());
        let _hold = disk.hold(film, 1500).unwrap();
        disk.write(film, 0, &[0; 1000]).unwrap();
        assert!(disk.write(film, 1, &[0; 1000]).is_err());
        assert!(disk.has(film, 0));
        disk.write(film, 1, &[0; 500]).unwrap();
    }

    #[test]
    fn makes_way_where_the_disk_is_nearly_full() {
        let dir = tempdir().unwrap();
        let film = FileKey::new("film", 1, None);
        let mut disk = Disk::open(dir.path(), 5000).unwrap();
        for number in 0..4 {
            disk.write(film, number, &[0; 1000]).unwrap();
        }
        assert_eq!((disk.limit(), disk.used()), (5000, 4000));
        disk.free = |_| Ok(LEFT_FREE - 1500);
        disk.write(film, 4, &[0; 1000]).unwrap();
        assert_eq!((disk.limit(), disk.used()), (2500, 2000));
        assert!(disk.has(film, 3) && disk.has(film, 4));
        // There is no room at all. Whoever has something to keep hears of it at once.
        disk.free = |_| Ok(0);
        assert!(disk.write(film, 5, &[0; 1000]).is_err());
        assert_eq!((disk.limit(), disk.used(), disk.budget()), (0, 0, 5000));
        assert!(Arc::new(disk).hold(film, 1).is_none());
    }

    #[test]
    fn notices_all_that_the_system_took() {
        let dir = tempdir().unwrap();
        let disk = Disk::open(dir.path(), 5000).unwrap();
        let (film, other) = (FileKey::new("film", 1, None), FileKey::new("other", 1, None));
        for number in 0..4 {
            disk.write(film, number, &[0; 100]).unwrap();
        }
        disk.write(other, 1, &[0; 100]).unwrap();
        for number in [1, 2] {
            fs::remove_file(disk.path(film, number)).unwrap();
        }
        assert!(disk.read(film, 1, 100).is_err());
        assert_eq!((disk.has(film, 2), disk.used()), (true, 400));
        assert_eq!(disk.check(film), HashSet::from([0, 3]));
        assert_eq!((disk.has(film, 2), disk.used()), (false, 300));
        assert_eq!(disk.check(FileKey::new("none", 1, None)), HashSet::new());
    }

    #[test]
    fn refuses_what_can_never_fit() {
        let dir = tempdir().unwrap();
        let disk = Disk::open(dir.path(), 100).unwrap();
        assert!(disk.write(FileKey::new("a", 1, None), 0, &[0; 101]).is_err());
        assert_eq!(disk.used(), 0);
    }
}
