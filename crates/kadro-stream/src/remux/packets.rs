//! A film packet by packet, for a player that takes those instead of a file.
//!
//! Windows reads Matroska by itself. But it goes nowhere in a film without an index, and as
//! long as it has less than five seconds in hand it holds back half of the sounds it has
//! read: on a line that is not much faster than the film the player ran dry with seconds of
//! it here. It takes a file 256 KiB at a time, too, which is long to wait for on such a line.
//! In a transport stream it lands behind the moment it is sent to: the next picture that it can
//! begin with may be seconds away. There are sounds in MP4 that it does not see, or that keep
//! it from opening the film. And it passes over the lists of edits there: the pictures of most
//! films wait for others, and come 60 ms after their sound then. Of a film that was cut without
//! coding it anew, what was cut off is shown.
//!
//! So Kadro takes the film apart by itself. What Windows is asked is only what the tracks are,
//! and all it needs for that is what a Matroska says of itself in front of its first cluster.

use std::{collections::VecDeque, sync::Arc};

use super::{
    Film, Input, MS, Maker, Mark, Piece, Remux, Start,
    mkv::{
        self, packets,
        walk::{Block, Takes, Walk},
    },
    sounds::Line,
};
use crate::{
    Result, Role,
    index::mkv::{
        CODEC_ID, CODEC_PRIVATE, DEFAULT_DURATION, TRACK, TRACK_NUMBER, blocks::Packing, find, number,
    },
};

/// A picture, or a packet of a sound.
#[derive(Clone, PartialEq)]
pub struct Packet {
    /// The number that its track has in the film.
    pub track: u64,
    /// When it is shown or heard, and how long if the film says so, in parts of 100 ns.
    pub time: i64,
    pub lasts: Option<i64>,
    /// Whether one can begin with it.
    pub key: bool,
    /// It consists of units, each of which has its length in front of it, in so many bytes.
    /// Of H.264 and H.265 that is so, and of nothing else. What stands in front of the film
    /// for their decoders is not in it.
    pub units: Option<usize>,
    /// What its decoder has to know, if that is not what is said of its track. Television has
    /// AAC that goes over from stereo to 5.1 and back.
    pub setup: Option<Vec<u8>>,
    pub data: Vec<u8>,
}

/// Sound that ends so much before the moment somebody goes to is left out. The pictures begin
/// at the keyframe before, which may be many seconds off, and a player would decode the sound
/// of all of them for nothing. Decoders want a little of it before they are in step.
const BEFORE: f64 = 1.0;

/// What the packets of a track have in common.
pub(super) struct Track {
    pub number: u64,
    is_sound: bool,
    packing: Packing,
    lasts: Option<i64>,
    units: Option<usize>,
    /// What decoders have to know before a keyframe, in the form that it would have there.
    front: Vec<u8>,
    /// The same for the first packet they get. It is one by itself.
    first: Vec<u8>,
}

impl Track {
    /// That of an entry in the list of tracks, with what is for its decoder.
    pub fn new(entry: &[u8], packing: Packing, setup: &[u8]) -> Self {
        let codec = find(entry, CODEC_ID).unwrap_or_default();
        let told = match codec {
            b"V_MPEG4/ISO/AVC" => setup.get(4),
            b"V_MPEGH/ISO/HEVC" => setup.get(21),
            _ => None,
        };
        let (front, first) = match codec {
            // Keyframes had better not say it again: <https://www.matroska.org/technical/codec_specs.html>.
            b"V_AV1" => (setup.get(4..).unwrap_or_default(), &[][..]),
            b"A_FLAC" => (&[][..], setup),
            _ => Default::default(),
        };
        Track {
            number: find(entry, TRACK_NUMBER).map_or(0, number),
            is_sound: codec.starts_with(b"A_"),
            packing,
            lasts: find(entry, DEFAULT_DURATION).map(|every| (number(every) / 100) as i64),
            units: told.map(|told| usize::from(told & 3) + 1),
            front: front.to_vec(),
            first: first.to_vec(),
        }
    }

    /// That of a whole entry which was made here.
    pub fn told(entry: &[u8]) -> Self {
        let entry = find(entry, TRACK).unwrap_or_default();
        Track::new(entry, Packing::None, find(entry, CODEC_PRIVATE).unwrap_or_default())
    }

    /// Whether nobody knows how to unpack it.
    pub fn is_closed(&self) -> bool {
        self.packing == Packing::Unknown
    }

    fn packet(&self, time: i64, lasts: Option<i64>, key: bool, data: Vec<u8>) -> Packet {
        Packet { track: self.number, time, lasts, key, units: self.units, setup: None, data }
    }
}

/// The way through a film from a moment on.
pub struct Packets {
    film: Arc<Remux>,
    input: Input,
    way: Way,
    taken: Taken,
}

/// Where that way is.
enum Way {
    /// Block by block through a Matroska.
    Mkv(Walk),
    /// All others go the way of those that are given another [wrapping](super). It begins when
    /// it is known which tracks somebody wants.
    Begins(Start),
    Made(Box<Maker>),
}

/// What came on the way.
struct Taken {
    /// Sound that ends before this is left out.
    from: i64,
    /// Those that are here and were not taken yet.
    here: VecDeque<Packet>,
    /// The tracks that some were of.
    begun: Vec<u64>,
    over: bool,
}

impl Packets {
    /// Those of a `film` from the last keyframe before `time` on, in seconds. It waits until
    /// that is found.
    pub(crate) async fn of(film: Arc<Remux>, time: f64, role: Role) -> Result<Self> {
        let input = film.input(role)?;
        let start = film.film.begins(&input.source, time, role).await?;
        let way = match &film.film {
            Film::Mkv(_) => Way::Mkv(Walk::new(Mark::at(start.pos))),
            _ => Way::Begins(start),
        };
        let from = ((time - BEFORE) * 10_000_000.0) as i64;
        let taken = Taken { from, here: VecDeque::new(), begun: Vec::new(), over: false };
        Ok(Packets { film, input, way, taken })
    }

    /// The next one of these tracks, as soon as it is here. `None` at the end of the film.
    pub async fn next(&mut self, tracks: &[u64]) -> Result<Option<Packet>> {
        let Packets { film, input, way, taken } = self;
        if let Way::Begins(start) = way {
            let sounds = film.tracks[1..].iter();
            let line = |track: &Track| if tracks.contains(&track.number) { Line::Plain } else { Line::Left };
            *way = Way::Made(Box::new(Maker::unpacks(&film.film, *start, sounds.map(line).collect())));
        }
        while taken.here.is_empty() && !taken.over {
            let wanted = match way {
                Way::Mkv(walk) => walk.wants(),
                Way::Made(maker) => maker.walk.wants(),
                Way::Begins(_) => unreachable!("it has begun"),
            };
            let data = input.read(wanted).await?;
            match (&mut *way, &film.film) {
                (Way::Mkv(walk), Film::Mkv(mkv)) => {
                    walk.feed(&data, &mut Taking { film: mkv, all: &film.tracks, tracks, taken });
                }
                (Way::Made(maker), other) => {
                    maker.walk.feed(other, &data, &mut maker.cluster);
                    for piece in maker.cluster.packets.iter_mut().flat_map(|packets| packets.drain(..)) {
                        let Piece { track, time, key, setup, data } = piece;
                        let track = &film.tracks[usize::from(track) - 1];
                        if tracks.contains(&track.number) {
                            let packet = track.packet(time * MS, track.lasts, key, data);
                            taken.add(track, Packet { setup, ..packet });
                        }
                    }
                    taken.over = maker.cluster.whole;
                }
                _ => taken.over = true,
            }
        }
        Ok(taken.here.pop_front())
    }
}

impl Taken {
    /// Whether nobody needs a sound that is heard at `time`.
    fn is_early(&self, track: &Track, time: i64, lasts: Option<i64>) -> bool {
        track.is_sound && time + lasts.unwrap_or(0) < self.from
    }

    fn add(&mut self, track: &Track, mut packet: Packet) {
        if self.is_early(track, packet.time, packet.lasts) {
            return;
        }
        if !self.begun.contains(&track.number) {
            self.begun.push(track.number);
            if !track.first.is_empty() {
                self.here.push_back(track.packet(packet.time, None, true, track.first.clone()));
            }
        }
        if packet.key && !track.front.is_empty() {
            packet.data.splice(..0, track.front.iter().copied());
        }
        self.here.push_back(packet);
    }
}

/// Takes the packets out of the blocks of a Matroska.
struct Taking<'a> {
    film: &'a mkv::Film,
    all: &'a [Track],
    /// The numbers of those that somebody wants.
    tracks: &'a [u64],
    taken: &'a mut Taken,
}

impl Takes for Taking<'_> {
    fn has(&self, track: u64) -> bool {
        self.tracks.contains(&track)
    }

    fn take(&mut self, block: Block) {
        let Some(track) = self.all.iter().find(|track| track.number == block.track) else {
            return;
        };
        let packets = packets(block.laced, block.data).unwrap_or_default();
        let lasts = block.lasts.map(|ticks| self.film.time(ticks as i64) / packets.len().max(1) as i64);
        let lasts = lasts.or(track.lasts);
        let mut time = self.film.time(block.ticks);
        for packet in packets {
            if !self.taken.is_early(track, time, lasts)
                && let Some(data) = track.packing.open(packet)
            {
                self.taken.add(track, track.packet(time, lasts, block.key, data));
            }
            time += lasts.unwrap_or(0);
        }
    }

    fn is_full(&self) -> bool {
        false
    }

    fn end(&mut self) {
        self.taken.over = true;
    }
}
