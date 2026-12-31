//! MP4 with sounds Android's player does not know, or a picture it does not find.

use super::{
    super::matroska::{number, text},
    *,
};
use crate::index::mp4::tests::{atom, numbers};

/// It plays samples, and none of the formats that can be decoded for it.
const CAN: Can = Can { samples: true, ..Can::SEE };

/// The parts of a second in which the picture counts, and those of a picture: there are 25.
const SCALE: i64 = 12_800;
const PICTURE: i64 = SCALE / 25;
/// The samples in a packet of the sound that comes along as it is.
const FRAME: i64 = 1024;

#[derive(Clone, Copy)]
enum Sound {
    /// One that nobody knows.
    Unknown,
    /// AAC. It comes along as it is.
    Plain,
    /// The same, with 312 samples in front that are no part of it.
    Opus,
    /// Samples that are known, by a name: how many bits, and whether the lower byte is first.
    Samples(&'static [u8; 4], usize, bool),
    /// What the tests of `kadro-sound` have, over and over: a name, the file, and how many
    /// samples a packet has.
    Clip(&'static [u8; 4], &'static str, i64),
}

const LONG: Sound = Sound::Samples(b"in24", 24, false);
const EAC3: Sound = Sound::Clip(b"ec-3", "5.1.eac3", 1536);
const TRUEHD: Sound = Sound::Clip(b"mlpa", "5.1.thd", 40);
const ALAC: Sound = Sound::Clip(b"alac", "5.1.caf", 4096);
const MP2: Sound = Sound::Clip(b"mp4a", "stereo.mp2", 1152);
const MP2_BY_NAME: Sound = Sound::Clip(b".mp2", "stereo.mp2", 1152);

struct Recipe {
    picture: &'static [u8; 4],
    sounds: &'static [Sound],
    seconds: i64,
    /// Pictures from one keyframe to the next. If each is one, nothing says so.
    group: u64,
    /// The last pictures of a group are made of the next one as well.
    open: bool,
    /// How much is hidden at the beginning, how much later than the sounds the picture
    /// begins, and how much longer they are, in milliseconds.
    cut: i64,
    late: i64,
    longer: i64,
    /// How long nothing is heard at the beginning, in milliseconds.
    quiet: i64,
    /// The picture stays the same, in milliseconds.
    still: Range<i64>,
    /// Pictures are said to be shown before their turn.
    early: bool,
    /// How long a chunk is, in milliseconds. All of a track may be in one.
    chunk: i64,
    /// The tables are behind all that, and have eight bytes for a place.
    behind: bool,
    /// It was filmed with a telephone.
    turned: bool,
    /// The picture changes what it is on the way.
    changes: bool,
    /// Its sounds are described as QuickTime does it, which says more of them.
    quicktime: bool,
}

impl Default for Recipe {
    fn default() -> Self {
        Recipe {
            picture: b"avc1",
            sounds: &[Sound::Unknown, Sound::Plain, LONG],
            seconds: 12,
            group: 50,
            open: false,
            cut: 0,
            late: 0,
            longer: 0,
            quiet: 0,
            still: 0..0,
            early: false,
            chunk: 500,
            behind: false,
            turned: false,
            changes: false,
            quicktime: false,
        }
    }
}

struct Made {
    dir: TempDir,
    /// When each is shown, which may be before the beginning.
    pictures: Vec<Block>,
    /// The sound that comes along as it is.
    plain: Vec<(i64, Vec<u8>)>,
}

/// A track on its way into the file.
#[derive(Default)]
struct Track {
    handler: &'static [u8],
    entry: Vec<u8>,
    scale: i64,
    /// So many milliseconds of nothing, and the ticks that are hidden after that.
    edits: [i64; 2],
    /// How long each sample lasts, and how long it waits.
    lasts: Vec<[u32; 2]>,
    waits: Vec<[u32; 2]>,
    keys: Vec<u32>,
    /// One, if they are all alike.
    sizes: Vec<u32>,
    /// When each chunk comes in the file, how many samples it has, and what they are.
    chunks: Vec<(i64, u32, Vec<u8>)>,
}

/// How many there are of the same behind one another.
fn runs(all: impl Iterator<Item = i64>) -> Vec<[u32; 2]> {
    let mut runs: Vec<[u32; 2]> = Vec::new();
    for one in all {
        let one = (one as i32).cast_unsigned();
        match runs.last_mut() {
            Some([count, same]) if *same == one => *count += 1,
            _ => runs.push([1, one]),
        }
    }
    runs
}

impl Track {
    /// Adds so many samples that begin at `time`, in milliseconds.
    fn add(&mut self, chunk: i64, time: i64, count: u32, data: &[u8]) {
        let begins = if chunk == 0 { 0 } else { time / chunk * chunk };
        match self.chunks.last_mut() {
            Some((begun, samples, all)) if *begun == begins => {
                *samples += count;
                all.extend_from_slice(data);
            }
            _ => self.chunks.push((begins, count, data.to_vec())),
        }
    }

    fn count(&self) -> u32 {
        self.chunks.iter().map(|(_, count, _)| count).sum()
    }

    /// Its boxes, with its chunks at these places.
    fn boxes(&self, id: u32, recipe: &Recipe, places: &[u64]) -> Vec<u8> {
        let table = |kind: &[u8; 4], rows: &[u32], width: usize| {
            atom(kind, &[&numbers(&[0, (rows.len() / width) as u32]), &numbers(rows)])
        };
        let one = 1u32 << 16;
        let matrix = match recipe.turned {
            false => [one, 0, 0, 0, one, 0, 0, 0, 1 << 30],
            true => [0, one, 0, one.wrapping_neg(), 0, 0, 0, 0, 1 << 30],
        };
        let tkhd = atom(b"tkhd", &[&numbers(&[3, 0, 0, id, 0, 0, 0, 0, 0, 0]), &numbers(&matrix), &[0; 8]]);
        let hidden = (self.edits[1] as i32).cast_unsigned();
        let mut edits = vec![[60_000, hidden, one]];
        if self.edits[0] > 0 {
            edits.insert(0, [self.edits[0] as u32, u32::MAX, one]);
        }
        let edits = match self.edits {
            [0, 0] => Vec::new(),
            _ => atom(b"edts", &[&table(b"elst", edits.as_flattened(), 3)]),
        };
        // It is in Japanese.
        let mdhd = atom(b"mdhd", &[&numbers(&[0, 0, 0, self.scale as u32, 0, 0x2a0e_0000])]);
        let hdlr = atom(b"hdlr", &[&[0; 8], self.handler, &[0; 12]]);
        let entries = if recipe.changes { [&self.entry[..]; 2].concat() } else { self.entry.clone() };
        let stsd = atom(b"stsd", &[&numbers(&[0, 1 + u32::from(recipe.changes)]), &entries]);
        let mut in_chunks = Vec::new();
        for (number, (_, count, _)) in (1..).zip(&self.chunks) {
            if in_chunks.last_chunk::<3>().is_none_or(|[_, before, _]| before != count) {
                in_chunks.extend([number, *count, 1]);
            }
        }
        let stsz = match self.sizes[..] {
            [same] => atom(b"stsz", &[&numbers(&[0, same, self.count()])]),
            _ => atom(b"stsz", &[&numbers(&[0, 0, self.count()]), &numbers(&self.sizes)]),
        };
        let places = if recipe.behind {
            let places: Vec<_> = places.iter().flat_map(|place| place.to_be_bytes()).collect();
            atom(b"co64", &[&numbers(&[0, self.chunks.len() as u32]), &places])
        } else {
            table(b"stco", &places.iter().map(|place| *place as u32).collect::<Vec<_>>(), 1)
        };
        let mut tables = vec![stsd, table(b"stts", self.lasts.as_flattened(), 2)];
        tables.extend((!self.waits.is_empty()).then(|| table(b"ctts", self.waits.as_flattened(), 2)));
        tables.extend((!self.keys.is_empty()).then(|| table(b"stss", &self.keys, 1)));
        tables.extend([table(b"stsc", &in_chunks, 3), stsz, places]);
        let minf = atom(b"minf", &[&atom(b"stbl", &[&tables.concat()])]);
        atom(b"trak", &[&tkhd, &edits, &atom(b"mdia", &[&mdhd, &hdlr, &minf])])
    }
}

impl Recipe {
    /// Its picture, and when each of them is shown.
    fn picture(&self) -> (Track, Vec<Block>) {
        let order = if self.open { open_order } else { order };
        let mut shown = order(self.seconds as u64 * 25, self.group);
        shown.retain(|number| !self.still.contains(&(*number as i64 * 40)));
        let mut turns = shown.clone();
        turns.sort_unstable();
        let after = turns.iter().skip(1).copied().chain([self.seconds as u64 * 25]);
        let delay = if self.early { 0 } else { 2 };
        let waits =
            shown.iter().zip(&turns).map(|(shown, turn)| (*shown as i64 - *turn as i64 + delay) * PICTURE);
        let is_key = |number: u64| number.is_multiple_of(self.group);
        let size = [&[0; 24][..], &640u16.to_be_bytes(), &360u16.to_be_bytes(), &[0; 50]].concat();
        let setup = match self.picture {
            b"avc1" => atom(b"avcC", &[&filler(1, 300)]),
            b"hvc1" => atom(b"hvcC", &[&filler(1, 300)]),
            b"av01" => atom(b"av1C", &[&filler(1, 300)]),
            b"mp4v" => {
                atom(b"esds", &[&[0, 0, 0, 0, 3, 30, 0, 1, 0, 4, 22, 0x20], &[0; 12], b"\x05\x07setting"])
            }
            _ => atom(b"vpcC", &[&[1, 0, 0, 0]]),
        };
        let mut track = Track {
            handler: b"vide",
            entry: atom(self.picture, &[&size, &setup]),
            scale: SCALE,
            edits: [self.late, delay * PICTURE + self.cut * SCALE / 1000],
            lasts: runs(turns.iter().zip(after).map(|(turn, after)| (after - turn) as i64 * PICTURE)),
            waits: runs(waits),
            ..Track::default()
        };
        if self.group > 1 {
            track.keys.extend((1..).zip(&shown).filter(|(_, picture)| is_key(**picture)).map(|(at, _)| at));
        }
        let mut pictures = Vec::new();
        for (number, turn) in shown.into_iter().zip(turns) {
            let data = filler(number, 400 + number as usize * 37 % 3000);
            track.sizes.push(data.len() as u32);
            track.add(self.chunk, turn as i64 * 40, 1, &data);
            let time = number as i64 * 40 - self.cut + self.late;
            pictures.push((1, time, if is_key(number) { KEY } else { 0 }, data));
        }
        (track, pictures)
    }

    /// One of its sounds, and the packets of the one that comes along as it is.
    fn sound(&self, sound: Sound) -> (Track, Vec<(i64, Vec<u8>)>) {
        let length = (self.seconds * 1000 + self.longer) * RATE / 1000;
        let (code, channels, bits, more) = match sound {
            Sound::Unknown => (b"QDM2", 2u8, 16, Vec::new()),
            Sound::Plain => {
                let setup = [5, 2, 0x11, 0x90, 6, 1, 2];
                let esds = [&[0, 0, 0, 0, 3, 25, 0, 1, 0, 4, 17, 0x40, 0x15][..], &[0; 11], &setup].concat();
                (b"mp4a", 2, 16, atom(b"esds", &[&esds]))
            }
            Sound::Opus => {
                let setup =
                    [0, 2, 312u16.to_be_bytes()[0], 312u16.to_be_bytes()[1], 0, 0, 0xbb, 0x80, 0, 5, 0];
                (b"Opus", 2, 16, atom(b"dOps", &[&setup]))
            }
            Sound::Samples(code @ b"ipcm", bits, lower) => {
                (code, 2, 16, atom(b"pcmC", &[&[0, 0, 0, 0, lower.into(), bits as u8]]))
            }
            Sound::Samples(code, bits, lower) => {
                (code, 2, bits, atom(b"wave", &[&atom(b"enda", &[&[0, lower.into()]])]))
            }
            // FFmpeg tells how many bits there are a second as well, and that behind it.
            Sound::Clip(code @ b"alac", name, _) => {
                let more = [atom(code, &[&[0; 4], &setup(name)]), atom(b"btrt", &[&[0; 12]])];
                (code, 6, 16, more.concat())
            }
            // It says no more than that it is one of MPEG's.
            Sound::Clip(code @ b"mp4a", ..) => {
                (code, 2, 16, atom(b"esds", &[&[0, 0, 0, 0, 3, 18, 0, 1, 0, 4, 13, 0x6b], &[0; 12]]))
            }
            Sound::Clip(code @ b".mp2", ..) => (code, 2, 16, Vec::new()),
            Sound::Clip(code, ..) => (code, 6, 16, Vec::new()),
        };
        let numbers = [[0, channels], [0, bits as u8], [0; 2], [0; 2], [0xbb, 0x80], [0; 2]];
        let version = [[0; 8], [0, u8::from(self.quicktime), 0, 0, 0, 0, 0, 0]];
        let longer = vec![0; if self.quicktime { 16 } else { 0 }];
        let entry = atom(code, &[version.as_flattened(), numbers.as_flattened(), &longer, &more]);
        let hidden = self.cut * RATE / 1000;
        let mut track =
            Track { handler: b"soun", entry, scale: RATE, edits: [self.quiet, hidden], ..Track::default() };
        let mut plain: Vec<(i64, _)> = Vec::new();
        let time = |at: i64| at * 1000 / RATE;
        match sound {
            Sound::Unknown => {
                for at in 0..length / 4800 {
                    track.add(self.chunk, at * 100, 1, &[7; 50]);
                }
                (track.lasts, track.sizes) = (vec![[track.count(), 4800]], vec![50]);
            }
            Sound::Plain => {
                // Its decoder gives a packet that is not part of the sound.
                track.edits[1] += FRAME;
                for number in 0..length / FRAME + 1 {
                    let data = filler(number as u64, 90 + number as usize * 53 % 700);
                    track.sizes.push(data.len() as u32);
                    track.add(self.chunk, time(number * FRAME), 1, &data);
                    let heard = (number - 1) * FRAME - hidden;
                    plain.push(((heard * 1000 + RATE / 2).div_euclid(RATE), data));
                }
                track.lasts = vec![[track.count(), FRAME as u32]];
            }
            Sound::Opus => {
                track.edits[1] += 312;
                for number in 0..length / 960 {
                    let data = filler(number as u64, 90);
                    track.add(self.chunk, time(number * 960), 1, &data);
                    // In Matroska what is in front counts as well.
                    plain.push((number * 20 - self.cut, data));
                }
                (track.lasts, track.sizes) = (vec![[track.count(), 960]], vec![90]);
            }
            Sound::Samples(_, bits, lower) => {
                // Pieces of ten milliseconds.
                for first in (0..length).step_by(480) {
                    let sound = (first..first + 480).flat_map(|at| [0, 1].map(|channel| sample(at, channel)));
                    let bytes = |sample: i16| {
                        let mut bytes = (i32::from(sample) << (bits - 16)).to_le_bytes();
                        if !lower {
                            bytes[..bits / 8].reverse();
                        }
                        bytes.into_iter().take(bits / 8)
                    };
                    track.add(self.chunk, time(first), 480, &sound.flat_map(bytes).collect::<Vec<_>>());
                }
                // QuickTime says so, whatever one takes.
                (track.lasts, track.sizes) = (vec![[track.count(), 1]], vec![1]);
            }
            Sound::Clip(_, name, each) => {
                for (number, data) in (0..length / each).zip(cut(name).iter().cycle()) {
                    track.sizes.push(data.len() as u32);
                    track.add(self.chunk, time(number * each), 1, data);
                }
                track.lasts = vec![[track.count(), each as u32]];
            }
        }
        let plain = plain.into_iter().map(|(time, data)| (time + self.quiet, data));
        (track, plain.collect())
    }

    fn make(&self) -> Made {
        let (picture, pictures) = self.picture();
        let (mut tracks, mut plain) = (vec![picture], Vec::new());
        for sound in self.sounds {
            let (track, packets) = self.sound(*sound);
            tracks.push(track);
            plain.extend(packets);
        }
        let length = self.seconds * 1000 + self.longer.max(0) - self.cut;
        let mvhd = atom(b"mvhd", &[&numbers(&[0, 0, 0, 1000, length as u32]), &[0; 80]]);
        // The chunks as they come in the file, and where they are in it.
        let mut order: Vec<_> = (0..tracks.len())
            .flat_map(|track| (0..tracks[track].chunks.len()).map(move |chunk| (track, chunk)))
            .collect();
        order.sort_by_key(|(track, chunk)| (tracks[*track].chunks[*chunk].0, *track));
        let data = |(track, chunk): &(usize, usize)| &tracks[*track].chunks[*chunk].2;
        let moov = |begins: usize| {
            let mut places = vec![Vec::new(); tracks.len()];
            let mut place = begins;
            for one in &order {
                places[one.0].push(place as u64);
                place += data(one).len();
            }
            let boxes: Vec<_> = (1..).zip(&tracks).zip(places).collect();
            let boxes = boxes.iter().map(|((id, track), places)| track.boxes(*id, self, places));
            atom(b"moov", &[&mvhd, &boxes.collect::<Vec<_>>().concat()])
        };
        let ftyp = atom(b"ftyp", &[b"isom", &[0; 4], b"isommp42"]);
        let mdat = atom(b"mdat", &[&order.iter().flat_map(data).copied().collect::<Vec<_>>()]);
        let begins = ftyp.len() + 8;
        let file = if self.behind {
            [ftyp, mdat, moov(begins)].concat()
        } else {
            let moov = moov(begins + moov(0).len());
            [ftyp, moov, mdat].concat()
        };
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("film.mp4"), file).unwrap();
        Made { dir, pictures, plain }
    }

    /// The moments a player can go to: those of its keyframes, if they are not too close.
    fn moments(&self) -> Vec<i64> {
        let keys = (0..self.seconds * 1000).step_by(self.group as usize * 40);
        let keys = keys.filter(|time| !self.still.contains(time)).map(|time| time - self.cut + self.late);
        let hidden = keys.clone().filter(|time| *time <= 0).count();
        let mut moments = vec![0];
        for time in keys.skip(hidden.max(1)) {
            if time - moments.last().unwrap() >= 250 {
                moments.push(time);
            }
        }
        moments
    }
}

impl Made {
    fn path(&self) -> PathBuf {
        self.dir.path().join("film.mp4")
    }

    fn place(&self) -> Place {
        Place::File(Arc::new(File::open(self.path()).unwrap()))
    }

    async fn open(&self) -> Arc<Remux> {
        Arc::new(Remux::open(self.place(), CAN).await.unwrap().expect("a film"))
    }

    /// The pictures from a moment on, as they come. What is hidden before the beginning is
    /// needed for what is shown.
    fn pictures(&self, moment: i64) -> Vec<Block> {
        let is_there = |(_, time, flags, _): &Block| *flags == KEY && *time <= moment;
        let begins = self.pictures.iter().rposition(is_there).unwrap_or(0);
        let first = self.pictures[begins].1;
        let shown = self.pictures[begins..].iter().filter(|(_, time, ..)| *time >= first);
        shown.map(|(track, time, flags, data)| (*track, (*time).max(0), *flags, data.clone())).collect()
    }
}

/// Goes from every moment to the end, as a player does. The third sound is one whose samples
/// are known.
async fn check(recipe: Recipe, what: &str) {
    let made = recipe.make();
    let film = made.open().await;
    assert!(film.sounds().map(|(_, comes)| comes).eq([false, true, true]), "{what}");
    let mut player = player(&film, Role::Player);
    let cues = cues(&mut player).await;
    let moments: Vec<_> = cues.iter().map(|(moment, _)| *moment).collect();
    assert_eq!(moments, recipe.moments(), "{what}");
    let hidden = recipe.cut * RATE / 1000;
    for (moment, pos) in cues.into_iter().rev() {
        let what = format!("{what}, from {moment}");
        let found = blocks(&mut player, pos).await;
        let plain = made.plain.iter().filter(|(time, _)| *time >= moment);
        let plain = plain.map(|(time, data)| (2, *time, KEY, data.clone())).collect();
        let others: Vec<_> = found.iter().filter(|block| block.0 < 3).cloned().collect();
        compare(&others, (made.pictures(moment), vec![plain]), &what);

        // The other sound, sample after sample.
        let mut next = moment * RATE / 1000 + hidden;
        for (time, first, count) in heard(&found, hidden, &what) {
            assert_eq!(first, next, "{what}");
            assert!((time * RATE / 1000 + hidden - first).abs() <= RATE / 1000, "{what}: {first} at {time}");
            assert!(count <= 1024, "{what}: {count} in a block");
            next = first + count;
        }
        let ends = (recipe.seconds * 1000 + recipe.longer).max(moment + recipe.cut);
        assert_eq!(next, ends * RATE / 1000, "{what}");

        // Wherever somebody is, the picture and the sound of a moment are near to one another. Only
        // what is left of samples at the end of a cluster comes behind its pictures.
        let is_rest = |block: &&Block| block.0 == 3 && block.3.len() < 4096;
        let mut latest = i64::MIN;
        for (track, time, ..) in found.iter().filter(|block| !is_rest(block)) {
            match track {
                1 => latest = latest.max(*time),
                _ => assert!(latest <= time + 250, "{what}: a picture of {latest} before {time}"),
            }
        }
        let mut earliest = i64::MAX;
        for (track, time, ..) in found.iter().rev() {
            match track {
                1 => earliest = earliest.min(*time),
                _ => assert!(earliest >= time - 250, "{what}: a picture of {earliest} behind {time}"),
            }
        }
    }
}

#[tokio::test]
async fn leads_from_every_moment_to_the_end() {
    check(Recipe::default(), "plain").await;
    check(Recipe { open: true, ..Recipe::default() }, "with pictures made of two groups").await;
    check(Recipe { early: true, ..Recipe::default() }, "with pictures before their turn").await;
    check(Recipe { chunk: 0, behind: true, ..Recipe::default() }, "one track behind the other").await;
    check(Recipe { chunk: 21, ..Recipe::default() }, "in small chunks").await;
    check(Recipe { group: 5, seconds: 3, ..Recipe::default() }, "many keyframes").await;
    check(Recipe { group: 1, seconds: 3, ..Recipe::default() }, "keyframes alone").await;
}

/// Not every track begins with the film and ends with it.
#[tokio::test]
async fn knows_when_what_is_there_is_shown() {
    check(Recipe { cut: 3010, ..Recipe::default() }, "cut in the middle of a group").await;
    check(Recipe { cut: 4000, open: true, ..Recipe::default() }, "cut at a keyframe").await;
    check(Recipe { late: 730, ..Recipe::default() }, "a picture that comes later").await;
    check(Recipe { longer: 14_000, ..Recipe::default() }, "a sound that goes on").await;
    check(Recipe { longer: -5000, ..Recipe::default() }, "a sound that ends before").await;
    let still = Recipe { seconds: 60, group: 100, still: 8000..48_000, ..Recipe::default() };
    check(still, "a picture that stays").await;
}

/// Samples of 16 bits need no decoder, only another name.
#[tokio::test]
async fn takes_samples_by_every_name() {
    for (sound, decodes) in [
        (Sound::Samples(b"ipcm", 16, true), false),
        (Sound::Samples(b"ipcm", 16, false), true),
        (Sound::Samples(b"ipcm", 24, true), true),
        (Sound::Samples(b"in24", 24, true), true),
        (Sound::Samples(b"in32", 32, false), true),
    ] {
        let recipe = Recipe { sounds: vec![sound].leak(), seconds: 6, ..Recipe::default() };
        let film = recipe.make().open().await;
        assert_eq!(film.decodes(0), decodes);
        let mut player = player(&film, Role::Player);
        let cues = cues(&mut player).await;
        let found = blocks(&mut player, cues[1].1).await;
        // It is the only one here.
        let sounds: Vec<_> = found.into_iter().filter(|block| block.0 == 2).collect();
        let sounds: Vec<_> = sounds.into_iter().map(|block| (3, block.1, block.2, block.3)).collect();
        let mut next = 96_000;
        for (_, first, count) in heard(&sounds, 0, "by another name") {
            assert_eq!(first, next);
            next += count;
        }
        assert_eq!(next, 288_000);
    }
}

async fn in_any_order(sounds: &'static [Sound], warm: i64) {
    let made = Recipe { sounds, ..Recipe::default() }.make();
    same_in_any_order(&made.open().await, warm).await;
}

#[tokio::test]
async fn gives_the_same_bytes_in_any_order() {
    in_any_order(&[LONG], 0).await;
}

#[tokio::test]
async fn gives_the_same_bytes_of_alac_in_any_order() {
    in_any_order(&[ALAC], 0).await;
}

#[tokio::test]
async fn gives_the_same_bytes_of_mp2_in_any_order() {
    in_any_order(&[MP2], 0).await;
}

/// In an MP4 it goes by the number of MP3, which every device plays: only its packets tell. Nor is
/// it found there by a device that has a decoder for it.
#[tokio::test]
async fn tells_mp2_from_mp3() {
    let knows = Can { decodes: |name| name == "MP2", ..CAN };
    for sound in [MP2, MP2_BY_NAME] {
        let made = Recipe { sounds: vec![sound].leak(), ..Recipe::default() }.make();
        for (can, decodes) in [(CAN, true), (knows, false)] {
            let film = Remux::open(made.place(), can).await.unwrap().unwrap();
            assert_eq!(film.sounds().collect::<Vec<_>>(), [("MP2", true)]);
            assert_eq!(film.decodes(0), decodes);
        }
    }
    // With other heads in front of its packets it is MP3, and nothing has to be done.
    let made = Recipe { sounds: &[MP2], ..Recipe::default() }.make();
    let mut file = std::fs::read(made.path()).unwrap();
    let heads: Vec<_> = file.windows(3).zip(0..).filter(|(head, _)| *head == [0xff, 0xfd, 0xa4]).collect();
    let heads: Vec<usize> = heads.into_iter().map(|(_, at)| at).collect();
    assert_eq!(heads.len(), 500);
    heads.into_iter().for_each(|at| file[at + 1] = 0xfb);
    std::fs::write(made.path(), file).unwrap();
    assert!(Remux::open(made.place(), CAN).await.unwrap().is_none());
}

#[tokio::test]
async fn gives_as_many_bytes_of_eac3_in_any_order() {
    in_any_order(&[EAC3], 12).await;
}

#[tokio::test]
async fn gives_as_many_bytes_of_truehd_in_any_order() {
    in_any_order(&[TRUEHD], 110).await;
}

/// Either what is in it is hit, or what its tables say of that.
#[tokio::test]
async fn makes_do_with_a_damaged_film() {
    for can in [CAN, Can::PACKETS] {
        damaged(can).await;
    }
}

async fn damaged(can: Can) {
    let sounds = if can.packets { &[LONG, ALAC, Sound::Plain] } else { &[LONG, EAC3, Sound::Plain] };
    let made = Recipe { sounds, seconds: 6, ..Recipe::default() }.make();
    let whole = std::fs::read(made.path()).unwrap();
    let tables = whole.windows(4).position(|name| name == b"mdat").unwrap();
    let (mut opened, mut told) = (0, 0);
    for seed in 0..60 {
        let mut noise = Noise(seed);
        let mut file = whole.clone();
        if seed % 3 == 0 {
            // It may end anywhere as well.
            for _ in 0..1 + seed / 3 {
                noise.hit(&mut file, tables);
            }
            file.truncate(tables + noise.below((file.len() - tables) as u64 * 2) as usize);
        } else {
            for _ in 0..1 + seed / 15 {
                let at = noise.below(tables as u64) as usize;
                file[at] = noise.below(256) as u8;
            }
        }
        std::fs::write(made.path(), &file).unwrap();
        let film = Remux::open(made.place(), can).await;
        let Some(film) = film.unwrap().map(Arc::new) else {
            continue;
        };
        *if seed % 3 == 0 { &mut opened } else { &mut told } += 1;
        if can.packets {
            let found = unpacked(&film, noise.below(6000) as f64 / 1000.0, &[1, 2, 3, 4]).await;
            assert!(found.iter().all(|packet| (1..=4).contains(&packet.track)));
        } else {
            play_some(&film, &mut noise).await;
        }
    }
    assert!(opened == 20 && told > 25, "{opened} {told}");
}

/// Android's player reads MP4 well. Only what it cannot play is worth all this.
#[tokio::test]
async fn leaves_what_can_be_played() {
    const PLAIN: &[Sound] = &[Sound::Plain];
    const SHORT: &[Sound] = &[Sound::Samples(b"twos", 16, false), Sound::Samples(b"sowt", 16, true)];
    let knows = Can { decodes: |format| format == "E-AC-3", ..CAN };
    for (recipe, can, what) in [
        (Recipe { sounds: PLAIN, ..Recipe::default() }, CAN, "a sound it knows"),
        (Recipe { sounds: SHORT, ..Recipe::default() }, CAN, "samples it knows"),
        (Recipe { sounds: &[Sound::Unknown], ..Recipe::default() }, CAN, "one that nobody knows"),
        (Recipe { sounds: &[], ..Recipe::default() }, CAN, "silent"),
        (Recipe { sounds: &[EAC3], ..Recipe::default() }, knows, "one it has a decoder for"),
        (Recipe::default(), Can { samples: false, ..CAN }, "a player that takes no samples"),
        (Recipe { turned: true, ..Recipe::default() }, CAN, "turned"),
        (Recipe { changes: true, ..Recipe::default() }, CAN, "one that changes"),
        (Recipe { picture: b"dvh1", ..Recipe::default() }, CAN, "Dolby Vision"),
        (Recipe { picture: b"apcn", ..Recipe::default() }, CAN, "ProRes"),
    ] {
        assert!(Remux::open(recipe.make().place(), can).await.unwrap().is_none(), "{what}");
    }
    // With one that it knows and one that it does not, both are decoded.
    let made = Recipe { sounds: &[EAC3, LONG], ..Recipe::default() }.make();
    let film = Remux::open(made.place(), knows).await.unwrap().unwrap();
    assert!(film.decodes(0) && film.decodes(1));
}

/// Older ones find VP9 in WebM, and not in an MP4. Then it is the same for who takes pictures.
#[tokio::test]
async fn shows_a_picture_that_the_player_does_not_find() {
    let recipe = Recipe { picture: b"vp09", sounds: &[Sound::Plain, LONG], ..Recipe::default() };
    let made = recipe.make();
    let old = Can { vp9_in_mp4: false, ..Can::SEE };
    assert!(Remux::open(made.place(), Can::SEE).await.unwrap().is_none());
    for (can, along) in [(old, [true, false]), (Can { samples: true, ..old }, [true, true])] {
        let film = Remux::open(made.place(), can).await.unwrap().map(Arc::new).unwrap();
        assert!(film.is_for_looks() && film.sounds().map(|(_, comes)| comes).eq(along));
        let mut player = player(&film, Role::Glimpse);
        let cues = cues(&mut player).await;
        for (moment, pos) in cues {
            assert_eq!(blocks(&mut player, pos).await, made.pictures(moment)[..1]);
        }
    }
    // What a player of MP4 finds is taken out of that.
    assert!(!Recipe::default().make().open().await.is_for_looks());
}

/// Whoever does that on Android ends all that is played there.
#[tokio::test]
async fn nobody_reads_alac_out_of_an_mp4() {
    let made = Recipe { sounds: &[Sound::Plain, ALAC], ..Recipe::default() }.make();
    for (can, along) in [(Can::SEE, [true, false]), (CAN, [true, true])] {
        let film = Remux::open(made.place(), can).await.unwrap().unwrap();
        assert!(film.is_for_looks() && film.sounds().map(|(_, comes)| comes).eq(along));
    }
}

/// Windows does not see ALAC in an MP4. So all of the film comes in packets, with what it knows.
#[tokio::test]
async fn gives_every_packet_from_the_keyframe_on() {
    const SOUNDS: &[Sound] = &[Sound::Unknown, Sound::Plain, LONG, ALAC, EAC3];
    let plain = || Recipe { sounds: SOUNDS, ..Recipe::default() };
    unpacks(plain(), "plain").await;
    unpacks(Recipe { open: true, chunk: 0, behind: true, ..plain() }, "one track behind the other").await;
    unpacks(Recipe { cut: 3010, ..plain() }, "cut in the middle of a group").await;
    unpacks(Recipe { quiet: 730, ..plain() }, "sounds that come later").await;
}

async fn unpacks(recipe: Recipe, what: &str) {
    let made = recipe.make();
    let film = Remux::open(made.place(), Can::PACKETS).await.unwrap().map(Arc::new).expect("a film");
    let expected = ["V_MPEG4/ISO/AVC", "A_AAC", "A_PCM/INT/BIG", "A_ALAC", "A_EAC3"];
    assert_eq!(codecs(&film), (1..).zip(expected).collect::<Vec<_>>());
    let hidden = (recipe.cut - recipe.quiet) * RATE / 1000;
    let length = recipe.seconds * RATE;
    let clip = |track, name, each: i64| -> Vec<Block> {
        let time = |number: i64| ((number * each - hidden) * 1000 + RATE / 2).div_euclid(RATE);
        let packets = (0..length / each).zip(cut(name).into_iter().cycle());
        packets.map(|(number, data)| (track, time(number), KEY, data)).collect()
    };
    let plain: Vec<Block> = made.plain.iter().map(|(time, data)| (2, *time, KEY, data.clone())).collect();
    let (alac, eac3) = (clip(4, "5.1.caf", 4096), clip(5, "5.1.eac3", 1536));
    let end = (recipe.seconds * 1000 - recipe.cut) as f64 / 1000.0;
    for time in [0.0, 0.5, 3.99, 4.0, 7.3, end] {
        let what = format!("{what}, from {time}");
        let sent = (time * 1000.0) as i64;
        let moment = recipe.moments().into_iter().rfind(|moment| *moment <= sent).unwrap();
        // Sounds are heard from the keyframe on, or from a second before the moment.
        let from = moment.max(sent - 1000);
        let heard_of = |sound: &[Block]| sound.iter().filter(|block| block.1 >= from).cloned().collect();
        let block = |packet: packets::Packet| {
            let units = (packet.track == 1).then_some(usize::from(filler(1, 300)[4] & 3) + 1);
            assert_eq!((packet.lasts, packet.units), (None, units), "{what}");
            (packet.track, packet.time / MS, if packet.key { KEY } else { 0 }, packet.data)
        };
        let found = unpacked(&film, time, &[1, 2, 3, 4, 5]).await;
        let found: Vec<Block> = found.into_iter().map(block).collect();
        let samples: Vec<_> = found.iter().filter(|block| block.0 == 3).cloned().collect();
        let sounds = vec![heard_of(&plain), samples.clone(), heard_of(&alac), heard_of(&eac3)];
        compare(&found, (made.pictures(moment), sounds), &what);

        // These are of 24 bits, the highest first. They come one behind the other.
        let short = |(track, time, flags, data): Block| {
            let data = data.as_chunks::<3>().0.iter().flat_map(|[high, low, _]| [*low, *high]).collect();
            (track, time, flags, data)
        };
        let mut next = None;
        for (time, first, count) in heard(&samples.into_iter().map(short).collect::<Vec<_>>(), hidden, &what)
        {
            assert!((time * RATE / 1000 + hidden - first).abs() <= RATE / 1000, "{what}: {first} at {time}");
            match next {
                Some(next) => assert_eq!(first, next, "{what}"),
                None => assert!((0..100).contains(&(time - from.max(recipe.quiet))), "{what}: {time}"),
            }
            next = Some(first + count);
        }
        assert_eq!(next, Some(length), "{what}");
    }
}

/// It gets a film as it is where it sees all there is in it.
#[tokio::test]
async fn takes_those_apart_that_have_to_be() {
    const AC3: Sound = Sound::Clip(b"ac-3", "FL+FR+FC+LFE+SL+SR.ac3", 1536);
    // What is in it does not matter here.
    const DTS: Sound = Sound::Clip(b"dtsc", "5.1.eac3", 1536);
    for (sound, quicktime, codec) in [
        (ALAC, false, Some("A_ALAC")),
        (DTS, false, Some("A_DTS")),
        (AC3, true, Some("A_AC3")),
        (EAC3, true, Some("A_EAC3")),
        (MP2_BY_NAME, true, Some("A_MPEG/L2")),
        (AC3, false, None),
        (EAC3, false, None),
        (MP2, false, None),
        (LONG, false, None),
        (LONG, true, None),
        (Sound::Plain, true, None),
        (Sound::Unknown, false, None),
    ] {
        let sounds = vec![sound].leak();
        let recipe = Recipe { sounds, quicktime, seconds: 2, early: true, ..Recipe::default() };
        let film = Remux::open(recipe.make().place(), Can::PACKETS).await.unwrap();
        assert_eq!(film.as_ref().map(|film| codecs(film)[1].1), codec, "{quicktime}");
    }
}

/// Windows shows what is hidden in front, and begins everything at once. Others do as the film
/// says.
#[tokio::test]
async fn takes_those_apart_whose_tracks_are_moved() {
    const PLAIN: &[Sound] = &[Sound::Plain];
    // Pictures that wait for others wait for 80 ms here, unless they are early.
    for (sounds, early, cut, late, quiet, apart) in [
        (PLAIN, true, 0, 0, 0, false),
        (PLAIN, false, 0, 0, 0, true),
        (PLAIN, true, 400, 0, 0, true),
        (PLAIN, true, 0, 200, 0, true),
        (PLAIN, true, 0, 0, 200, true),
        (&[], true, 0, 0, 0, false),
        (&[], false, 0, 0, 0, true),
        // Windows may know that one.
        (&[Sound::Plain, Sound::Unknown], false, 0, 0, 0, false),
    ] {
        let made = Recipe { sounds, early, cut, late, quiet, seconds: 2, ..Recipe::default() }.make();
        let what = format!("{} sounds, {early}, {cut}, {late}, {quiet}", sounds.len());
        for (can, apart) in [(Can::PACKETS, apart), (Can::PLAY, false), (CAN, false)] {
            let film = Remux::open(made.place(), can).await.unwrap();
            assert_eq!(film.is_some(), apart, "{what}, {can:?}");
        }
    }
}

/// What the tables say of the picture is told in the words of Matroska.
#[tokio::test]
async fn says_what_its_tracks_are() {
    let setup = filler(1, 300);
    for (picture, codec, setup) in [
        (b"avc1", "V_MPEG4/ISO/AVC", &setup[..]),
        (b"hvc1", "V_MPEGH/ISO/HEVC", &setup),
        (b"av01", "V_AV1", &setup),
        (b"mp4v", "V_MPEG4/ISO/ASP", b"setting"),
    ] {
        let made = Recipe { picture, seconds: 2, ..Recipe::default() }.make();
        let film = made.open().await;
        let says = |part: &[u8]| film.header.windows(part.len()).filter(|bytes| *bytes == part).count();
        assert_eq!((says(&text(0x86, codec)), says(setup)), (1, 1), "{codec}");
        assert_eq!((says(&text(0x86, "A_AAC")), says(&text(0x86, "A_PCM/INT/LIT"))), (1, 1));
        assert_eq!(says(&text(0x22_b59c, "ja")), 2);
    }
}

#[tokio::test]
async fn tells_what_opus_has_in_front() {
    let made = Recipe { sounds: &[Sound::Opus, LONG], seconds: 6, ..Recipe::default() }.make();
    let film = made.open().await;
    let says = |part: &[u8]| film.header.windows(part.len()).any(|bytes| bytes == part);
    // The lower bytes come first there.
    assert!(says(b"OpusHead\x01\x02\x38\x01\x80\xbb\0\0\x05\0\0"));
    assert!(says(&number(0x56aa, 312 * 1_000_000 / 48)));
    let mut player = player(&film, Role::Player);
    for (moment, pos) in cues(&mut player).await {
        let found = blocks(&mut player, pos).await;
        let found = found.into_iter().filter(|block| block.0 == 2).map(|(_, time, _, data)| (time, data));
        assert!(found.eq(made.plain.iter().filter(|(time, _)| *time >= moment).cloned()), "from {moment}");
    }
}

/// A film as it lies on a server. The player gets it with another wrapping, and pictures are
/// still taken out of the film as it is.
#[tokio::test(flavor = "multi_thread")]
async fn goes_over_the_network_to_where_it_is_sent() {
    // Where the tracks are not side by side, each has to be fetched on its own.
    for (chunk, behind, soon) in [(500, false, 1200), (0, true, 2500)] {
        let recipe =
            Recipe { sounds: &[Sound::Plain, EAC3], seconds: 60, chunk, behind, ..Recipe::default() };
        let made = recipe.make();
        let line =
            Conditions { delay: Duration::from_millis(50), total: Some(1_500_000), ..Conditions::default() };
        let origin = Origin::start(Files::Folder(made.dir.path().to_owned()), line).await;
        let streams = Streams::start(None, 0).await.unwrap();
        let url = origin.url("/film.mp4").parse().unwrap();
        let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
        let id = streams.open(file, None, Config::default()).await.unwrap().id;
        assert!(streams.remux(id, CAN).await);
        assert_eq!(streams.along(id), Some(vec![true, true]));
        let Some(StreamFile::Remuxed(reader)) = streams.descriptor(id, Role::Player) else {
            panic!("it has no other wrapping");
        };
        let mut player = Player { reader: *reader, pos: 0 };
        let cues = cues(&mut player).await;
        for (sent, from) in [(41.3, 40_000), (13.0, 12_000), (59.0, 58_000)] {
            let begun = Instant::now();
            streams.go(id, sent, 1.0);
            let (time, pos) = cues.iter().rfind(|(time, _)| *time as f64 <= sent * 1000.0).unwrap();
            assert_eq!(*time, from);
            let until = (sent * 1000.0) as i64 + 500;
            let found = blocks_until(&mut player, *pos, until).await;
            let took = begun.elapsed();
            assert!(took < Duration::from_millis(soon), "to {sent}: {took:?}, {chunk}");
            assert!(found[0] == made.pictures(from)[0] && found.iter().any(|block| block.0 == 3));

            // The same as from the file itself.
            let film = made.open().await;
            let mut here = super::player(&film, Role::Player);
            assert!(blocks_until(&mut here, *pos, until).await == found, "to {sent}, {chunk}");
        }
        let Some(StreamFile::Plain(looks)) = streams.descriptor(id, Role::Lookup) else {
            panic!("somebody has to look through all this");
        };
        assert_eq!(looks.size(), std::fs::metadata(made.path()).unwrap().len());
        streams.close(id);
        drop(origin);

        // One on this device.
        let id = streams.remux_file(File::open(made.path()).unwrap(), CAN).await.unwrap();
        assert!(matches!(streams.descriptor(id, Role::Player), Some(StreamFile::Remuxed(_))));
        assert!(streams.descriptor(id, Role::Lookup).is_none() && streams.cuts(id).await.is_none());
        streams.close(id);
    }
}
