//! Decodes the sounds in `tests/sounds`, where every speaker has a tone of its own:
//! `make.sh` beside them made them.

use std::{
    env,
    f64::consts::TAU,
    fs, panic,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

use kadro_aac::latm;
use kadro_sound::{Counter, Decoder, Format, Pcm, SECOND, Sound};

/// The bits of the speakers, their names in the files, and their tones.
const SPEAKERS: [(&str, u32, f64); 11] = [
    ("FL", 1, 400.0),
    ("FR", 1 << 1, 500.0),
    ("FC", 1 << 2, 600.0),
    ("LFE", 1 << 3, 60.0),
    ("BL", 1 << 4, 700.0),
    ("BR", 1 << 5, 800.0),
    ("FLC", 1 << 6, 1200.0),
    ("FRC", 1 << 7, 1300.0),
    ("BC", 1 << 8, 900.0),
    ("SL", 1 << 9, 1000.0),
    ("SR", 1 << 10, 1100.0),
];

/// How loud every tone is, but for DTS' low one: FFmpeg codes that quieter, and
/// decodes it just as we do.
const LOUD: f64 = 0.25;
const LOW_IN_DTS: f64 = 0.1026;

struct Film {
    name: &'static str,
    format: Format,
    speakers: u32,
    rate: u32,
    packets: Vec<Vec<u8>>,
    /// When each packet begins, and when the last one ends.
    times: Vec<i64>,
}

impl Film {
    fn time(&self, packet: usize) -> i64 {
        self.times[packet]
    }

    /// From where to where it has all its tones as loud as they are.
    fn settled(&self) -> std::ops::Range<usize> {
        // These begin with some silence.
        let from = if matches!(self.format, Format::Aac { .. } | Format::Mp2) { 50 } else { 10 };
        let thousandth = self.rate as usize / 1000;
        from * thousandth..(from + 35) * thousandth
    }

    /// Whether its frames are told by what they begin with, so that a packet need not
    /// begin with one.
    fn marked(&self) -> bool {
        matches!(self.format, Format::Ac3 | Format::Dts | Format::TrueHd | Format::Aac { heads: true, .. })
    }

    fn decoder(&self) -> Decoder {
        Decoder::new(self.format.clone()).unwrap()
    }

    /// All its sounds from one of its packets on.
    fn sounds(&self, from: usize) -> Vec<Sound> {
        let mut decoder = self.decoder();
        let later = self.packets.iter().enumerate().skip(from);
        later.flat_map(|(at, packet)| decoder.decode(packet, Some(self.time(at)))).collect()
    }
}

/// `FL+FR+LFE` as bits.
fn bits(speakers: &str) -> u32 {
    speakers.split('+').map(|name| SPEAKERS.iter().find(|one| one.0 == name).unwrap().1).sum()
}

/// One of the files. Every packet has so many samples in each channel.
fn film(name: &'static str, speakers: &str, rate: u32, samples: i64) -> Film {
    let bytes = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sounds").join(name)).unwrap();
    let (format, packets) = match name.rsplit_once('.').unwrap().1 {
        "ac3" | "eac3" => (Format::Ac3, alike(&bytes, &[0x0b, 0x77])),
        "dts" => (Format::Dts, alike(&bytes, &[0x7f, 0xfe, 0x80, 0x01])),
        "thd" => (Format::TrueHd, units(&bytes)),
        // The setup for this rate, with no number for the speakers, or that for eight.
        "aac" => {
            let heads = name != "7.1.aac";
            let setup = vec![0x11, if heads { 0x80 } else { 0xb8 }];
            (Format::Aac { setup, heads }, adts(&bytes, heads))
        }
        "latm" => (Format::Aac { setup: Vec::new(), heads: true }, loas(&bytes)),
        "flac" => {
            let first = bytes.windows(2).position(|mark| mark == [0xff, 0xf8]).unwrap();
            (Format::Flac { rate }, alike(&bytes[first..], &[0xff, 0xf8]))
        }
        "ogg" => {
            let mut packets = ogg(&bytes);
            let mut heads = packets.drain(..3);
            let (head, _, setup) = (heads.next().unwrap(), heads.next(), heads.next().unwrap());
            drop(heads);
            (Format::Vorbis { head, setup }, packets)
        }
        "caf" => (Format::Alac(part(&bytes, b"kuki").to_vec()), caf(&bytes)),
        "mp2" => (Format::Mp2, alike(&bytes, &bytes[..2])),
        _ => {
            let mut packets = ogg(&bytes);
            let head = packets.remove(0);
            // What the file is called.
            packets.remove(0);
            (Format::Opus(head), packets)
        }
    };
    let times = (0..=packets.len() as i64).map(|at| at * samples * SECOND / rate as i64).collect();
    let mut film = Film { name, format, speakers: bits(speakers), rate, packets, times };
    let last = film.packets.len();
    match film.format {
        // Its packets are longer and shorter, and the first has no sound of its own.
        Format::Vorbis { .. } => {
            let mut decoder = film.decoder();
            let mut end = 0;
            for (at, packet) in film.packets.iter().enumerate() {
                film.times[at] = end;
                end += decoder.decode(packet, Some(end)).iter().map(Sound::length).sum::<i64>();
            }
            film.times[last] = end;
        }
        // The last one is shorter, and says how many samples it has.
        Format::Alac(_) => {
            let head = u64::from_be_bytes(*film.packets[last - 1].first_chunk().unwrap());
            let count = (last as i64 - 1) * samples + (head >> 9 & 0xffff_ffff) as i64;
            film.times[last] = count * SECOND / rate as i64;
        }
        _ => {}
    }
    film
}

/// The tones as they are.
fn pcm(name: &'static str, speakers: &str, pcm: Pcm) -> Film {
    const SAMPLES: usize = 1000;
    let tones = speakers.split('+').map(|name| SPEAKERS.iter().find(|one| one.0 == name).unwrap().2);
    let tones: Vec<f64> = tones.collect();
    assert_eq!(pcm.channels as usize, tones.len());
    let packet = |at: usize| {
        let samples = (at * SAMPLES..(at + 1) * SAMPLES).flat_map(|sample| {
            tones.iter().flat_map(move |tone| {
                let value = LOUD * (TAU * tone * sample as f64 / pcm.rate as f64).sin();
                let size = pcm.bits as usize / 8;
                let mut bytes = match (pcm.float, size) {
                    (true, _) => (value as f32).to_le_bytes().to_vec(),
                    (false, 1) => vec![(value * 128.0 + 128.0) as u8],
                    _ => ((value * 2_147_483_648.0) as i32).to_le_bytes()[4 - size..].to_vec(),
                };
                if pcm.big {
                    bytes.reverse();
                }
                bytes
            })
        });
        samples.collect()
    };
    let packets: Vec<Vec<u8>> = (0..8).map(packet).collect();
    let times = (0..=packets.len()).map(|at| (at * SAMPLES) as i64 * SECOND / pcm.rate as i64);
    Film {
        name,
        format: Format::Pcm(pcm),
        speakers: bits(speakers),
        rate: pcm.rate,
        times: times.collect(),
        packets,
    }
}

/// AAC as streams have it, with the heads of the packets or without.
fn adts(bytes: &[u8], heads: bool) -> Vec<Vec<u8>> {
    let packets = kadro_aac::packets(bytes);
    packets.map(|(head, packet)| packet[if heads { 0 } else { head.own }..].to_vec()).collect()
}

/// The same in LATM, as television has it.
fn loas(mut bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    while let Some((packet, behind)) = latm::first(bytes) {
        packets.push(packet.to_vec());
        bytes = behind;
    }
    packets
}

/// Frames that all begin with a mark, and are about as long as each other.
fn alike(bytes: &[u8], mark: &[u8]) -> Vec<Vec<u8>> {
    let mut packets: Vec<Vec<u8>> = Vec::new();
    let mut from = 0;
    while from < bytes.len() {
        let least = from + packets.last().map_or(128, |last| last.len() * 3 / 4);
        let next = (least..bytes.len()).find(|&at| bytes[at..].starts_with(mark)).unwrap_or(bytes.len());
        packets.push(bytes[from..next].to_vec());
        from = next;
    }
    packets
}

/// TrueHD, whose parts begin with half of their length.
fn units(mut bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    while let [first, second, ..] = bytes {
        let long = ((*first as usize & 15) << 8 | *second as usize) * 2;
        let (packet, rest) = bytes.split_at(long);
        packets.push(packet.to_vec());
        bytes = rest;
    }
    packets
}

fn ogg(mut bytes: &[u8]) -> Vec<Vec<u8>> {
    let (mut packets, mut open) = (Vec::new(), Vec::new());
    while bytes.starts_with(b"OggS") {
        let lengths = &bytes[27..27 + bytes[26] as usize];
        let mut body = &bytes[27 + lengths.len()..];
        for &length in lengths {
            let (part, rest) = body.split_at(length as usize);
            open.extend_from_slice(part);
            body = rest;
            if length < 255 {
                packets.push(std::mem::take(&mut open));
            }
        }
        bytes = body;
    }
    packets
}

/// A part of a CAF, by its name.
fn part<'a>(bytes: &'a [u8], name: &[u8; 4]) -> &'a [u8] {
    let mut rest = &bytes[8..];
    loop {
        let (head, others) = rest.split_at(12);
        let len = u64::from_be_bytes(*head[4..].first_chunk().unwrap()) as usize;
        let part;
        (part, rest) = others.split_at(len);
        if head.starts_with(name) {
            return part;
        }
    }
}

/// The packets of a CAF, whose sizes are in a part of their own.
fn caf(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut data = &part(bytes, b"data")[4..];
    let (mut packets, mut len) = (Vec::new(), 0);
    for byte in &part(bytes, b"pakt")[24..] {
        len = len << 7 | usize::from(byte & 0x7f);
        if byte >> 7 == 0 {
            let (packet, rest) = data.split_at(len);
            packets.push(packet.to_vec());
            (data, len) = (rest, 0);
        }
    }
    packets
}

fn films() -> Vec<Film> {
    let mut films = Vec::new();
    for name in [
        "FC.ac3",
        "FC+LFE.ac3",
        "FL+FR.ac3",
        "FL+FR+LFE.ac3",
        "FL+FR+FC.ac3",
        "FL+FR+FC+LFE.ac3",
        "FL+FR+BC.ac3",
        "FL+FR+LFE+BC.ac3",
        "FL+FR+FC+BC.ac3",
        "FL+FR+FC+LFE+BC.ac3",
        "FL+FR+SL+SR.ac3",
        "FL+FR+FC+SL+SR.ac3",
        "FL+FR+FC+LFE+SL+SR.ac3",
    ] {
        films.push(film(name, name.strip_suffix(".ac3").unwrap(), 48_000, 1536));
    }
    let surround = "FL+FR+FC+LFE+SL+SR";
    films.extend([
        film("44100.ac3", "FL+FR", 44_100, 1536),
        film("stereo.eac3", "FL+FR", 48_000, 1536),
        film("5.1.eac3", surround, 48_000, 1536),
        film("mono.dts", "FC", 48_000, 512),
        film("stereo.dts", "FL+FR", 48_000, 512),
        film("quad.dts", "FL+FR+SL+SR", 48_000, 512),
        film("5.1.dts", surround, 48_000, 512),
        film("stereo.thd", "FL+FR", 48_000, 40),
        film("5.1.thd", surround, 48_000, 40),
        film("96000.thd", "FL+FR", 96_000, 80),
        film("mono.opus", "FC", 48_000, 960),
        film("stereo.opus", "FL+FR", 48_000, 960),
        film("5.1.opus", "FL+FR+FC+LFE+BL+BR", 48_000, 960),
        film("7.1.opus", "FL+FR+FC+LFE+BL+BR+SL+SR", 48_000, 960),
        film("7.1.aac", "FL+FR+FC+LFE+BL+BR+SL+SR", 48_000, 1024),
        film("sides.aac", surround, 48_000, 1024),
        film("wide.aac", "FL+FR+FC+LFE+BL+BR+SL+SR", 48_000, 1024),
        film("sides.latm", surround, 48_000, 1024),
        film("5.1.ogg", "FL+FR+FC+LFE+BL+BR", 48_000, 0),
        film("7.1.ogg", "FL+FR+FC+LFE+BL+BR+SL+SR", 48_000, 0),
        film("5.1.flac", "FL+FR+FC+LFE+BL+BR", 48_000, 512),
        film("7.1.flac", "FL+FR+FC+LFE+BL+BR+SL+SR", 96_000, 1024),
        film("mono.caf", "FC", 48_000, 4096),
        film("stereo.caf", "FL+FR", 44_100, 4096),
        film("5.1.caf", "FL+FR+FC+LFE+BL+BR", 48_000, 4096),
        film("wide.caf", "FL+FR+FC+LFE+BL+BR+FLC+FRC", 16_000, 4096),
        film("stereo.mp2", "FL+FR", 48_000, 1152),
        film("mono.mp2", "FC", 32_000, 1152),
        film("half.mp2", "FL+FR", 24_000, 1152),
        film("joint.mp2", "FL+FR", 44_100, 1152),
    ]);
    let plain = |channels, bits| Pcm { rate: 48_000, channels, bits, float: false, big: false };
    films.extend([
        pcm("8 bits", "FL+FR", plain(2, 8)),
        pcm("16 bits", "FL+FR+FC+LFE+BL+BR", plain(6, 16)),
        pcm("16 bits, big", "FL+FR+FC+LFE+BL+BR", Pcm { big: true, ..plain(6, 16) }),
        pcm("24 bits", "FL+FR+FC+LFE+BL+BR+SL+SR", Pcm { rate: 96_000, ..plain(8, 24) }),
        pcm("32 bits", "FC", plain(1, 32)),
        pcm("floats", "FL+FR", Pcm { float: true, ..plain(2, 32) }),
    ]);
    films
}

/// How loud a tone is in a channel of a sound.
fn loudness(samples: &[f32], channels: usize, channel: usize, rate: u32, tone: f64) -> f64 {
    let (mut sine, mut cosine, mut weight) = (0.0, 0.0, 0.0);
    let count = samples.len() / channels;
    for at in 0..count {
        // Without edges, which have a bit of every tone.
        let window = 0.5 - 0.5 * (TAU * at as f64 / count as f64).cos();
        let sample = samples[at * channels + channel] as f64 * window;
        let angle = TAU * tone * at as f64 / rate as f64;
        sine += sample * angle.sin();
        cosine += sample * angle.cos();
        weight += window;
    }
    2.0 * sine.hypot(cosine) / weight
}

fn joined(sounds: &[Sound]) -> Vec<f32> {
    sounds.iter().flat_map(|sound| sound.samples.iter().copied()).collect()
}

/// How much two sounds differ at most.
fn apart(one: &[f32], other: &[f32]) -> f32 {
    one.iter().zip(other).map(|(one, other)| (one - other).abs()).fold(0.0, f32::max)
}

#[test]
fn every_speaker_gets_its_tone() {
    for film in films() {
        let sounds = film.sounds(0);
        assert!(sounds.iter().all(|sound| sound.speakers == film.speakers), "{}", film.name);
        assert!(sounds.iter().all(|sound| sound.rate == film.rate), "{}", film.name);
        let channels = film.speakers.count_ones() as usize;
        let settled = film.settled();
        let samples = &joined(&sounds)[settled.start * channels..settled.end * channels];
        let here: Vec<_> = SPEAKERS.iter().filter(|speaker| film.speakers & speaker.1 != 0).collect();
        for (channel, (speaker, _, own)) in here.iter().enumerate() {
            for (_, _, tone) in &here {
                let loud = loudness(samples, channels, channel, film.rate, *tone);
                let wanted = match film.format {
                    _ if tone != own => 0.0,
                    Format::Dts if *speaker == "LFE" => LOW_IN_DTS,
                    _ => LOUD,
                };
                // As little of so low a tone is not all that exact in Vorbis.
                let exact = if matches!(film.format, Format::Vorbis { .. }) && *speaker == "LFE" {
                    0.05
                } else {
                    0.01
                };
                assert!((loud - wanted).abs() < exact, "{}: {speaker} has {tone} Hz at {loud}", film.name);
            }
        }
    }
}

#[test]
fn time_goes_on_without_gaps() {
    for film in films() {
        let sounds = film.sounds(0);
        assert_eq!(sounds[0].time, 0, "{}", film.name);
        for pair in sounds.windows(2) {
            let end = pair[0].time + pair[0].length();
            assert!((pair[1].time - end).abs() <= 1, "{}: {end}, then {}", film.name, pair[1].time);
        }
        let last = sounds.last().unwrap();
        let (length, all) = (last.time + last.length(), film.time(film.packets.len()));
        // Opus begins a bit before the film does.
        let early = if matches!(film.format, Format::Opus(_)) { SECOND / 100 } else { 0 };
        // Every time is rounded.
        let round = film.packets.len() as i64;
        assert!((all - early - round..=all + round).contains(&length), "{}: {length} of {all}", film.name);
    }
}

#[test]
fn containers_may_round_times() {
    for film in films() {
        let exact = film.sounds(0);
        let mut decoder = film.decoder();
        let millisecond = SECOND / 1000;
        let rounded = film.packets.iter().enumerate().flat_map(|(at, packet)| {
            decoder.decode(packet, Some((film.time(at) + millisecond / 2) / millisecond * millisecond))
        });
        assert!(rounded.eq(exact.iter().cloned()), "{}", film.name);
    }
}

#[test]
fn a_gap_stays_one() {
    for film in films() {
        let mut decoder = film.decoder();
        let half = film.packets.len() / 2;
        let gap = SECOND / 5;
        let sounds = film.packets.iter().enumerate().flat_map(|(at, packet)| {
            let time = film.time(at) + if at < half { 0 } else { gap };
            decoder.decode(packet, Some(time))
        });
        let sounds: Vec<Sound> = sounds.collect();
        let gaps: Vec<i64> =
            sounds.windows(2).map(|pair| pair[1].time - pair[0].time - pair[0].length()).collect();
        assert_eq!(gaps.iter().filter(|&&found| found > 1).count(), 1, "{}", film.name);
        assert!(gaps.iter().any(|found| (found - gap).abs() <= 2), "{}: {gaps:?}", film.name);
    }
}

/// Transport streams do not always have a frame in a packet.
#[test]
fn frames_are_put_together_again() {
    for film in films().iter().filter(|film| film.marked()) {
        let whole = joined(&film.sounds(0));
        let bytes = film.packets.concat();
        for size in [100, 333, 1000, 5000] {
            let mut decoder = film.decoder();
            let sounds: Vec<Sound> = bytes
                .chunks(size)
                .enumerate()
                .flat_map(|(at, part)| decoder.decode(part, (at == 0).then_some(0)))
                .collect();
            let cut = joined(&sounds);
            assert_eq!(cut.len(), whole.len(), "{} in parts of {size}", film.name);
            assert_eq!(apart(&cut, &whole), 0.0, "{} in parts of {size}", film.name);
        }
    }
}

#[test]
fn after_a_jump_the_sound_is_the_same() {
    for film in films() {
        let whole = film.sounds(0);
        let from = film.packets.len() / 2;
        let mut decoder = film.decoder();
        // Another place, in the middle of a frame.
        decoder.decode(&film.packets[0], Some(0));
        decoder.decode(&film.packets[1][..film.packets[1].len() / 2], Some(film.time(1)));
        decoder.reset();
        let later = film.packets.iter().enumerate().skip(from);
        let sounds: Vec<Sound> =
            later.flat_map(|(at, packet)| decoder.decode(packet, Some(film.time(at)))).collect();
        // What is before the first whole frame, and what only the packets before
        // could tell, is lost.
        let settled = film.time(film.packets.len()) - SECOND / 50;
        let since = |sounds: &[Sound]| -> Vec<f32> {
            let channels = sounds[0].channels();
            let first = &sounds[0];
            let skip = ((settled - first.time) * film.rate as i64 + SECOND / 2) / SECOND;
            joined(sounds)[skip as usize * channels..].to_vec()
        };
        let (one, other) = (since(&whole), since(&sounds));
        assert_eq!(one.len(), other.len(), "{}", film.name);
        // Opus and AC-3 fill in noise that is never the same.
        assert!(apart(&one, &other) < 0.02, "{}: {}", film.name, apart(&one, &other));
    }
}

#[test]
fn a_damaged_frame_is_as_long_as_it_was() {
    for film in films().iter().filter(|film| !matches!(film.format, Format::TrueHd)) {
        let whole = film.sounds(0);
        let mut decoder = film.decoder();
        let sounds = film.packets.iter().enumerate().flat_map(|(at, packet)| {
            let mut packet = packet.clone();
            if at == film.packets.len() / 2 {
                let (from, to) = (packet.len() / 4, packet.len() * 3 / 4);
                packet[from..to].fill(0xff);
            }
            decoder.decode(&packet, Some(film.time(at)))
        });
        let sounds: Vec<Sound> = sounds.collect();
        assert_eq!(joined(&sounds).len(), joined(&whole).len(), "{}", film.name);
    }
}

#[test]
fn nothing_comes_of_nothing() {
    let no_bits = Pcm { rate: 48_000, channels: 2, bits: 0, float: false, big: false };
    for format in [
        Format::Opus(b"OpusHead".to_vec()),
        Format::Vorbis { head: Vec::new(), setup: Vec::new() },
        Format::Alac(vec![0; 24]),
        Format::Pcm(no_bits),
    ] {
        assert!(Decoder::new(format).is_none());
    }
    for film in films() {
        let mut decoder = film.decoder();
        assert!(decoder.decode(&[], Some(0)).is_empty(), "{}", film.name);
        if film.marked() || matches!(film.format, Format::Flac { .. } | Format::Mp2) {
            assert!(decoder.decode(&[0; 4000], Some(0)).is_empty(), "{}", film.name);
        }
        let first = film.packets.iter().take(2).flat_map(|packet| decoder.decode(packet, Some(0)));
        assert!(first.count() > 0, "{}", film.name);
    }
}

/// The standard has two numbers for eight speakers: 7, which everybody uses for what
/// films have, and the later 12, which is meant for it.
#[test]
fn both_numbers_for_eight_speakers_are_known() {
    let mut film = films().into_iter().find(|film| film.name == "7.1.aac").unwrap();
    assert!(matches!(&film.format, Format::Aac { setup, .. } if setup[..2] == [0x11, 0xb8]));
    let sounds = joined(&film.sounds(0));
    film.format = Format::Aac { setup: vec![0x11, 0xe0], heads: false };
    assert!(joined(&film.sounds(0)) == sounds);
}

/// Transport streams have no setup for it. Some players make one up.
#[test]
fn frames_with_heads_need_no_setup() {
    for name in ["sides.aac", "wide.aac"] {
        let mut film = films().into_iter().find(|film| film.name == name).unwrap();
        let sounds = joined(&film.sounds(0));
        film.format = Format::Aac { setup: Vec::new(), heads: true };
        assert!(joined(&film.sounds(0)) == sounds, "{name}");
    }
}

#[test]
fn two_speakers_hear_all_of_it() {
    for film in films() {
        let sounds: Vec<Sound> = film.sounds(0).iter().map(Sound::stereo).collect();
        assert!(sounds.iter().all(|sound| sound.speakers == 3 && sound.rate == film.rate), "{}", film.name);
        let settled = film.settled();
        let samples = &joined(&sounds)[settled.start * 2..settled.end * 2];
        for (name, bit, tone) in SPEAKERS.iter().filter(|speaker| film.speakers & speaker.1 != 0) {
            let half = LOUD * 0.5f64.sqrt();
            let (left, right) = match *name {
                "FL" => (LOUD, 0.0),
                "FR" => (0.0, LOUD),
                "FC" if film.speakers & 3 == 0 => (LOUD, LOUD),
                "FC" => (half, half),
                "LFE" => (0.0, 0.0),
                "BC" => (LOUD / 2.0, LOUD / 2.0),
                "FLC" => (half, 0.0),
                _ if name.ends_with('L') => (half, 0.0),
                _ => (0.0, half),
            };
            for (channel, wanted) in [left, right].into_iter().enumerate() {
                let loud = loudness(samples, 2, channel, film.rate, *tone);
                assert!(
                    (loud - wanted).abs() < 0.01,
                    "{}: {name} ({bit:#x}) in {channel}: {loud}",
                    film.name
                );
            }
        }
    }
}

/// Voices are to stay in front, and what is behind there, whatever a film has.
#[test]
fn others_speakers_take_over() {
    const SURROUND: u32 = 0x3f;
    const ALL: u32 = 0x63f;
    let half = LOUD * 0.5f64.sqrt();
    for (film, wanted, heard) in [
        // The pair at the sides is the one behind, where there is no other.
        ("5.1.eac3", SURROUND, vec![("SL", "BL", LOUD), ("SR", "BR", LOUD)]),
        ("5.1.eac3", ALL, vec![("SL", "SL", LOUD), ("SR", "SR", LOUD)]),
        ("7.1.opus", SURROUND, vec![("BL", "BL", LOUD), ("SL", "BL", half), ("SR", "BR", half)]),
        ("FL+FR+FC+BC.ac3", SURROUND, vec![("BC", "BL", half), ("BC", "BR", half), ("FC", "FC", LOUD)]),
        ("FC.ac3", SURROUND, vec![("FC", "FC", LOUD)]),
        ("stereo.dts", 1 << 2, vec![("FL", "FC", half), ("FR", "FC", half)]),
    ] {
        let film = films().into_iter().find(|one| one.name == film).unwrap();
        let sounds: Vec<Sound> = film.sounds(0).iter().map(|sound| sound.on(wanted)).collect();
        assert!(sounds.iter().all(|sound| sound.speakers == wanted), "{}", film.name);
        let (channels, settled) = (wanted.count_ones() as usize, film.settled());
        let samples = &joined(&sounds)[settled.start * channels..settled.end * channels];
        let there: Vec<_> = SPEAKERS.iter().filter(|speaker| wanted & speaker.1 != 0).collect();
        for (tone_of, _, tone) in SPEAKERS.iter().filter(|speaker| film.speakers & speaker.1 != 0) {
            for (channel, (name, ..)) in there.iter().enumerate() {
                let told = heard.iter().find(|(from, to, _)| from == tone_of && to == name);
                let same = tone_of == name && !heard.iter().any(|(from, ..)| from == tone_of);
                let expected = told.map_or(if same { LOUD } else { 0.0 }, |(.., loud)| *loud);
                let loud = loudness(samples, channels, channel, film.rate, *tone);
                assert!((loud - expected).abs() < 0.01, "{}: {tone_of} in {name}: {loud}", film.name);
            }
        }
    }
}

/// A film in another wrapping has to say where everything is before it is decoded.
#[test]
fn a_packet_tells_how_long_it_is() {
    for film in films() {
        let mut decoder = film.decoder();
        let first = &decoder.decode(&film.packets[0], Some(0));
        let each = first.first().map_or(0, |sound| sound.samples.len() / sound.channels());
        let counter = Counter::new(&film.format, film.rate, each);
        // Those of FLAC and with heads are not asked for.
        let counted = !matches!(film.format, Format::Flac { .. } | Format::Aac { heads: true, .. });
        assert_eq!(counter.is_some(), counted, "{}", film.name);
        let Some(counter) = counter else { continue };
        for (at, packet) in film.packets.iter().enumerate().skip(1) {
            let sounds = decoder.decode(packet, Some(film.time(at)));
            let count: usize = sounds.iter().map(|sound| sound.samples.len() / sound.channels()).sum();
            assert_eq!(counter.count(packet), count, "{}, packet {at}", film.name);
        }
        if film.marked() || film.format == Format::Mp2 {
            let two = film.packets[..2].concat();
            let each = [0, 1].map(|at| counter.count(&film.packets[at]));
            assert_eq!(counter.count(&two), each[0] + each[1], "{}", film.name);
        }
        for damaged in [&[][..], &film.packets[0][..1], &[0; 100], &[0xff; 100]] {
            assert!(counter.count(damaged) <= 20_000, "{}", film.name);
        }
    }
}

/// Films come from anywhere, and their packets may hold anything. With
/// `KADRO_ROUNDS` it tries as often as that says.
#[test]
fn nothing_in_a_packet_does_harm() {
    static PANICS: AtomicUsize = AtomicUsize::new(0);
    let before = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        PANICS.fetch_add(1, Ordering::Relaxed);
        before(info);
    }));
    let rounds = env::var("KADRO_ROUNDS").map_or(30, |rounds| rounds.parse().unwrap());
    let films = films();
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 16) as usize % below.max(1)
    };
    for round in 0..rounds {
        for film in &films {
            let mut packets = film.packets.clone();
            for _ in 0..=random(4) {
                let at = random(packets.len());
                let size = packets[at].len();
                // What a packet begins with says most about the rest.
                let place = if random(2) == 0 { random(size.min(24)) } else { random(size) };
                match random(6) {
                    0 | 1 if size > 0 => packets[at][place] ^= 1 << random(8),
                    2 if size > 0 => {
                        let end = (place + random(64)).min(size);
                        packets[at][place..end].iter_mut().for_each(|byte| *byte = random(256) as u8);
                    }
                    3 => packets[at].truncate(place),
                    4 => packets[at] = (0..random(3000)).map(|_| random(256) as u8).collect(),
                    _ => {
                        let other = random(packets.len());
                        packets.swap(at, other);
                    }
                }
            }
            let mut decoder = film.decoder();
            let counter = Counter::new(&film.format, film.rate, 1024);
            for (at, packet) in packets.iter().enumerate() {
                let began = Instant::now();
                let count = counter.as_ref().map_or(0, |counter| counter.count(packet));
                assert!(count <= packet.len().max(2) * 2880, "{} in round {round}: {count}", film.name);
                let sounds = decoder.decode(packet, Some(film.time(at)));
                assert!(began.elapsed().as_millis() < 2000, "{} in round {round}", film.name);
                let length: i64 = sounds.iter().map(Sound::length).sum();
                assert!(length < SECOND, "{} in round {round}: {length}", film.name);
                for sound in sounds {
                    let whole = sound.samples.len() % sound.channels() == 0;
                    assert!(whole && sound.rate > 0, "{} in round {round}", film.name);
                    let fine = sound.samples.iter().all(|sample| sample.abs() <= 4.0);
                    assert!(fine, "{} in round {round}", film.name);
                }
            }
        }
    }
    assert_eq!(PANICS.load(Ordering::Relaxed), 0);
}
