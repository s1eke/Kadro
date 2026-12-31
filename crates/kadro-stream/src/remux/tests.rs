mod mkv;
mod mp4;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use kadro_origin::{Conditions, Files, Origin};
use tempfile::{TempDir, tempdir};
use tokio::time::{sleep, timeout};

use super::*;
use crate::{
    Access, Config, Http, HttpFile, Playing, StreamFile, Streams,
    index::{
        mkv::{CLUSTER, CODEC_ID, Head, SEGMENT, TRACK_NUMBER, elements, find},
        ts::{
            packets::{
                Packets, Unit,
                tests::{packets, unit},
            },
            pictures::tests::marked,
            sounds::tests::{STEREO, adts, loas},
            tables::tests::{of_programs, of_streams},
        },
    },
};

/// A player that gets along with nothing but Matroska with an index.
const CAN: Can = Can::SEE;

/// Samples a second, in each channel, of the sounds that are decoded.
const RATE: i64 = 48_000;
/// Ticks of a picture: there are 25 in a second.
const PICTURE: u64 = 3600;
/// Those of a frame of sound.
const FRAME: u64 = 1920;
/// By x264: 1920 × 1080 at 25 pictures a second.
const SPS: [u8; 28] = [
    0x67, 0x64, 0, 0x28, 0xac, 0xd9, 0x40, 0x78, 2, 0x27, 0xe5, 0xc0, 0x44, 0, 0, 3, 0, 4, 0, 0, 3, 0, 0xc8,
    0x3c, 0x60, 0xc6, 0x58, 0x80,
];
const PPS: [u8; 6] = [0x68, 0xeb, 0xe3, 0xcb, 0x22, 0xc0];
/// The same for MPEG-2: 720 × 576.
const SEQUENCE: [u8; 9] = [0xb3, 0x2d, 0x02, 0x40, 0x33, 0xff, 0xff, 0xe0, 0x18];

/// What a player should find: the number of the track, the time in milliseconds, what the
/// block says of itself, and what is in it.
type Block = (u64, i64, u8, Vec<u8>);

/// What a frame in LATM says of itself, by its number.
type Says = fn(u64) -> Option<&'static [u8]>;

/// A sound that the tests of `kadro-sound` have: its number in a list of streams, its file, and
/// how many ticks a packet lasts.
type Clip = (u8, &'static str, u64);

const AC3: Clip = (0x81, "FL+FR+FC+LFE+SL+SR.ac3", 2880);
const MP2: Clip = (0x03, "stereo.mp2", 2160);

/// A film made up for a test.
struct Made {
    dir: TempDir,
    /// The pictures and the frames of its sounds, as they come in the file.
    pictures: Vec<Block>,
    sounds: Vec<Vec<Block>>,
}

struct Recipe {
    seconds: u64,
    /// Its pictures are MPEG-2, and not H.264.
    old: bool,
    /// Pictures from one keyframe to the next.
    group: u64,
    /// Bytes of a picture that says how large it is by its number.
    picture: fn(u64) -> usize,
    sounds: usize,
    /// Whether they are in LATM.
    latm: Option<Says>,
    /// Frames of theirs that have six channels, and not two. Those in LATM say it themselves.
    others: Range<u64>,
    /// One more, over and over.
    clip: Option<Clip>,
    /// When it begins, in ticks.
    begins: u64,
    /// Bytes in front of each packet.
    before: usize,
    /// How much later than the picture the sound of a moment comes, in ticks.
    late: u64,
}

impl Default for Recipe {
    fn default() -> Self {
        Recipe {
            seconds: 30,
            old: false,
            group: 50,
            picture: |number| 500 + number as usize * 37 % 3000,
            sounds: 1,
            latm: None,
            others: 0..0,
            clip: None,
            begins: 126_000,
            before: 0,
            late: 0,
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

/// The packets of a sound that the tests of `kadro-sound` have.
fn cut(name: &str) -> Vec<Vec<u8>> {
    let bytes = clip(name);
    if name.ends_with(".caf") {
        return cut_caf(&bytes);
    }
    let (mut packets, mut rest) = (Vec::new(), &bytes[..]);
    while let [first, second, third, fourth, ..] = *rest {
        let two = |high: u8, low: u8| usize::from(high) << 8 | usize::from(low);
        let len = match name.rsplit_once('.').unwrap().1 {
            // By how many bits it has a second, which is 192,000.
            "ac3" => 768,
            "mp2" => 576,
            "eac3" => ((two(third, fourth) & 0x7ff) + 1) * 2,
            _ => (two(first, second) & 0xfff) * 2,
        };
        let (packet, others) = rest.split_at(len);
        packets.push(packet.to_vec());
        rest = others;
    }
    packets
}

fn clip(name: &str) -> Vec<u8> {
    let sounds = Path::new(env!("CARGO_MANIFEST_DIR")).join("../kadro-sound/tests/sounds");
    std::fs::read(sounds.join(name)).unwrap()
}

/// The packets of a CAF, but for the last one, which is shorter. How long they are is in a part
/// of its own.
fn cut_caf(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut data = &part_of_caf(bytes, b"data")[4..];
    let (mut packets, mut len) = (Vec::new(), 0);
    for byte in &part_of_caf(bytes, b"pakt")[24..] {
        len = len << 7 | usize::from(byte & 0x7f);
        if byte >> 7 == 0 {
            let packet;
            (packet, data) = data.split_at(len);
            packets.push(packet.to_vec());
            len = 0;
        }
    }
    packets.pop();
    packets
}

fn part_of_caf<'a>(bytes: &'a [u8], name: &[u8; 4]) -> &'a [u8] {
    let head = bytes.windows(8).position(|head| head.starts_with(name) && head[4..] == [0; 4]).unwrap();
    let len = u64::from_be_bytes(*bytes[head + 4..].first_chunk().unwrap());
    &bytes[head + 12..][..len as usize]
}

/// What a decoder of one of them has to know beforehand, if there is something.
fn setup(name: &str) -> Vec<u8> {
    match name.ends_with(".caf") {
        // In front are two boxes.
        true => part_of_caf(&clip(name), b"kuki")[24..].to_vec(),
        false => Vec::new(),
    }
}

fn ms(ticks: u64) -> i64 {
    (ticks as f64 / 90.0).round() as i64
}

/// The numbers of pictures as they are decoded: each third one goes before the two that
/// are shown before it. A `group` begins with a keyframe.
fn order(count: u64, group: u64) -> Vec<u64> {
    let mut order = Vec::new();
    for first in (0..count).step_by(group as usize) {
        let end = (first + group).min(count);
        order.push(first);
        let mut next = first + 1;
        while next < end {
            let far = (next + 2).min(end - 1);
            order.push(far);
            order.extend(next..far);
            next = far + 1;
        }
    }
    order
}

/// The same where the last pictures of a group come behind the next keyframe: they are made
/// of both.
fn open_order(count: u64, group: u64) -> Vec<u64> {
    let mut order = order(count, group);
    let turn = |picture: &u64| {
        let last = group - picture % group;
        if last <= 2 { (picture + last, 3 - last) } else { (*picture, 0) }
    };
    let turns: HashMap<_, _> = (0..).zip(&order).map(|(at, picture)| (*picture, at)).collect();
    order.sort_by_key(|picture| {
        let (behind, by) = turn(picture);
        (turns.get(&behind).copied().unwrap_or(u64::MAX), by)
    });
    order
}

impl Recipe {
    fn make(&self) -> Made {
        let mut pictures = Vec::new();
        // What is in the file, by the time at which it is decoded.
        let mut parts: Vec<(u64, Vec<u8>)> = Vec::new();
        for (turn, number) in (0u64..).zip(order(self.seconds * 25, self.group)) {
            let key = number % self.group == 0;
            let kind = match key {
                _ if self.old => [0x01, 0x88],
                true => [0x65, 0x88],
                false => [0x41, 0x9a],
            };
            let slice = [
                &kind[..],
                &number.to_be_bytes().map(|byte| byte | 0x80),
                &filler(number, (self.picture)(number)),
            ]
            .concat();
            let units: Vec<&[u8]> = match (self.old, key) {
                (true, true) => vec![&SEQUENCE, &[0, 0x10, 8], &slice],
                (true, false) => vec![&[0, 0x10, 0x10], &slice],
                (false, true) => vec![&[9, 0xf0], &SPS, &PPS, &slice],
                (false, false) => vec![&[9, 0xf0], &slice],
            };
            let packed = |units: &[&[u8]]| -> Vec<u8> {
                units
                    .iter()
                    .flat_map(|unit| [&(unit.len() as u32).to_be_bytes()[..], unit].concat())
                    .collect()
            };
            let flags = if key { KEY } else { 0 };
            let data = if self.old { marked(&units) } else { packed(&units[1..]) };
            pictures.push((1, ms(number * PICTURE), flags, data));
            let time = self.begins + (number + 2) * PICTURE;
            parts.push((turn * PICTURE, packets(0x100, &unit(0xe0, time, &marked(&units)))));
        }
        let mut sounds = Vec::new();
        for sound in 0..self.sounds {
            let mut blocks = Vec::new();
            let mut stream = Vec::new();
            let mut starts = Vec::new();
            for number in 0..self.seconds * 90_000 / FRAME {
                let mut data = filler(number ^ (sound as u64 + 7) << 32, 60 + number as usize % 90);
                if number % 3 == 0 {
                    // It looks like the beginning of a frame of 8 KB.
                    data[20..27].copy_from_slice(&[0xff, 0xf1, 0x50, 0x83, 0xff, 0xff, 0xfc]);
                    // And here of one of 2 KB in LATM, where all is moved by a bit.
                    data[29..33].copy_from_slice(&[0x10, 0xad, 0xd0, 0x01]);
                }
                starts.push(stream.len());
                let mut packet = match self.latm {
                    Some(says) => loas(says(number), &data),
                    None => adts(&data),
                };
                if self.others.contains(&number) && self.latm.is_none() {
                    packet[2] |= 1;
                }
                stream.extend(packet);
                blocks.push((sound as u64 + 2, ms(number * FRAME), KEY, data));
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
                parts.push((last * FRAME + self.late, piece));
                (at, size) = (end, 500 + size * 7 % 900);
            }
            sounds.push(blocks);
        }
        if let Some((_, name, each)) = self.clip {
            let frames = cut(name);
            for (at, frame) in (0..self.seconds * 90_000 / each).zip(frames.iter().cycle()) {
                let time = self.begins + 2 * PICTURE + at * each;
                parts.push((at * each, packets(0x110, &unit(0xbd, time, frame))));
            }
        }
        parts.sort_by_key(|(time, _)| *time);

        let kind = if self.old { 0x02 } else { 0x1b };
        let mut streams: Vec<(u8, u16, &[u8])> = vec![(kind, 0x100, b"")];
        let aac = if self.latm.is_some() { 0x11 } else { 0x0f };
        streams.extend((0..self.sounds).map(|sound| (aac, 0x101 + sound as u16, &b"\x0a\x04chi\0"[..])));
        streams.extend(self.clip.map(|(kind, ..)| (kind, 0x110, &b"\x0a\x04eng\0"[..])));
        let tables =
            [packets(0, &of_programs(&[0x1000])), packets(0x1000, &of_streams(b"", &streams))].concat();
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
    fn path(&self) -> PathBuf {
        self.dir.path().join("film.ts")
    }

    fn place(&self) -> Place {
        Place::File(Arc::new(File::open(self.path()).unwrap()))
    }

    async fn open(&self) -> Arc<Remux> {
        Arc::new(Remux::open(self.place(), CAN).await.unwrap().expect("a film"))
    }

    /// What there is from a keyframe on: the pictures in the order of the file.
    fn from(&self, time: i64) -> (Vec<Block>, Vec<Vec<Block>>) {
        let begins = self
            .pictures
            .iter()
            .position(|(_, at, flags, _)| *flags == KEY && *at == time)
            .expect("a keyframe");
        let shown = |blocks: &[Block]| -> Vec<Block> {
            blocks.iter().filter(|(_, at, ..)| *at >= time).cloned().collect()
        };
        (shown(&self.pictures[begins..]), self.sounds.iter().map(|sound| shown(sound)).collect())
    }
}

/// What is known of a transport stream.
fn ts(film: &Remux) -> &ts::Film {
    match &film.film {
        Film::Ts(film) => film,
        _ => panic!("it is another film"),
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

/// The moments in the index of the file, with their places. It is where the list
/// of the parts says.
async fn cues(player: &mut Player) -> Vec<(i64, u64)> {
    assert_eq!(player.element().await.0, 0x1a45_dfa3);
    player.pos = 0;
    let (_, len) = player.element().await;
    player.pos += len;
    let (id, len) = player.element().await;
    assert_eq!(id, 0x1853_8067);
    let segment = player.pos;
    assert_eq!(segment + len, player.reader.size());
    let (mut parts, mut told, mut cues) = (Vec::new(), Vec::new(), Vec::new());
    loop {
        let begins = player.pos;
        let (id, len) = player.element().await;
        let end = player.pos + len;
        if id == 0x1f43_b675 {
            assert_eq!(told, parts);
            return cues;
        }
        if id == 0x114d_9b74 {
            assert_eq!(begins, segment);
            while player.pos < end {
                let (id, len) = player.element().await;
                assert_eq!((id, len), (0x4dbb, 18));
                // The id of the part, then its place.
                let entry = player.bytes(18).await;
                assert_eq!((&entry[..3], &entry[7..10]), (&[0x53, 0xab, 0x84][..], &[0x53, 0xac, 0x88][..]));
                told.push((value(&entry[3..7]), segment + value(&entry[10..])));
            }
        } else if id != 0xec {
            parts.push((id, begins));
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
    blocks_until(player, pos, i64::MAX).await
}

/// The same up to the first one that is shown or heard at `until`.
async fn blocks_until(player: &mut Player, pos: u64, until: i64) -> Vec<Block> {
    player.pos = pos;
    let mut blocks: Vec<Block> = Vec::new();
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
                    let time = base + i64::from(after);
                    if time >= until {
                        return blocks;
                    }
                    blocks.push((track, time, block[3], block[4..].to_vec()));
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
            assert!(
                *found == expected,
                "{what}: {at} of track {track}: {:?} not {:?}",
                short(found),
                short(expected)
            );
        }
        assert_eq!(found.len(), expected.len(), "{what}: track {track}");
    }
}

/// What Windows is told of a film beforehand: what that says of itself, its tracks, and
/// something empty of each.
fn told(film: &Remux) -> [&[u8]; 3] {
    let about = film.about().expect("its packets are to be had");
    let ebml = Head::read(about).unwrap();
    let segment = &about[(ebml.header + ebml.len.unwrap()) as usize..];
    let head = Head::read(segment).unwrap();
    assert_eq!((head.id, head.len), (SEGMENT, None));
    let parts: Vec<_> = elements(&segment[head.header as usize..]).collect();
    let [(0x1549_a966, info), (0x1654_ae6b, tracks), (CLUSTER, cluster)] = parts[..] else {
        panic!("{:x?}", parts.iter().map(|(id, _)| id).collect::<Vec<_>>());
    };
    [info, tracks, cluster]
}

/// The numbers and the codecs of its tracks.
fn codecs(film: &Remux) -> Vec<(u64, &str)> {
    let track = |(_, entry)| {
        let codec = std::str::from_utf8(find(entry, CODEC_ID).unwrap()).unwrap();
        (value(find(entry, TRACK_NUMBER).unwrap()), codec)
    };
    elements(told(film)[1]).map(track).collect()
}

/// All packets of these `tracks` from a moment on, in seconds, as Windows' player gets them.
async fn unpacked(film: &Arc<Remux>, time: f64, tracks: &[u64]) -> Vec<packets::Packet> {
    let mut packets = packets::Packets::of(film.clone(), time, Role::Player).await.unwrap();
    let mut all = Vec::new();
    while let Some(packet) = packets.next(tracks).await.unwrap() {
        all.push(packet);
    }
    // It stays at the end.
    assert!(packets.next(tracks).await.unwrap().is_none());
    all
}

fn player(film: &Arc<Remux>, role: Role) -> Player {
    Player { reader: film.read(role).unwrap(), pos: 0 }
}

/// A sample of a sound that is decoded, where they are known. They are different for more
/// than a second.
fn sample(at: i64, channel: i64) -> i16 {
    (at * 7919 + channel * 31) as i16
}

/// The samples in the blocks of the third track, which are known: each block's time in milliseconds, the
/// number of its first sample, and how many there are, all of which are what they should
/// be. The sound is so many samples earlier than its blocks say.
fn heard(found: &[Block], early: i64, what: &str) -> Vec<(i64, i64, i64)> {
    let mut stretches = Vec::new();
    for (_, time, flags, data) in found.iter().filter(|block| block.0 == 3) {
        assert_eq!((*flags, data.len() % 4), (KEY, 0), "{what}");
        let samples: Vec<_> = data.as_chunks().0.iter().map(|bytes| i16::from_le_bytes(*bytes)).collect();
        // It is the one near this time that has the first sample.
        let near = time * RATE / 1000 + early;
        let is_first = |at: &i64| [sample(*at, 0), sample(*at, 1)] == samples[..2];
        let first = (near - 480..near + 480).find(is_first);
        let first = first.unwrap_or_else(|| panic!("{what}: nothing like it at {time}"));
        for (at, pair) in (first..).zip(samples.as_chunks::<2>().0) {
            assert_eq!(*pair, [sample(at, 0), sample(at, 1)], "{what}: {at} in the block at {time}");
        }
        stretches.push((*time, first, samples.len() as i64 / 2));
    }
    stretches
}

/// The keyframe a player should begin with to get to a moment.
fn keyframe(pictures: &[Block], moment: i64, every: i64) -> i64 {
    let mut keys: Vec<_> =
        pictures.iter().filter(|(_, _, flags, _)| *flags == KEY).map(|(_, time, ..)| *time).collect();
    keys.sort_unstable();
    let soon = keys.iter().find(|time| (moment..moment + every).contains(*time));
    *soon.unwrap_or_else(|| keys.iter().rfind(|time| **time < moment).unwrap())
}

async fn check(recipe: Recipe, what: &str) {
    let made = recipe.make();
    let film = made.open().await;
    let mut player = player(&film, Role::Player);
    let cues = cues(&mut player).await;
    assert_eq!(cues.len() as u64, recipe.seconds * 1000 / ts(&film).moments.every as u64);
    let step = (cues.len() / 13).max(1);
    for (moment, pos) in cues.iter().rev().step_by(step).chain([&cues[0]]) {
        let from = keyframe(&made.pictures, *moment, ts(&film).moments.every);
        let found = blocks(&mut player, *pos).await;
        compare(&found, made.from(from), &format!("{what}, from {moment}"));
    }
}

#[tokio::test]
async fn leads_from_every_moment_to_the_end() {
    check(Recipe::default(), "plain").await;
    let sounds = Recipe { sounds: 3, begins: (1 << 33) - 10 * 90_000, ..Recipe::default() };
    check(sounds, "three sounds, and time begins anew").await;
    let silent = Recipe { sounds: 0, group: 12, before: 4, ..Recipe::default() };
    check(silent, "silent, as on a Blu-ray").await;
    let seldom = Recipe { group: 260, ..Recipe::default() };
    check(seldom, "few keyframes").await;
    let only = Recipe { group: 1, seconds: 5, ..Recipe::default() };
    check(only, "keyframes alone").await;
    let uneven = Recipe {
        seconds: 60,
        picture: |number| if number % 500 < 250 { 200 } else { 20_000 },
        ..Recipe::default()
    };
    check(uneven, "uneven").await;
    let latm = Recipe {
        sounds: 2,
        latm: Some(|number| (number % 20 == 5).then_some(STEREO)),
        begins: (1 << 33) - 10 * 90_000,
        ..Recipe::default()
    };
    check(latm, "in LATM").await;
}

/// Goes to some moments and takes all there is from there on, as Windows' player does. A sound
/// that is over long before is left out.
async fn unpacks(recipe: Recipe, expected: &[&str], what: &str) {
    let made = recipe.make();
    let film = Remux::open(made.place(), Can::PACKETS).await.unwrap().map(Arc::new).expect("a film");
    assert!(codecs(&film).into_iter().eq((1..).zip(expected.iter().copied())), "{:?}", codecs(&film));
    let every = ts(&film).moments.every;
    let tracks: Vec<_> = (1..=expected.len() as u64).collect();
    let clip = recipe.clip.map(|(_, name, each)| (cut(name), each, 2 + recipe.sounds as u64));
    let end = recipe.seconds as f64;
    for time in [0.0, 1.9, 2.0, end * 0.37, end - 0.01, end] {
        let what = format!("{what}, from {time}");
        // It looks for one of as many moments as an index would have, and for the keyframe
        // before that.
        let moment = ((time * 1000.0) as i64).min(recipe.seconds as i64 * 1000 - 1) / every * every;
        let from = keyframe(&made.pictures, moment, 1);
        let (pictures, mut sounds) = made.from(from);
        sounds.extend(clip.iter().map(|(frames, each, track)| {
            let blocks = (0..recipe.seconds * 90_000 / each).zip(frames.iter().cycle());
            let blocks = blocks.map(|(at, frame)| (*track, ms(at * each), KEY, frame.clone()));
            blocks.filter(|block| block.1 >= from).collect()
        }));
        let lasts = |track: u64| match (track, &clip) {
            (1, _) => 400_000,
            (_, Some((_, each, clip))) if *clip == track => *each as i64 * 1000 / 9,
            _ => 1024 * 10_000_000 / RATE,
        };
        for sound in &mut sounds {
            sound.retain(|block| block.1 * MS + lasts(block.0) >= ((time - 1.0) * 1e7) as i64);
        }

        let found = unpacked(&film, time, &tracks).await;
        let block = |packet: &packets::Packet| {
            let units = (packet.track == 1 && !recipe.old).then_some(4);
            assert_eq!((packet.lasts, packet.units), (Some(lasts(packet.track)), units), "{what}");
            (packet.track, packet.time / MS, if packet.key { KEY } else { 0 }, packet.data.clone())
        };
        compare(&found.iter().map(block).collect::<Vec<_>>(), (pictures, sounds), &what);

        // Nobody wants the others.
        let last = tracks.len() as u64;
        let some = unpacked(&film, time, &[last]).await;
        assert!(some == found.into_iter().filter(|packet| packet.track == last).collect::<Vec<_>>());
    }
}

#[tokio::test]
async fn gives_every_packet_from_the_keyframe_on() {
    let avc = "V_MPEG4/ISO/AVC";
    unpacks(Recipe::default(), &[avc, "A_AAC"], "plain").await;
    let begins = (1 << 33) - 10 * 90_000;
    let several = Recipe { sounds: 2, begins, clip: Some(AC3), ..Recipe::default() };
    unpacks(several, &[avc, "A_AAC", "A_AAC", "A_AC3"], "three sounds, and time begins anew").await;
    let old = Recipe { old: true, group: 12, clip: Some(MP2), sounds: 0, ..Recipe::default() };
    unpacks(old, &["V_MPEG2", "A_MPEG/L2"], "MPEG-2").await;
    let silent = Recipe { sounds: 0, before: 4, ..Recipe::default() };
    unpacks(silent, &[avc], "silent, as on a Blu-ray").await;
    let seldom = Recipe { group: 260, ..Recipe::default() };
    unpacks(seldom, &[avc, "A_AAC"], "few keyframes").await;
    let says: Says = |number| (number % 20 == 5).then_some(STEREO);
    let latm = Recipe { latm: Some(says), late: 27_000, ..Recipe::default() };
    unpacks(latm, &[avc, "A_AAC"], "in LATM, and later than the picture").await;
}

/// Television goes over from stereo to 5.1 where a film begins, and back behind it. The decoder
/// has to hear of that.
#[tokio::test]
async fn packets_say_that_their_sound_has_become_another() {
    const SURROUND: &[u8] = &[0x11, 0xb0];
    const OTHERS: Range<u64> = 405..805;
    let says: Says =
        |number| (number % 20 == 5).then_some(if OTHERS.contains(&number) { SURROUND } else { STEREO });
    for latm in [None, Some(says)] {
        let made = Recipe { latm, others: OTHERS, ..Recipe::default() }.make();
        let film = Remux::open(made.place(), Can::PACKETS).await.unwrap().map(Arc::new).expect("a film");
        let sounds = &made.sounds[0];
        for time in [0.0, 12.0, 20.0] {
            let found = unpacked(&film, time, &[2]).await;
            let first = sounds.len() - found.len();
            assert!(first == 0 || (sounds[first - 1].1 as f64) < time * 1000.0, "{time}: {first}");
            // Behind a jump one in LATM does not say at once what it is.
            let mut said = latm.is_none();
            for (number, packet) in (first as u64..).zip(&found) {
                let (_, time, _, data) = &sounds[number as usize];
                assert!((packet.time / MS - time).abs() <= 1 && packet.data == *data, "{number}");
                said |= number % 20 == 5;
                let other = OTHERS.contains(&number).then_some(SURROUND);
                let setup = packet.setup.as_deref();
                assert!(setup == other || !said && setup.is_none(), "{number}, from {first}: {setup:x?}");
            }
        }

        // Who takes a file was told once what it gets. In LATM the others are left out.
        let film = made.open().await;
        let mut player = player(&film, Role::Player);
        let first = cues(&mut player).await[0].1;
        let found = blocks(&mut player, first).await;
        for (number, block) in (0..).zip(sounds) {
            match (latm, OTHERS.contains(&number)) {
                // This one does not say that it is another.
                (Some(says), true) if says(number).is_none() => {}
                (_, other) => assert_eq!(found.contains(block), latm.is_none() || !other, "{number}"),
            }
        }
    }
}

/// Android's player knows no AC-3 in a Matroska, and most have no decoder for MP2. It gets samples,
/// if it takes those.
#[tokio::test]
async fn decodes_what_the_player_does_not_know() {
    decodes(AC3, "AC-3", 6).await;
    decodes(MP2, "MP2", 2).await;
}

async fn decodes(clip: Clip, name: &str, channels: usize) {
    let made = Recipe { clip: Some(clip), ..Recipe::default() }.make();
    let told = |film: &Remux| film.sounds().map(|(name, comes)| (name.to_owned(), comes)).collect::<Vec<_>>();
    assert_eq!(told(&*made.open().await), [("AAC".into(), true), (name.into(), false)]);

    let film = Remux::open(made.place(), Can { samples: true, ..CAN }).await.unwrap().map(Arc::new).unwrap();
    assert_eq!(told(&film), [("AAC".into(), true), (name.into(), true)]);
    assert!(!film.decodes(0) && film.decodes(1));
    // Milliseconds in a packet.
    let each = clip.2 as i64 / 90;
    let mut player = player(&film, Role::Player);
    let cues = cues(&mut player).await;
    for way in [0, 30, 77, 110] {
        let (moment, pos) = cues[way];
        let from = keyframe(&made.pictures, moment, ts(&film).moments.every);
        let (decoded, others): (Vec<_>, Vec<_>) =
            blocks(&mut player, pos).await.into_iter().partition(|block| block.0 == 3);
        compare(&others, made.from(from), &format!("beside it, from {moment}"));
        // One behind the other to the end, from the first packet that begins behind the keyframe.
        let first = from.div_euclid(each) * each + if from % each == 0 { 0 } else { each };
        let mut next = first * 48;
        let mut loud = 0.0;
        for (_, time, _, data) in &decoded {
            assert!((time * 48 - next).abs() <= 48, "{moment}: {time}, not {}", next / 48);
            let samples =
                data.as_chunks().0.iter().map(|bytes| f64::from(i16::from_le_bytes(*bytes)) / 32768.0);
            loud += samples.map(|sample| sample * sample).sum::<f64>();
            next += (data.len() / 2 / channels) as i64;
        }
        assert_eq!(next, 30_000 / each * each * 48, "{moment}");
        // Every speaker has a tone, a quarter as loud as can be.
        let loud = (loud / ((next - first * 48) as f64 * channels as f64)).sqrt();
        assert!((0.12..0.18).contains(&loud), "{moment}: {loud}");
    }
}

/// Some devices have a decoder for it.
#[tokio::test]
async fn leaves_mp2_to_who_knows_it() {
    let made = Recipe { clip: Some(MP2), ..Recipe::default() }.make();
    let can = Can { samples: true, decodes: |name| name == "MP2", ..CAN };
    let film = Remux::open(made.place(), can).await.unwrap().map(Arc::new).unwrap();
    assert!(film.sounds().all(|(_, comes)| comes) && !film.decodes(1));
    let mut player = player(&film, Role::Player);
    let first = cues(&mut player).await[0].1;
    let found = blocks(&mut player, first).await.into_iter().filter(|block| block.0 == 3);
    let frames = cut(MP2.1).into_iter().cycle().zip(0..30_000 / 24);
    assert!(found.eq(frames.map(|(frame, at)| (3, at * 24, KEY, frame))));
}

/// Whoever looks for pictures goes through the beginning first.
#[tokio::test]
async fn shows_little_of_the_beginning_to_one_who_looks() {
    let made = Recipe::default().make();
    let film = made.open().await;
    let mut player = player(&film, Role::Lookup);
    let cues = cues(&mut player).await;
    let found = blocks(&mut player, cues[0].1).await;
    let (pictures, sounds) = made.from(0);
    for (track, all) in [(1, &pictures), (2, &sounds[0])] {
        let shown: Vec<_> = found.iter().filter(|block| block.0 == track).collect();
        assert!(shown.iter().zip(all).all(|(shown, block)| *shown == block));
        let until = shown.iter().map(|block| block.1).max().unwrap();
        assert!((900..1200).contains(&until), "{until} of {track}");
    }
    // All other moments are as they are for a player.
    for moment in [1, 41, 119] {
        let from = keyframe(&made.pictures, cues[moment].0, ts(&film).moments.every);
        let found = blocks(&mut player, cues[moment].1).await;
        compare(&found, made.from(from), &format!("a look at {moment}"));
    }
}

/// The pictures over the seek bar are those of any keyframes near by. Nothing
/// else is read for them.
#[tokio::test]
async fn shows_what_is_near_over_the_seek_bar() {
    let recipe = Recipe {
        seconds: 240,
        picture: |number| if number % 1500 < 700 { 200 } else { 2000 },
        ..Recipe::default()
    };
    let made = recipe.make();
    let film = made.open().await;
    let mut player = player(&film, Role::Glimpse);
    let cues = cues(&mut player).await;
    let mut exact = 0;
    for way in [0, 1, 6, 300, 301, 457, 600, 731, 959] {
        let (moment, pos) = cues[way];
        let found = blocks(&mut player, pos).await;
        let [(1, from, KEY, _)] = found[..] else {
            panic!("{} for {moment}", found.len());
        };
        assert!((from - moment).abs() <= 3200, "{from} for {moment}");
        assert!(found[0] == made.from(from).0[0]);
        exact += usize::from(from == keyframe(&made.pictures, moment, ts(&film).moments.every));

        // It stays the same once somebody knows better.
        film.find(moment as f64 / 1000.0, Role::Index).await.unwrap();
        player.reader.ways.clear();
        assert!(blocks(&mut player, pos).await == found);
    }
    assert!(exact < 8, "it looked for what nobody needs");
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

    /// Something in a file is missing, stands there twice, or is not what it was, behind the
    /// `first` bytes.
    fn hit(&mut self, file: &mut Vec<u8>, first: usize) {
        let at = first + self.below((file.len() - first) as u64 - 3000) as usize;
        let len = self.below(3000) as usize;
        match self.below(4) {
            0 => drop(file.drain(at..at + len)),
            1 => file.extend_from_within(at..at + len),
            2 => file[at..at + len].fill(self.below(256) as u8),
            _ => file[at] ^= 0xff,
        }
    }
}

/// Plays from two moments to the end, whatever comes.
async fn play_some(film: &Arc<Remux>, noise: &mut Noise) {
    let mut player = player(film, Role::Player);
    let cues = cues(&mut player).await;
    let tracks = 1..=1 + film.lines.len() as u64;
    for _ in 0..2 {
        let (_, pos) = cues[noise.below(cues.len() as u64) as usize];
        let found = blocks(&mut player, pos).await;
        assert!(found.iter().all(|(track, time, ..)| tracks.contains(track) && *time >= 0));
    }
}

/// The system keeps pages of the file in mind, and throws others away: whatever is read
/// again has to be the same. A decoder that begins in the middle of a sound may give other
/// samples for so many milliseconds, but never more or fewer.
async fn same_in_any_order(film: &Arc<Remux>, warm: i64) {
    const LEN: usize = 1024 * 1024;
    let begins = |way: u64, cluster: u64| film.header.len() as u64 + (way * film.clusters + cluster) * ROOM;
    let mut player = player(film, Role::Player);
    let mut all = Vec::new();
    for (way, cluster) in [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (2, 0), (2, 1)] {
        let begins = begins(way, cluster);
        let mut data = vec![0; LEN];
        assert_eq!(player.reader.read(begins, &mut data).await, Ok(LEN));
        assert!(data[..4] == [0x1f, 0x43, 0xb6, 0x75], "{way} {cluster}");
        // Up to there its decoder may have to find its feet.
        player.pos = begins;
        player.element().await;
        let (_, len) = player.element().await;
        let time = value(&player.bytes(len as usize).await) as i64;
        let mut settled = 0;
        if warm > 0 {
            blocks_until(&mut player, begins, time + warm).await;
            settled = (player.pos - begins) as usize;
        }
        all.push((begins, settled, data));
    }
    let mut noise = Noise(7);
    for turn in 0..40 {
        if turn % 6 == 0 {
            player.reader = film.read(Role::Player).unwrap();
        }
        let (begins, settled, before) = &all[noise.below(all.len() as u64) as usize];
        let at = noise.below(LEN as u64) as usize;
        let len = noise.below((LEN - at).min(200_000) as u64 + 1) as usize;
        let mut data = vec![1; len];
        assert_eq!(player.reader.read(begins + at as u64, &mut data).await, Ok(len));
        let differs = data.iter().zip(&before[at..]).rposition(|(one, other)| one != other);
        assert!(differs.is_none_or(|last| at + last < *settled), "{begins}: {at} {differs:?}, {settled}");
    }
    // What the blocks say of themselves is the same even there.
    let heads = |blocks: Vec<Block>| -> Vec<_> {
        blocks.into_iter().map(|(track, time, flags, data)| (track, time, flags, data.len())).collect()
    };
    player.reader = film.read(Role::Player).unwrap();
    let in_order = heads(blocks_until(&mut player, begins(0, 0), 11_000).await);
    for cluster in [2, 1] {
        // This reader knows where it begins, and made nothing else.
        player.reader = film.read(Role::Player).unwrap();
        player.reader.read(begins(0, cluster), &mut [0; 16]).await.unwrap();
        player.reader.ways[0].made.clear();
        let found = heads(blocks_until(&mut player, begins(0, cluster), 11_000).await);
        assert!(!found.is_empty() && in_order.ends_with(&found), "{cluster}");
    }
}

#[tokio::test]
async fn gives_the_same_bytes_in_any_order() {
    let recipe =
        Recipe { sounds: 2, picture: |number| 3000 + number as usize * 37 % 9000, ..Recipe::default() };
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
    let recipe = Recipe { sounds: 2, seconds: 12, ..Recipe::default() };
    let made = recipe.make();
    let path = made.path();
    let whole = std::fs::read(&path).unwrap();
    let mut opened = 0;
    for seed in 0..60 {
        let mut noise = Noise(seed);
        let mut file = whole.clone();
        for _ in 0..1 + seed % 30 {
            noise.hit(&mut file, 2048);
        }
        if seed % 5 == 0 {
            file.truncate(2048 + noise.below(file.len() as u64 - 2048) as usize);
        }
        std::fs::write(&path, &file).unwrap();
        let Some(film) = Remux::open(made.place(), CAN).await.unwrap().map(Arc::new) else {
            continue;
        };
        opened += 1;
        play_some(&film, &mut noise).await;
    }
    assert!(opened > 40, "{opened}");
}

#[tokio::test]
async fn makes_do_with_a_damaged_film_in_packets() {
    let made = Recipe { sounds: 2, seconds: 12, clip: Some(AC3), ..Recipe::default() }.make();
    let whole = std::fs::read(made.path()).unwrap();
    let mut opened = 0;
    for seed in 0..60 {
        let mut noise = Noise(seed);
        let mut file = whole.clone();
        for _ in 0..1 + seed % 30 {
            noise.hit(&mut file, 2048);
        }
        std::fs::write(made.path(), &file).unwrap();
        let Some(film) = Remux::open(made.place(), Can::PACKETS).await.unwrap().map(Arc::new) else {
            continue;
        };
        opened += 1;
        let found = unpacked(&film, noise.below(12_000) as f64 / 1000.0, &[1, 2, 3, 4]).await;
        assert!(found.iter().all(|packet| packet.time >= 0));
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

    film.find(17.3, Role::Index).await.unwrap();
    let index = film.index();
    assert!(index.knows(17.3) && index.knows(16.1) && !index.knows(20.0));
    assert_eq!(index.point(17.3).time, 16.0);
    // The place is that of the keyframe.
    let file = std::fs::read(made.path()).unwrap();
    let place = index.point(17.3).pos as usize;
    let packet = &file[place..place + 188];
    assert_eq!((packet[0], packet[1] & 0x5f, packet[2]), (0x47, 0x41, 0));
    assert!(packet.windows(4).any(|bytes| bytes == [0, 0, 1, 0xe0]));
    assert!((index.time_at(place as u64) - 16.0).abs() < 0.5);
    // A little before a keyframe it begins with that.
    film.find(19.9, Role::Index).await.unwrap();
    assert_eq!(film.index().point(19.9).time, 18.0);
    let recipe = Recipe { group: 53, ..Recipe::default() };
    let made = recipe.make();
    let film = made.open().await;
    film.find(19.05, Role::Index).await.unwrap();
    assert_eq!(film.index().point(19.05).time, 19.08);
}

/// Television sends the sound of a moment long after its picture.
#[tokio::test]
async fn knows_how_far_the_sound_is_behind() {
    for late in [0, 27_000, 90_000] {
        let recipe = Recipe { late, ..Recipe::default() };
        let made = recipe.make();
        let film = made.open().await;
        let mut player = player(&film, Role::Player);
        let cues = cues(&mut player).await;
        blocks_until(&mut player, cues[0].1, 12_000).await;
        // Where its sound is complete up to a time, in milliseconds.
        let file = std::fs::read(made.path()).unwrap();
        let mut packets = Packets::new(ts(&film).stream.layout, 0);
        packets.feed(&file);
        let mut sound = Vec::new();
        while let Some(packet) = packets.next() {
            if packet.stream == 0x101 && packet.begins {
                sound.push((ts(&film).time_of(Unit::new(&packet).unwrap().time().unwrap()), packet.pos));
            }
        }
        let index = film.index();
        for time in [1.0, 2.5, 4.0, 7.7] {
            let needed = index.stretch(time, 2.0);
            let at = sound.partition_point(|(from, _)| *from as f64 <= (time + 2.0) * 1000.0);
            assert!(needed.end + 6000 > sound[at].1, "{late}: {needed:?} not up to {:?}", sound[at]);
            // And not much more than that.
            let more = needed.end.saturating_sub(sound[at].1);
            assert!(more < 60_000, "{late}: {needed:?} up to {:?}", sound[at]);
        }
    }
}

/// The end of the film is where the seek bar ends: a player is sent there, too.
#[tokio::test]
async fn begins_with_the_last_keyframe_behind_the_end() {
    let film = Recipe::default().make().open().await;
    for time in [30.0, 1e9] {
        let guess = film.index().point(time);
        assert!((24.0..30.0).contains(&guess.time), "{guess:?}");
    }
    film.find(1e9, Role::Index).await.unwrap();
    for time in [29.9, 30.0, 1e9] {
        assert!(film.index().knows(time));
        assert_eq!(film.index().point(time).time, 28.0);
    }
}

/// A film of `seconds` with a sound, about 250 KB a second.
fn usual(seconds: u64) -> Made {
    let recipe = Recipe {
        seconds,
        picture: |number| 6000 + number as usize * 37 % 5000 + if number % 50 == 0 { 40_000 } else { 0 },
        ..Recipe::default()
    };
    recipe.make()
}

/// Only then it is known what the player needs there.
#[tokio::test(flavor = "multi_thread")]
async fn keeps_the_player_until_the_place_is_found() {
    let made = usual(120);
    let line =
        Conditions { delay: Duration::from_millis(50), total: Some(1_500_000), ..Conditions::default() };
    let origin = Origin::start(Files::Folder(made.dir.path().to_owned()), line).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let url = origin.url("/film.ts").parse().unwrap();
    let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
    let id = streams.open(file, None, Config::default()).await.unwrap().id;
    assert!(streams.remux(id, CAN).await);
    streams.go(id, 0.0, 1.0);
    let session = streams.session(id).unwrap();
    session.arrives().await;
    streams.playing(id, Playing { time: 0.0, rate: 1.0, duration: 120.0 });
    // What it needs there comes in half a second.
    streams.go(id, 81.3, 1.0);
    assert!(session.awaits() && session.is_far() && *session.held().borrow());
    timeout(Duration::from_secs(5), session.nears()).await.unwrap();
    assert!(session.awaits() && *session.held().borrow());
    timeout(Duration::from_secs(5), session.arrives()).await.unwrap();
    assert!(!session.awaits() && !*session.held().borrow());
    // The next time all is known and here.
    streams.go(id, 81.1, 1.0);
    assert!(!session.awaits() && !session.is_far() && !*session.held().borrow());
}

#[tokio::test(flavor = "multi_thread")]
async fn goes_over_the_network_to_where_it_is_sent() {
    let made = usual(120);
    let line =
        Conditions { delay: Duration::from_millis(50), total: Some(1_500_000), ..Conditions::default() };
    let origin = Origin::start(Files::Folder(made.dir.path().to_owned()), line).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let url = origin.url("/film.ts").parse().unwrap();
    let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
    let id = streams.open(file, None, Config::default()).await.unwrap().id;
    assert!(streams.remux(id, CAN).await);
    let Some(StreamFile::Remuxed(reader)) = streams.descriptor(id, Role::Player) else {
        panic!("it has no other wrapping");
    };
    let mut player = Player { reader: *reader, pos: 0 };
    let cues = cues(&mut player).await;

    // To where it is sent, and the keyframe it begins with there.
    for (sent, from) in [(81.3, 80_000), (31.0, 30_000), (119.0, 118_000), (120.0, 118_000), (57.9, 56_000)] {
        let (before, begun) = (origin.sent(), Instant::now());
        streams.go(id, sent, 1.0);
        let (_, pos) = cues.iter().rfind(|(time, _)| *time as f64 <= sent * 1000.0).unwrap();
        // It plays up to there.
        let until = (sent * 1000.0) as i64 + 500;
        let found = blocks_until(&mut player, *pos, until).await;
        let (took, len) = (begun.elapsed(), origin.sent() - before);
        let (pictures, sounds) = made.from(from);
        for (track, all) in [(1, &pictures), (2, &sounds[0])] {
            let of: Vec<_> = found.iter().filter(|block| block.0 == track).collect();
            assert!(of.iter().zip(all).all(|(found, block)| *found == block), "to {sent}: {track}");
            let last = of.last().expect("something").1;
            assert!(last > until.min(119_900) - 400, "to {sent}: {track} up to {last}");
        }
        // Two seconds of film take 0.3 s on this line, and looking for them a
        // little more.
        assert!(took < Duration::from_millis(1800), "to {sent}: {took:?}");
        assert!(len < 2_500_000, "to {sent}: {len} bytes");
        assert!(streams.landing(id, sent, 0.0) == sent && streams.progress(id, sent).is_some());
    }
    streams.close(id);
}

/// Films in two languages say nothing of their speakers in their frames. In Matroska it
/// has to be told beforehand.
#[tokio::test]
async fn speakers_are_told_at_the_beginning() {
    let films = Path::new(env!("CARGO_MANIFEST_DIR")).join("../kadro-aac/tests/films");
    let setup = [0x11, 0x80, 0x04, 0xc8, 0x00, 0x00, 0x00, 0x10, 0x00];
    for (name, channels, comes) in [("languages.ts", 2, true), ("sides.ts", 6, false), ("latm.ts", 6, false)]
    {
        let place = Place::File(Arc::new(File::open(films.join(name)).unwrap()));
        let film = Arc::new(Remux::open(place, CAN).await.unwrap().unwrap());
        assert_eq!(film.sounds().collect::<Vec<_>>(), [("AAC", comes)]);
        assert_eq!((film.voices[0].channels, film.voices[0].rate), (channels, 48_000));
        let mut player = player(&film, Role::Player);
        let first = cues(&mut player).await[0].1;
        player.pos = 0;
        let head = player.bytes(first as usize).await;
        let told = [&[0x63, 0xa2, 0x80 | setup.len() as u8][..], &setup].concat();
        assert_eq!(head.windows(told.len()).any(|part| part == told), comes, "{name}: {head:02x?}");
        let frames = blocks(&mut player, first).await.iter().filter(|block| block.0 == 2).count();
        assert!(if comes { (225..=236).contains(&frames) } else { frames == 0 }, "{name}: {frames}");
    }
}

/// Eight speakers take so many bytes that each packet is a unit of its own, and only the
/// first one lists them. The others begin like 5.1.
#[tokio::test]
async fn a_list_of_speakers_is_kept_until_the_sound_is_known() {
    let listed = |data: &[u8]| {
        let mut packet = adts(data);
        // No number for its speakers.
        packet[3] &= 0x3f;
        packet
    };
    let list = b"\xa0\x99\x09\x00\x04\x00\x18\xc8\x0dLavc62.11.100";
    let mut file = [packets(0, &of_programs(&[0x1000])), {
        let streams = of_streams(b"", &[(0x1b, 0x100, b""), (0x0f, 0x101, b"")]);
        packets(0x1000, &streams)
    }]
    .concat();
    for number in 0..50 {
        let slice = [&[0x65, 0x88][..], &filler(number, 900)].concat();
        let picture = marked(&[&[9, 0xf0], &SPS, &PPS, &slice]);
        let sound = match number {
            0 => listed(&[&list[..], &filler(number, 900)].concat()),
            _ => listed(&[&[0x21][..], &filler(number, 900)].concat()),
        };
        file.extend(packets(0x100, &unit(0xe0, 90_000 + number * PICTURE, &picture)));
        file.extend(packets(0x101, &unit(0xc0, 90_000 + number * FRAME, &sound)));
    }
    let dir = tempdir().unwrap();
    let path = dir.path().join("film.ts");
    std::fs::write(&path, file).unwrap();
    let film = Remux::open(Place::File(Arc::new(File::open(path).unwrap())), CAN).await.unwrap().unwrap();
    assert_eq!(film.voices[0].channels, 8);
    let setup = &ts(&film).stream.sounds[0].setup;
    assert_eq!(setup, &[0x11, 0x80, 0x04, 0xc8, 0x48, 0x00, 0x20, 0x00, 0xc6, 0x40, 0x00]);
}

/// Six speakers in a list keep Android's player from opening a film at all: it gets samples.
/// Each speaker has a tone, a tenth as loud as can be.
#[tokio::test]
async fn decodes_what_lists_its_speakers() {
    let films = Path::new(env!("CARGO_MANIFEST_DIR")).join("../kadro-aac/tests/films");
    for name in ["sides.ts", "latm.ts"] {
        let place = Place::File(Arc::new(File::open(films.join(name)).unwrap()));
        let film = Remux::open(place, Can { samples: true, ..CAN }).await.unwrap().map(Arc::new).unwrap();
        assert!(film.decodes(0), "{name}");
        let mut player = player(&film, Role::Player);
        let cues = cues(&mut player).await;
        for (moment, pos) in [cues[0], cues[8]] {
            let found = blocks(&mut player, pos).await;
            let samples: Vec<_> =
                found.iter().filter(|block| block.0 == 2).flat_map(|block| &block.3).collect();
            let samples: Vec<_> =
                samples.as_chunks().0.iter().map(|[low, high]| i16::from_le_bytes([**low, **high])).collect();
            let seconds = samples.len() as f64 / 6.0 / RATE as f64;
            assert!((seconds - (5.0 - moment as f64 / 1000.0)).abs() < 0.1, "{name}, {moment}: {seconds} s");
            // As the players know them: the two in front, the one in the middle, the low one, and the sides.
            for (channel, hz) in [400.0, 500.0, 600.0, 60.0, 1000.0, 1100.0].into_iter().enumerate() {
                let second = samples.iter().skip(channel).step_by(6).skip(4800).take(RATE as usize);
                let turn = std::f64::consts::TAU * hz / RATE as f64;
                let (sin, cos) = second.zip(0..).fold((0.0, 0.0), |(sin, cos), (sample, at)| {
                    let (sample, at) = (f64::from(*sample) / 32768.0, f64::from(at) * turn);
                    (sin + sample * at.sin(), cos + sample * at.cos())
                });
                let loud = sin.hypot(cos) * 2.0 / RATE as f64;
                assert!((0.09..0.11).contains(&loud), "{name}, {moment}: {hz} Hz at {loud}");
            }
        }
    }
}

#[tokio::test]
async fn leaves_other_films_as_they_are() {
    let dir = tempdir().unwrap();
    let file = |name: &str, data: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, data).unwrap();
        Place::File(Arc::new(File::open(path).unwrap()))
    };
    // Something else, nothing, and one without pictures.
    assert!(Remux::open(file("film.mkv", b"\x1a\x45\xdf\xa3 and more"), CAN).await.unwrap().is_none());
    assert!(Remux::open(file("empty.ts", b""), CAN).await.unwrap().is_none());
    let tables =
        [packets(0, &of_programs(&[0x1000])), packets(0x1000, &of_streams(b"", &[(0x0f, 0x101, b"")]))]
            .concat();
    let sound = packets(0x101, &unit(0xc0, 9000, &adts(&[1; 300]).repeat(9)));
    assert!(Remux::open(file("radio.ts", &[tables, sound].concat()), CAN).await.unwrap().is_none());
}
