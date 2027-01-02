//! Opening videos for playing, and what the player's controls ask while one
//! plays.

use std::{
    fmt::Display,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use kadro_library::title_of;
#[cfg(any(target_os = "linux", windows))]
use kadro_stream::index::tracks;
use kadro_stream::{
    Config, Contents, Drive, HttpFile, Playing, Ready, RemoteFile, Session, index::length_of, parse_address,
};
use nsh_core::prelude::*;
use percent_encoding::percent_decode_str;
use tokio::time::timeout;

#[cfg(target_os = "android")]
use crate::android::{
    facts as android,
    films::{self, Wrapped},
};
#[cfg(windows)]
use crate::films::{self, Wrapped};
use crate::{
    core::{Core, DECODED, Spot, core, spot},
    covers::{self, Cover},
    facts::{Facts, Lacks},
    glimpses::Glimpses,
    inside::Readers,
    library::{Known, changed, known},
    sounds::{self, SoundTrack, Told},
    stills::{self, Shown, Stills},
    system::joined,
    values::{Failure, Media, Place, PlaceKind},
};

/// A wait nobody notices.
const SHORTLY: Duration = Duration::from_millis(100);

/// A video open for playing.
pub struct Open {
    media: i64,
    title: String,
    /// The number of its stream, when Kadro reads it from the network.
    stream: Option<u32>,
    /// What its player reads, when that does not get along with the file here.
    #[cfg(any(target_os = "android", windows))]
    #[cfg_attr(windows, expect(dead_code, reason = "it is there as long as the video is open"))]
    wrapped: Option<Wrapped>,
    /// What `Video` is given: `src`, and `spare`.
    src: Vec<String>,
    /// Where to read pictures from, the best place first. There is none when a
    /// stream cannot be read twice.
    look: Vec<String>,
    /// Those over the seek bar.
    glimpses: Arc<Glimpses>,
    /// Where it was when a picture of that was last remembered.
    left: Mutex<Option<f64>>,
    /// In bytes.
    size: Option<u64>,
    /// What the system said of it, once asked.
    #[cfg(target_os = "android")]
    film: crate::android::facts::OnceFilm,
    #[cfg(target_os = "android")]
    sounds: crate::android::sounds::OnceSounds,
    /// The path of a file here, and what that said of itself, once asked.
    pub file: Option<PathBuf>,
    contents: OnceLock<Option<Contents>>,
    /// The subtitles inside it that were asked for.
    pub readers: Readers,
    /// For pictures as long as it is open: those over the seek bar, and those
    /// that are its subtitles.
    pub folder: Option<PathBuf>,
}

/// A video ready to be played.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Opened {
    /// For `Player`'s other functions.
    pub id: u32,
    /// For `Video`.
    pub src: String,
    /// The same, for a player that could not open `src`.
    #[prop(nullable)]
    pub spare: Option<String>,
    pub media: Media,
    /// It comes from the network.
    pub remote: bool,
    /// Kadro fetches it, ahead of the player. When not, a remote video is up
    /// to the player: a live stream, for one.
    pub cached: bool,
    /// The player can be sent to any place in it. When not, it plays from its
    /// beginning on, and that is all.
    pub jumps: bool,
    /// Pictures can be taken out of it.
    pub stills: bool,
}

/// A stretch of playing time, in seconds.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Stretch {
    pub start: f64,
    pub end: f64,
}

/// How a video from the network is coming in.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Progress {
    /// The playing time that is here.
    pub buffered: Vec<Stretch>,
    /// Bytes a second coming in.
    pub speed: f64,
    /// The playback speed the connection can keep up with, once known.
    #[prop(nullable)]
    pub fastest: Option<f64>,
    /// Playback stands still for want of data.
    pub waiting: bool,
    /// The seconds until it goes on, when that is because the server gives the
    /// video from its beginning only (`Player.comes`).
    #[prop(nullable)]
    pub wait: Option<f64>,
    /// The connection broke and is being mended: the code of why.
    #[prop(nullable)]
    pub trouble: Option<String>,
    /// It is lost for good: the code of why.
    #[prop(nullable)]
    pub failed: Option<String>,
}

/// A picture of a video for lists.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Picture {
    pub path: String,
    /// How long the video plays, in seconds, if it was found out with it.
    #[prop(nullable)]
    pub length: Option<f64>,
    /// How large it is, in pixels. It has the shape of the video.
    #[prop(nullable)]
    pub width: Option<u32>,
    #[prop(nullable)]
    pub height: Option<u32>,
}

impl From<Cover> for Picture {
    fn from(cover: Cover) -> Self {
        let (width, height) = cover.size.unzip();
        Picture { path: cover.path, length: cover.length, width, height }
    }
}

/// Whose player had better pause.
#[derive(Clone, Debug, Default, PartialEq, JsObject)]
pub struct Held {
    /// Videos open for playing, by number.
    pub videos: Vec<u32>,
}

/// Opening videos, and what the player's controls ask while one plays.
#[module]
pub struct Player;

/// The number for the next video opened.
static NEXT: AtomicU32 = AtomicU32::new(1);

pub fn opened(id: u32) -> Option<Arc<Open>> {
    core().ok()?.open.lock().unwrap().get(&id).cloned()
}

pub fn stream_of(id: u32) -> Option<(Arc<Core>, u32)> {
    let core = core().ok()?;
    let stream = core.open.lock().unwrap().get(&id)?.stream?;
    Some((core, stream))
}

/// A video's player plays the sound with this number: how much of the video it
/// takes in at a time depends on that.
fn hears(id: u32, number: u32) {
    if let Some((core, stream)) = stream_of(id) {
        core.streams.hears(stream, number as usize);
    }
}

/// What a video says of itself. One from the network has to be read first:
/// after `patience` it is `None`.
pub async fn contents_of(id: u32, patience: Duration) -> Option<Contents> {
    if let Some((core, stream)) = stream_of(id) {
        let asked = core.runtime.spawn({
            let core = core.clone();
            async move { timeout(patience, core.streams.contents(stream)).await }
        });
        return asked.await.ok()?.ok()?;
    }
    let open = opened(id)?;
    blocking(move || open.contents().cloned()).await.ok()?
}

/// The file of a video from the network, for what it knows of its player.
fn session_of(id: u32) -> Option<Session> {
    let (core, stream) = stream_of(id)?;
    core.streams.session(stream)
}

/// Whether what the player of a video needs to go on is still to come. Android's may answer
/// nobody until then.
#[cfg(target_os = "android")]
pub(crate) fn awaits(id: u32) -> bool {
    session_of(id).is_some_and(|session| session.awaits())
}

/// Waits until that is here.
#[cfg(target_os = "android")]
pub(crate) async fn arrived(id: u32) {
    if let Some(session) = session_of(id) {
        session.arrives().await;
    }
}

/// The sounds of a video, and where each is among those the system tells of.
/// `src` is what its `Video` has. There are none where there is no choice.
async fn sounds_of(id: u32, src: String) -> Vec<(SoundTrack, Option<usize>)> {
    let Some(open) = opened(id) else {
        return Vec::new();
    };
    let contents = contents_of(id, SHORTLY).await.unwrap_or_default();
    if sounds::count(&contents) == 1 {
        // Asking the system takes a moment.
        return Vec::new();
    }
    #[cfg(target_os = "linux")]
    let told: Vec<Told> = {
        let _ = &open;
        let told = run_on_main_thread(move || kadro_gst::sounds(&src)).await;
        let sound = |sound: kadro_gst::Sound| Told {
            codec: sound.codec,
            channels: sound.channels,
            language: sound.language.as_deref().and_then(tracks::language),
            title: sound.title,
            playable: sound.playable,
            on: sound.on,
            ..Told::default()
        };
        told.unwrap_or_default().into_iter().map(sound).collect()
    };
    #[cfg(target_os = "android")]
    let told: Vec<Told> = match open.along() {
        Some(along) => {
            arrived(id).await;
            let on = crate::android::sounds::playing(id, src).await;
            let sounds = sounds::wrapped(&contents, &along, on);
            return if sounds.len() > 1 { sounds } else { Vec::new() };
        }
        None => crate::android::sounds::of(id, open.look.first().cloned(), src, &open.sounds).await,
    };
    #[cfg(windows)]
    let told: Vec<Told> = {
        let _ = &open;
        let told = run_on_main_thread(move || kadro_mf::film(&src)).await;
        let sound = |sound: kadro_mf::Sound| Told {
            codec: sound.codec,
            channels: sound.channels,
            sample_rate: sound.sample_rate,
            language: sound.language.as_deref().and_then(tracks::language),
            title: sound.title,
            playable: sound.playable,
            on: sound.on,
        };
        told.ok().flatten().map(|film| film.sounds.into_iter().map(sound).collect()).unwrap_or_default()
    };
    #[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
    let told: Vec<Told> = {
        let _ = (&open, src);
        Vec::new()
    };
    let sounds = sounds::sounds(&contents, told);
    if sounds.len() > 1 { sounds } else { Vec::new() }
}

#[module]
impl Player {
    /// Opens a video, and remembers it. Close what it gives when it is done
    /// with, also when it came too late to be played. Its player gets it once
    /// `prepare` is done.
    pub async fn open(video: Known) -> Result<Opened, JsError> {
        let core = core()?;
        let place = video.place.clone();
        if place.kind != PlaceKind::File {
            stop_covers(&core);
        }
        let found = find(&core, &place).await?;
        let remote = !matches!(found, Found::Direct(_, true));
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let ready = blocking(move || {
            // What the network calls it goes first. A list may only have it by its
            // address, and the server may know a better name than that.
            let name = match &found {
                Found::Stream(ready) => ready.name.clone(),
                Found::Direct(..) if remote => name_of(&place.path),
                Found::Direct(..) => None,
            };
            let title = name.map(|name| title_of(&name)).or(video.title);
            let media = known(&core, Known { title, ..video })?;
            let mut size = match &found {
                Found::Stream(ready) => ready.size,
                Found::Direct(..) => None,
            };
            #[cfg(target_os = "android")]
            let wrapped = match &found {
                Found::Direct(uri, true) => Wrapped::of(uri, false),
                _ => None,
            };
            #[cfg(windows)]
            let wrapped = match &found {
                Found::Direct(path, true) => Wrapped::of(path),
                _ => None,
            };
            let (src, stream, look, cached, jumps) = match found {
                Found::Direct(uri, local) => {
                    #[cfg(any(target_os = "android", windows))]
                    let better = wrapped.as_ref().map(|film| (film.film.clone(), film.look.clone()));
                    #[cfg(not(any(target_os = "android", windows)))]
                    let better: Option<(String, Option<String>)> = None;
                    let (film, pictures) = better.unzip();
                    let look = pictures.flatten().into_iter().chain(local.then(|| uri.clone()));
                    (film.into_iter().chain([uri.clone()]).collect(), None, look.collect(), false, true)
                }
                Found::Stream(ready) => {
                    let (src, look) = addresses_of(&core, &ready);
                    #[cfg(windows)]
                    if ready.cached {
                        films::attend(&core, ready.id, src[0].clone());
                    }
                    (src, Some(ready.id), look, ready.cached, ready.jumps)
                }
            };
            let src: Vec<String> = src;
            let stills = stills::POSSIBLE && !look.is_empty();
            let file = matches!(media.place, kadro_library::Place::File(_))
                .then(|| PathBuf::from(media.place.path()));
            if let Some(file) = &file {
                size = fs::metadata(file).ok().map(|file| file.len());
            }
            let open = Open {
                media: media.id,
                title: media.title.clone(),
                stream,
                #[cfg(any(target_os = "android", windows))]
                wrapped,
                src: src.clone(),
                look,
                glimpses: Arc::default(),
                left: Mutex::default(),
                size,
                #[cfg(target_os = "android")]
                film: OnceLock::new(),
                #[cfg(target_os = "android")]
                sounds: OnceLock::new(),
                file,
                contents: OnceLock::new(),
                readers: Readers::default(),
                folder: core.pictures.folder(id),
            };
            core.open.lock().unwrap().insert(id, Arc::new(open));
            let mut src = src.into_iter();
            Ok(Opened {
                id,
                src: src.next().unwrap_or_default(),
                spare: src.next(),
                media: media.into(),
                remote,
                cached,
                jumps,
                stills,
            })
        });
        let ready = joined(ready.await)?;
        #[cfg(any(target_os = "android", windows))]
        if let Some(held) = session_of(id).map(|session| session.held()) {
            // Signals are for this thread only. It ends with the stream.
            Owner::detached().run(|| drop(spawn(watch(id, held))));
        }
        Ok(ready)
    }

    /// Waits until a video from the network is what its player needs. Where the
    /// system's own does not get along with the film as it is, that takes the
    /// film's index, which may be the last to come from a server that gives it from
    /// its beginning only: `progress` tells how long that is, and closing the video
    /// ends it. Whether the player can be sent to any place in it: if not, it may be
    /// when the video is opened again once all of it is here.
    pub async fn prepare(id: u32) -> bool {
        #[cfg(target_os = "android")]
        if let Some((core, stream)) = stream_of(id) {
            let wrapping = core.runtime.spawn({
                let core = core.clone();
                async move { films::wrap(&core, stream, false).await }
            });
            let _ = wrapping.await;
        }
        #[cfg(target_os = "linux")]
        if let Some((core, stream)) = stream_of(id) {
            let listing = core.runtime.spawn({
                let core = core.clone();
                async move { core.streams.list(stream).await }
            });
            return listing.await.unwrap_or(true);
        }
        #[cfg(windows)]
        if let Some((core, stream)) = stream_of(id) {
            let unpacking = core.runtime.spawn({
                let core = core.clone();
                async move { core.streams.unpack(stream).await }
            });
            return unpacking.await.unwrap_or(true);
        }
        #[cfg(not(any(target_os = "android", target_os = "linux", windows)))]
        let _ = id;
        true
    }

    /// Tells where the player is and how fast it plays, once it has opened the
    /// video: once a second, and at every change of speed. How much is fetched
    /// ahead follows from it.
    pub fn playing(id: u32, time: f64, rate: f64, duration: f64) {
        if let Some((core, stream)) = stream_of(id) {
            let playing = Playing { time, rate, duration };
            core.streams.playing(stream, playing);
        }
    }

    /// Plays what a `Video` shows of `src` at `rate`, with its pitch kept, on
    /// the systems where `Video`'s own `rate` cannot (`Started.speeds`). It
    /// may come before the `Video`.
    pub fn set_rate(src: String, rate: f64, cx: &mut ModuleCx) {
        #[cfg(target_os = "linux")]
        drop(cx.run_on_main_thread(move || kadro_gst::set_rate(&src, rate)));
        #[cfg(not(target_os = "linux"))]
        let _ = (src, rate, cx);
    }

    /// Lets the graphics card decode, or leaves it to the processor, on the
    /// systems where that is up to Kadro (`Started.hardware`). What plays goes
    /// on with the other.
    pub fn set_hardware(on: bool, cx: &mut ModuleCx) {
        #[cfg(target_os = "linux")]
        drop(cx.run_on_main_thread(move || kadro_gst::set_hardware_decoding(on)));
        #[cfg(not(target_os = "linux"))]
        let _ = (on, cx);
    }

    /// What a video is, and how it is being played. `src` is what its `Video`
    /// has.
    pub async fn facts(id: u32, src: String) -> Option<Facts> {
        let open = opened(id)?;
        let contents = contents_of(id, SHORTLY).await;
        #[cfg(target_os = "linux")]
        let mut told = crate::facts::of(src).await;
        #[cfg(windows)]
        let mut told = {
            let picture = contents.as_ref().and_then(|contents| tracks::picture(&contents.tracks));
            crate::facts::of(src, picture.and_then(|(_, picture)| picture.bits)).await
        };
        #[cfg(target_os = "android")]
        let mut told = {
            let film = android::film(open.look.first().cloned(), &open.film).await;
            let work = android::work(src.clone()).await;
            let mut told = Facts::on_android(film.unwrap_or_default(), work);
            // That is about the first sound: another may be the one that plays, or it is
            // decoded for the player, who takes it for something else.
            if let Some(along) = open.along() {
                let on = crate::android::sounds::playing(id, src).await;
                told.sound = contents.as_ref().and_then(|contents| sounds::heard(contents, &along, on));
            } else if let Some(sound) = crate::android::sounds::heard(id, src, &open.sounds).await {
                told.sound = Some(sound.into());
            }
            told
        };
        #[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
        let mut told = {
            let _ = src;
            Facts::default()
        };
        if let Some(contents) = &contents {
            told.complete(contents);
        }
        told.size = open.size.map(|size| size as f64);
        Some(told)
    }

    /// Whether a video on this device can be read, when its player failed: it may be
    /// gone by now, or not meant for Kadro. `true` for others.
    pub async fn is_there(id: u32) -> bool {
        let Some(open) = opened(id) else {
            return true;
        };
        let there = blocking(move || match &open.file {
            Some(file) => fs::File::open(file).is_ok(),
            #[cfg(target_os = "android")]
            None => open.src.last().is_none_or(|address| films::is_there(address)),
            #[cfg(not(target_os = "android"))]
            None => true,
        });
        there.await.unwrap_or(true)
    }

    /// The formats in a video that this device cannot play, when it has
    /// played for some seconds, or failed. The system's players keep that to
    /// themselves, and play on with the rest. `src` is what its `Video` has.
    pub async fn lacks(id: u32, src: String) -> Lacks {
        #[cfg(target_os = "linux")]
        {
            let _ = id;
            crate::facts::lacks(src).await
        }
        #[cfg(target_os = "android")]
        {
            let work = android::work(src).await;
            // Reading the film is worth it only when something is missing.
            if work.as_ref().is_some_and(|work| crate::facts::plays(work) == (true, true)) {
                return Lacks::default();
            }
            let Some(open) = opened(id) else {
                return Lacks::default();
            };
            let Some(film) = android::film(open.look.first().cloned(), &open.film).await else {
                return Lacks::default();
            };
            let contents = contents_of(id, SHORTLY).await.unwrap_or_default();
            let mut lacks = Lacks::on_android(&film, work.as_ref(), &contents);
            // What is decoded for the player is not missing, whatever the film as it is says.
            if open.along().is_some_and(|along| along.contains(&true)) {
                lacks.sound = None;
            }
            lacks
        }
        #[cfg(windows)]
        match contents_of(id, SHORTLY).await {
            Some(contents) => crate::facts::lacks(src, contents).await,
            None => Lacks::default(),
        }
        #[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
        {
            let _ = (id, src);
            Lacks::default()
        }
    }

    /// The sounds of a video to choose from, once its `Video` has loaded: `src`
    /// is what that has. There are none with only one, and where the choice is
    /// not Kadro's to give (Apple's systems).
    pub async fn sounds(id: u32, src: String) -> Vec<SoundTrack> {
        let sounds = sounds_of(id, src).await;
        let sounds: Vec<_> = sounds.into_iter().map(|(sound, _)| sound).collect();
        if let Some(sound) = sounds.iter().find(|sound| sound.on) {
            hears(id, sound.number);
        }
        sounds
    }

    /// Plays the sound with this number in `sounds`, from where it is. Whether
    /// it does. On Linux it may come before the `Video`.
    pub async fn choose_sound(id: u32, src: String, number: u32) -> bool {
        #[cfg(target_os = "linux")]
        {
            // GStreamer tells of all of them.
            let _ = id;
            let chosen = run_on_main_thread(move || kadro_gst::choose_sound(&src, number as usize));
            chosen.await.is_ok()
        }
        #[cfg(any(target_os = "android", windows))]
        {
            let sounds = sounds_of(id, src.clone()).await;
            let chosen = match sounds.get(number as usize) {
                #[cfg(target_os = "android")]
                Some((SoundTrack { playable: true, .. }, Some(place))) => {
                    crate::android::sounds::choose(src, *place).await
                }
                #[cfg(windows)]
                Some((SoundTrack { playable: true, .. }, Some(place))) => {
                    let place = *place;
                    let chosen = run_on_main_thread(move || kadro_mf::choose_sound(&src, place));
                    chosen.await.unwrap_or(false)
                }
                _ => false,
            };
            if chosen {
                hears(id, number);
            }
            chosen
        }
        #[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
        {
            let _ = (id, src, number);
            false
        }
    }

    /// Stops the decoder of `src` once its `Video` is gone. GTK may hold on
    /// to it for longer.
    pub fn release(src: String, cx: &mut ModuleCx) {
        #[cfg(target_os = "linux")]
        drop(cx.run_on_main_thread(move || kadro_gst::release(&src)));
        #[cfg(not(target_os = "linux"))]
        let _ = (src, cx);
    }

    /// The user holds the seek bar at `time`: what the player needs there is
    /// fetched now. `null` when they let go.
    pub fn aim(id: u32, time: Option<f64>) {
        if let Some((core, stream)) = stream_of(id) {
            core.streams.aim(stream, time);
        }
    }

    /// The seconds until a player that is sent to `time` can go on there, when the
    /// server gives the video from its beginning only: all before that has to
    /// come first. `null` for others.
    pub fn comes(id: u32, time: f64) -> Option<f64> {
        let (core, stream) = stream_of(id)?;
        core.streams.comes(stream, time)
    }

    /// Where to go when the user drags to `time`, if up to `slack` seconds
    /// earlier is as good: to the keyframe there, when all from there on
    /// would take long to come.
    pub fn landing(id: u32, time: f64, slack: f64) -> f64 {
        match stream_of(id) {
            Some((core, stream)) => core.streams.landing(stream, time, slack),
            None => time,
        }
    }

    /// Where a video that was left at `time` goes on: there, or up to twelve
    /// seconds before, where it would take long to begin otherwise.
    pub async fn resume(id: u32, time: f64) -> f64 {
        let Some((core, stream)) = stream_of(id) else {
            return time;
        };
        let asked = core.runtime.spawn({
            let core = core.clone();
            async move { core.streams.resume(stream, time).await }
        });
        asked.await.unwrap_or(time)
    }

    /// The player is about to be sent to `time`, to play at the speed `rate` from
    /// there: what it needs for that comes first, and no more of where it was.
    /// `duration` is that of the video, as far as is known. Whether it is to be
    /// sent there only once the place `nears`.
    pub fn go(id: u32, time: f64, rate: f64, duration: f64) -> bool {
        let Some((core, stream)) = stream_of(id) else {
            return false;
        };
        core.streams.lasts(stream, duration);
        core.streams.go(stream, time, rate);
        // While Android's player waits for what it reads where it was sent, it answers
        // nobody, and whoever asks it something waits as well: the whole app.
        cfg!(target_os = "android") && session_of(id).is_some_and(|session| session.is_far())
    }

    /// Waits until what the player needs where `go` said comes in a moment.
    pub async fn nears(id: u32) {
        if let Some(session) = session_of(id) {
            session.nears().await;
        }
    }

    /// The videos that are to pause until there is enough of them to go on:
    /// their player cannot tell by itself.
    pub fn held(_cx: &mut ModuleCx) -> Signal<Held> {
        global::<Held>()
    }

    /// How a video from the network is coming in, with the player at `time`.
    /// `null` for others.
    pub fn progress(id: u32, time: f64) -> Option<Progress> {
        let (core, stream) = stream_of(id)?;
        let progress = core.streams.progress(stream, time)?;
        let buffered = progress.buffered.into_iter();
        Some(Progress {
            buffered: buffered.map(|time| Stretch { start: time.start, end: time.end }).collect(),
            speed: progress.speed,
            fastest: progress.fastest,
            waiting: progress.waiting,
            wait: progress.wait,
            trouble: progress.trouble.map(|(error, _)| error.code().to_owned()),
            failed: progress.failed.map(|error| error.code().to_owned()),
        })
    }

    /// Frames a second, when the video's index says so. It is read first: a
    /// video from the network may take a moment.
    pub async fn frame_rate(id: u32) -> Option<f64> {
        contents_of(id, Duration::MAX).await?.frame_rate
    }

    /// A picture of the video near `time`, for the seek bar: its path. While
    /// one is being taken, only the last one asked for follows it; the
    /// others are `null`. It is not waited for long once another is asked for.
    pub async fn preview(id: u32, time: f64) -> Option<String> {
        let open = opened(id)?;
        let turn = open.glimpses.ask();
        let path = open.folder.as_ref()?.join(format!("{}.jpg", (time * 1000.0) as u64));
        if path.is_file() {
            return Some(path.to_str()?.to_owned());
        }
        let turn = core().ok()?.runtime.spawn(turn).await.ok()??;
        let taken = blocking(move || {
            let picture = |video: &Stills| video.at(time, false).map_err(|error| error.to_string());
            match turn.take(|| open.stills(stills::glimpses), picture) {
                Ok(picture) => stills::write(path, &picture?),
                Err(error) => {
                    log::debug!("no picture for the seek bar: {error}");
                    None
                }
            }
        });
        taken.await.ok()?
    }

    /// Saves the picture the video shows, that of `time`, as large as it is,
    /// among the user's pictures. Gives its path.
    pub async fn capture(id: u32, time: f64) -> Result<String, JsError> {
        let open = opened(id).ok_or_else(|| Failure::new("closed", "the video is closed"))?;
        let shown = Shown::of(&open.src, None);
        let name = picture_name(&open.title, time);
        let taken = blocking(move || {
            if let Some(picture) = shown.and_then(Shown::jpeg).filter(|picture| !stills::is_empty(picture)) {
                return Ok(picture);
            }
            let taken = open.stills(|address| Stills::open(address, None));
            let taken = taken.map_err(|error| Failure::new("capture", error))?;
            taken.at(time, true).map_err(|error| Failure::new("capture", error))
        });
        Ok(save_picture(name, joined(taken.await)?).await?)
    }

    /// Remembers where a video is, as `close` does, while it stays open: the
    /// system may end an app without a word, and take away what a page shows
    /// before the page is told.
    pub async fn keep(id: u32, time: f64, duration: f64) -> Result<(), JsError> {
        let core = core()?;
        let Some(open) = opened(id) else {
            return Ok(());
        };
        let shown = Shown::of(&open.src, Some(stills::WIDTH));
        let kept = blocking(move || {
            core.library.save_position(open.media, time, duration)?;
            Ok(take_left(&core, &open, shown, time, duration).is_some())
        });
        if joined(kept.await)? {
            changed(|changes| changes.history += 1);
        }
        Ok(())
    }

    /// Ends a video, left at `time`. Where it was left is remembered with a
    /// picture: with the one its `Video` shows now, so close it before that goes.
    /// `duration` is 0 when it never began to play.
    ///
    /// # Rust
    ///
    /// Taking `cx`, it runs before what is changed in the interface after it.
    pub fn close(id: u32, time: f64, duration: f64, _cx: &mut ModuleCx) {
        let Ok(core) = core() else { return };
        let Some(open) = core.open.lock().unwrap().remove(&id) else {
            return;
        };
        #[cfg(target_os = "android")]
        if let Some(stream) = open.stream {
            // The system ends its player only once it got what it waits for,
            // and the interface with it.
            core.streams.let_go(stream);
        }
        let played = duration > 0.0;
        let shown = if played { Shown::of(&open.src, Some(stills::WIDTH)) } else { None };
        let end = async move {
            if played {
                let (core, media) = (core.clone(), open.media);
                let saved = blocking(move || core.library.save_position(media, time, duration));
                if let Ok(Err(error)) = saved.await {
                    log::warn!("where it was left is not remembered: {error}");
                }
                changed(|changes| changes.history += 1);
            }
            // The stream stays open until the picture is taken.
            let taken = blocking(move || {
                open.glimpses.close();
                let taken = played && take_left(&core, &open, shown, time, duration).is_some();
                if let Some(stream) = open.stream {
                    core.streams.close(stream);
                }
                if let Some(folder) = &open.folder {
                    let _ = fs::remove_dir_all(folder);
                }
                taken
            });
            if taken.await.unwrap_or(false) {
                changed(|changes| changes.history += 1);
            }
        };
        Owner::detached().run(|| drop(spawn(end)));
    }

    /// A picture of a video on this device or on a server, for lists. `size` and
    /// `modified` are what the list says of its file, if anything: one that
    /// changed gets another picture. `null` when there is none, which it does not
    /// change without `take`. Rejects with `closed` when a video is opened
    /// meanwhile, which has the line for itself.
    pub async fn still(
        place: Place,
        size: Option<f64>,
        modified: Option<f64>,
        take: bool,
    ) -> Result<Option<Picture>, JsError> {
        let told = covers::version(size.map(|size| size as u64), modified.map(|time| time as u64));
        Ok(cover_of(core()?, place, told, take).await?.map(Picture::from))
    }
}

/// The cover of a film. If there is none and it may `take` one, it does so now. `told`
/// is the state of its file by the list it is in.
async fn cover_of(
    core: Arc<Core>,
    place: Place,
    told: Option<u64>,
    take: bool,
) -> Result<Option<Cover>, Failure> {
    let known = {
        let (core, place) = (core.clone(), place.clone());
        blocking(move || {
            let version = match place.kind {
                // Those of a list are not looked at one by one: on a drive of the network that takes
                // longer than to list them.
                PlaceKind::File if told.is_none() => {
                    let file = kadro_files::read(Path::new(&place.path));
                    let file = file.ok_or_else(|| Failure::new("notFound", "it is gone"))?;
                    covers::version(file.size, file.modified)
                }
                _ => told,
            };
            Ok((core.covers.find(&place, version), version))
        })
    };
    let (known, version) = joined(known.await)?;
    if known.is_some() || !take || !stills::POSSIBLE {
        return Ok(known);
    }
    let file = (place.kind == PlaceKind::File).then(|| PathBuf::from(&place.path));
    let spot = spot(&place).await?;
    let weight = match &spot {
        // An address on the web may be good for one player only.
        None if file.is_none() => return Ok(None),
        // Each takes connections of its own.
        Some(Spot { drive: Drive::Dav(_), .. }) => DECODED / 2,
        _ => 1,
    };
    let turn = core.decoding.clone().acquire_many_owned(weight).await;
    let turn = turn.map_err(|error| Failure::new("closed", error))?;
    let (look, lent) = match spot {
        None => {
            let path = PathBuf::from(&place.path);
            let address = blocking(move || stills::address_of(&path)).await;
            (vec![joined(address)?], None)
        }
        Some(spot) => {
            let file = spot.drive.file(&spot.path)?;
            let ready = open_stream(&core, file, name_of(&spot.path), Config::for_a_look(), true).await?;
            let lent = Lent::new(&core, ready.id)?;
            (addresses_of(&core, &ready).1, Some(lent))
        }
    };
    let taken = blocking(move || {
        let _turn = turn;
        #[cfg(windows)]
        let wrapped = look.first().and_then(|path| Wrapped::of(path));
        #[cfg(windows)]
        let look: Vec<_> = wrapped.iter().filter_map(|film| film.look.clone()).chain(look).collect();
        let taken = look.iter().find_map(|address| {
            let taken = Stills::open(address, Some(stills::WIDTH));
            let taken = taken.and_then(|video| video.telling(stills::is_empty));
            taken.inspect_err(|error| log::debug!("no picture of a video: {error}")).ok()
        });
        (taken, file.and_then(|path| length_of(fs::File::open(path).ok()?)))
    });
    let (taken, length) = taken.await.map_err(|error| Failure::new("closed", error))?;
    let length = match &lent {
        Some(lent) => lent.length().await?,
        None => length,
    };
    // One that cannot be decoded is tried again when Kadro starts anew: the decoder
    // may have been busy, or missing.
    let Some(jpeg) = taken else { return Ok(None) };
    let kept = blocking(move || Ok(core.covers.keep(&place, version, length, &jpeg)));
    joined(kept.await)
}

/// A stream that is open for a cover, until a film is to be played.
struct Lent {
    core: Arc<Core>,
    stream: u32,
}

impl Lent {
    fn new(core: &Arc<Core>, stream: u32) -> Result<Self, Failure> {
        core.lent.lock().unwrap().insert(stream);
        let lent = Lent { core: core.clone(), stream };
        // One may have been opened while the server was asked.
        if core.plays() {
            return Err(Failure::new("closed", "a film plays"));
        }
        Ok(lent)
    }

    /// How long the film plays, if its index is here. It fails when the stream
    /// was closed: what came of it until then is no cover.
    async fn length(&self) -> Result<Option<f64>, Failure> {
        if !self.core.lent.lock().unwrap().contains(&self.stream) {
            return Err(Failure::new("closed", "a film is to be played"));
        }
        let (core, stream) = (self.core.clone(), self.stream);
        let contents = async move { timeout(SHORTLY, core.streams.contents(stream)).await };
        let contents = self.core.runtime.spawn(contents).await.ok().and_then(Result::ok).flatten();
        Ok(contents.and_then(|contents| Some(contents.index?.duration)))
    }
}

impl Drop for Lent {
    fn drop(&mut self) {
        self.core.lent.lock().unwrap().remove(&self.stream);
        self.core.streams.close(self.stream);
    }
}

/// A film is to be played: covers give the line back.
fn stop_covers(core: &Core) {
    let lent = std::mem::take(&mut *core.lent.lock().unwrap());
    lent.into_iter().for_each(|stream| core.streams.close(stream));
}

impl Open {
    /// What a file here says of itself. It is read once.
    pub fn contents(&self) -> Option<&Contents> {
        let read = || Contents::of_file(fs::File::open(self.file.as_ref()?).ok()?).ok();
        self.contents.get_or_init(read).as_ref()
    }

    /// Whether each of its sounds is in what its player reads, when that has another wrapping.
    #[cfg(target_os = "android")]
    fn along(&self) -> Option<Vec<bool>> {
        let wrapped = self.wrapped.as_ref().map(|film| film.stream);
        core().ok()?.streams.along(self.stream.or(wrapped)?)
    }

    /// Has `open` open it for taking pictures, by its best address.
    fn stills<E: Display>(&self, open: impl Fn(&str) -> Result<Stills, E>) -> Result<Stills, String> {
        let mut failed = "it cannot be read twice".to_owned();
        for address in &self.look {
            match open(address) {
                Ok(stills) => return Ok(stills),
                Err(error) => failed = error.to_string(),
            }
        }
        Err(failed)
    }
}

/// Where the player finds a stream, and what takes pictures out of it: the
/// best address first.
fn addresses_of(core: &Core, ready: &Ready) -> (Vec<String>, Vec<String>) {
    #[cfg(target_os = "android")]
    let films = ready.cached.then(|| films::addresses(ready.id));
    #[cfg(windows)]
    let films = ready.cached.then(|| Some(films::addresses(ready.id, ready.name.as_deref())));
    #[cfg(not(any(target_os = "android", windows)))]
    let films: Option<Option<(String, String)>> = None;
    let (film, pictures) = films.flatten().unzip();
    let src = film.into_iter().chain([ready.url.clone()]);
    let look = pictures.into_iter().chain(core.streams.look(ready.id));
    (src.collect(), look.collect())
}

/// Tells the interface whenever a video is to pause or to go on.
#[cfg(any(target_os = "android", windows))]
async fn watch(id: u32, mut held: tokio::sync::watch::Receiver<bool>) {
    let tell = |now: bool| {
        let all = global::<Held>();
        all.update(|all| {
            all.videos.retain(|video| *video != id);
            if now {
                all.videos.push(id);
            }
        });
    };
    while held.changed().await.is_ok() {
        let now = *held.borrow_and_update();
        // Windows' player waits by itself, as long as there is something to hear it with.
        #[cfg(windows)]
        let now = now && !kadro_mf::can_be_heard();
        tell(now);
    }
    tell(false);
}

enum Found {
    /// The player opens it by itself. `true`: a file on this device.
    Direct(String, bool),
    Stream(Ready),
}

/// Finds a video where it is, for its player.
async fn find(core: &Core, place: &Place) -> Result<Found, Failure> {
    if place.kind == PlaceKind::File {
        let path = PathBuf::from(&place.path);
        #[cfg(target_os = "android")]
        crate::android::ask_to_read(&path).await?;
        let address = blocking(move || stills::address_of(&path)).await;
        return Ok(Found::Direct(joined(address)?, true));
    }
    let mut config = Config { tells_size: !cfg!(windows), ..Config::default() };
    if let Some(connections) = core.connections() {
        config.connections = connections;
    }
    if let Some(spot) = spot(place).await? {
        let file = spot.drive.file(&spot.path)?;
        return Ok(Found::Stream(open_stream(core, file, name_of(&spot.path), config, false).await?));
    }
    let url = parse_address(&place.path)?;
    if !matches!(url.scheme(), "http" | "https") {
        // `rtsp:` and others, where the system's player knows them.
        let local = url.scheme() == "content";
        return Ok(Found::Direct(url.into(), local));
    }
    let name = name_of(url.path());
    let access = {
        let url = url.clone();
        joined(blocking(move || crate::core::core()?.access_to(&url)).await)?
    };
    let file = HttpFile::new(core.http.clone(), url, access)?;
    Ok(Found::Stream(open_stream(core, file, name, config, false).await?))
}

/// Opens a file from the network, for a player or for who only `looks` at it.
async fn open_stream(
    core: &Core,
    file: impl RemoteFile,
    name: Option<String>,
    config: Config,
    looks: bool,
) -> Result<Ready, Failure> {
    let runtime = core.runtime;
    let core = crate::core::core()?;
    let opening = runtime.spawn(async move {
        let ready = core.streams.open(file, name, config).await?;
        #[cfg(target_os = "android")]
        if ready.cached && looks {
            films::wrap(&core, ready.id, true).await;
        } else if !ready.jumps && ready.size.is_some() && !looks {
            // There is no room for it here. The system's player takes some of it, asks for
            // the rest later, and believes the film to end where it does not get that.
            core.streams.close(ready.id);
            return Err(kadro_stream::Error::Storage);
        }
        #[cfg(windows)]
        if ready.cached && looks {
            core.streams.unpack(ready.id).await;
        }
        #[cfg(not(any(target_os = "android", windows)))]
        let _ = looks;
        Ok::<_, kadro_stream::Error>(ready)
    });
    Ok(opening.await.map_err(|error| Failure::new("closed", error))??)
}

/// The name at the end of a path on the network, if it is one of a file.
fn name_of(path: &str) -> Option<String> {
    let name = path.trim_end_matches('/').rsplit('/').next()?;
    let name = percent_decode_str(name).decode_utf8_lossy();
    // `watch`, `download`: the server may know better.
    (name.contains('.')).then(|| name.into_owned())
}

#[cfg(target_os = "android")]
use crate::android::save_picture;

/// Saves a picture among the user's.
#[cfg(not(target_os = "android"))]
async fn save_picture(name: String, picture: Vec<u8>) -> Result<String, Failure> {
    let saved = blocking(move || {
        let unable = |why: &str| Failure::new("capture", why);
        let folder = kadro_files::pictures().ok_or_else(|| unable("no folder"))?;
        let folder = folder.join("Kadro");
        fs::create_dir_all(&folder)?;
        stills::write_to_stay(folder.join(name), &picture).ok_or_else(|| unable("not written"))
    });
    joined(saved.await)
}

/// Remembers a picture of where a video was left: the one it has `shown`, or one
/// taken out of it.
fn take_left(core: &Core, open: &Open, shown: Option<Shown>, time: f64, duration: f64) -> Option<()> {
    let mut left = open.left.lock().unwrap();
    // At the very end there is only black.
    let most = duration * 0.96;
    let shown = shown.filter(|_| time <= most).and_then(Shown::jpeg);
    let picture = match shown.filter(|picture| !stills::is_empty(picture)) {
        Some(picture) => picture,
        // It is out of sight by now, and remembered already.
        None if left.is_some_and(|before| (before - time).abs() < 2.0) => return None,
        None => {
            // The pictures over the seek bar are smaller: open it anew.
            open.glimpses.close();
            let stills = open.stills(|address| Stills::open(address, Some(stills::WIDTH)));
            match stills.and_then(|stills| picture_of(&stills, time.min(most))) {
                Ok(picture) => picture?,
                Err(error) => {
                    log::debug!("no picture of where it was left: {error}");
                    return None;
                }
            }
        }
    };
    let path = core.pictures.keep_left(open.media, &picture)?;
    let old = core.library.save_still(open.media, &path).ok()?;
    core.pictures.delete(old);
    *left = Some(time);
    Some(())
}

/// What was on the screen at `time`; between two scenes, where that may be
/// nothing but black, what was there a little before.
fn picture_of(stills: &Stills, time: f64) -> Result<Option<Vec<u8>>, String> {
    for before in [0.0, 2.0, 6.0] {
        let picture = stills.at((time - before).max(0.0), true).map_err(|error| error.to_string())?;
        if !stills::is_empty(&picture) {
            return Ok(Some(picture));
        }
    }
    Ok(None)
}

/// A file name that says what the picture shows: `Film 00.42.10.250.jpg`.
fn picture_name(title: &str, time: f64) -> String {
    let title: String = title
        .chars()
        .map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { ' ' } else { c })
        .take(120)
        .collect();
    let ms = (time * 1000.0).max(0.0) as u64;
    let (seconds, ms) = (ms / 1000, ms % 1000);
    format!("{} {:02}.{:02}.{:02}.{ms:03}.jpg", title.trim(), seconds / 3600, seconds / 60 % 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_what_comes_from_the_network() {
        assert_eq!(name_of("/a/%E7%AC%AC%201%20%E9%9B%86.mkv").as_deref(), Some("第 1 集.mkv"));
        assert_eq!(name_of("/watch"), None);
        assert_eq!(name_of("/"), None);
    }

    #[test]
    fn names_pictures_after_their_moment() {
        assert_eq!(picture_name("A: B/C?", 2530.25), "A  B C 00.42.10.250.jpg");
        assert_eq!(picture_name("第 1 集", 3661.0), "第 1 集 01.01.01.000.jpg");
    }

    #[test]
    #[cfg(windows)]
    fn a_film_left_open_goes_with_its_core() {
        use crate::core::start;

        let core = start(None, None).unwrap();
        let film = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/films/Harbour (2019).mp4");
        let open = Open {
            media: 1,
            title: String::new(),
            stream: None,
            wrapped: Some(Wrapped::of(film).unwrap()),
            src: Vec::new(),
            look: Vec::new(),
            glimpses: Arc::default(),
            left: Mutex::default(),
            size: None,
            file: None,
            contents: OnceLock::new(),
            readers: Readers::default(),
            folder: None,
        };
        core.open.lock().unwrap().insert(1, Arc::new(open));
        drop(core);
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn(move || tell.send(start(None, None).is_ok()));
        assert_eq!(told.recv_timeout(Duration::from_secs(10)), Ok(true));
    }
}
