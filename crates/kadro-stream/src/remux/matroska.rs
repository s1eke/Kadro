//! Writes Matroska (RFC 9559), as much of it as a player needs.

const EBML: u32 = 0x1a45_dfa3;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114d_9b74;
const INFO: u32 = 0x1549_a966;
const DURATION: u32 = 0x4489;
const TRACKS: u32 = 0x1654_ae6b;
const TRACK: u32 = 0xae;
const CUES: u32 = 0x1c53_bb6b;
const CLUSTER: u32 = 0x1f43_b675;
const TIMESTAMP: u32 = 0xe7;
const VOID: u32 = 0xec;
const SIMPLE_BLOCK: u8 = 0xa3;

/// What a block says of itself: that one can begin with it, and that there are several
/// packets in it, in one of three ways.
pub const KEY: u8 = 0x80;
pub const LACED: u8 = 0x06;

/// The head of an element that says its length in eight bytes, for one with an
/// `id` of four.
pub const HEAD: usize = 12;
/// The least that something to be passed over takes.
pub const LEAST: u64 = 9;

fn id_of(id: u32) -> impl Iterator<Item = u8> {
    id.to_be_bytes().into_iter().skip_while(|byte| *byte == 0)
}

/// A length in eight bytes.
fn long(len: u64) -> [u8; 8] {
    (len | 1 << 56).to_be_bytes()
}

/// An element with what is in it.
pub fn element(id: u32, data: &[u8]) -> Vec<u8> {
    let mut made: Vec<u8> = id_of(id).collect();
    match data.len() {
        // All ones would say that nobody knows.
        len @ ..0x7f => made.push(0x80 | len as u8),
        len => made.extend(long(len as u64)),
    }
    made.extend(data);
    made
}

pub fn number(id: u32, number: u64) -> Vec<u8> {
    let bytes = number.to_be_bytes();
    let first = bytes.iter().position(|byte| *byte != 0).unwrap_or(7);
    element(id, &bytes[first..])
}

pub fn float(id: u32, number: f64) -> Vec<u8> {
    element(id, &number.to_be_bytes())
}

pub fn text(id: u32, text: &str) -> Vec<u8> {
    element(id, text.as_bytes())
}

/// The head of an element of `len` bytes in all, which is to be passed over.
pub fn void(len: u64) -> Vec<u8> {
    let mut made = vec![VOID as u8];
    made.extend(long(len - LEAST));
    made
}

/// The beginning of a cluster that takes up `len` bytes in all.
pub fn cluster(len: u64) -> Vec<u8> {
    let mut made: Vec<u8> = id_of(CLUSTER).collect();
    made.extend(long(len - HEAD as u64));
    made
}

/// The time that those in the cluster count from, in milliseconds.
pub fn timestamp(time: u64) -> Vec<u8> {
    element(TIMESTAMP, &time.to_be_bytes())
}

/// Adds a block to a cluster: something to be shown or heard `after` the time
/// of that. `write` writes it.
pub fn block(made: &mut Vec<u8>, track: u8, after: i16, flags: u8, write: impl FnOnce(&mut Vec<u8>)) {
    made.push(SIMPLE_BLOCK);
    let len_at = made.len();
    made.extend([0; 4]);
    made.push(0x80 | track);
    made.extend(after.to_be_bytes());
    made.push(flags);
    write(made);
    let len = (made.len() - len_at - 4) as u32 | 0x1000_0000;
    made[len_at..len_at + 4].copy_from_slice(&len.to_be_bytes());
}

/// Where a player finds the film from a moment on.
pub struct Entry {
    /// In ticks. One is a millisecond, unless the film has its own.
    pub time: u64,
    /// Behind the header.
    pub pos: u64,
}

/// The head of a file.
fn ebml() -> Vec<u8> {
    let parts = [
        number(0x4286, 1),
        number(0x42f7, 1),
        number(0x42f2, 4),
        number(0x42f3, 8),
        text(0x4282, "matroska"),
        number(0x4287, 4),
        number(0x4285, 2),
    ];
    element(EBML, &parts.concat())
}

/// What is said of a film that plays for so many seconds.
fn said(duration: f64) -> Vec<u8> {
    let parts = [
        // A tick is a millisecond.
        number(0x2a_d7b1, 1_000_000),
        self::duration(duration * 1000.0),
        text(0x4d80, "Kadro"),
        text(0x5741, "Kadro"),
    ];
    parts.concat()
}

fn info(duration: f64) -> Vec<u8> {
    element(INFO, &said(duration))
}

/// What a film that plays for so many seconds says before its clusters, if it has these
/// `tracks` and nobody goes anywhere in it.
pub fn about(duration: f64, tracks: &[Vec<u8>]) -> Vec<u8> {
    front(&said(duration), &tracks.concat(), 1, &[])
}

/// A film of one picture, taken from another one: what a block of that holds, and
/// what the `entry` of its track says.
pub fn still(entry: &[u8], block: &[u8]) -> Vec<u8> {
    let picture = element(u32::from(SIMPLE_BLOCK), block);
    let cluster = element(CLUSTER, &[timestamp(0), picture].concat());
    let tracks = element(TRACKS, &element(TRACK, entry));
    [ebml(), element(SEGMENT, &[info(1.0), tracks, cluster].concat())].concat()
}

/// A cluster with nothing in it but one empty packet of each of the `tracks`.
pub fn nothing(tracks: impl Iterator<Item = u64>) -> Vec<u8> {
    let blocks = tracks.map(|number| {
        // The first bit that is set says how many bytes the number takes.
        let len = (64 - number.leading_zeros()).div_ceil(7).clamp(1, 8);
        let number = number | 1 << (7 * len);
        let mut block = number.to_be_bytes()[8 - len as usize..].to_vec();
        block.extend([0, 0, KEY, 0]);
        element(u32::from(SIMPLE_BLOCK), &block)
    });
    element(CLUSTER, &[timestamp(0)].into_iter().chain(blocks).collect::<Vec<_>>().concat())
}

/// A place, which counts from behind the head of the segment. It takes as many bytes
/// wherever it is.
fn place(id: u32, pos: u64) -> Vec<u8> {
    element(id, &pos.to_be_bytes())
}

/// Where a player finds each moment of the track with the number `picture`, when what the
/// places count from is `begins`. Of no moments there is nothing to say.
fn cues(picture: u64, entries: &[Entry], begins: u64) -> Vec<u8> {
    let points = entries.iter().flat_map(|entry| {
        let place = [number(0xf7, picture), place(0xf1, begins + entry.pos)].concat();
        element(0xbb, &[number(0xb3, entry.time), element(0xb7, &place)].concat())
    });
    if entries.is_empty() { Vec::new() } else { element(CUES, &points.collect::<Vec<_>>()) }
}

/// How many ticks a film plays.
pub fn duration(ticks: f64) -> Vec<u8> {
    float(DURATION, ticks)
}

/// What comes before the clusters of a film that are as they were: what it says about itself,
/// what its `tracks` are, and where to find each moment of the one with the number `picture`.
/// Nobody knows how much there is to come.
pub fn front(about: &[u8], tracks: &[u8], picture: u64, entries: &[Entry]) -> Vec<u8> {
    let (about, tracks) = (element(INFO, about), element(TRACKS, tracks));
    let begins = about.len() + tracks.len() + cues(picture, entries, 0).len();
    let mut made = ebml();
    made.extend(id_of(SEGMENT));
    made.extend([1, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
    made.extend([about, tracks, cues(picture, entries, begins as u64)].concat());
    made
}

/// What comes before the clusters, which take up `behind` bytes: how many seconds the
/// film plays, what its `tracks` are, and where to find each moment.
pub fn header(duration: f64, tracks: &[Vec<u8>], entries: &[Entry], behind: u64) -> Vec<u8> {
    let (ebml, info, tracks) = (ebml(), info(duration), element(TRACKS, &tracks.concat()));

    // Android's player looks into the cues only if this is there.
    let parts = |parts: [(u32, usize); 3]| {
        let entries = parts.map(|(id, pos)| {
            element(0x4dbb, &[element(0x53ab, &id.to_be_bytes()), place(0x53ac, pos as u64)].concat())
        });
        element(SEEK_HEAD, &entries.concat())
    };
    let info_at = parts([(INFO, 0), (TRACKS, 0), (CUES, 0)]).len();
    let tracks_at = info_at + info.len();
    let cues_at = tracks_at + tracks.len();
    let parts = parts([(INFO, info_at), (TRACKS, tracks_at), (CUES, cues_at)]);
    let whole = ebml.len() + HEAD + cues_at + cues(1, entries, 0).len() + LEAST as usize;
    let whole = whole.next_multiple_of(4096);
    let begins = (whole - ebml.len() - HEAD) as u64;

    let mut made = ebml;
    made.extend(id_of(SEGMENT));
    made.extend(long(begins + behind));
    made.extend([parts, info, tracks, cues(1, entries, begins)].concat());
    made.extend(void((whole - made.len()) as u64));
    made.resize(whole, 0);
    made
}

/// What a track is.
pub const PICTURE: u64 = 1;
pub const SOUND: u64 = 2;

/// The entry of a track: `setup` is for its decoder, and `more` is what else there is to
/// say.
pub fn track(id: u8, kind: u64, codec: &str, setup: &[u8], more: &[Vec<u8>]) -> Vec<u8> {
    let mut parts = vec![
        number(0xd7, u64::from(id)),
        number(0x73c5, u64::from(id)),
        number(0x83, kind),
        // Never several frames in a block.
        number(0x9c, 0),
        text(0x86, codec),
    ];
    if !setup.is_empty() {
        parts.push(element(0x63a2, setup));
    }
    parts.extend_from_slice(more);
    element(TRACK, &parts.concat())
}

/// The entry of a sound in samples of 16 bits, the lower byte first.
pub fn samples(id: u8, language: Option<&str>, rate: u32, channels: u32) -> Vec<u8> {
    let audio = [float(0xb5, f64::from(rate)), number(0x9f, u64::from(channels)), number(0x6264, 16)];
    let mut more = Vec::new();
    more.extend(language.map(|language| text(0x22_b59c, language)));
    more.push(element(0xe1, &audio.concat()));
    track(id, SOUND, "A_PCM/INT/LIT", &[], &more)
}
