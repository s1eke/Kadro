//! The players behind NSH's `Video`.
//!
//! NSH has Windows make one for each film, and lets nobody else near it. Whoever asks
//! for an object is given the program's own maker of it before the system's, if there
//! is one. So Kadro has one: it leaves the making to the system's, and remembers what
//! comes of it. NSH is given that with help for [jumps](crate::jumps).

use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    mem::ManuallyDrop,
    ptr,
};

use percent_encoding::percent_decode_str;
use windows::{
    Win32::{
        Foundation::CLASS_E_NOAGGREGATION,
        Graphics::{
            Direct3D11::{
                D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0, D3D11_DECODER_PROFILE_H264_VLD_NOFGT,
                D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10,
                D3D11_DECODER_PROFILE_MPEG2_VLD, D3D11_DECODER_PROFILE_MPEG2and1_VLD,
                D3D11_DECODER_PROFILE_VC1_D2010, D3D11_DECODER_PROFILE_VC1_VLD,
                D3D11_DECODER_PROFILE_VP8_VLD, D3D11_DECODER_PROFILE_VP9_VLD_10BIT_PROFILE2,
                D3D11_DECODER_PROFILE_VP9_VLD_PROFILE0, D3D11_VIDEO_DECODER_DESC, ID3D11VideoDevice,
            },
            Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_FORMAT_P010},
        },
        Media::MediaFoundation::{
            CLSID_MFMediaEngineClassFactory, IMFAttributes, IMFDXGIDeviceManager, IMFMediaEngine,
            IMFMediaEngineClassFactory, IMFMediaEngineClassFactory_Impl, IMFMediaEngineEx,
            IMFMediaEngineExtension, IMFMediaError, IMFMediaTimeRange, MF_E_SHUTDOWN,
            MF_MEDIA_ENGINE_AUDIOONLY, MF_MEDIA_ENGINE_DXGI_MANAGER, MF_MEDIA_ENGINE_EXTENSION,
            MF_MEDIA_ENGINE_READY_HAVE_METADATA, MF_MEDIA_ENGINE_STATISTIC,
            MF_MEDIA_ENGINE_STATISTIC_FRAMES_DROPPED, MF_MEDIA_ENGINE_STATISTIC_FRAMES_RENDERED,
            MF_MT_AAC_PAYLOAD_TYPE, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
            MF_MT_FRAME_RATE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_MT_TRANSFER_FUNCTION, MF_SD_LANGUAGE,
            MF_SD_STREAM_NAME, MFAudioFormat_ADTS, MFMediaType_Audio, MFMediaType_Video, MFVideoFormat_WMV3,
            MFVideoTransFunc_2084, MFVideoTransFunc_HLG,
        },
        System::Com::{
            CLSCTX_INPROC_SERVER, CoGetClassObject, CoRegisterClassObject, IClassFactory, IClassFactory_Impl,
            REGCLS_MULTIPLEUSE,
            StructuredStorage::{PROPVARIANT, PropVariantToGUID},
        },
    },
    core::{BOOL, BSTR, Error, GUID, IUnknown, Interface, Ref, Result as Answer, implement},
};

use crate::{
    formats::{is_heard, name_of},
    given::{Extension, HUSH},
    jumps::asked,
    sound::NAME_IN_MATROSKA,
    start,
};

thread_local! {
    /// Those made on this thread, the last one last. They are not given back when it
    /// ends: Media Foundation may be gone by then.
    static PLAYERS: ManuallyDrop<RefCell<Vec<Player>>> = const { ManuallyDrop::new(RefCell::new(Vec::new())) };
}

#[derive(Clone)]
struct Player {
    engine: IMFMediaEngineEx,
    /// The way to the graphics card that NSH has it decode with.
    cards: Option<IMFDXGIDeviceManager>,
}

/// What a film has, and how it is played.
#[derive(Clone, Debug, PartialEq)]
pub struct Film {
    /// Its picture, if the player has one of it.
    pub picture: Option<Picture>,
    /// Its sounds, in its own order.
    pub sounds: Vec<Sound>,
}

/// The picture of a film.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    /// The name of its format: `H.264`.
    pub codec: String,
    /// In pixels, as the next one is.
    pub width: u32,
    /// See `width`.
    pub height: u32,
    /// How many there are a second, if the file says.
    pub frame_rate: Option<f64>,
    /// How values become light, by the number of ITU-T H.273: 16 is PQ, 18 is HLG.
    pub transfer: Option<u32>,
    /// How many were shown since the film was opened.
    pub shown: u64,
    /// How many came too late for that.
    pub lost: u64,
}

/// One of the sounds of a film.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sound {
    /// The name of its format: `AAC`.
    pub codec: String,
    /// How many channels it has.
    pub channels: Option<u32>,
    /// How many samples a second there are.
    pub sample_rate: Option<u32>,
    /// As the file has it: `jpn`, `en`.
    pub language: Option<String>,
    /// What its maker called it.
    pub title: Option<String>,
    /// Something here decodes it.
    pub playable: bool,
    /// It is the one that plays.
    pub on: bool,
}

/// Gets to know the players that are made on this thread from now on. The functions
/// here that ask one are for the same thread: that of the interface.
pub fn watch() -> Result<(), Error> {
    thread_local!(static WATCHING: Cell<bool> = const { Cell::new(false) });
    if WATCHING.get() {
        return Ok(());
    }
    start()?;
    let what = &CLSID_MFMediaEngineClassFactory;
    // SAFETY: plain calls. COM keeps our maker for as long as the thread uses COM.
    unsafe {
        let theirs = CoGetClassObject::<IClassFactory>(what, CLSCTX_INPROC_SERVER, None)?;
        let ours = IClassFactory::from(Factory(theirs));
        CoRegisterClassObject(what, &ours, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE)?;
    }
    WATCHING.set(true);
    Ok(())
}

/// Gives a [`Maker`] to those who ask for the maker of players.
#[implement(IClassFactory)]
struct Factory(IClassFactory);

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        wanted: *const GUID,
        object: *mut *mut c_void,
    ) -> Answer<()> {
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        // SAFETY: `wanted` and `object` are the caller's, as `IClassFactory` has it.
        unsafe {
            let maker = IMFMediaEngineClassFactory::from(Maker(self.0.CreateInstance(None)?));
            maker.query(wanted, object).ok()
        }
    }

    fn LockServer(&self, lock: BOOL) -> Answer<()> {
        // SAFETY: a plain call.
        unsafe { self.0.LockServer(lock.as_bool()) }
    }
}

/// Has the system make a player, and remembers it.
#[implement(IMFMediaEngineClassFactory)]
struct Maker(IMFMediaEngineClassFactory);

impl IMFMediaEngineClassFactory_Impl for Maker_Impl {
    fn CreateInstance(&self, flags: u32, attributes: Ref<IMFAttributes>) -> Answer<IMFMediaEngine> {
        let attributes = attributes.as_ref();
        if let Some(attributes) = attributes {
            // SAFETY: a plain call.
            unsafe {
                attributes
                    .SetUnknown(&MF_MEDIA_ENGINE_EXTENSION, &IMFMediaEngineExtension::from(Extension))?
            };
        }
        // SAFETY: what the caller gives goes on as it is.
        let player = unsafe { self.0.CreateInstance(flags, attributes)? };
        if let Ok(engine) = player.cast() {
            // SAFETY: a plain call.
            let cards =
                |given: &IMFAttributes| unsafe { given.GetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER) }.ok();
            let mut players = living();
            players.push(Player { engine, cards: attributes.and_then(cards) });
            PLAYERS.with(|all| all.replace(players));
        }
        match attributes {
            Some(attributes) if flags & MF_MEDIA_ENGINE_AUDIOONLY.0 as u32 == 0 => asked(player, attributes),
            _ => Ok(player),
        }
    }

    fn CreateTimeRange(&self) -> Answer<IMFMediaTimeRange> {
        // SAFETY: a plain call.
        unsafe { self.0.CreateTimeRange() }
    }

    fn CreateError(&self) -> Answer<IMFMediaError> {
        // SAFETY: a plain call.
        unsafe { self.0.CreateError() }
    }
}

/// The players that were not shut down. They are taken out of their place: a call to
/// one may have others made or shut down before it returns.
fn living() -> Vec<Player> {
    let mut players = PLAYERS.with(|players| players.borrow().clone());
    players.retain(|player| {
        // SAFETY: a plain call.
        let source = unsafe { player.engine.GetCurrentSource() };
        source.err().is_none_or(|error| error.code() != MF_E_SHUTDOWN)
    });
    players
}

/// The player that has what `Video` was given as `src`.
fn player(src: &str) -> Option<Player> {
    living().into_iter().rev().find(|player| {
        // SAFETY: a plain call.
        let address = unsafe { player.engine.GetCurrentSource() };
        address.is_ok_and(|address| is_for(&address.to_string(), src))
    })
}

/// Whether a player's address is for `src`. That may be a path: then NSH has made the
/// address of it, `file:///C:/film.mkv` or `file://server/share/film.mkv`.
fn is_for(address: &str, src: &str) -> bool {
    if src.contains("://") {
        return address == src;
    }
    let Some(path) = address.strip_prefix("file://") else {
        return false;
    };
    let path = percent_decode_str(path).decode_utf8_lossy().replace('/', r"\");
    let src = src.replace('/', r"\");
    match path.strip_prefix('\\') {
        Some(path) => path == src,
        None => src.strip_prefix(r"\\") == Some(&path),
    }
}

/// What there is in the film that plays from `src`. Nothing before it was opened, and
/// when it cannot be.
pub fn film(src: &str) -> Option<Film> {
    let engine = player(src)?.engine;
    // SAFETY: plain calls.
    let (opened, failed, seen) = unsafe {
        let ready = i32::from(engine.GetReadyState());
        let opened = ready >= MF_MEDIA_ENGINE_READY_HAVE_METADATA.0;
        (opened, engine.GetError().is_ok(), engine.HasVideo().as_bool())
    };
    if !opened || failed {
        return None;
    }
    let picture = streams(&engine, MFMediaType_Video).first().filter(|_| seen).map(|&stream| {
        let (width, height) = size_of_picture(&engine);
        // Of films in Matroska it says half of what there is.
        let halved = text(&engine, stream, &NAME_IN_MATROSKA).is_some();
        let rate = about::<u64>(&engine, stream, &MF_MT_FRAME_RATE).filter(|_| !halved);
        let transfer = about::<u32>(&engine, stream, &MF_MT_TRANSFER_FUNCTION).unwrap_or_default() as i32;
        Picture {
            codec: name_of(guid(&engine, stream, &MF_MT_SUBTYPE).unwrap_or_default()),
            width,
            height,
            frame_rate: rate
                .map(|rate| (rate >> 32) as f64 / (rate as u32) as f64)
                .filter(|rate| rate.is_normal()),
            transfer: match transfer {
                _ if transfer == MFVideoTransFunc_2084.0 => Some(16),
                _ if transfer == MFVideoTransFunc_HLG.0 => Some(18),
                _ => None,
            },
            shown: count(&engine, MF_MEDIA_ENGINE_STATISTIC_FRAMES_RENDERED),
            lost: count(&engine, MF_MEDIA_ENGINE_STATISTIC_FRAMES_DROPPED),
        }
    });
    let sound = |stream| {
        let format = guid(&engine, stream, &MF_MT_SUBTYPE).unwrap_or_default();
        // Of AAC in most transport streams, and of all in LATM, it says two channels and
        // 48 kHz, whatever there is.
        let in_latm = about(&engine, stream, &MF_MT_AAC_PAYLOAD_TYPE) == Some(3u32);
        let made_up = format == MFAudioFormat_ADTS || in_latm;
        let number = |key| about(&engine, stream, key).filter(|_| !made_up);
        Sound {
            codec: name_of(format),
            channels: number(&MF_MT_AUDIO_NUM_CHANNELS),
            sample_rate: number(&MF_MT_AUDIO_SAMPLES_PER_SECOND),
            language: text(&engine, stream, &MF_SD_LANGUAGE),
            title: text(&engine, stream, &MF_SD_STREAM_NAME),
            playable: is_heard(format),
            // SAFETY: a plain call.
            on: unsafe { engine.GetStreamSelection(stream) }.is_ok_and(BOOL::as_bool),
        }
    };
    let sounds = streams(&engine, MFMediaType_Audio).into_iter().map(sound).collect();
    Some(Film { picture, sounds })
}

/// Plays the sound with this number in [`Film::sounds`], and no other. Whether it does.
pub fn choose_sound(src: &str, number: usize) -> bool {
    let Some(Player { engine, .. }) = player(src) else {
        return false;
    };
    let sounds = streams(&engine, MFMediaType_Audio);
    let Some(chosen) = sounds.get(number) else {
        return false;
    };
    // SAFETY: plain calls.
    let choose = || unsafe {
        for stream in &sounds {
            engine.SetStreamSelection(*stream, stream == chosen)?;
        }
        engine.ApplyStreamSelections()
    };
    choose().inspect_err(|error| log::warn!("the player keeps its sound: {error}")).is_ok()
}

/// Whether the graphics card decodes the picture of the film from `src`, which has so
/// many bits for each colour. Windows' decoders have it do so whenever it can.
pub fn on_card(src: &str, bits: u32) -> bool {
    let Some(Player { engine, cards: Some(cards) }) = player(src) else {
        return false;
    };
    let streams = streams(&engine, MFMediaType_Video);
    let Some(format) = streams.first().and_then(|stream| guid(&engine, *stream, &MF_MT_SUBTYPE)) else {
        return false;
    };
    let deep = bits > 8;
    let ways: &[GUID] = match name_of(format).as_str() {
        "H.264" if !deep => &[D3D11_DECODER_PROFILE_H264_VLD_NOFGT],
        "H.265" if deep => &[D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10],
        "H.265" => &[D3D11_DECODER_PROFILE_HEVC_VLD_MAIN],
        "AV1" => &[D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0],
        "VP9" if deep => &[D3D11_DECODER_PROFILE_VP9_VLD_10BIT_PROFILE2],
        "VP9" => &[D3D11_DECODER_PROFILE_VP9_VLD_PROFILE0],
        "VP8" => &[D3D11_DECODER_PROFILE_VP8_VLD],
        "MPEG-2" => &[D3D11_DECODER_PROFILE_MPEG2_VLD, D3D11_DECODER_PROFILE_MPEG2and1_VLD],
        name if name == "VC-1" || format == MFVideoFormat_WMV3 => {
            &[D3D11_DECODER_PROFILE_VC1_VLD, D3D11_DECODER_PROFILE_VC1_D2010]
        }
        _ => return false,
    };
    let (width, height) = size_of_picture(&engine);
    let Some(card) = card(&cards) else {
        return false;
    };
    ways.iter().any(|way| {
        let wanted = D3D11_VIDEO_DECODER_DESC {
            Guid: *way,
            SampleWidth: width,
            SampleHeight: height,
            OutputFormat: if deep { DXGI_FORMAT_P010 } else { DXGI_FORMAT_NV12 },
        };
        // SAFETY: a plain call.
        unsafe { card.GetVideoDecoderConfigCount(&wanted) }.is_ok_and(|count| count > 0)
    })
}

/// The part of a graphics card that is for films, if it has one.
fn card(cards: &IMFDXGIDeviceManager) -> Option<ID3D11VideoDevice> {
    let mut card = ptr::null_mut();
    // SAFETY: the handle is given back, and what comes of it is of the kind asked for.
    unsafe {
        let handle = cards.OpenDeviceHandle().ok()?;
        let got = cards.GetVideoService(handle, &ID3D11VideoDevice::IID, &mut card);
        let _ = cards.CloseDeviceHandle(handle);
        got.ok()?;
        (!card.is_null()).then(|| ID3D11VideoDevice::from_raw(card))
    }
}

/// The numbers of the streams of one kind that are in the film.
fn streams(engine: &IMFMediaEngineEx, kind: GUID) -> Vec<u32> {
    // SAFETY: a plain call.
    let count = unsafe { engine.GetNumberOfStreams() }.unwrap_or_default();
    let is_it = |stream: &u32| guid(engine, *stream, &MF_MT_MAJOR_TYPE) == Some(kind);
    let is_there = |stream: &u32| about::<u32>(engine, *stream, &HUSH).is_none();
    (0..count).filter(is_it).filter(is_there).collect()
}

fn size_of_picture(engine: &IMFMediaEngineEx) -> (u32, u32) {
    let (mut width, mut height) = (0, 0);
    // SAFETY: a plain call; it leaves them as they are when it fails.
    let _ = unsafe { engine.GetNativeVideoSize(Some(&mut width), Some(&mut height)) };
    (width, height)
}

fn count(engine: &IMFMediaEngineEx, what: MF_MEDIA_ENGINE_STATISTIC) -> u64 {
    // SAFETY: a plain call.
    let Ok(count) = (unsafe { engine.GetStatistics(what) }) else {
        return 0;
    };
    u64::try_from(&count).or_else(|_| u32::try_from(&count).map(u64::from)).unwrap_or(0)
}

fn about<T>(engine: &IMFMediaEngineEx, stream: u32, what: &GUID) -> Option<T>
where
    T: for<'a> TryFrom<&'a PROPVARIANT>,
{
    // SAFETY: a plain call.
    let told = unsafe { engine.GetStreamAttribute(stream, what) }.ok()?;
    if told.is_empty() { None } else { T::try_from(&told).ok() }
}

fn guid(engine: &IMFMediaEngineEx, stream: u32, what: &GUID) -> Option<GUID> {
    // SAFETY: plain calls; the value lives until it was read.
    unsafe { PropVariantToGUID(&engine.GetStreamAttribute(stream, what).ok()?).ok() }
}

fn text(engine: &IMFMediaEngineEx, stream: u32, what: &GUID) -> Option<String> {
    about::<BSTR>(engine, stream, what).map(|text| text.to_string()).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_is_known_by_what_video_was_given() {
        let web = "http://127.0.0.1:4000/films/1%20a.mkv";
        assert!(is_for(web, web));
        assert!(!is_for(web, "http://127.0.0.1:4000/films/2.mkv"));
        assert!(!is_for(web, r"C:\films\1 a.mkv"));
        // As NSH writes them: it escapes no more than it must.
        assert!(is_for("file:///C:/片%20库/100%25%20%231%3F.mkv", r"C:\片 库\100% #1?.mkv"));
        assert!(is_for("file:///C:/films/1.mkv", "C:/films/1.mkv"));
        assert!(is_for("file://nas/films/1.mkv", r"\\nas\films\1.mkv"));
        assert!(!is_for("file:///C:/films/1.mkv", r"\\C:\films\1.mkv"));
        assert!(!is_for("file:///C:/films/1.mkv", r"D:\films\1.mkv"));
    }
}
