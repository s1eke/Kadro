//! A film packet by packet, as Windows' player takes it.

use super::*;
use crate::{Steady, index::mkv::blocks::begin, remux::packets::Packet};

/// In the order in which the film lists them.
const ALL: &[u64] = &[UNKNOWN, PICTURES, PLAIN, SAMPLES];
const FLAC: Clip = ("A_FLAC", "5.1.caf", 4096);

impl Recipe {
    /// What a player gets that wants these `tracks` from `time` on, in seconds: all from the
    /// beginning of the cluster that has the keyframe before, but for sounds that are over long
    /// before.
    fn unpacked(&self, made: &Made, time: f64, tracks: &[u64]) -> Vec<Packet> {
        let mut moment = (time * 1000.0) as i64;
        if self.cued == Cued::Never {
            // One of as many as an index would have.
            moment = moment.min(self.seconds * 1000 - 1) / APART as i64 * APART as i64;
        }
        let keys = made.parts.iter().filter(|part| part.track == PICTURES && part.key);
        let keys = keys.filter(|part| part.ticks * self.scale / 1_000_000 <= moment);
        let begins = keys.max_by_key(|part| part.ticks).unwrap().turn / self.cluster;

        let setup = filler(1, 300);
        let units = match self.picture {
            "V_MPEG4/ISO/AVC" => Some(usize::from(setup[4] & 3) + 1),
            "V_MPEGH/ISO/HEVC" => Some(usize::from(setup[21] & 3) + 1),
            _ => None,
        };
        let mut packets = Vec::new();
        for part in made.parts.iter().filter(|part| tracks.contains(&part.track)) {
            if part.turn / self.cluster < begins {
                continue;
            }
            let count = part.packets.len() as i64;
            let lasts = self.lasts(part.track).map(|each| match self.groups {
                // All of a block together, in ticks.
                true => self.ticks(each * count) * self.scale / 100 / count,
                false => each / 100,
            });
            let sound = part.track != PICTURES;
            let time_of = |at: i64| part.ticks * self.scale / 100 + at * lasts.unwrap_or(0);
            for (data, at) in part.packets.iter().zip(0..) {
                if sound && time_of(at + 1) < ((time - 1.0) * 1e7) as i64 {
                    continue;
                }
                let made = |lasts, data| Packet {
                    track: part.track,
                    time: time_of(at),
                    lasts,
                    key: part.key,
                    units: units.filter(|_| !sound),
                    setup: None,
                    data,
                };
                // What stands in front of the film for these comes along with it.
                if part.track == SAMPLES && self.clip == Some(FLAC) && packets.iter().all(is_not(SAMPLES)) {
                    packets.push(made(None, super::setup(FLAC.1)));
                }
                let front = if self.picture == "V_AV1" && part.key && !sound { &setup[4..] } else { &[] };
                packets.push(made(lasts, [front, data].concat()));
            }
        }
        packets
    }
}

fn is_not(track: u64) -> impl Fn(&Packet) -> bool {
    move |packet| packet.track != track
}

async fn open(made: &Made) -> Arc<Remux> {
    Arc::new(Remux::open(made.place(), Can::PACKETS).await.unwrap().expect("a film"))
}

/// Goes to some moments, and takes all there is from there on, of all tracks and of some.
async fn check(recipe: Recipe, what: &str) {
    let made = recipe.make();
    let film = open(&made).await;
    tells_of(&recipe, &made, &film);
    let end = recipe.seconds as f64;
    for time in [0.0, 0.99, 3.39, 4.0, end * 0.7, end] {
        for tracks in [ALL, &[PICTURES, SAMPLES], &[PLAIN]] {
            let found = super::unpacked(&film, time, tracks).await;
            let expected = recipe.unpacked(&made, time, tracks);
            let short = |packet: &Packet| {
                let Packet { track, time, lasts, key, units, setup, data } = packet;
                format!("{track} at {time} for {lasts:?}, {key}, {units:?}, {setup:?}, {} bytes", data.len())
            };
            for (at, (found, expected)) in found.iter().zip(&expected).enumerate() {
                let (is, not) = (short(found), short(expected));
                assert!(found == expected, "{what}, from {time}: {at} is {is}, not {not}");
            }
            assert_eq!(found.len(), expected.len(), "{what}, from {time}");
        }
    }
}

/// Before that a player hears what the film says of itself and of its tracks, and gets something
/// empty of each: otherwise Windows takes a track for one that nobody wants.
fn tells_of(recipe: &Recipe, made: &Made, film: &Remux) {
    let all = std::fs::read(made.path()).unwrap();
    let [info, tracks, cluster] = told(film);
    // It is told how long it is, if it does not say so.
    let length = if recipe.length == Length::Told { Vec::new() } else { recipe.duration() };
    for data in [info.strip_suffix(&length[..]).expect("how long it is"), tracks] {
        assert!(all.windows(data.len()).any(|bytes| bytes == data));
    }
    let blocks: Vec<_> = elements(cluster).collect();
    assert_eq!((blocks[0].0, value(blocks[0].1)), (TIMESTAMP, 0));
    let empty = |(id, block): &(u32, &[u8])| {
        assert_eq!(*id, SIMPLE_BLOCK);
        let (track, ticks, flags, data) = begin(block).unwrap();
        assert_eq!((ticks, flags, data), (0, KEY, &[0][..]));
        track
    };
    let tracks = ALL.iter().filter(|track| **track == PICTURES || recipe.sounds.contains(track));
    assert!(blocks[1..].iter().map(empty).eq(tracks.copied()));
}

#[tokio::test]
async fn gives_every_packet_from_the_keyframe_on() {
    let plain = || Recipe { lasting: true, ..Recipe::default() };
    check(plain(), "plain").await;
    check(Recipe { lasting: false, ..plain() }, "without saying how long they last").await;
    check(Recipe { cued: Cued::Last, ..plain() }, "its index behind the rest").await;
    check(Recipe { groups: true, ..plain() }, "in groups").await;
    check(Recipe { open: true, ..plain() }, "with pictures made of two groups").await;
    check(Recipe { live: true, cluster: 900, ..plain() }, "without lengths").await;
    check(Recipe { scale: 100_000, cluster: 3000, ..plain() }, "in finer ticks").await;
    check(Recipe { group: 7, cluster: 5000, seconds: 6, ..plain() }, "many keyframes in a cluster").await;
    check(Recipe { silent: 5000..7000, ..plain() }, "with a gap").await;
}

#[tokio::test]
async fn gives_them_without_an_index_as_well() {
    let plain = || Recipe { cued: Cued::Never, seconds: 24, lasting: true, ..Recipe::default() };
    check(plain(), "plain").await;
    check(Recipe { groups: true, open: true, ..plain() }, "in groups, made of two").await;
    check(Recipe { group: 7, cluster: 5000, ..plain() }, "many keyframes in a cluster").await;
    check(Recipe { group: 260, cluster: 900, ..plain() }, "few keyframes").await;
    check(Recipe { group: 10_000, ..plain() }, "only one keyframe").await;
    // As browsers record.
    let untold = || Recipe { length: Length::Untold, live: true, lasting: false, ..plain() };
    check(Recipe { cluster: 4000, group: 100, ..untold() }, "a recording").await;
    check(Recipe { length: Length::Zero, scale: 100_000, cluster: 3000, ..untold() }, "of no length").await;
}

#[tokio::test]
async fn takes_blocks_apart() {
    for lacing in [0x02, 0x04, 0x06] {
        let laced = || Recipe { lacing, ..Recipe::default() };
        // All of a block begin at once, as far as anybody can say.
        check(laced(), "laced").await;
        check(Recipe { lasting: true, ..laced() }, "laced, and each lasts so long").await;
        check(Recipe { lasting: true, groups: true, ..laced() }, "laced in groups").await;
        check(Recipe { packed: Packed::Stripped, ..laced() }, "laced and stripped").await;
    }
    let zlib = || Recipe { packed: Packed::Zlib, lasting: true, ..Recipe::default() };
    check(zlib(), "zlib").await;
    check(Recipe { lacing: 0x02, groups: true, ..zlib() }, "zlib, laced").await;
}

/// Some of it stands in front of the film, and has to come before what it is for.
#[tokio::test]
async fn gives_decoders_what_they_have_to_know() {
    for picture in ["V_AV1", "V_MPEGH/ISO/HEVC", "V_VP9"] {
        check(Recipe { picture, ..Recipe::default() }, picture).await;
    }
    check(Recipe { clip: Some(FLAC), ..Recipe::default() }, "FLAC").await;
    check(Recipe { clip: Some(EAC3), ..Recipe::default() }, "E-AC-3").await;
}

/// Nobody gets anything of such a film, so it had better be left to who may know more.
#[tokio::test]
async fn leaves_what_is_packed_in_other_ways() {
    let made = Recipe { packed: Packed::Zlib, ..Recipe::default() }.make();
    let mut film = std::fs::read(made.path()).unwrap();
    let packed = number(0x4254, 0);
    let at = film.windows(packed.len()).position(|bytes| bytes == packed).unwrap();
    // It is that of bzip2.
    film[at + packed.len() - 1] = 1;
    std::fs::write(made.path(), film).unwrap();
    assert!(Remux::open(made.place(), Can::PACKETS).await.unwrap().is_none());
}

/// Those of a film as it lies on a server are the same as from this device.
#[tokio::test(flavor = "multi_thread")]
async fn goes_over_the_network_to_where_it_is_sent() {
    // Without an index the place is looked for: that is a few requests more.
    for (cued, most) in [(Cued::First, 1200), (Cued::Never, 1800)] {
        let made = Recipe { cued, clip: Some(EAC3), seconds: 60, ..Recipe::default() }.make();
        let (streams, id, _origin) = opened(&made, 1_500_000).await;
        // Until it is asked for, nobody gets any of them.
        assert!(streams.about(id).is_none());
        assert_eq!(streams.packets(id, 0.0, Role::Player).await.err(), Some(Error::Closed));
        assert!(streams.unpack(id).await);
        let film = open(&made).await;
        assert_eq!(streams.about(id).as_deref(), film.about());
        for sent in [41.3, 13.0, 59.0] {
            let begun = Instant::now();
            streams.go(id, sent, 1.0);
            let mut packets = streams.packets(id, sent, Role::Player).await.unwrap();
            let mut found = Vec::new();
            while let Some(packet) = packets.next(ALL).await.unwrap() {
                let over = packet.time > ((sent + 0.5) * 1e7) as i64;
                found.push(packet);
                if over {
                    break;
                }
            }
            let took = begun.elapsed();
            assert!(took < Duration::from_millis(most), "to {sent}: {took:?}");
            assert!(super::unpacked(&film, sent, ALL).await.starts_with(&found), "to {sent}");
        }
        let mut packets = streams.packets(id, 20.0, Role::Player).await.unwrap();
        streams.close(id);
        assert_eq!(packets.next(ALL).await.err(), Some(Error::Closed));
        assert!(!streams.unpack(id).await && streams.about(id).is_none());
    }
}

/// Opens a film on a server, on a line that brings so many bytes a second.
async fn opened(made: &Made, total: u64) -> (Streams, u32, Origin) {
    let line = Conditions { delay: Duration::from_millis(50), total: Some(total), ..Conditions::default() };
    let origin = Origin::start(Files::Folder(made.dir.path().to_owned()), line).await;
    let streams = Streams::start(None, 0).await.unwrap();
    let url = origin.url("/film.mkv").parse().unwrap();
    let file = HttpFile::new(Http::new().unwrap(), url, Access::default()).unwrap();
    let id = streams.open(file, None, Config::default()).await.unwrap().id;
    (streams, id, origin)
}

/// A player that has nothing in hand so far.
struct Waits;

impl Steady for Waits {
    fn left(&self) -> Option<f64> {
        None
    }

    fn needs(&self) -> f64 {
        1.4
    }
}

/// First the place is looked for, then it is known roughly, and then it is found: all that is
/// one wait, and everybody can see it.
#[tokio::test(flavor = "multi_thread")]
async fn says_all_the_way_that_the_player_waits() {
    let made = Recipe { cued: Cued::Never, clip: Some(EAC3), seconds: 120, ..Recipe::default() }.make();
    let (streams, id, _origin) = opened(&made, 500_000).await;
    let session = streams.session(id).unwrap();
    session.asks(Arc::new(Waits));
    assert!(streams.unpack(id).await);
    let begun = Instant::now();
    streams.go(id, 81.3, 1.0);
    let held = session.held();
    let says = async {
        while *held.borrow() {
            let waits = streams.progress(id, 81.3).unwrap().waiting;
            // A moment's wait is not worth a word.
            assert!(waits || begun.elapsed() < Duration::from_millis(250), "{:?}", begun.elapsed());
            sleep(Duration::from_millis(5)).await;
        }
        begun.elapsed()
    };
    let (found, waited) = tokio::join!(streams.packets(id, 81.3, Role::Player), says);
    assert!(found.is_ok() && waited > Duration::from_secs(1), "{waited:?}");
    streams.close(id);
}

/// What Windows reads by itself on this device is left to it.
#[tokio::test]
async fn takes_a_film_on_this_device_apart_if_that_has_no_index() {
    let streams = Streams::start(None, 0).await.unwrap();
    for cued in [Cued::First, Cued::Last, Cued::Never] {
        let recipe = Recipe { cued, ..Recipe::default() };
        let made = recipe.make();
        let id = streams.unpack_file(File::open(made.path()).unwrap()).await;
        assert_eq!(id.is_some(), cued == Cued::Never);
        let Some(id) = id else {
            continue;
        };
        let mut packets = streams.packets(id, 7.7, Role::Player).await.unwrap();
        for expected in recipe.unpacked(&made, 7.7, ALL) {
            assert!(packets.next(ALL).await.unwrap() == Some(expected));
        }
        streams.close(id);
        assert!(streams.about(id).is_none());
    }
    // Nor is there anything to be had of what is no film.
    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("a.mkv"), filler(1, 9000)).unwrap();
    assert!(streams.unpack_file(File::open(dir.path().join("a.mkv")).unwrap()).await.is_none());
}

#[tokio::test]
async fn makes_do_with_damaged_films() {
    let recording = Recipe { cued: Cued::Never, live: true, length: Length::Untold, ..Recipe::default() };
    for recipe in [
        Recipe { lacing: 0x06, lasting: true, seconds: 6, ..Recipe::default() },
        Recipe { clip: Some(FLAC), groups: true, seconds: 6, ..Recipe::default() },
        Recipe { packed: Packed::Zlib, seconds: 6, ..Recipe::default() },
        Recipe { seconds: 24, ..recording },
    ] {
        let made = recipe.make();
        let whole = std::fs::read(made.path()).unwrap();
        let mut opened = 0;
        for seed in 0..30 {
            let mut noise = damage(&made, &whole, seed);
            let Some(film) = Remux::open(made.place(), Can::PACKETS).await.unwrap().map(Arc::new) else {
                continue;
            };
            opened += 1;
            for _ in 0..2 {
                let time = noise.below(recipe.seconds as u64 * 1000) as f64 / 1000.0;
                let found = super::unpacked(&film, time, ALL).await;
                assert!(found.iter().all(|packet| ALL.contains(&packet.track)));
            }
        }
        assert!(opened > 15, "{opened}");
    }
}
