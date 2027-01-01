use std::{
    f64::consts::TAU,
    fs,
    path::PathBuf,
    ptr, slice,
    sync::{MutexGuard, mpsc::Receiver},
    time::{Duration, Instant},
};

use kadro_stream::{Error, Role, Streams, remux::packets};
use kadro_viewer::engine;
use tokio::runtime::Runtime;
use windows::Win32::Media::MediaFoundation::{
    IMFMediaEngine, IMFSample, IMFSourceReader, MF_MEDIA_ENGINE_EVENT, MF_MEDIA_ENGINE_EVENT_CANPLAY,
    MF_MEDIA_ENGINE_EVENT_ENDED, MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_SEEKED,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_NALU_LENGTH_INFORMATION, MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ANY_STREAM,
    MF_SOURCE_READERF_ENDOFSTREAM, MFAudioFormat_Float, MFCreateMediaType,
    MFCreateSourceReaderFromMediaSource, MFCreateSourceReaderFromURL, MFMediaType_Audio,
    MFSampleExtension_CleanPoint,
};
use windows::core::HSTRING;

use super::*;
use crate::{Stills, choose_sound, decode_at_any_speed, decode_sounds, film, watch};

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::new().unwrap())
}

fn streams() -> &'static Streams {
    static STREAMS: OnceLock<Streams> = OnceLock::new();
    STREAMS.get_or_init(|| runtime().block_on(Streams::start(None, 0)).unwrap())
}

fn path(name: &str) -> PathBuf {
    PathBuf::from(format!("{}/tests/films/{name}", env!("CARGO_MANIFEST_DIR")))
}

/// The address of a film that Kadro takes apart.
fn unpacked(name: &str) -> String {
    give(given_here);
    let film = fs::File::open(path(name)).unwrap();
    let stream = runtime().block_on(streams().unpack_file(film)).unwrap();
    format!("{SCHEME}{stream}/{name}")
}

/// One that Windows reads as a file. So many bytes of that are to be had.
fn whole(name: &str, most: usize) -> String {
    give(given_here);
    format!("{SCHEME}up to {most}/{name}")
}

fn given_here(address: &str, time: f64) -> Option<Given> {
    let (what, name) = address.strip_prefix(SCHEME)?.split_once('/')?;
    Some(match what.strip_prefix("up to ") {
        Some(most) => {
            let film = Kept { bytes: fs::read(path(name)).ok()?, most: most.parse().ok()? };
            Given::Whole(Arc::new(film), name.to_owned())
        }
        None => {
            let film = Taken { stream: what.parse().ok()?, time, way: Mutex::default() };
            Given::Packets(Arc::new(film))
        }
    })
}

struct Taken {
    stream: u32,
    time: f64,
    way: Mutex<Option<packets::Packets>>,
}

impl Packets for Taken {
    fn about(&self) -> Vec<u8> {
        streams().about(self.stream).unwrap()
    }

    fn next(&self, tracks: &[u32]) -> Result<Option<Packet>, Gone> {
        let tracks: Vec<_> = tracks.iter().map(|track| u64::from(*track)).collect();
        let mut way = lock(&self.way);
        let next = runtime().block_on(async {
            if way.is_none() {
                *way = Some(streams().packets(self.stream, self.time, Role::Player).await?);
            }
            way.as_mut().ok_or(Error::Closed)?.next(&tracks).await
        });
        let packets::Packet { track, time, lasts, key, units, setup, data } = match next.map_err(|_| Gone)? {
            Some(packet) => packet,
            None => return Ok(None),
        };
        Ok(Some(Packet { track: track as u32, time, lasts, key, units, setup, data }))
    }

    fn stop(&self) {}
}

struct Kept {
    bytes: Vec<u8>,
    most: usize,
}

impl File for Kept {
    fn size(&self) -> Option<u64> {
        Some(self.bytes.len() as u64)
    }

    fn read(&self, pos: u64, into: &mut [u8]) -> Option<usize> {
        let rest = &self.bytes[self.bytes.len().min(pos as usize)..];
        let len = rest.len().min(into.len());
        into[..len].copy_from_slice(&rest[..len]);
        (pos as usize + len <= self.most).then_some(len)
    }

    fn stop(&self) {}
}

// --- What comes out of it ------------------------------------------------------

fn reader(address: &str) -> IMFSourceReader {
    let source = source(address, Reads::Ahead).unwrap().unwrap();
    unsafe { MFCreateSourceReaderFromMediaSource(&source, None).unwrap() }
}

fn bytes(sample: &IMFSample) -> Vec<u8> {
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer().unwrap();
        let (mut data, mut len) = (ptr::null_mut(), 0);
        buffer.Lock(&mut data, None, Some(&mut len)).unwrap();
        let bytes = slice::from_raw_parts(data, len as usize).to_vec();
        buffer.Unlock().unwrap();
        bytes
    }
}

/// The next sample, the number of its stream, and when it is. None at the end of that.
fn read(reader: &IMFSourceReader, stream: u32) -> (u32, i64, Option<IMFSample>, bool) {
    let (mut number, mut flags, mut time, mut sample) = (0, 0, 0, None);
    let (at, what) = (Some(&raw mut number), Some(&raw mut flags));
    unsafe { reader.ReadSample(stream, 0, at, what, Some(&mut time), Some(&mut sample)).unwrap() };
    (number, time, sample, flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0)
}

/// How many channels the sound has that is read, and how many values a second.
fn form(reader: &IMFSourceReader, stream: u32) -> (usize, f64) {
    unsafe {
        let form = reader.GetCurrentMediaType(stream).unwrap();
        let channels = form.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap();
        (channels as usize, form.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap().into())
    }
}

/// What a source has of a film: when, how long, whether one can begin with it, how long its
/// units are, and the bytes.
type Told = (i64, i64, bool, Vec<u8>, Vec<u8>);

/// By track.
fn samples(reader: &IMFSourceReader) -> Vec<Vec<Told>> {
    let mut all = Vec::new();
    unsafe { reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, true).unwrap() };
    while unsafe { reader.GetNativeMediaType(all.len() as u32, 0) }.is_ok() {
        all.push(Vec::new());
    }
    let mut open = all.len();
    while open > 0 {
        let (stream, time, sample, over) = read(reader, MF_SOURCE_READER_ANY_STREAM.0 as u32);
        open -= usize::from(over);
        let Some(sample) = sample else { continue };
        let told = unsafe {
            let mut units = vec![0; sample.GetBlobSize(&MF_NALU_LENGTH_INFORMATION).unwrap_or(0) as usize];
            let _ = sample.GetBlob(&MF_NALU_LENGTH_INFORMATION, &mut units, None);
            let key = sample.GetUINT32(&MFSampleExtension_CleanPoint) == Ok(1);
            (time, sample.GetSampleDuration().unwrap_or(0), key, units, bytes(&sample))
        };
        all[stream as usize].push(told);
    }
    all
}

/// Decoders get the same from Kadro as from Windows, whatever the pictures and sounds are.
#[test]
fn gives_what_windows_reads_in_a_matroska() {
    crate::start().unwrap();
    for (name, count) in [("cut.mkv", [60, 48, 85].as_slice()), ("pictures.mkv", &[20, 20, 20, 20])] {
        let address = HSTRING::from(path(name).as_path());
        let theirs = samples(&unsafe { MFCreateSourceReaderFromURL(&address, None) }.unwrap());
        let mut ours = samples(&reader(&unpacked(name)));
        assert_eq!(theirs.iter().map(Vec::len).collect::<Vec<_>>(), count, "{name}");
        // What a decoder of FLAC has to know comes as a packet by itself, which has no time.
        if let Some(first) = ours.get_mut(2).and_then(|sound| sound.first_mut()) {
            first.0 = theirs[2][0].0;
        }
        for (track, (ours, theirs)) in ours.iter().zip(&theirs).enumerate() {
            assert!(ours == theirs, "track {track} of {name}");
        }
    }
}

/// The sound of a film from its beginning to its end: how loud a tone of 400 Hz is in every
/// tenth of a second of its first channel.
fn tones(address: &str, stream: u32) -> Vec<f64> {
    let reader = reader(address);
    unsafe {
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).unwrap();
        reader.SetStreamSelection(stream, true).unwrap();
        let floats = MFCreateMediaType().unwrap();
        floats.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).unwrap();
        floats.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float).unwrap();
        reader.SetCurrentMediaType(stream, None, &floats).unwrap();
    }
    let (mut sound, mut rate) = (Vec::new(), 0.0);
    loop {
        let (_, time, sample, over) = read(&reader, stream);
        if let Some(sample) = sample {
            let channels;
            // Decoders know that for sure once they have something.
            (channels, rate) = form(&reader, stream);
            let (time, there) = (time as f64 / 1e7, sound.len() as f64 / rate);
            if sound.is_empty() {
                sound.resize((time * rate).max(0.0) as usize, 0.0);
            } else {
                // Nobody hears of a gap: it goes on where it was, but for the packet that some
                // decoders need to get going again.
                assert!((there - time).abs() < 0.08, "stream {stream} goes from {there} to {time}");
            }
            let bytes = bytes(&sample);
            let values = bytes.as_chunks().0.iter().map(|value| f64::from(f32::from_le_bytes(*value)));
            sound.extend(values.step_by(channels));
        }
        if over {
            break;
        }
    }
    let loud = |part: &[f64]| {
        let turn = |at: usize| TAU * 400.0 * at as f64 / rate;
        let sum = |wave: fn(f64) -> f64| -> f64 {
            part.iter().enumerate().map(|(at, value)| value * wave(turn(at))).sum()
        };
        2.0 * sum(f64::sin).hypot(sum(f64::cos)) / part.len() as f64
    };
    sound.chunks_exact((rate / 10.0) as usize).map(loud).collect()
}

/// Where the clock of a player goes by a sound that has a gap, it stands still, or leaps.
#[test]
fn a_gap_in_a_sound_is_silent() {
    decode_sounds().unwrap();
    crate::start().unwrap();
    let address = unpacked("gaps.mkv");
    for (stream, name) in
        (1..).zip(["AAC", "Opus", "Vorbis", "MP3", "MP2", "AC-3", "FLAC", "ALAC", "PCM of 8 bits", "PCM"])
    {
        let loud = tones(&address, stream);
        // Some of them begin later than others: their decoders have to get going.
        let silent = |at: &usize| loud[*at] < 0.002;
        let from = (4..loud.len()).find(silent).unwrap_or(loud.len());
        let until = (from..loud.len()).find(|at| !silent(at)).unwrap_or(loud.len());
        assert!((8..12).contains(&from) && (3..=6).contains(&(until - from)), "{name}: {loud:.3?}");
        // It begins and ends somewhere in the tenth before and the one behind.
        let sounds = loud[3..from - 1].iter().chain(&loud[until + 1..19]);
        assert!(sounds.clone().count() > 5, "{name}: {loud:.3?}");
        assert!(sounds.into_iter().all(|loud| (loud - 0.1).abs() < 0.015), "{name}: {loud:.3?}");
    }
}

/// It is stereo at first, then 5.1 from the end of the first second on, and stereo again in the
/// third one. Windows' decoder is silent where it is not what it was.
#[test]
fn a_sound_that_becomes_another_is_heard() {
    decode_sounds().unwrap();
    crate::start().unwrap();
    let loud = tones(&unpacked("turns.ts"), 1);
    // Its encoder had to get going each time.
    let is_new = |at: usize| at % 10 < 2;
    let sounds = (0..29).filter(|at| !is_new(*at)).map(|at| loud[at]);
    assert!(sounds.into_iter().all(|loud| (loud - 0.1).abs() < 0.015), "{loud:.3?}");
}

// --- Playing it ----------------------------------------------------------------

struct Playing {
    engine: IMFMediaEngine,
    heard: Receiver<MF_MEDIA_ENGINE_EVENT>,
    _alone: Option<MutexGuard<'static, ()>>,
}

/// Where there is nothing to hear a film with, every player looks for that for two seconds
/// before it begins, and the others do not do what they are told meanwhile.
static ALONE: Mutex<()> = Mutex::new(());

impl Playing {
    /// Opens a film, and waits until it can be played.
    fn of(address: &str) -> Self {
        engine::begin();
        watch().unwrap();
        decode_sounds().unwrap();
        decode_at_any_speed().unwrap();
        let alone = (!can_be_heard()).then(|| lock(&ALONE));
        let (engine, heard) = engine::player();
        unsafe { engine.SetSource(&BSTR::from(address)).unwrap() };
        let playing = Playing { engine, heard, _alone: alone };
        playing.until(MF_MEDIA_ENGINE_EVENT_CANPLAY);
        playing
    }

    /// Waits for something, and tells the times of the pictures that were shown until then.
    fn until(&self, what: MF_MEDIA_ENGINE_EVENT) -> Vec<f64> {
        let mut shown = Vec::new();
        for _ in 0..4000 {
            for event in self.heard.try_iter() {
                if event == what {
                    return shown;
                }
                assert_ne!(event, MF_MEDIA_ENGINE_EVENT_ERROR, "it does not play");
            }
            shown.extend(engine::turn(&self.engine));
        }
        panic!("{} never came", what.0);
    }

    fn time(&self) -> f64 {
        unsafe { self.engine.GetCurrentTime() }
    }

    /// Lets it play until it is so far.
    fn plays_to(&self, time: f64) {
        for _ in 0..4000 {
            engine::turn(&self.engine);
            if self.time() >= time {
                return;
            }
        }
        panic!("it stands at {}", self.time());
    }

    /// By how much its clock goes on in a while.
    fn goes_on_for(&self, wait: Duration) -> f64 {
        let before = self.time();
        self.shows_for(wait);
        self.time() - before
    }

    /// The times of the pictures that it shows in a while.
    fn shows_for(&self, wait: Duration) -> Vec<f64> {
        let (mut shown, end) = (Vec::new(), Instant::now() + wait);
        while Instant::now() < end {
            shown.extend(engine::turn(&self.engine));
        }
        // Without a graphics card it takes each one for new every time it is asked.
        shown.dedup();
        shown
    }

    fn goes_to(&self, time: f64) {
        unsafe { self.engine.SetCurrentTime(time).unwrap() };
    }

    fn plays(&self) {
        unsafe { self.engine.Play().unwrap() };
    }

    /// Until everything stands still.
    fn pauses(&self) {
        unsafe { self.engine.Pause().unwrap() };
        self.goes_on_for(Duration::from_millis(200));
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        let _ = unsafe { self.engine.Shutdown() };
    }
}

/// Windows itself goes nowhere in it.
#[test]
fn a_recording_that_was_cut_short_plays_from_everywhere() {
    let address = unpacked("cut.mkv");
    let playing = Playing::of(&address);
    assert!((unsafe { playing.engine.GetDuration() } - 6.0).abs() < 0.2);
    let told = film(&address).unwrap();
    let picture = told.picture.unwrap();
    assert_eq!((picture.codec.as_str(), picture.width, picture.height), ("H.264", 96, 54));
    let sounds: Vec<_> =
        told.sounds.iter().map(|one| (one.codec.as_str(), one.language.as_deref())).collect();
    assert_eq!(sounds, [("AAC", Some("en")), ("FLAC", None)]);
    playing.plays();
    playing.plays_to(0.3);
    playing.goes_to(4.55);
    playing.until(MF_MEDIA_ENGINE_EVENT_SEEKED);
    playing.plays_to(4.6);
    assert!(choose_sound(&address, 1));
    playing.pauses();
    playing.goes_to(2.05);
    let mut shown = playing.until(MF_MEDIA_ENGINE_EVENT_SEEKED);
    playing.plays();
    shown.extend(playing.until(MF_MEDIA_ENGINE_EVENT_ENDED));
    // What was there before the jump may still come once.
    let shown: Vec<_> = shown.into_iter().skip_while(|&time| time > 4.5).collect();
    // The picture of the moment itself comes first, not that of the keyframe before.
    assert!((shown[0] - 2.05).abs() < 0.11, "{shown:?}");
    assert!(shown.is_sorted() && shown.len() > 20, "{shown:?}");
}

/// Its player gets a sound that is not in the film. Nobody is told of that one, and the clock
/// waits. Where there is nothing to hear it with, the player is paused as well, as in Kadro.
#[test]
fn a_film_without_a_sound_waits_when_it_is_told_to() {
    let address = unpacked("mute.mkv");
    let playing = Playing::of(&address);
    let waits = |wait: Option<Wait>| {
        hold(&address, wait);
        match wait {
            _ if can_be_heard() => {}
            Some(_) => unsafe { playing.engine.Pause().unwrap() },
            None => playing.plays(),
        }
    };
    assert!(film(&address).unwrap().sounds.is_empty());
    playing.plays();
    playing.plays_to(0.5);
    let (left, needs) = (left(&address).unwrap(), needs(&address).unwrap());
    assert!(left > 0.0 && left < 6.0 && needs > 0.0, "{left} s left, {needs} needed");

    waits(Some(Wait::Here));
    playing.goes_on_for(Duration::from_millis(100));
    let went = playing.goes_on_for(Duration::from_millis(400));
    assert!(went < 0.02, "it went on for {went} s");
    waits(None);
    playing.plays_to(1.0);

    waits(Some(Wait::There));
    playing.goes_to(4.0);
    playing.goes_on_for(Duration::from_millis(500));
    assert!((playing.time() - 4.0).abs() < 0.02, "it is at {}", playing.time());
    waits(None);
    playing.until(MF_MEDIA_ENGINE_EVENT_SEEKED);
    playing.plays_to(4.3);
    playing.until(MF_MEDIA_ENGINE_EVENT_ENDED);
}

/// Windows' decoder says that it does no more than 3×. By itself a player shows only the keyframes
/// of the first film beyond that, one in five seconds. The second one, which comes from Kadro, goes
/// on at 3×.
#[test]
fn every_picture_is_shown_at_any_speed() {
    let file = format!("file:///{}", path("long.mp4").display()).replace('\\', "/");
    // With so many pictures in a second of the film.
    for (address, rate, speeds) in [(file, 10.0, [4.0, 1.0].as_slice()), (unpacked("mute.mkv"), 25.0, &[4.0])]
    {
        let playing = Playing::of(&address);
        playing.plays();
        for &speed in speeds {
            unsafe { playing.engine.SetPlaybackRate(speed).unwrap() };
            // It takes a moment until that is so.
            playing.goes_on_for(Duration::from_millis(400));
            let (before, began) = (playing.time(), Instant::now());
            let shown = playing.shows_for(Duration::from_secs(1));
            let went = playing.time() - before;
            let goes = went / began.elapsed().as_secs_f64();
            assert!((goes / speed - 1.0).abs() < 0.1, "{address} goes at {goes}× in place of {speed}×");
            assert!(shown.len() as f64 > went * rate / 2.0, "at {speed}× {address} shows {shown:?}");
        }
    }
}

#[test]
fn windows_reads_other_films_as_files() {
    let playing = Playing::of(&whole("usual.mp4", usize::MAX));
    playing.plays();
    playing.until(MF_MEDIA_ENGINE_EVENT_ENDED);
    playing.goes_to(0.5);
    playing.until(MF_MEDIA_ENGINE_EVENT_SEEKED);
    playing.plays();
    playing.until(MF_MEDIA_ENGINE_EVENT_ENDED);
}

/// Its player has all of it by then, and forgets that over the pause.
#[test]
fn a_film_that_was_paused_right_before_its_end_ends() {
    for (address, late) in [(unpacked("cut.mkv"), 5.5), (whole("usual.mp4", usize::MAX), 0.5)] {
        let playing = Playing::of(&address);
        playing.goes_to(late);
        playing.until(MF_MEDIA_ENGINE_EVENT_SEEKED);
        playing.plays();
        playing.plays_to(late + 0.1);
        playing.pauses();
        playing.plays();
        playing.until(MF_MEDIA_ENGINE_EVENT_ENDED);
    }
}

#[test]
fn a_film_that_is_lost_on_the_way_fails() {
    engine::begin();
    watch().unwrap();
    for address in [whole("usual.mp4", 1000), format!("{SCHEME}up to 9/gone.mp4")] {
        let (engine, heard) = engine::player();
        unsafe { engine.SetSource(&BSTR::from(&address)).unwrap() };
        let mut told = heard.iter().take_while(|event| *event != MF_MEDIA_ENGINE_EVENT_CANPLAY);
        assert!(told.any(|event| event == MF_MEDIA_ENGINE_EVENT_ERROR), "{address} plays");
        unsafe { engine.Shutdown().unwrap() };
    }
}

#[test]
fn pictures_are_taken_out_of_films_it_gives() {
    decode_at_any_speed().unwrap();
    for address in [unpacked("cut.mkv"), whole("usual.mp4", usize::MAX)] {
        let stills = Stills::open(&address, None).unwrap();
        for exact in [false, true] {
            assert!(stills.at(0.75, exact).unwrap().starts_with(&[0xff, 0xd8]));
        }
        assert!(!stills.telling(<[u8]>::is_empty).unwrap().is_empty());
    }
    let recording = Stills::open(&unpacked("cut.mkv"), None).unwrap();
    let at = |time, exact| recording.at(time, exact).unwrap();
    // That of the keyframe before, or the very one.
    assert_eq!(at(4.55, false), at(4.032, true));
    assert_ne!(at(4.55, true), at(4.55, false));
}
