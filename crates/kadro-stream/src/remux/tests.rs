use tempfile::{TempDir, tempdir};

use super::*;
use crate::index::ts::{
    packets::tests::{packets, unit},
    pictures::tests::marked,
    sounds::tests::adts,
    tables::tests::{of_programs, of_streams},
};

/// Ticks of a picture: there are 25 in a second.
const PICTURE: u64 = 3600;
/// Those of a frame of sound.
const FRAME: u64 = 1920;
/// By x264: 1920 × 1080 at 25 pictures a second.
const SPS: [u8; 28] = [
    0x67, 0x64, 0, 0x28, 0xac, 0xd9, 0x40, 0x78, 2, 0x27, 0xe5, 0xc0, 0x44, 0, 0, 3, 0, 4, 0, 0, 3, 0, 0xc8, 0x3c,
    0x60, 0xc6, 0x58, 0x80,
];
const PPS: [u8; 6] = [0x68, 0xeb, 0xe3, 0xcb, 0x22, 0xc0];

/// What a player should find: the number of the track, the time in milliseconds,
/// whether one can begin with it, and what is in it.
type Block = (u64, i64, bool, Vec<u8>);

/// A film made up for a test.
struct Made {
    dir: TempDir,
    /// The pictures and the frames of its sounds, as they come in the file.
    pictures: Vec<Block>,
    sounds: Vec<Vec<Block>>,
}

struct Recipe {
    seconds: u64,
    /// Pictures from one keyframe to the next.
    group: u64,
    /// Bytes of a picture that says how large it is by its number.
    picture: fn(u64) -> usize,
    sounds: usize,
    /// When it begins, in ticks.
    begins: u64,
    /// Bytes in front of each packet.
    before: usize,
}

impl Default for Recipe {
    fn default() -> Self {
        Recipe {
            seconds: 30,
            group: 50,
            picture: |number| 500 + number as usize * 37 % 3000,
            sounds: 1,
            begins: 126_000,
            before: 0,
        }
    }
}

/// Bytes that look like nothing else.
fn filler(seed: u64, len: usize) -> Vec<u8> {
    let mut noise = seed as u32 ^ 0x5bd1_e995;
    let next = |_| {
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        // Never a mark of its own.
        (noise >> 24) as u8 | 1
    };
    (0..len).map(next).collect()
}

fn ms(ticks: u64) -> i64 {
    (ticks as f64 / 90.0).round() as i64
}

impl Recipe {
    fn make(&self) -> Made {
        let count = self.seconds * 25;
        // As they are decoded: each third one goes before the two that are
        // shown before it.
        let mut order = Vec::new();
        for first in (0..count).step_by(self.group as usize) {
            let end = (first + self.group).min(count);
            order.push(first);
            let mut next = first + 1;
            while next < end {
                let far = (next + 2).min(end - 1);
                order.push(far);
                order.extend(next..far);
                next = far + 1;
            }
        }
        let mut pictures = Vec::new();
        // What is in the file, by the time at which it is decoded.
        let mut parts: Vec<(u64, Vec<u8>)> = Vec::new();
        for (turn, number) in (0u64..).zip(order) {
            let key = number % self.group == 0;
            let kind = if key { [0x65, 0x88] } else { [0x41, 0x9a] };
            let slice = [&kind[..], &number.to_be_bytes().map(|byte| byte | 0x80), &filler(number, (self.picture)(number))].concat();
            let mut units: Vec<&[u8]> = vec![&[9, 0xf0]];
            if key {
                units.extend([&SPS[..], &PPS]);
            }
            units.push(&slice);
            let packed = |units: &[&[u8]]| -> Vec<u8> {
                units.iter().flat_map(|unit| [&(unit.len() as u32).to_be_bytes()[..], unit].concat()).collect()
            };
            pictures.push((1, ms(number * PICTURE), key, packed(&units[1..])));
            let time = self.begins + (number + 2) * PICTURE;
            parts.push((turn * PICTURE, packets(0x100, &unit(0xe0, time, &marked(&units)))));
        }
        let mut sounds = Vec::new();
        for sound in 0..self.sounds {
            let mut blocks = Vec::new();
            let mut stream = Vec::new();
            let mut starts = Vec::new();
            for number in 0..self.seconds * 90_000 / FRAME {
                let data = filler(number ^ (sound as u64 + 7) << 32, 60 + number as usize % 90);
                starts.push(stream.len());
                stream.extend(adts(&data));
                blocks.push((sound as u64 + 2, ms(number * FRAME), true, data));
            }
            // Cut anywhere: each piece tells the time of the first frame that
            // begins in it.
            let (mut at, mut size) = (0, 700);
            while at < stream.len() {
                let end = (at + size).min(stream.len());
                let first = starts.partition_point(|start| *start < at);
                if end < stream.len() && starts.get(first).is_none_or(|start| *start >= end) {
                    size += 100;
                    continue;
                }
                let time = self.begins + 2 * PICTURE + first as u64 * FRAME;
                let piece = packets(0x101 + sound as u16, &unit(0xc0 + sound as u8, time, &stream[at..end]));
                // It is written once all of it is there.
                let last = starts.partition_point(|start| *start < end) as u64;
                parts.push((last * FRAME, piece));
                (at, size) = (end, 500 + size * 7 % 900);
            }
            sounds.push(blocks);
        }
        parts.sort_by_key(|(time, _)| *time);

        let streams: Vec<(u8, u16, &[u8])> = std::iter::once((0x1b, 0x100, &b""[..]))
            .chain((0..self.sounds).map(|sound| (0x0f, 0x101 + sound as u16, &b"\x0a\x04chi\0"[..])))
            .collect();
        let tables = [packets(0, &of_programs(&[0x1000])), packets(0x1000, &of_streams(b"", &streams))].concat();
        let mut file = tables.clone();
        for (number, (_, data)) in (1..).zip(&parts) {
            file.extend(data);
            if number % 100 == 0 {
                file.extend(&tables);
            }
        }
        if self.before > 0 {
            file = file.chunks(188).flat_map(|packet| [&vec![0; self.before][..], packet].concat()).collect();
        }
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("film.ts"), file).unwrap();
        Made { dir, pictures, sounds }
    }
}

impl Made {
    fn place(&self) -> Place {
        Place::File(self.dir.path().join("film.ts"))
    }

    async fn open(&self) -> Arc<Remux> {
        Arc::new(Remux::open(self.place()).await.unwrap().expect("a film"))
    }

    /// What there is from a keyframe on: the pictures in the order of the file.
    fn from(&self, time: i64) -> (Vec<Block>, Vec<Vec<Block>>) {
        let begins = self.pictures.iter().position(|(_, at, key, _)| *key && *at == time).expect("a keyframe");
        let shown = |blocks: &[Block]| -> Vec<Block> {
            blocks.iter().filter(|(_, at, ..)| *at >= time).cloned().collect()
        };
        (shown(&self.pictures[begins..]), self.sounds.iter().map(|sound| shown(sound)).collect())
    }
}

/// Reads as a player does: a little at a time.
struct Player {
    reader: Reader,
    pos: u64,
}

impl Player {
    async fn bytes(&mut self, len: usize) -> Vec<u8> {
        let mut data = vec![0; len];
        let read = self.reader.read(self.pos, &mut data).await.unwrap();
        assert_eq!(read, len, "at {}", self.pos);
        self.pos += len as u64;
        data
    }

    async fn number(&mut self, keep: bool) -> u64 {
        let first = self.bytes(1).await[0];
        let more = first.leading_zeros() as usize;
        let first = if keep { first } else { first & (0x7f >> more) };
        let rest = self.bytes(more).await;
        rest.iter().fold(u64::from(first), |number, byte| number << 8 | u64::from(*byte))
    }

    /// The id of the element here, and its length.
    async fn element(&mut self) -> (u64, u64) {
        (self.number(true).await, self.number(false).await)
    }
}

fn value(data: &[u8]) -> u64 {
    data.iter().fold(0, |number, byte| number << 8 | u64::from(*byte))
}

/// The moments in the index of the file, with their places.
async fn cues(player: &mut Player) -> Vec<(i64, u64)> {
    assert_eq!(player.element().await.0, 0x1a45_dfa3);
    player.pos = 0;
    let (_, len) = player.element().await;
    player.pos += len;
    let (id, len) = player.element().await;
    assert_eq!(id, 0x1853_8067);
    let segment = player.pos;
    assert_eq!(segment + len, player.reader.size());
    let mut cues = Vec::new();
    loop {
        let (id, len) = player.element().await;
        let end = player.pos + len;
        if id == 0x1f43_b675 {
            return cues;
        }
        if id == 0x1c53_bb6b {
            while player.pos < end {
                let (id, len) = player.element().await;
                assert_eq!(id, 0xbb);
                let point = player.bytes(len as usize).await;
                // The time, then the track and the place.
                assert_eq!(point[0], 0xb3);
                let time = value(&point[2..2 + usize::from(point[1] & 0x7f)]);
                let place = value(&point[point.len() - 8..]);
                cues.push((time as i64, segment + place));
            }
        }
        player.pos = end;
    }
}

/// All blocks from a place on, up to the end of the file.
async fn blocks(player: &mut Player, pos: u64) -> Vec<Block> {
    player.pos = pos;
    let mut blocks = Vec::new();
    while player.pos < player.reader.size() {
        let (id, len) = player.element().await;
        let end = player.pos + len;
        if id == 0xec {
            player.pos = end;
            continue;
        }
        assert_eq!(id, 0x1f43_b675, "at {}", player.pos);
        let mut base = 0;
        while player.pos < end {
            let (id, len) = player.element().await;
            match id {
                0xe7 => base = value(&player.bytes(len as usize).await) as i64,
                0xa3 => {
                    let block = player.bytes(len as usize).await;
                    let after = i16::from_be_bytes([block[1], block[2]]);
                    let track = u64::from(block[0] & 0x7f);
                    blocks.push((track, base + i64::from(after), block[3] & 0x80 != 0, block[4..].to_vec()));
                }
                0xec => player.pos += len,
                _ => panic!("{id:x} in a cluster"),
            }
        }
        assert_eq!(player.pos, end);
    }
    assert_eq!(player.pos, player.reader.size());
    blocks
}

/// Whether the blocks are those there should be.
fn compare(found: &[Block], expected: (Vec<Block>, Vec<Vec<Block>>), what: &str) {
    let of = |track: u64| found.iter().filter(move |block| block.0 == track);
    let short = |block: &Block| (block.1, block.2, block.3.len());
    let (pictures, sounds) = expected;
    for (track, expected) in (1..).zip(std::iter::once(pictures).chain(sounds)) {
        let found: Vec<_> = of(track).collect();
        for (at, (found, expected)) in found.iter().zip(&expected).enumerate() {
            assert!(*found == expected, "{what}: {at} of track {track}: {:?} not {:?}", short(found), short(expected));
        }
        assert_eq!(found.len(), expected.len(), "{what}: track {track}");
    }
}

fn player(film: &Arc<Remux>) -> Player {
    Player {
        reader: film.read(Role::Player).unwrap(),
        pos: 0,
    }
}

/// The keyframe a player should begin with to get to a moment.
fn keyframe(made: &Made, moment: i64, every: i64) -> i64 {
    let mut keys: Vec<_> = made.pictures.iter().filter(|(_, _, key, _)| *key).map(|(_, time, ..)| *time).collect();
    keys.sort_unstable();
    let soon = keys.iter().find(|time| (moment..moment + every).contains(*time));
    *soon.unwrap_or_else(|| keys.iter().rfind(|time| **time < moment).unwrap())
}

async fn check(recipe: Recipe, what: &str) {
    let made = recipe.make();
    let film = made.open().await;
    let mut player = player(&film);
    let cues = cues(&mut player).await;
    assert_eq!(cues.len() as u64, recipe.seconds * 1000 / film.every as u64);
    let step = (cues.len() / 13).max(1);
    for (moment, pos) in cues.iter().rev().step_by(step).chain([&cues[0]]) {
        let from = keyframe(&made, *moment, film.every);
        let found = blocks(&mut player, *pos).await;
        compare(&found, made.from(from), &format!("{what}, from {moment}"));
    }
}

#[tokio::test]
async fn leads_from_every_moment_to_the_end() {
    check(Recipe::default(), "plain").await;
    let sounds = Recipe {
        sounds: 3,
        begins: (1 << 33) - 10 * 90_000,
        ..Recipe::default()
    };
    check(sounds, "three sounds, and time begins anew").await;
    let silent = Recipe {
        sounds: 0,
        group: 12,
        before: 4,
        ..Recipe::default()
    };
    check(silent, "silent, as on a Blu-ray").await;
    let seldom = Recipe {
        group: 260,
        ..Recipe::default()
    };
    check(seldom, "few keyframes").await;
    let only = Recipe {
        group: 1,
        seconds: 5,
        ..Recipe::default()
    };
    check(only, "keyframes alone").await;
    let uneven = Recipe {
        seconds: 60,
        picture: |number| if number % 500 < 250 { 200 } else { 20_000 },
        ..Recipe::default()
    };
    check(uneven, "uneven").await;
}

/// Numbers that have nothing to do with one another.
struct Noise(u32);

impl Noise {
    fn below(&mut self, most: u64) -> u64 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let first = u64::from(self.0 >> 8);
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (first << 24 | u64::from(self.0 >> 8)) % most
    }
}

#[tokio::test]
async fn gives_the_same_bytes_in_any_order() {
    let recipe = Recipe {
        sounds: 2,
        picture: |number| 3000 + number as usize * 37 % 9000,
        ..Recipe::default()
    };
    let made = recipe.make();
    let film = made.open().await;
    let begins = |way: u64, cluster: u64| film.header.len() as u64 + (way * film.clusters + cluster) * ROOM;
    const LEN: usize = 1024 * 1024;
    let mut all = HashMap::new();
    let mut reader = film.read(Role::Player).unwrap();
    for way in [0, 30, 31, 50] {
        for cluster in 0..4 {
            let mut data = vec![0; LEN];
            assert_eq!(reader.read(begins(way, cluster), &mut data).await, Ok(LEN));
            assert!(data[..4] == [0x1f, 0x43, 0xb6, 0x75], "{way} {cluster}");
            all.insert((way, cluster), data);
        }
    }
    // A new one looks for everything itself.
    let film = made.open().await;
    let mut reader = film.read(Role::Player).unwrap();
    let mut noise = Noise(7);
    for _ in 0..400 {
        let way = [0, 30, 31, 50][noise.below(4) as usize];
        let cluster = noise.below(4);
        let at = noise.below(LEN as u64) as usize;
        let len = noise.below((LEN - at).min(200_000) as u64 + 1) as usize;
        let mut data = vec![1; len];
        assert_eq!(reader.read(begins(way, cluster) + at as u64, &mut data).await, Ok(len));
        assert!(data == all[&(way, cluster)][at..at + len], "{way} {cluster} {at} {len}");
    }
    // The beginning, across its end, and the end.
    let mut data = vec![1; film.header.len() + 100];
    assert_eq!(reader.read(0, &mut data).await, Ok(data.len()));
    assert!(data[film.header.len()..] == all[&(0, 0)][..100]);
    assert_eq!(reader.read(film.size() - 10, &mut data).await, Ok(10));
    assert_eq!(reader.read(film.size(), &mut data).await, Ok(0));
}

#[tokio::test]
async fn makes_do_with_a_damaged_film() {
    let recipe = Recipe {
        sounds: 2,
        seconds: 12,
        ..Recipe::default()
    };
    let made = recipe.make();
    let path = made.dir.path().join("film.ts");
    let whole = std::fs::read(&path).unwrap();
    let mut opened = 0;
    for seed in 0..60 {
        let mut noise = Noise(seed);
        let mut file = whole.clone();
        for _ in 0..1 + seed % 30 {
            let at = 2048 + noise.below(file.len() as u64 - 6000) as usize;
            let len = noise.below(3000) as usize;
            match noise.below(4) {
                // Something is missing, stands there twice, or is not what it
                // was.
                0 => drop(file.drain(at..at + len)),
                1 => file.extend_from_within(at..at + len),
                2 => file[at..at + len].fill(noise.below(256) as u8),
                _ => file[at] ^= 0xff,
            }
        }
        if seed % 5 == 0 {
            file.truncate(2048 + noise.below(file.len() as u64 - 2048) as usize);
        }
        std::fs::write(&path, &file).unwrap();
        let Some(film) = Remux::open(made.place()).await.unwrap().map(Arc::new) else {
            continue;
        };
        opened += 1;
        let mut player = player(&film);
        let cues = cues(&mut player).await;
        for _ in 0..3 {
            let (_, pos) = cues[noise.below(cues.len() as u64) as usize];
            let found = blocks(&mut player, pos).await;
            assert!(found.iter().all(|(track, time, ..)| (1..=3).contains(track) && *time >= 0));
        }
    }
    assert!(opened > 40, "{opened}");
}

#[tokio::test]
async fn tells_where_a_player_begins() {
    let made = Recipe::default().make();
    let film = made.open().await;
    let index = film.index();
    assert_eq!(index.duration, 30.0);
    assert!(index.knows(0.1) && !index.knows(17.3) && !index.is_exact());
    // About two seconds before, as far as that is known.
    let guess = index.point(17.3);
    assert!((14.0..17.3).contains(&guess.time), "{guess:?}");

    film.find(17.3).await.unwrap();
    let index = film.index();
    assert!(index.knows(17.3) && index.knows(16.1) && !index.knows(20.0));
    assert_eq!(index.point(17.3).time, 16.0);
    // The place is that of the keyframe.
    let Place::File(path) = made.place() else { panic!() };
    let file = std::fs::read(path).unwrap();
    let place = index.point(17.3).pos as usize;
    let packet = &file[place..place + 188];
    assert_eq!((packet[0], packet[1] & 0x5f, packet[2]), (0x47, 0x41, 0));
    assert!(packet.windows(4).any(|bytes| bytes == [0, 0, 1, 0xe0]));
    assert!((index.time_at(place as u64) - 16.0).abs() < 0.5);
    // A little before a keyframe it begins with that.
    film.find(19.9).await.unwrap();
    assert_eq!(film.index().point(19.9).time, 18.0);
    let recipe = Recipe {
        group: 53,
        ..Recipe::default()
    };
    let made = recipe.make();
    let film = made.open().await;
    film.find(19.05).await.unwrap();
    assert_eq!(film.index().point(19.05).time, 19.08);
}

#[tokio::test]
async fn leaves_other_films_as_they_are() {
    let dir = tempdir().unwrap();
    let file = |name: &str, data: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, data).unwrap();
        Place::File(path)
    };
    // Something else, nothing, and one without pictures.
    assert!(Remux::open(file("film.mkv", b"\x1a\x45\xdf\xa3 and more")).await.unwrap().is_none());
    assert!(Remux::open(file("empty.ts", b"")).await.unwrap().is_none());
    let tables = [packets(0, &of_programs(&[0x1000])), packets(0x1000, &of_streams(b"", &[(0x0f, 0x101, b"")]))].concat();
    let sound = packets(0x101, &unit(0xc0, 9000, &adts(&[1; 300]).repeat(9)));
    assert!(Remux::open(file("radio.ts", &[tables, sound].concat())).await.unwrap().is_none());
    assert!(Remux::open(Place::File(dir.path().join("missing.ts"))).await.is_err());
}
