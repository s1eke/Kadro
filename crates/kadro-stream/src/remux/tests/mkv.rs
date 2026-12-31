//! Matroska with sounds Android's player does not know.

mod front;
mod unpacked;

use super::{
    super::{
        matroska::{element, float, number, text},
        mkv::{laced, packets},
    },
    *,
};
use crate::index::mkv::{
    AUDIO, BLOCK, BLOCK_DURATION, BLOCK_GROUP, CLUSTER, CODEC_ID, CODEC_PRIVATE, DEFAULT_DURATION, ENCODINGS,
    LANGUAGE, SEGMENT, SIMPLE_BLOCK, TIMESTAMP, TRACK, TRACK_NUMBER, TRACK_TYPE,
};

/// It plays samples, and none of the formats that can be decoded for it.
const CAN: Can = Can { samples: true, ..Can::SEE };

/// The numbers of the tracks: none of them is what it will be.
const PICTURES: u64 = 9;
const PLAIN: u64 = 300;
const SAMPLES: u64 = 3;
const UNKNOWN: u64 = 4;

/// A sound that the tests of `kadro-sound` have: its codec, its file, and how many samples
/// a packet of it has.
type Clip = (&'static str, &'static str, i64);

const EAC3: Clip = ("A_EAC3", "5.1.eac3", 1536);
const TRUEHD: Clip = ("A_TRUEHD", "5.1.thd", 40);
const ALAC: Clip = ("A_ALAC", "5.1.caf", 4096);
const MP2: Clip = ("A_MPEG/L2", "stereo.mp2", 1152);

/// Where the index of the film is.
#[derive(Clone, Copy, PartialEq)]
enum Cued {
    /// In front of its clusters.
    First,
    /// Behind them, as most have it.
    Last,
    Never,
}

/// What the film says of how long it is.
#[derive(Clone, Copy, PartialEq)]
enum Length {
    Told,
    /// What was to be put right at the end of the recording.
    Zero,
    Untold,
}

/// How the blocks of the film are packed.
#[derive(Clone, Copy, PartialEq)]
enum Packed {
    Not,
    Zlib,
    /// What all have in front is said once.
    Stripped,
}

struct Recipe {
    /// What its pictures are called.
    picture: &'static str,
    /// The sounds in it, by their tracks.
    sounds: &'static [u64],
    /// What is repeated as the one to be decoded. Otherwise that is of samples that are
    /// known.
    clip: Option<Clip>,
    cued: Cued,
    seconds: i64,
    /// Pictures from one keyframe to the next. There are 25 a second.
    group: u64,
    /// The last pictures of a group come behind the next keyframe: they are made of both.
    open: bool,
    /// How long a cluster is, in milliseconds.
    cluster: i64,
    /// Nanoseconds in a tick.
    scale: i64,
    /// In which way several packets of a sound are in a block.
    lacing: u8,
    packed: Packed,
    /// Blocks are in groups, which say of what others a picture is made.
    groups: bool,
    /// It says how long the pictures last, and the packets of the sound that comes along as it is.
    lasting: bool,
    /// Clusters do not say how long they are.
    live: bool,
    length: Length,
    /// What a decoder gives first is not part of the sound, for so many nanoseconds.
    early: i64,
    /// Without any sound, in milliseconds.
    silent: std::ops::Range<i64>,
}

impl Default for Recipe {
    fn default() -> Self {
        Recipe {
            picture: "V_MPEG4/ISO/AVC",
            sounds: &[UNKNOWN, PLAIN, SAMPLES],
            clip: None,
            cued: Cued::First,
            seconds: 12,
            group: 50,
            open: false,
            cluster: 1300,
            scale: 1_000_000,
            lacing: 0,
            packed: Packed::Not,
            groups: false,
            lasting: false,
            live: false,
            length: Length::Told,
            early: 0,
            silent: 0..0,
        }
    }
}

/// What a block of the film holds, before it is packed.
struct Part {
    /// When it comes in the file, in milliseconds.
    turn: i64,
    track: u64,
    ticks: i64,
    /// Whether one can begin with it.
    key: bool,
    packets: Vec<Vec<u8>>,
}

struct Made {
    dir: TempDir,
    /// All there is in it, as it comes.
    parts: Vec<Part>,
    pictures: Vec<Block>,
    /// The packets of the sound that comes along as it is, by their blocks.
    plain: Vec<(i64, Vec<Vec<u8>>)>,
}

/// The packets of a block in one of the ways there are.
fn lace(packets: &[Vec<u8>], way: u8) -> Vec<u8> {
    let sizes: Vec<_> = packets.iter().map(Vec::len).collect();
    let mut made = vec![packets.len() as u8 - 1];
    match way {
        0 => return packets.concat(),
        0x02 => return laced(packets),
        0x04 => assert!(sizes.iter().all(|size| *size == sizes[0])),
        _ => {
            let two = |value: i64| (value as u16 | 0x4000).to_be_bytes();
            made.extend(two(sizes[0] as i64));
            for pair in sizes[..sizes.len() - 1].windows(2) {
                made.extend(two(pair[1] as i64 - pair[0] as i64 + 0x1fff));
            }
        }
    }
    [made, packets.concat()].concat()
}

impl Recipe {
    fn ticks(&self, nanoseconds: i64) -> i64 {
        (nanoseconds + self.scale / 2) / self.scale
    }

    fn duration(&self) -> Vec<u8> {
        float(0x4489, (self.seconds * 1_000_000_000 / self.scale) as f64)
    }

    fn pack(&self, data: &[u8], stripped: &[u8]) -> Vec<u8> {
        match self.packed {
            Packed::Not => data.to_vec(),
            Packed::Zlib => miniz_oxide::deflate::compress_to_vec_zlib(data, 1),
            Packed::Stripped => data.strip_prefix(stripped).unwrap().to_vec(),
        }
    }

    /// How long a packet of a track lasts, in nanoseconds, if it says so.
    fn lasts(&self, track: u64) -> Option<i64> {
        let each = match track {
            PICTURES => 40_000_000,
            PLAIN => 24_000_000,
            _ => return None,
        };
        self.lasting.then_some(each)
    }

    fn track(&self, id: u64, kind: u64, codec: &str, setup: &[u8], more: &[u8], stripped: &[u8]) -> Vec<u8> {
        let mut parts = vec![number(TRACK_NUMBER, id), number(0x73c5, id), number(TRACK_TYPE, kind)];
        parts.push(text(CODEC_ID, codec));
        let compression = match self.packed {
            Packed::Not => None,
            Packed::Zlib => Some(number(0x4254, 0)),
            Packed::Stripped => Some([number(0x4254, 3), element(0x4255, stripped)].concat()),
        };
        // Zlib is for the setup as well.
        let scope = if self.packed == Packed::Zlib { 3 } else { 1 };
        if !setup.is_empty() {
            let setup = if scope == 3 { self.pack(setup, b"") } else { setup.to_vec() };
            parts.push(element(CODEC_PRIVATE, &setup));
        }
        parts.extend(compression.map(|how| {
            let encoding = [number(0x5032, scope), element(0x5034, &how)].concat();
            element(ENCODINGS, &element(0x6240, &encoding))
        }));
        if let Some(each) = self.lasts(id).filter(|_| !self.groups) {
            parts.push(number(DEFAULT_DURATION, each as u64));
        }
        parts.push(more.to_vec());
        element(TRACK, &parts.concat())
    }

    fn make(&self) -> Made {
        let mut parts = Vec::new();
        let mut pictures = Vec::new();
        let order = if self.open { open_order } else { order };
        for (turn, picture) in (0..).zip(order(self.seconds as u64 * 25, self.group)) {
            let (key, time) = (picture % self.group == 0, picture as i64 * 40);
            let data = [&b"\0\0\x01"[..], &filler(picture, 400 + picture as usize * 37 % 3000)].concat();
            pictures.push((1, time, if key { KEY } else { 0 }, data.clone()));
            let ticks = self.ticks(time * 1_000_000);
            parts.push(Part { turn: turn * 40, track: PICTURES, ticks, key, packets: vec![data] });
        }
        let many = if self.lacing == 0 { 1 } else { 3 };
        let mut plain = Vec::new();
        for block in 0..self.seconds * 1000 / (24 * many) {
            let time = block * 24 * many;
            let packets: Vec<_> = (0..many)
                .map(|at| {
                    let seed = (block * many + at) as u64;
                    let more = if self.lacing == 0x04 { 0 } else { seed as usize * 53 % 700 };
                    [&b"\xff\xfb"[..], &filler(seed, 90 + more)].concat()
                })
                .collect();
            plain.push((time, packets.clone()));
            let ticks = self.ticks(time * 1_000_000);
            parts.push(Part { turn: time, track: PLAIN, ticks, key: true, packets });
        }
        // 1000 samples a packet: they fit into neither ticks nor blocks.
        let clip = self.clip.map(|(_, name, _)| cut(name)).unwrap_or_default();
        let each = self.clip.map_or(1000, |(.., each)| each);
        for block in 0..self.seconds * RATE / (each * many) {
            let first = block * each * many;
            let begins = first * 1_000_000_000 / RATE;
            if self.silent.contains(&(begins / 1_000_000)) {
                continue;
            }
            let packet = |number: i64| -> Vec<u8> {
                if self.clip.is_some() {
                    return clip[number as usize % clip.len()].clone();
                }
                let from = number * each;
                let sound = (from..from + each).flat_map(|at| [0, 1].map(|channel| sample(at, channel)));
                // Of 24 bits.
                sound.flat_map(|sample| [0, sample as u8, (sample >> 8) as u8]).collect()
            };
            let packets = (0..many).map(|at| packet(block * many + at)).collect();
            let (turn, ticks) = (begins / 1_000_000, self.ticks(begins));
            parts.push(Part { turn, track: SAMPLES, ticks, key: true, packets });
        }
        for block in 0..self.seconds * 10 {
            let ticks = self.ticks(block * 100_000_000);
            let packets = vec![vec![7; 50]];
            parts.push(Part { turn: block * 100, track: UNKNOWN, ticks, key: true, packets });
        }
        parts.retain(|part| part.track == PICTURES || self.sounds.contains(&part.track));
        parts.sort_by_key(|part| part.turn);

        let mut clusters = Vec::new();
        let mut cues: Vec<(i64, u64)> = Vec::new();
        let mut len = 0u64;
        for some in parts.chunk_by(|a, b| a.turn / self.cluster == b.turn / self.cluster) {
            let base = some[0].ticks;
            let mut blocks = number(TIMESTAMP, base as u64);
            if self.live {
                // What some have as well.
                blocks = [element(0xbf, &[1, 2, 3, 4]), blocks, number(0xa7, 5), element(0xec, &[0; 300])]
                    .concat();
            }
            for Part { track, ticks: time, key, packets, .. } in some {
                if *track == PICTURES && *key {
                    cues.push((*time, len));
                }
                let stripped: &[u8] = match *track {
                    PICTURES => b"\0\0\x01",
                    PLAIN => b"\xff\xfb",
                    SAMPLES => b"\0",
                    _ => b"",
                };
                // Those packed are not alike any more.
                let lacing = if self.packed == Packed::Zlib { self.lacing & 0x02 } else { self.lacing };
                let lacing = if packets.len() == 1 { 0 } else { lacing };
                let packed: Vec<_> = packets.iter().map(|packet| self.pack(packet, stripped)).collect();
                let data = lace(&packed, lacing);
                let id = if *track < 0x80 {
                    vec![0x80 | *track as u8]
                } else {
                    (*track as u16 | 0x4000).to_be_bytes().to_vec()
                };
                let after = ((time - base) as i16).to_be_bytes();
                let flags = if *key && !self.groups { KEY | lacing } else { lacing };
                let block = [&id[..], &after, &[flags], &data].concat();
                blocks.extend(if self.groups {
                    // Those that are made of others say so.
                    let other = if *key { Vec::new() } else { element(0xfb, &[0xd8]) };
                    let lasts = self.lasts(*track).map(|each| self.ticks(each * packets.len() as i64));
                    let lasts = lasts.map_or(Vec::new(), |lasts| number(BLOCK_DURATION, lasts as u64));
                    element(BLOCK_GROUP, &[element(BLOCK, &block), lasts, other].concat())
                } else {
                    element(SIMPLE_BLOCK, &block)
                });
            }
            let cluster = if self.live {
                [&CLUSTER.to_be_bytes()[..], &[1, 255, 255, 255, 255, 255, 255, 255], &blocks].concat()
            } else {
                element(CLUSTER, &blocks)
            };
            len += cluster.len() as u64;
            clusters.push(cluster);
        }

        let audio = |rate: f64, channels, bits| {
            element(AUDIO, &[float(0xb5, rate), number(0x9f, channels), number(0x6264, bits)].concat())
        };
        let video = element(0xe0, &[number(0xb0, 640), number(0xba, 360)].concat());
        let delay = number(0x56aa, self.early as u64);
        let (codec, name) = self.clip.map_or(("A_PCM/INT/LIT", ""), |(codec, name, _)| (codec, name));
        let channels = if name.starts_with("5.1") { 6 } else { 2 };
        let told = self.clip.map(|(_, name, _)| setup(name)).unwrap_or_default();
        let more = [text(LANGUAGE, "chi"), delay, audio(48_000.0, channels, 24)].concat();
        let mut tracks = vec![
            (UNKNOWN, self.track(UNKNOWN, 2, "A_REAL/COOK", b"", &audio(44_100.0, 2, 16), b"")),
            (PICTURES, self.track(PICTURES, 1, self.picture, &filler(1, 300), &video, b"\0\0\x01")),
            (PLAIN, self.track(PLAIN, 2, "A_MPEG/L3", b"", &audio(48_000.0, 2, 16), b"\xff\xfb")),
            (SAMPLES, self.track(SAMPLES, 2, codec, &told, &more, b"\0")),
        ];
        tracks.retain(|(id, _)| *id == PICTURES || self.sounds.contains(id));
        let tracks: Vec<_> = tracks.into_iter().map(|(_, track)| track).collect();
        let duration = match self.length {
            Length::Told => self.duration(),
            Length::Zero => float(0x4489, 0.0),
            Length::Untold => Vec::new(),
        };
        let info = element(0x1549_a966, &[number(0x2a_d7b1, self.scale as u64), duration].concat());
        let tracks = element(0x1654_ae6b, &tracks.concat());
        let place = |at: u64| element(0xf1, &at.to_be_bytes());
        let cues_by = |begins: u64| {
            let points = cues.iter().flat_map(|(time, at)| {
                let places = element(0xb7, &[number(0xf7, PICTURES), place(begins + at)].concat());
                element(0xbb, &[number(0xb3, *time as u64), places].concat())
            });
            element(0x1c53_bb6b, &points.collect::<Vec<_>>())
        };
        let clusters = clusters.concat();
        // What says where the index is, if it is not in front.
        let told = |at: usize| {
            let entry = [element(0x53ab, &0x1c53_bb6bu32.to_be_bytes()), element(0x53ac, &at.to_be_bytes())];
            element(0x114d_9b74, &element(0x4dbb, &entry.concat()))
        };
        let front = info.len() + tracks.len();
        let (list, first, last) = match self.cued {
            Cued::First => (Vec::new(), cues_by((front + cues_by(0).len()) as u64), Vec::new()),
            Cued::Last => {
                let begins = told(0).len() + front;
                (told(begins + clusters.len()), Vec::new(), cues_by(begins as u64))
            }
            Cued::Never => Default::default(),
        };
        let ebml = element(0x1a45_dfa3, &text(0x4282, "matroska"));
        let segment = [&SEGMENT.to_be_bytes()[..], &[1, 255, 255, 255, 255, 255, 255, 255]].concat();
        let file = [ebml, segment, list, info, tracks, first, clusters, last].concat();
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("film.mkv"), file).unwrap();
        Made { dir, parts, pictures, plain }
    }
}

impl Made {
    fn path(&self) -> PathBuf {
        self.dir.path().join("film.mkv")
    }

    fn place(&self) -> Place {
        Place::File(Arc::new(File::open(self.path()).unwrap()))
    }

    async fn open(&self) -> Arc<Remux> {
        Arc::new(Remux::open(self.place(), CAN).await.unwrap().expect("a film"))
    }
}

/// Goes from every moment to the end, as a player does.
async fn check(recipe: Recipe, what: &str) {
    let made = recipe.make();
    let film = made.open().await;
    let formats: Vec<_> = film.sounds().map(|(format, comes)| (format.to_owned(), comes)).collect();
    assert_eq!(
        formats.iter().map(|(_, comes)| *comes).collect::<Vec<_>>(),
        [false, true, true],
        "{formats:?}"
    );
    assert!((0..3).map(|sound| film.decodes(sound)).eq([false, false, true]));
    let mut player = player(&film, Role::Player);
    let cues = cues(&mut player).await;
    let listed = recipe.cued != Cued::Never;
    assert_eq!(film.is_sought(), !listed);
    // It has all keyframes, or else as many moments as there are.
    let every = if listed { recipe.group as i64 * 40 } else { APART as i64 };
    let early = recipe.early * RATE / 1_000_000_000;
    assert_eq!(cues.len() as i64, (recipe.seconds * 1000 + every - 1) / every, "{what}");
    let step = (cues.len() / 13).max(1);
    for (number, (at, pos)) in cues.iter().enumerate().rev().step_by(step).chain([(0, &cues[0])]) {
        assert_eq!(*at, number as i64 * every);
        let what = format!("{what}, from {at}");
        let found = blocks(&mut player, *pos).await;
        assert!(found.iter().all(|block| (1..=3).contains(&block.0)));

        // The pictures from the keyframe on, as they are.
        let moment = &keyframe(&made.pictures, *at, every);
        assert!(!listed || moment == at);
        let begins = made.pictures.iter().position(|(_, time, flags, _)| *flags == KEY && time == moment);
        let shown = made.pictures[begins.unwrap()..].iter().filter(|(_, time, ..)| time >= moment);
        let pictures: Vec<_> = found.iter().filter(|block| block.0 == 1).collect();
        assert!(pictures.iter().copied().eq(shown), "{what}: {} pictures", pictures.len());

        // The sound that needs nothing, however its packets are wrapped.
        let plain = made.plain.iter().filter(|(time, _)| *time >= moment - 1);
        let found_plain = found.iter().filter(|block| block.0 == 2).map(|(_, time, flags, data)| {
            assert!(flags & KEY != 0);
            let packets = packets(*flags, data).unwrap();
            (*time, packets.into_iter().map(<[u8]>::to_vec).collect::<Vec<_>>())
        });
        assert!(found_plain.eq(plain.cloned()), "{what}: the sound as it is");

        // The other one, sample after sample.
        let mut next = None;
        for (time, first, count) in heard(&found, early, &what) {
            // Its time, but for what is rounded.
            assert!((time * RATE / 1000 + early - first).abs() <= RATE / 1000, "{what}: {first} at {time}");
            assert!(count <= 1024, "{what}: {count} in a block");
            match next {
                None => {
                    // It goes on behind the silence.
                    let silent = recipe.silent.contains(moment);
                    let wanted = if silent { recipe.silent.end } else { *moment } * RATE / 1000 + early;
                    let near = wanted - RATE / 500..=wanted + if silent { 1000 } else { 1 };
                    assert!(near.contains(&first), "{what}: {first}, not {wanted}");
                }
                Some(next) if next != first => {
                    let gap = [next, first].map(|at| at * 1000 / RATE);
                    let silent = &recipe.silent;
                    assert!(
                        gap[0] >= silent.start - 25 && gap[1] <= silent.end + 65,
                        "{what}: a gap at {gap:?}"
                    );
                    assert!(gap[1] - gap[0] > silent.end - silent.start - 65);
                }
                _ => {}
            }
            next = Some(first + count);
        }
        let each = if recipe.lacing == 0 { 1000 } else { 3000 };
        assert_eq!(next, Some(recipe.seconds * RATE / each * each), "{what}");
    }
}

#[tokio::test]
async fn leads_from_every_cue_to_the_end() {
    check(Recipe::default(), "plain").await;
    check(Recipe { groups: true, ..Recipe::default() }, "in groups").await;
    check(Recipe { open: true, ..Recipe::default() }, "with pictures made of two groups").await;
    check(Recipe { live: true, cluster: 900, ..Recipe::default() }, "without lengths").await;
    check(Recipe { scale: 100_000, cluster: 3000, ..Recipe::default() }, "in finer ticks").await;
    let many = Recipe { group: 7, cluster: 5000, seconds: 6, ..Recipe::default() };
    check(many, "many keyframes in a cluster").await;
    check(Recipe { silent: 5000..7000, ..Recipe::default() }, "with a gap").await;
    // As Opus has it.
    check(Recipe { early: 6_500_000, ..Recipe::default() }, "with something in front").await;
}

/// Films whose recording broke off have no index.
#[tokio::test]
async fn finds_the_moments_of_a_film_that_does_not_list_them() {
    let plain = || Recipe { cued: Cued::Never, seconds: 24, ..Recipe::default() };
    check(plain(), "plain").await;
    check(Recipe { groups: true, ..plain() }, "in groups").await;
    check(Recipe { open: true, ..plain() }, "with pictures made of two groups").await;
    check(Recipe { live: true, cluster: 900, ..plain() }, "without lengths").await;
    check(Recipe { scale: 100_000, cluster: 3000, ..plain() }, "in finer ticks").await;
    check(Recipe { group: 7, cluster: 5000, ..plain() }, "many keyframes in a cluster").await;
    check(Recipe { group: 260, cluster: 900, ..plain() }, "few keyframes").await;
    check(Recipe { group: 10_000, ..plain() }, "only one keyframe").await;
    // As browsers record.
    let untold = || Recipe { length: Length::Untold, ..plain() };
    check(untold(), "without its length").await;
    check(Recipe { length: Length::Zero, live: true, ..untold() }, "without a length").await;
    check(Recipe { live: true, cluster: 4000, group: 100, ..untold() }, "without any lengths").await;
    check(
        Recipe { open: true, scale: 100_000, cluster: 3000, ..untold() },
        "without its length, made of two",
    )
    .await;
    check(Recipe { cluster: 30_000, groups: true, ..untold() }, "without its length, in one cluster").await;
}

/// Whatever is at its end: nothing but sound, a cluster that broke off, or something else.
#[tokio::test]
async fn finds_out_how_long_a_film_is() {
    let recipe = || Recipe { cued: Cued::Never, length: Length::Untold, seconds: 24, ..Recipe::default() };
    let length = |file: Vec<u8>| async move {
        let dir = tempdir().unwrap();
        let path = dir.path().join("film.mkv");
        std::fs::write(&path, file).unwrap();
        let place = Place::File(Arc::new(File::open(&path).unwrap()));
        let film = Remux::open(place, CAN).await.unwrap();
        film.map(|film| film.film.duration())
    };
    for live in [false, true] {
        let made = Recipe { live, ..recipe() }.make();
        let whole = std::fs::read(made.path()).unwrap();
        let clusters: Vec<_> = whole
            .windows(4)
            .zip(0..)
            .filter(|(id, _)| *id == CLUSTER.to_be_bytes())
            .map(|(_, at)| at)
            .collect();
        let clusters: &[usize] = &clusters;
        let last = clusters[clusters.len() - 1];
        assert_eq!(length(whole.clone()).await, Some(24.0));
        // The recording broke off in its last cluster, or between two of them.
        let broken = length(whole[..last + (whole.len() - last) / 2].to_vec()).await.unwrap();
        assert!((22.0..24.0).contains(&broken), "{broken}");
        // The last cluster begins at 23.4 s. Not all pictures before it are shown before that,
        // and some that are shown before the last of them came behind it.
        let shown = made.pictures[..585].iter().map(|(_, time, ..)| *time).max().unwrap() + 40;
        let without = (length(whole[..last].to_vec()).await.unwrap() * 1000.0).round() as i64;
        assert!((shown..shown + 100).contains(&without), "{without} instead of {shown}");
        // Something comes behind it: what it is called, and much that is nothing.
        let tags = element(0x1254_c367, &[7; 3000]);
        let nothing = element(0xec, &vec![0; 3 << 20]);
        assert_eq!(length([whole.clone(), tags, nothing].concat()).await, Some(24.0));
        // There is nothing but its head.
        assert_eq!(length(whole[..clusters[0]].to_vec()).await, None);
    }
}

#[tokio::test]
async fn takes_blocks_apart() {
    for lacing in [0x02, 0x04, 0x06] {
        check(Recipe { lacing, ..Recipe::default() }, "laced").await;
        check(Recipe { lacing, packed: Packed::Stripped, ..Recipe::default() }, "laced and stripped").await;
    }
    check(Recipe { packed: Packed::Zlib, ..Recipe::default() }, "zlib").await;
    check(Recipe { packed: Packed::Zlib, lacing: 0x02, groups: true, ..Recipe::default() }, "zlib, laced")
        .await;
    check(Recipe { packed: Packed::Stripped, ..Recipe::default() }, "stripped").await;
}

async fn in_any_order(clip: Option<Clip>, warm: i64) {
    let made = Recipe { clip, sounds: &[SAMPLES], ..Recipe::default() }.make();
    same_in_any_order(&made.open().await, warm).await;
}

#[tokio::test]
async fn gives_the_same_bytes_in_any_order() {
    in_any_order(None, 0).await;
}

#[tokio::test]
async fn gives_the_same_bytes_without_an_index_in_any_order() {
    let made = Recipe { cued: Cued::Never, sounds: &[SAMPLES], seconds: 24, ..Recipe::default() }.make();
    same_in_any_order(&made.open().await, 0).await;
}

#[tokio::test]
async fn gives_the_same_bytes_of_alac_in_any_order() {
    in_any_order(Some(ALAC), 0).await;
}

#[tokio::test]
async fn gives_the_same_bytes_of_mp2_in_any_order() {
    in_any_order(Some(MP2), 0).await;
}

/// Android's player knows it, but not every device has a decoder for it.
#[tokio::test]
async fn leaves_mp2_to_who_knows_it() {
    let made = Recipe { clip: Some(MP2), sounds: &[SAMPLES], ..Recipe::default() }.make();
    let knows = Can { decodes: |name| name == "MP2", ..CAN };
    assert!(Remux::open(made.place(), knows).await.unwrap().is_none());
    assert!(made.open().await.decodes(0));
}

#[tokio::test]
async fn gives_as_many_bytes_of_eac3_in_any_order() {
    in_any_order(Some(EAC3), 12).await;
}

#[tokio::test]
async fn gives_as_many_bytes_of_truehd_in_any_order() {
    in_any_order(Some(TRUEHD), 110).await;
}

async fn damaged(clip: Option<Clip>, lacing: u8) {
    damaged_one(Recipe { clip, lacing, seconds: 6, ..Recipe::default() }).await;
}

/// Leaves something out of a film, or writes it twice, or something else.
fn damage(made: &Made, whole: &[u8], seed: u32) -> Noise {
    let mut noise = Noise(seed);
    let mut file = whole.to_vec();
    for _ in 0..1 + seed {
        // Sometimes what comes before the clusters is hit as well.
        noise.hit(&mut file, if seed.is_multiple_of(4) { 40 } else { 1500 });
    }
    if seed.is_multiple_of(5) {
        file.truncate(2048 + noise.below(file.len() as u64 - 2048) as usize);
    }
    std::fs::write(made.path(), &file).unwrap();
    noise
}

async fn damaged_one(recipe: Recipe) {
    let made = recipe.make();
    let whole = std::fs::read(made.path()).unwrap();
    let mut opened = 0;
    for seed in 0..30 {
        let mut noise = damage(&made, &whole, seed);
        let Some(film) = Remux::open(made.place(), CAN).await.unwrap().map(Arc::new) else {
            continue;
        };
        opened += 1;
        play_some(&film, &mut noise).await;
    }
    assert!(opened > 20, "{opened}");
}

#[tokio::test]
async fn makes_do_with_a_damaged_film() {
    damaged(None, 0x06).await;
}

#[tokio::test]
async fn makes_do_with_a_damaged_film_without_an_index() {
    damaged_one(Recipe { cued: Cued::Never, seconds: 24, cluster: 600, ..Recipe::default() }).await;
    damaged_one(Recipe { cued: Cued::Never, seconds: 24, live: true, groups: true, ..Recipe::default() })
        .await;
    let recording = Recipe { cued: Cued::Never, live: true, length: Length::Untold, ..Recipe::default() };
    damaged_one(Recipe { seconds: 24, ..recording }).await;
}

#[tokio::test]
async fn makes_do_with_damaged_eac3() {
    damaged(Some(EAC3), 0x02).await;
}

#[tokio::test]
async fn makes_do_with_damaged_truehd() {
    damaged(Some(TRUEHD), 0).await;
}

/// Android's player reads Matroska well. Only what it cannot play is worth all this.
#[tokio::test]
async fn leaves_what_can_be_played() {
    for (recipe, can, what) in [
        (Recipe { sounds: &[PLAIN], ..Recipe::default() }, CAN, "a sound it knows"),
        (Recipe { sounds: &[UNKNOWN], ..Recipe::default() }, CAN, "one that nobody knows"),
        (Recipe { sounds: &[], ..Recipe::default() }, CAN, "silent"),
        (
            Recipe { cued: Cued::Last, sounds: &[PLAIN], ..Recipe::default() },
            CAN,
            "its index behind the rest",
        ),
        (Recipe::default(), Can { samples: false, ..CAN }, "a player that takes no samples"),
    ] {
        assert!(Remux::open(recipe.make().place(), can).await.unwrap().is_none(), "{what}");
    }
    // It reads all of one without an index before it begins, whatever it plays of it.
    for (sounds, can, comes) in [
        (&[PLAIN][..], CAN, vec![true]),
        (&[UNKNOWN, PLAIN], CAN, vec![false, true]),
        (&[PLAIN, SAMPLES], Can { samples: false, ..CAN }, vec![true, false]),
        (&[], CAN, vec![]),
    ] {
        let made = Recipe { cued: Cued::Never, sounds, ..Recipe::default() }.make();
        let film = Remux::open(made.place(), can).await.unwrap().expect("a film");
        assert_eq!(film.sounds().map(|(_, comes)| comes).collect::<Vec<_>>(), comes);
    }
}

/// A film as it lies on a server: the player gets it with another wrapping, and pictures
/// are still taken out of the film as it is.
#[tokio::test(flavor = "multi_thread")]
async fn goes_over_the_network_to_where_it_is_sent() {
    goes_over_the_network(Recipe::default(), 1200).await;
}

/// Without an index the place is looked for: that is a few requests more.
#[tokio::test(flavor = "multi_thread")]
async fn looks_for_the_place_over_the_network() {
    goes_over_the_network(Recipe { cued: Cued::Never, ..Recipe::default() }, 1800).await;
}

/// As browsers record: nothing in it says how long it is.
#[tokio::test(flavor = "multi_thread")]
async fn looks_for_the_place_in_a_recording_over_the_network() {
    let recording = Recipe { cued: Cued::Never, live: true, length: Length::Untold, ..Recipe::default() };
    goes_over_the_network(recording, 1800).await;
}

/// Takes `most` milliseconds for each jump, on a line of 1.5 MB a second.
async fn goes_over_the_network(recipe: Recipe, most: u64) {
    let cued = recipe.cued;
    let made = Recipe { clip: Some(EAC3), seconds: 60, ..recipe }.make();
    let line =
        Conditions { delay: Duration::from_millis(50), total: Some(1_500_000), ..Conditions::default() };
    let origin = Origin::start(Files::Folder(made.dir.path().to_owned()), line).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let url = origin.url("/film.mkv").parse().unwrap();
    let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
    let id = streams.open(file, None, Config::default()).await.unwrap().id;
    assert!(streams.remux(id, CAN).await);
    let Some(StreamFile::Remuxed(reader)) = streams.descriptor(id, Role::Player) else {
        panic!("it has no other wrapping");
    };
    let mut player = Player { reader: *reader, pos: 0 };
    let cues = cues(&mut player).await;
    for (sent, from) in [(41.3, 40_000), (13.0, 12_000), (59.0, 58_000)] {
        let begun = Instant::now();
        streams.go(id, sent, 1.0);
        let (time, pos) = cues.iter().rfind(|(time, _)| *time as f64 <= sent * 1000.0).unwrap();
        assert!(*time == from || cued == Cued::Never);
        let found = blocks_until(&mut player, *pos, (sent * 1000.0) as i64 + 500).await;
        let took = begun.elapsed();
        assert!(took < Duration::from_millis(most), "to {sent}: {took:?}");
        let first = |track| found.iter().find(|block| block.0 == track).expect("something").1;
        assert!(first(1) == from && (from - 1..from + 23).contains(&first(3)), "to {sent}");

        // The same as from the file itself.
        let film = made.open().await;
        let mut here = super::player(&film, Role::Player);
        assert!(blocks_until(&mut here, *pos, (sent * 1000.0) as i64 + 500).await == found, "to {sent}");
    }
    assert_eq!(streams.cuts(id).await, Some(60.0));
    let still = streams.keyframe(id, 31.0, Role::Glimpse).await.unwrap().unwrap();
    let picture = &made.pictures.iter().find(|(_, time, ..)| *time == 30_000).unwrap().3;
    assert!(still.windows(picture.len()).any(|part| part == *picture));
    streams.close(id);
    drop(origin);

    // One on this device.
    let id = streams.remux_file(File::open(made.path()).unwrap(), CAN).await.unwrap();
    assert!(matches!(streams.descriptor(id, Role::Player), Some(StreamFile::Remuxed(_))));
    assert_eq!(streams.cuts(id).await, Some(60.0));
    assert_eq!(streams.keyframe(id, 31.0, Role::Glimpse).await, Ok(Some(still)));
    streams.close(id);
}

/// From a server that sends a film in order, the index is the last to come, as a rule.
#[tokio::test(flavor = "multi_thread")]
async fn begins_before_its_index_comes() {
    let made =
        Recipe { cued: Cued::Last, sounds: &[PLAIN, SAMPLES], seconds: 60, ..Recipe::default() }.make();
    let size = std::fs::metadata(made.path()).unwrap().len();
    // All of it takes five seconds.
    let line = Conditions { no_ranges: true, total: Some(size / 5), ..Conditions::default() };
    let origin = Origin::start(Files::Folder(made.dir.path().to_owned()), line).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let url = origin.url("/film.mkv").parse().unwrap();
    let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
    let begun = Instant::now();
    let id = streams.open(file, None, Config::default()).await.unwrap().id;
    assert!(streams.remux(id, CAN).await);
    let Some(StreamFile::Remuxed(reader)) = streams.descriptor(id, Role::Player) else {
        panic!("it has no other wrapping");
    };
    let mut player = Player { reader: *reader, pos: 0 };
    let cues = cues(&mut player).await;
    blocks_until(&mut player, cues[0].1, 1000).await;
    let took = begun.elapsed();
    assert!(took < Duration::from_millis(900), "{took:?}");

    for sent in [23.3, 11.1, 42.0] {
        let moment = (sent * 1000.0) as i64;
        let asked = begun.elapsed().as_secs_f64();
        // When it has come, as far as anybody can say.
        let comes = asked + streams.comes(id, sent).unwrap();
        streams.go(id, sent, 1.0);
        let (at, pos) = cues.iter().rfind(|(time, _)| *time <= moment).unwrap();
        let told = async {
            while !player_waits(&streams, id) {
                sleep(Duration::from_millis(5)).await;
            }
            begun.elapsed().as_secs_f64() + streams.progress(id, sent).unwrap().wait.unwrap_or_default()
        };
        let told = timeout(Duration::from_millis(400), told);
        let found = async {
            let found = blocks_until(&mut player, *pos, moment + 200).await;
            (found, begun.elapsed().as_secs_f64())
        };
        let ((found, here), told) = tokio::join!(found, told);
        // It is there as soon as that is, without waiting for the rest.
        assert!(here < asked.max(5.0 * sent / 60.0) + 0.7, "{sent} after {here}");
        assert_eq!(told.is_ok(), sent != 11.1, "whether it waits at {sent}");
        // By then it is known how fast the line is.
        if sent == 42.0 {
            let told = told.unwrap();
            assert!((told - here).abs() < 0.8 && (comes - here).abs() < 0.8, "{comes}, {told}, {here}");
        }
        let first = found.iter().find(|block| block.0 == 1).expect("a picture").1;
        assert_eq!(first, keyframe(&made.pictures, *at, APART as i64), "to {sent}");
    }

    // Pictures are taken out of what is here.
    let still = streams.keyframe(id, 31.0, Role::Glimpse).await.unwrap().unwrap();
    let picture = &made.pictures.iter().find(|(_, time, ..)| *time == 30_000).unwrap().3;
    assert!(still.windows(picture.len()).any(|part| part == *picture));
    assert_eq!(streams.cuts(id).await, Some(60.0));
    assert!(begun.elapsed() < Duration::from_millis(4800), "all of it is here");
    assert!(origin.sent() < size);
    streams.close(id);
}

/// How long a recording is tells its end, and that comes last.
#[tokio::test(flavor = "multi_thread")]
async fn does_not_send_a_player_to_what_is_far_from_here() {
    let made = Recipe { cued: Cued::Last, sounds: &[PLAIN], seconds: 60, ..Recipe::default() }.make();
    let size = std::fs::metadata(made.path()).unwrap().len();
    // All of it takes ten seconds.
    let line = Conditions { no_ranges: true, total: Some(size / 10), ..Conditions::default() };
    let origin = Origin::start(Files::Folder(made.dir.path().to_owned()), line).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let url = origin.url("/film.mkv").parse().unwrap();
    let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
    let begun = Instant::now();
    let id = streams.open(file, None, Config::default()).await.unwrap().id;
    assert!(streams.remux(id, CAN).await);
    let session = streams.session(id).unwrap();
    streams.go(id, 42.0, 1.0);
    // Meanwhile it opens the film, and shows what that begins with.
    let Some(StreamFile::Remuxed(reader)) = streams.descriptor(id, Role::Player) else {
        panic!("it has no other wrapping");
    };
    let mut player = Player { reader: *reader, pos: 0 };
    let cues = cues(&mut player).await;
    blocks_until(&mut player, cues[0].1, 1000).await;
    sleep(Duration::from_millis(1500)).await;
    assert!(session.is_far() && *session.held().borrow());
    // It can go back to that at any time.
    streams.go(id, 0.0, 1.0);
    assert!(!session.is_far());
    streams.go(id, 42.0, 1.0);
    assert!(session.is_far());
    blocks_until(&mut player, cues[0].1, 1000).await;
    session.nears().await;
    let near = begun.elapsed().as_secs_f64();
    assert!((6.0..8.5).contains(&near), "{near}");
    session.arrives().await;
    assert!(!*session.held().borrow());
    streams.close(id);
}

#[tokio::test(flavor = "multi_thread")]
async fn waits_for_the_end_of_a_recording() {
    let recording = Recipe { cued: Cued::Never, live: true, length: Length::Untold, ..Recipe::default() };
    let made = Recipe { sounds: &[PLAIN, SAMPLES], seconds: 60, ..recording }.make();
    let size = std::fs::metadata(made.path()).unwrap().len();
    // All of it takes three seconds.
    let line = Conditions { no_ranges: true, total: Some(size / 3), ..Conditions::default() };
    let origin = Origin::start(Files::Folder(made.dir.path().to_owned()), line).await;
    let streams = Arc::new(Streams::start(None, 0).await.unwrap());
    let url = origin.url("/film.mkv").parse().unwrap();
    let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
    let begun = Instant::now();
    let id = streams.open(file, None, Config::default()).await.unwrap().id;
    let wrapping = tokio::spawn({
        let streams = streams.clone();
        async move { streams.remux(id, CAN).await }
    });
    // Meanwhile it is told how long that is.
    sleep(Duration::from_millis(1500)).await;
    let wait = streams.progress(id, 0.0).unwrap().wait.expect("a wait");
    assert!((0.8..2.2).contains(&wait), "{wait}");
    assert!(wrapping.await.unwrap());
    let took = begun.elapsed().as_secs_f64();
    assert!((2.5..4.0).contains(&took), "{took}");
    assert_eq!(streams.cuts(id).await, Some(60.0));
    streams.close(id);
}

fn player_waits(streams: &Streams, id: u32) -> bool {
    streams.progress(id, 0.0).unwrap().wait.is_some()
}

/// The examples of the standard (RFC 9559, 10.3).
#[test]
fn knows_the_ways_packets_are_laced() {
    let sound: Vec<u8> = (0..2300).map(|at| (at % 251) as u8).collect();
    let parts = [&sound[..800], &sound[800..1300], &sound[1300..]];
    let ogg = [&[2, 255, 255, 255, 35, 255, 245], &sound[..]].concat();
    assert_eq!(packets(0x82, &ogg).unwrap(), parts);
    assert_eq!(laced(&parts.map(<[u8]>::to_vec)), ogg);
    let own = [&[2, 0x43, 0x20, 0x5e, 0xd3], &sound[..]].concat();
    assert_eq!(packets(0x86, &own).unwrap(), parts);
    let alike = [&[2], &sound[..2100]].concat();
    assert_eq!(packets(0x84, &alike).unwrap(), sound[..2100].chunks(700).collect::<Vec<_>>());
    assert_eq!(packets(0x80, &sound).unwrap(), [&sound]);
    // What says more than there is.
    for (flags, data) in [(0x82, &ogg), (0x86, &own)] {
        for len in [0, 1, 3, 6, 500, 1200] {
            assert_eq!(packets(flags, &data[..len]), None, "{flags:x} {len}");
        }
    }
}
