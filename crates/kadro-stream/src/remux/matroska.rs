//! Writes Matroska (RFC 9559), as much of it as a player needs.

use crate::index::ts::{Film, Voice, pictures::Shape, tables::Coding};

const EBML: u32 = 0x1a45_dfa3;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114d_9b74;
const INFO: u32 = 0x1549_a966;
const TRACKS: u32 = 0x1654_ae6b;
const TRACK: u32 = 0xae;
const CUES: u32 = 0x1c53_bb6b;
const CLUSTER: u32 = 0x1f43_b675;
const TIMESTAMP: u32 = 0xe7;
const VOID: u32 = 0xec;
const SIMPLE_BLOCK: u8 = 0xa3;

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
fn element(id: u32, data: &[u8]) -> Vec<u8> {
    let mut made: Vec<u8> = id_of(id).collect();
    match data.len() {
        // All ones would say that nobody knows.
        len @ ..0x7f => made.push(0x80 | len as u8),
        len => made.extend(long(len as u64)),
    }
    made.extend(data);
    made
}

fn number(id: u32, number: u64) -> Vec<u8> {
    let bytes = number.to_be_bytes();
    let first = bytes.iter().position(|byte| *byte != 0).unwrap_or(7);
    element(id, &bytes[first..])
}

fn float(id: u32, number: f64) -> Vec<u8> {
    element(id, &number.to_be_bytes())
}

fn text(id: u32, text: &str) -> Vec<u8> {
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
pub fn block(made: &mut Vec<u8>, track: u8, after: i16, key: bool, write: impl FnOnce(&mut Vec<u8>)) {
    made.push(SIMPLE_BLOCK);
    let len_at = made.len();
    made.extend([0; 4]);
    made.push(0x80 | track);
    made.extend(after.to_be_bytes());
    made.push(if key { 0x80 } else { 0 });
    write(made);
    let len = (made.len() - len_at - 4) as u32 | 0x1000_0000;
    made[len_at..len_at + 4].copy_from_slice(&len.to_be_bytes());
}

/// Whether a player finds the sound of `voice` in Matroska: Android's knows no
/// AC-3 and no DTS there. Nor does it play a film whose AAC lists its speakers, unless
/// there are two of them.
pub fn carries(voice: &Voice) -> bool {
    match voice.coding {
        Coding::Aac if voice.frame.channels == 0 => (1..=2).contains(&voice.channels),
        Coding::Aac => true,
        Coding::Mpeg => voice.frame.sort > 1,
        _ => false,
    }
}

/// Where a player finds the film from a moment on.
pub struct Entry {
    /// In milliseconds.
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
fn info(duration: f64) -> Vec<u8> {
    let parts = [
        // A tick is a millisecond.
        number(0x2a_d7b1, 1_000_000),
        float(0x4489, duration * 1000.0),
        text(0x4d80, "Kadro"),
        text(0x5741, "Kadro"),
    ];
    element(INFO, &parts.concat())
}

/// A film of one picture, taken from another one: what a block of that holds, and
/// what the `entry` of its track says.
pub fn still(entry: &[u8], block: &[u8]) -> Vec<u8> {
    let picture = element(u32::from(SIMPLE_BLOCK), block);
    let cluster = element(CLUSTER, &[timestamp(0), picture].concat());
    let tracks = element(TRACKS, &element(TRACK, entry));
    [ebml(), element(SEGMENT, &[info(1.0), tracks, cluster].concat())].concat()
}

/// What comes before the clusters, which take up `behind` bytes. It says where
/// to find each moment.
pub fn header(film: &Film, voices: &[Voice], entries: &[Entry], behind: u64) -> Vec<u8> {
    let (ebml, info) = (ebml(), info(film.duration));
    let sounds = voices.iter().zip(2..).map(|(voice, number)| sound(voice, number));
    let tracks: Vec<u8> = std::iter::once(picture(film)).chain(sounds).flatten().collect();
    let tracks = element(TRACKS, &tracks);

    // All places count from behind the head of the segment, and each takes as
    // many bytes wherever it is.
    let place = |id: u32, pos: u64| element(id, &pos.to_be_bytes());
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
    let cues = |begins: u64| {
        let points = entries.iter().flat_map(|entry| {
            let place = [number(0xf7, 1), place(0xf1, begins + entry.pos)].concat();
            element(0xbb, &[number(0xb3, entry.time), element(0xb7, &place)].concat())
        });
        element(CUES, &points.collect::<Vec<_>>())
    };
    let whole = (ebml.len() + HEAD + cues_at + cues(0).len() + LEAST as usize).next_multiple_of(4096);
    let begins = (whole - ebml.len() - HEAD) as u64;

    let mut made = ebml;
    made.extend(id_of(SEGMENT));
    made.extend(long(begins + behind));
    made.extend([parts, info, tracks, cues(begins)].concat());
    made.extend(void((whole - made.len()) as u64));
    made.resize(whole, 0);
    made
}

fn track(id: u8, kind: u64, codec: &str, setup: &[u8], more: &[Vec<u8>]) -> Vec<u8> {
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

fn picture(film: &Film) -> Vec<u8> {
    let Shape { width, height, pixel, bits, colour, .. } = film.setup.shape;
    let mut video = vec![number(0xb0, u64::from(width)), number(0xba, u64::from(height))];
    if let Some((wide, high)) = pixel {
        let shown = u64::from(width) * u64::from(wide) / u64::from(high);
        video.extend([number(0x54b0, shown), number(0x54ba, u64::from(height))]);
    }
    if let Some(colour) = colour {
        let parts = [
            number(0x55b1, u64::from(colour.matrix)),
            number(0x55b2, u64::from(bits)),
            number(0x55b9, if colour.full { 2 } else { 1 }),
            number(0x55ba, u64::from(colour.transfer)),
            number(0x55bb, u64::from(colour.primaries)),
        ];
        video.push(element(0x55b0, &parts.concat()));
    }
    let mut more = Vec::new();
    more.extend(film.rate.map(|rate| number(0x23_e383, (1e9 / rate) as u64)));
    more.push(element(0xe0, &video.concat()));
    let codec = match film.coding {
        Coding::H265 => "V_MPEGH/ISO/HEVC",
        _ => "V_MPEG4/ISO/AVC",
    };
    track(1, 1, codec, &film.setup.record, &more)
}

fn sound(voice: &Voice, id: u8) -> Vec<u8> {
    let frame = &voice.frame;
    let audio = [float(0xb5, f64::from(frame.rate)), number(0x9f, u64::from(voice.channels))];
    let mut more = Vec::new();
    more.extend(voice.language.as_deref().map(|language| text(0x22_b59c, language)));
    more.push(number(0x23_e383, frame.lasts().as_nanos() as u64));
    more.push(element(0xe1, &audio.concat()));
    match voice.coding {
        Coding::Aac => track(id, 2, "A_AAC", &voice.setup, &more),
        _ if frame.sort == 3 => track(id, 2, "A_MPEG/L3", &[], &more),
        _ => track(id, 2, "A_MPEG/L2", &[], &more),
    }
}
