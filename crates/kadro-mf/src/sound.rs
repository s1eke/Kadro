//! A decoder for the sounds Windows has none for, in Media Foundation's terms.
//!
//! Windows 11 comes without one for Dolby's sounds and for DTS. Those it has for AAC
//! and Opus take no more than six channels and two. What Matroska files have of
//! samples that are not coded it describes wrongly, and then finds nothing to play
//! them with. A film with such a sound does not open at all, not even its picture.
//! Others are played, but not well: FLAC with many channels is ten decibels too quiet,
//! Vorbis has the voices on the left, ALAC has every speaker of 5.1 at the place of
//! another, and AAC that lists its speakers is silent, which is what FFmpeg makes of 5.1
//! with a pair at the sides.
//!
//! This decoder is for all of these. It is known to our own process only; the player
//! finds it as it finds the system's, before those. Were it to refuse a sound, the
//! player would not ask another: so what Windows plays well it takes too, and has
//! Windows' own decoder do it, for as long as that goes well.
//!
//! MP3 and MP2 it only takes to be [silent](SILENCE) where they have a gap.

use std::{
    collections::VecDeque,
    ffi::c_void,
    iter,
    mem::{self, ManuallyDrop},
    ops::Range,
    slice,
    sync::{Mutex, MutexGuard, OnceLock, PoisonError},
};

use kadro_aac::{Head, find, latm};
use kadro_sound::{Decoder, Format, Pcm, SECOND, STEREO, Sound};
use windows::{
    Win32::{
        Foundation::{CLASS_E_NOAGGREGATION, E_INVALIDARG, E_NOTIMPL},
        Media::MediaFoundation::{
            IMFAttributes, IMFMediaEvent, IMFMediaType, IMFSample, IMFTransform, IMFTransform_Impl,
            MF_E_INVALIDMEDIATYPE, MF_E_INVALIDSTREAMNUMBER, MF_E_NO_MORE_TYPES, MF_E_NOTACCEPTING,
            MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE, MF_E_TRANSFORM_TYPE_NOT_SET,
            MF_MT_ALL_SAMPLES_INDEPENDENT, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
            MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_CHANNEL_MASK, MF_MT_AUDIO_NUM_CHANNELS,
            MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_FIXED_SIZE_SAMPLES, MF_MT_MAJOR_TYPE,
            MF_MT_MPEG4_SAMPLE_DESCRIPTION, MF_MT_SUBTYPE, MF_MT_USER_DATA, MFAudioFormat_AAC,
            MFAudioFormat_ADTS, MFAudioFormat_ALAC, MFAudioFormat_DTS_HD, MFAudioFormat_DTS_RAW,
            MFAudioFormat_Dolby_AC3, MFAudioFormat_Dolby_DDPlus, MFAudioFormat_FLAC, MFAudioFormat_Float,
            MFAudioFormat_MP3, MFAudioFormat_MPEG, MFAudioFormat_Opus, MFAudioFormat_PCM,
            MFAudioFormat_Vorbis, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Audio,
            MFSampleExtension_Discontinuity, MFT_CATEGORY_AUDIO_DECODER, MFT_ENUM_FLAG_SYNCMFT,
            MFT_INPUT_STATUS_ACCEPT_DATA, MFT_INPUT_STREAM_INFO, MFT_INPUT_STREAM_WHOLE_SAMPLES,
            MFT_MESSAGE_COMMAND_DRAIN, MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_TYPE, MFT_OUTPUT_DATA_BUFFER,
            MFT_OUTPUT_DATA_BUFFER_FORMAT_CHANGE, MFT_OUTPUT_STATUS_SAMPLE_READY, MFT_OUTPUT_STREAM_INFO,
            MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_OUTPUT_STREAM_WHOLE_SAMPLES, MFT_REGISTER_TYPE_INFO,
            MFT_SET_TYPE_TEST_ONLY, MFTRegisterLocal,
        },
        System::Com::{IClassFactory, IClassFactory_Impl},
    },
    core::{BOOL, Error, GUID, IUnknown, Interface, Ref, Result as Answer, implement, w},
};

use crate::{formats, start};

// Nobody gave these a name.
/// AC-3 and DTS by the numbers they have in AVI and in transport streams.
pub const AC3_BY_NUMBER: GUID = GUID::from_u128(0x00002000_0000_0010_8000_00aa00389b71);
pub const DTS_BY_NUMBER: GUID = GUID::from_u128(0x00002001_0000_0010_8000_00aa00389b71);
pub const TRUEHD: GUID = GUID::from_u128(0xeb27cec4_163e_4ca3_8b74_8e25f91b517e);
/// What goes by its four letters in MP4.
const fn in_mp4(letters: &[u8; 4]) -> GUID {
    GUID { data1: u32::from_be_bytes(*letters), ..GUID::from_u128(0x767a_494d_b478_f29d_25dc_9037) }
}
pub const FLAC_IN_MP4: GUID = in_mp4(b"fLaC");
pub const ALAC_IN_MP4: GUID = in_mp4(b"alac");
/// Samples that are not coded: whole numbers, and floats.
pub const PCM_IN_MP4: GUID = in_mp4(b"ipcm");
pub const FLOATS_IN_MP4: GUID = in_mp4(b"fpcm");
/// These letters are for many sounds. All that Windows knows of have names of their own;
/// this one it does not.
pub const MP2_IN_MP4: GUID = in_mp4(b"mp4a");

/// What it takes.
const CODED: [GUID; 22] = [
    MFAudioFormat_Dolby_AC3,
    AC3_BY_NUMBER,
    MFAudioFormat_Dolby_DDPlus,
    MFAudioFormat_DTS_HD,
    MFAudioFormat_DTS_RAW,
    DTS_BY_NUMBER,
    TRUEHD,
    MFAudioFormat_AAC,
    MFAudioFormat_ADTS,
    MFAudioFormat_Opus,
    MFAudioFormat_Vorbis,
    MFAudioFormat_FLAC,
    FLAC_IN_MP4,
    MFAudioFormat_ALAC,
    ALAC_IN_MP4,
    MP2_IN_MP4,
    MFAudioFormat_MPEG,
    MFAudioFormat_MP3,
    MFAudioFormat_PCM,
    MFAudioFormat_Float,
    PCM_IN_MP4,
    FLOATS_IN_MP4,
];

/// The name a format has in a Matroska file: `A_PCM/INT/BIG`.
pub const NAME_IN_MATROSKA: GUID = GUID::from_u128(0x9668dde5_c869_4d6a_b02e_463b7c231b53);

/// On a packet with nothing in it: there is no sound for as long as that lasts. A player whose
/// decoder has nothing for it leaves out the time as well, or stands still.
pub const SILENCE: GUID = GUID::from_u128(0x5b0f6c1e_9a37_4d0e_8c52_71d3e4a9b806);

/// On a packet of AAC that is of another kind than its type says: what a decoder has to know of
/// that (`AudioSpecificConfig`). Television goes over from stereo to 5.1 and back.
pub const SETUP: GUID = GUID::from_u128(0x2e8d41f7_60b5_4c1a_9f0d_c7b8135a6e42);

/// How much sound is handed on at once, if there is as much: TrueHD has 1200 packets
/// a second.
const ENOUGH: i64 = SECOND / 50;

/// So many bytes of silence are in a sample at the most, where the player has none for it.
const MOST: usize = 64 * 1024;

/// The one stream that goes in, and the one that comes out.
const STREAM: u32 = 0;

/// Lets everything in this process that plays through Media Foundation decode such
/// sounds. To be called before the first film is opened.
pub fn register() -> Result<(), Error> {
    static REGISTERED: OnceLock<Result<(), Error>> = OnceLock::new();
    let registered = REGISTERED.get_or_init(|| {
        start()?;
        let audio =
            |subtype| MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Audio, guidSubtype: subtype };
        // SAFETY: it copies what it is told, and keeps the factory.
        unsafe {
            MFTRegisterLocal(
                &IClassFactory::from(Factory),
                &MFT_CATEGORY_AUDIO_DECODER,
                w!("Kadro's decoder for sounds"),
                MFT_ENUM_FLAG_SYNCMFT.0 as u32,
                Some(&CODED.map(audio)),
                Some(&[audio(MFAudioFormat_Float)]),
            )
        }
    });
    registered.clone()
}

/// Whether a coded sound comes by this decoder.
pub fn decodes(kind: &IMFMediaType) -> bool {
    subtype(kind).is_some_and(|subtype| CODED.contains(&subtype))
}

#[implement(IClassFactory)]
struct Factory;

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
        let decoder = IMFTransform::from(Transform(Mutex::default()));
        // SAFETY: both are the caller's, as `IClassFactory` has it.
        unsafe { decoder.query(wanted, object).ok() }
    }

    fn LockServer(&self, _lock: BOOL) -> Answer<()> {
        Ok(())
    }
}

/// What the player is told about samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Shape {
    rate: u32,
    speakers: u32,
}

impl Shape {
    fn of(sound: &Sound) -> Shape {
        Shape { rate: sound.rate, speakers: sound.speakers }
    }

    fn media_type(self) -> Result<IMFMediaType, Error> {
        let channels = self.speakers.count_ones();
        let sample = size_of::<f32>() as u32;
        // SAFETY: plain calls on an object of our own.
        unsafe {
            let kind = MFCreateMediaType()?;
            kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            kind.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
            kind.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
            kind.SetUINT32(&MF_MT_AUDIO_CHANNEL_MASK, self.speakers)?;
            kind.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, self.rate)?;
            kind.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, sample * 8)?;
            kind.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, sample * channels)?;
            kind.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, sample * channels * self.rate)?;
            kind.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            kind.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)?;
            Ok(kind)
        }
    }

    /// What a player may have it as: with all its speakers, or mixed for two. It takes
    /// the first that suits what is plugged in. Without the second Windows would mix,
    /// ten decibels quieter than its decoder for AAC does.
    fn offers(self) -> impl Iterator<Item = Shape> {
        let stereo = Shape { speakers: STEREO, ..self };
        [self].into_iter().chain((self.speakers.count_ones() > 2).then_some(stereo))
    }

    /// Whether a media type is this one, as far as it says anything.
    fn is(self, kind: &IMFMediaType) -> bool {
        subtype(kind) == Some(MFAudioFormat_Float)
            && number(kind, &MF_MT_AUDIO_NUM_CHANNELS) == Some(self.speakers.count_ones())
            && number(kind, &MF_MT_AUDIO_SAMPLES_PER_SECOND) == Some(self.rate)
    }
}

/// What a file says its sound is, and what most likely comes of it.
#[expect(non_upper_case_globals, reason = "they are Media Foundation's names")]
fn coded(kind: &IMFMediaType) -> Option<(Format, Shape)> {
    let data = data(kind)?;
    let channels = number(kind, &MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2);
    let rate = number(kind, &MF_MT_AUDIO_SAMPLES_PER_SECOND).filter(|&rate| rate > 0).unwrap_or(48_000);
    let format = match subtype(kind)? {
        MFAudioFormat_Dolby_AC3 | AC3_BY_NUMBER | MFAudioFormat_Dolby_DDPlus => Format::Ac3,
        MFAudioFormat_DTS_HD | MFAudioFormat_DTS_RAW | DTS_BY_NUMBER => Format::Dts,
        TRUEHD => Format::TrueHd,
        // Before the setup there is what `HEAACWAVEINFO` has behind its first part. That
        // begins with a number for how the frames come: 1 is with heads, and 3 in LATM.
        MFAudioFormat_AAC => Format::Aac { setup: data.get(12..)?.to_vec(), heads: matches!(data[0], 1 | 3) },
        // The heads say everything. What comes in LATM is called the same where there are
        // but a few seconds of it.
        MFAudioFormat_ADTS => Format::Aac { setup: Vec::new(), heads: true },
        MFAudioFormat_Opus => Format::Opus(data),
        MFAudioFormat_Vorbis => vorbis(&data)?,
        MFAudioFormat_FLAC | FLAC_IN_MP4 => Format::Flac { rate },
        MFAudioFormat_ALAC | ALAC_IN_MP4 => Format::Alac(data),
        MP2_IN_MP4 => matches!(object(&described(kind)?)?, 0x69 | 0x6b).then_some(Format::Mp2)?,
        subtype @ (PCM_IN_MP4 | FLOATS_IN_MP4) => {
            let described = described(kind)?;
            let [_, _, _, _, flags, bits] = *inside(&described, b"pcmC")?.first_chunk()?;
            let (float, big) = (subtype == FLOATS_IN_MP4, flags & 1 == 0);
            Format::Pcm(Pcm { rate, channels, bits: bits.into(), float, big })
        }
        subtype @ (MFAudioFormat_PCM | MFAudioFormat_Float) => {
            let bits = number(kind, &MF_MT_AUDIO_BITS_PER_SAMPLE)?;
            let big = text(kind, &NAME_IN_MATROSKA).is_some_and(|name| name.ends_with("/BIG"));
            Format::Pcm(Pcm { rate, channels, bits, float: subtype == MFAudioFormat_Float, big })
        }
        _ => return None,
    };
    // Opus is decoded at one rate, whatever it was made from.
    let rate = if matches!(format, Format::Opus(_)) { 48_000 } else { rate };
    let shape = Shape { rate, speakers: format.speakers(channels) };
    Some((format, shape))
}

/// Windows' own decoder for a sound, set up for it: only where that does it well.
#[expect(non_upper_case_globals, reason = "they are Media Foundation's names")]
fn theirs(kind: &IMFMediaType) -> Option<IMFTransform> {
    let subtype = subtype(kind)?;
    let most = match subtype {
        MFAudioFormat_AAC | MFAudioFormat_ADTS => 6,
        MFAudioFormat_Opus | MFAudioFormat_Vorbis | MFAudioFormat_MPEG | MFAudioFormat_MP3 => 2,
        // Those of FLAC and ALAC lose the time, or fall silent, where a sound has a gap.
        _ => return None,
    };
    if number(kind, &MF_MT_AUDIO_NUM_CHANNELS).is_some_and(|channels| channels > most) {
        return None;
    }
    // Of AAC that lists its speakers instead of having a number for them it makes nothing.
    let lists = |data: Vec<u8>| data.get(12..).and_then(kadro_aac::setting) == Some(0);
    if subtype == MFAudioFormat_AAC && data(kind).is_some_and(lists) {
        return None;
    }
    formats::theirs(MFT_CATEGORY_AUDIO_DECODER, MFMediaType_Audio, subtype).into_iter().find_map(|found| {
        // SAFETY: plain calls on objects that are there.
        unsafe {
            let decoder: IMFTransform = found.ActivateObject().ok()?;
            decoder.SetInputType(STREAM, kind, 0).ok()?;
            Some(decoder)
        }
    })
}

/// Whether the frames of a sound have heads, as those of AAC in transport streams do, or
/// come in LATM.
/// What the film says of such a sound may be made up, and it may become another.
fn has_heads(kind: &IMFMediaType) -> bool {
    matches!(coded(kind), Some((Format::Aac { heads: true, .. }, _)))
}

/// Whether Windows' decoder makes nothing of a packet of it: one that lists its speakers,
/// that has no word about them at all, or more than six.
fn is_beyond_theirs(packet: &[u8]) -> bool {
    let setting = match find(packet).and_then(|at| Head::read(&packet[at..])) {
        Some(head) => Some(head.setting),
        None => iter::successors(latm::first(packet), |(_, behind)| latm::first(behind))
            .find_map(|(frame, _)| kadro_aac::setting(&latm::told(frame)?.setup)),
    };
    setting.is_some_and(|setting| !(1..=6).contains(&setting))
}

/// What a file has for the decoder of a sound.
fn data(kind: &IMFMediaType) -> Option<Vec<u8>> {
    bytes(kind, &MF_MT_USER_DATA)
}

/// How an MP4 describes a sound: the box with that (`stsd`), as it is in the file.
fn described(kind: &IMFMediaType) -> Option<Vec<u8>> {
    bytes(kind, &MF_MT_MPEG4_SAMPLE_DESCRIPTION)
}

fn bytes(kind: &IMFMediaType, key: &GUID) -> Option<Vec<u8>> {
    // SAFETY: plain calls on an object that is there; the blob's length is its own.
    unsafe {
        let mut data = vec![0; kind.GetBlobSize(key).unwrap_or(0) as usize];
        if !data.is_empty() {
            kind.GetBlob(key, &mut data, None).ok()?;
        }
        Some(data)
    }
}

/// What is in one of the boxes of a description.
fn inside<'a>(described: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let at = described.windows(4).position(|letters| letters == name)?;
    described.get(at + 4..)
}

/// The number MPEG-4 has for a sound (`objectTypeIndication`).
fn object(described: &[u8]) -> Option<u8> {
    // A part begins with its kind and its length, which has up to four bytes: all but the
    // last with their highest bit.
    let part = |data: &'_ [u8], kind: u8| {
        let (first, rest) = data.split_first()?;
        let long = rest.iter().take(3).take_while(|byte| **byte >= 0x80).count();
        (*first == kind).then_some(1 + long + 1)
    };
    let data = inside(described, b"esds")?.get(4..)?;
    // Behind the head of the first, a number and what else there is, which is nothing.
    let data = data.get(part(data, 3)? + 3..)?;
    data.get(part(data, 4)?).copied()
}

fn subtype(kind: &IMFMediaType) -> Option<GUID> {
    // SAFETY: a plain call on an object that is there.
    unsafe { kind.GetGUID(&MF_MT_SUBTYPE) }.ok()
}

fn number(kind: &IMFMediaType, key: &GUID) -> Option<u32> {
    // SAFETY: a plain call on an object that is there.
    unsafe { kind.GetUINT32(key) }.ok()
}

/// Takes apart what Media Foundation has of Vorbis: `VORBISFORMAT2`, which ends with
/// the lengths of the three packets a file begins with, and these behind it.
fn vorbis(data: &[u8]) -> Option<Format> {
    let (lengths, mut rest) = data.get(12..)?.split_at_checked(12)?;
    let mut packets = lengths.as_chunks().0.iter().map(|length| {
        let (packet, others) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
        rest = others;
        Some(packet.to_vec())
    });
    let (head, _names, setup) = (packets.next()??, packets.next()??, packets.next()??);
    Some(Format::Vorbis { head, setup })
}

fn text(kind: &IMFMediaType, key: &GUID) -> Option<String> {
    // SAFETY: the buffer has room for the text and the zero behind it.
    unsafe {
        let mut text = vec![0; kind.GetStringLength(key).ok()? as usize + 1];
        kind.GetString(key, &mut text, None).ok()?;
        text.pop();
        String::from_utf16(&text).ok()
    }
}

#[implement(IMFTransform)]
struct Transform(Mutex<State>);

#[derive(Default)]
struct State {
    /// Windows' decoder, if that does the work: then there is nothing else here, but for
    /// whether it has to be watched if the packets become others.
    theirs: Option<IMFTransform>,
    watched: bool,
    /// Then there is silence once it has given all it has.
    silence: Range<i64>,
    input: Option<(IMFMediaType, Decoder)>,
    /// What the packets have as their [`SETUP`] now.
    setup: Option<Vec<u8>>,
    /// What comes next, as far as is known, and what the player has it as.
    coming: Option<Shape>,
    agreed: Option<Shape>,
    /// A stretch that is not long enough yet, and those that are.
    open: Option<Sound>,
    ready: VecDeque<Sound>,
    /// What comes next does not go on where the last one ended.
    torn: bool,
}

// SAFETY: what Media Foundation hands out may be used from any thread.
unsafe impl Send for State {}

impl State {
    fn new(kind: &IMFMediaType) -> Option<State> {
        let Some(theirs) = theirs(kind) else {
            return State::ours(kind, None);
        };
        Some(State { theirs: Some(theirs), watched: has_heads(kind), ..State::default() })
    }

    fn ours(kind: &IMFMediaType, setup: Option<Vec<u8>>) -> Option<State> {
        let (format, shape) = coded(kind)?;
        let format = setup.clone().map_or(format, |setup| Format::Aac { setup, heads: false });
        let input = Some((kind.clone(), Decoder::new(format)?));
        Some(State { input, setup, coming: Some(shape), torn: true, ..State::default() })
    }

    /// Goes on with packets that have this [`SETUP`]. Windows' decoder is left out from here on:
    /// it makes nothing of them.
    fn turn(&mut self, setup: Option<Vec<u8>>) {
        let had = mem::take(self);
        let kind = match (&had.theirs, &had.input) {
            // SAFETY: a plain call on an object that is there.
            (Some(theirs), _) => unsafe { theirs.GetInputCurrentType(STREAM) }.ok(),
            (None, input) => input.as_ref().map(|(kind, _)| kind.clone()),
        };
        *self = match kind.and_then(|kind| State::ours(&kind, setup.clone())) {
            // The player agreed on something with the other. It has to ask again.
            Some(ours) if had.theirs.is_some() => State { agreed: Some(Shape::default()), ..ours },
            Some(ours) => State { coming: had.coming, agreed: had.agreed, open: had.open, ..ours },
            None => {
                log::warn!("nothing decodes what the sound has become");
                State { setup, watched: false, ..had }
            }
        };
    }

    fn forget(&mut self) {
        if let Some((_, decoder)) = &mut self.input {
            decoder.reset();
        }
        self.open = None;
        self.ready.clear();
        self.torn = true;
    }

    /// For so long there is nothing in the sound.
    fn hush(&mut self, when: Range<i64>) {
        if let (Some((_, decoder)), Some(shape)) = (&mut self.input, self.coming) {
            decoder.reset();
            let samples = vec![0.0; samples(&when, shape.rate) * shape.speakers.count_ones() as usize];
            self.gather(Sound { time: when.start, rate: shape.rate, speakers: shape.speakers, samples });
        }
    }

    fn gather(&mut self, sound: Sound) {
        let follows = |open: &Sound| {
            Shape::of(open) == Shape::of(&sound) && (open.time + open.length() - sound.time).abs() <= 1
        };
        match &mut self.open {
            Some(open) if follows(open) => open.samples.extend(sound.samples),
            open => {
                let before = open.replace(sound);
                self.ready.extend(before);
            }
        }
        if self.open.as_ref().is_some_and(|open| open.length() >= ENOUGH) {
            self.close();
        }
    }

    fn close(&mut self) {
        self.ready.extend(self.open.take());
    }
}

impl Transform {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes in that there is nothing in the sound for so long.
    fn hush(&self, stream: u32, silence: Range<i64>) -> Answer<()> {
        the(stream)?;
        let mut state = self.state();
        if !state.silence.is_empty() || !state.ready.is_empty() {
            return Err(MF_E_NOTACCEPTING.into());
        }
        let Some(theirs) = state.theirs.clone() else {
            state.hush(silence);
            return Ok(());
        };
        state.silence = silence;
        drop(state);
        // What it still has comes before that.
        // SAFETY: a plain call on an object that is there.
        unsafe { theirs.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0) }
    }
}

/// How many samples of each channel a stretch has.
fn samples(when: &Range<i64>, rate: u32) -> usize {
    ((when.end - when.start).max(0) * i64::from(rate) / SECOND) as usize
}

/// How long there is silence, if a packet says no more than that.
fn silence(packet: &IMFSample) -> Option<Range<i64>> {
    // SAFETY: plain calls on an object that is there.
    unsafe {
        packet.GetUINT32(&SILENCE).ok()?;
        let begins = packet.GetSampleTime().ok()?;
        Some(begins..begins + packet.GetSampleDuration().ok()?)
    }
}

/// See [`SETUP`].
fn setup(packet: &IMFSample) -> Option<Vec<u8>> {
    // SAFETY: plain calls on an object that is there; the blob's length is its own.
    unsafe {
        let mut setup = vec![0; packet.GetBlobSize(&SETUP).ok()? as usize];
        packet.GetBlob(&SETUP, &mut setup, None).ok()?;
        Some(setup)
    }
}

/// Fills a sample of the player's with silence, in the form `kind` has. Takes away from the
/// stretch as much as there is room for.
fn fill(sample: &IMFSample, kind: &IMFMediaType, silence: &mut Range<i64>) -> Answer<()> {
    let rate = number(kind, &MF_MT_AUDIO_SAMPLES_PER_SECOND).filter(|&rate| rate > 0);
    let block = number(kind, &MF_MT_AUDIO_BLOCK_ALIGNMENT).filter(|&block| block > 0);
    let (rate, block) = rate.zip(block).ok_or(MF_E_INVALIDMEDIATYPE)?;
    // SAFETY: the buffer is locked while it is written to, as far as it goes.
    unsafe {
        let buffer = sample.GetBufferByIndex(0)?;
        let (mut to, mut room) = (std::ptr::null_mut(), 0);
        buffer.Lock(&mut to, Some(&mut room), None)?;
        let all = samples(silence, rate);
        let count = all.min((room / block) as usize);
        let bytes = count * block as usize;
        to.write_bytes(0, bytes);
        buffer.Unlock()?;
        buffer.SetCurrentLength(bytes as u32)?;
        let lasts = count as i64 * SECOND / i64::from(rate);
        sample.SetSampleTime(silence.start)?;
        sample.SetSampleDuration(lasts)?;
        silence.start = if count == all { silence.end } else { silence.start + lasts };
    }
    Ok(())
}

fn the(stream: u32) -> Answer<()> {
    if stream == STREAM { Ok(()) } else { Err(MF_E_INVALIDSTREAMNUMBER.into()) }
}

/// Leaves a call to Windows' decoder, if that does the work.
macro_rules! or_theirs {
    ($self:ident.$call:ident($($with:expr),*)) => {
        let theirs = $self.state().theirs.clone();
        if let Some(theirs) = theirs {
            // SAFETY: what the caller gives goes on as it is.
            return unsafe { theirs.$call($($with),*) };
        }
    };
}

/// The interface's own words are at
/// <https://learn.microsoft.com/windows/win32/medfound/basic-mft-processing-model>.
impl IMFTransform_Impl for Transform_Impl {
    fn GetStreamLimits(
        &self,
        least_in: *mut u32,
        most_in: *mut u32,
        least_out: *mut u32,
        most_out: *mut u32,
    ) -> Answer<()> {
        for number in [least_in, most_in, least_out, most_out] {
            // SAFETY: the caller's.
            unsafe { number.write(1) };
        }
        Ok(())
    }

    fn GetStreamCount(&self, inputs: *mut u32, outputs: *mut u32) -> Answer<()> {
        // SAFETY: the caller's.
        unsafe {
            inputs.write(1);
            outputs.write(1);
        }
        Ok(())
    }

    /// They are counted from 0.
    fn GetStreamIDs(&self, _: u32, _: *mut u32, _: u32, _: *mut u32) -> Answer<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetInputStreamInfo(&self, stream: u32, info: *mut MFT_INPUT_STREAM_INFO) -> Answer<()> {
        or_theirs!(self.GetInputStreamInfo(stream, info));
        the(stream)?;
        let flags = MFT_INPUT_STREAM_WHOLE_SAMPLES.0 as u32;
        // SAFETY: the caller's.
        unsafe { info.write(MFT_INPUT_STREAM_INFO { dwFlags: flags, ..Default::default() }) };
        Ok(())
    }

    fn GetOutputStreamInfo(&self, stream: u32) -> Answer<MFT_OUTPUT_STREAM_INFO> {
        or_theirs!(self.GetOutputStreamInfo(stream));
        the(stream)?;
        let flags = MFT_OUTPUT_STREAM_WHOLE_SAMPLES.0 | MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0;
        Ok(MFT_OUTPUT_STREAM_INFO { dwFlags: flags as u32, ..Default::default() })
    }

    fn GetAttributes(&self) -> Answer<IMFAttributes> {
        or_theirs!(self.GetAttributes());
        Err(E_NOTIMPL.into())
    }

    fn GetInputStreamAttributes(&self, stream: u32) -> Answer<IMFAttributes> {
        or_theirs!(self.GetInputStreamAttributes(stream));
        Err(E_NOTIMPL.into())
    }

    fn GetOutputStreamAttributes(&self, stream: u32) -> Answer<IMFAttributes> {
        or_theirs!(self.GetOutputStreamAttributes(stream));
        Err(E_NOTIMPL.into())
    }

    fn DeleteInputStream(&self, _: u32) -> Answer<()> {
        Err(E_NOTIMPL.into())
    }

    fn AddInputStreams(&self, _: u32, _: *const u32) -> Answer<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetInputAvailableType(&self, stream: u32, index: u32) -> Answer<IMFMediaType> {
        the(stream)?;
        let subtype = CODED.get(index as usize).ok_or(MF_E_NO_MORE_TYPES)?;
        // SAFETY: plain calls on an object of our own.
        unsafe {
            let kind = MFCreateMediaType()?;
            kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            kind.SetGUID(&MF_MT_SUBTYPE, subtype)?;
            Ok(kind)
        }
    }

    fn GetOutputAvailableType(&self, stream: u32, index: u32) -> Answer<IMFMediaType> {
        or_theirs!(self.GetOutputAvailableType(stream, index));
        the(stream)?;
        let coming = self.state().coming.ok_or(MF_E_TRANSFORM_TYPE_NOT_SET)?;
        coming.offers().nth(index as usize).ok_or(MF_E_NO_MORE_TYPES)?.media_type()
    }

    fn SetInputType(&self, stream: u32, kind: Ref<IMFMediaType>, flags: u32) -> Answer<()> {
        the(stream)?;
        let state = match kind.as_ref() {
            Some(kind) => State::new(kind).ok_or(MF_E_INVALIDMEDIATYPE)?,
            None => State::default(),
        };
        if flags & MFT_SET_TYPE_TEST_ONLY.0 as u32 == 0 {
            *self.state() = state;
        }
        Ok(())
    }

    fn SetOutputType(&self, stream: u32, kind: Ref<IMFMediaType>, flags: u32) -> Answer<()> {
        or_theirs!(self.SetOutputType(stream, kind.as_ref(), flags));
        the(stream)?;
        let mut state = self.state();
        let agreed = match kind.as_ref() {
            Some(kind) => {
                let mut offers = state.coming.ok_or(MF_E_TRANSFORM_TYPE_NOT_SET)?.offers();
                Some(offers.find(|offer| offer.is(kind)).ok_or(MF_E_INVALIDMEDIATYPE)?)
            }
            None => None,
        };
        if flags & MFT_SET_TYPE_TEST_ONLY.0 as u32 == 0 {
            log::debug!("the player has the sound as {agreed:x?}");
            state.agreed = agreed;
        }
        Ok(())
    }

    fn GetInputCurrentType(&self, stream: u32) -> Answer<IMFMediaType> {
        or_theirs!(self.GetInputCurrentType(stream));
        the(stream)?;
        let state = self.state();
        let (kind, _) = state.input.as_ref().ok_or(MF_E_TRANSFORM_TYPE_NOT_SET)?;
        Ok(kind.clone())
    }

    fn GetOutputCurrentType(&self, stream: u32) -> Answer<IMFMediaType> {
        or_theirs!(self.GetOutputCurrentType(stream));
        the(stream)?;
        self.state().agreed.ok_or(MF_E_TRANSFORM_TYPE_NOT_SET)?.media_type()
    }

    fn GetInputStatus(&self, stream: u32) -> Answer<u32> {
        if !self.state().silence.is_empty() {
            return Ok(0);
        }
        or_theirs!(self.GetInputStatus(stream));
        the(stream)?;
        let accepts = self.state().ready.is_empty();
        Ok(if accepts { MFT_INPUT_STATUS_ACCEPT_DATA.0 as u32 } else { 0 })
    }

    fn GetOutputStatus(&self) -> Answer<u32> {
        let is_silent = !self.state().silence.is_empty();
        if !is_silent {
            or_theirs!(self.GetOutputStatus());
        }
        let waits = is_silent || !self.state().ready.is_empty();
        Ok(if waits { MFT_OUTPUT_STATUS_SAMPLE_READY.0 as u32 } else { 0 })
    }

    fn SetOutputBounds(&self, _: i64, _: i64) -> Answer<()> {
        Err(E_NOTIMPL.into())
    }

    fn ProcessEvent(&self, stream: u32, event: Ref<IMFMediaEvent>) -> Answer<()> {
        or_theirs!(self.ProcessEvent(stream, event.as_ref()));
        Err(E_NOTIMPL.into())
    }

    fn ProcessMessage(&self, message: MFT_MESSAGE_TYPE, about: usize) -> Answer<()> {
        if message == MFT_MESSAGE_COMMAND_FLUSH {
            self.state().silence = 0..0;
        }
        or_theirs!(self.ProcessMessage(message, about));
        match message {
            MFT_MESSAGE_COMMAND_FLUSH => self.state().forget(),
            MFT_MESSAGE_COMMAND_DRAIN => self.state().close(),
            _ => {}
        }
        Ok(())
    }

    fn ProcessInput(&self, stream: u32, packet: Ref<IMFSample>, flags: u32) -> Answer<()> {
        if let Some(silence) = packet.as_ref().and_then(silence) {
            return self.hush(stream, silence);
        }
        let mut state = self.state();
        if !state.silence.is_empty() || !state.ready.is_empty() {
            return Err(MF_E_NOTACCEPTING.into());
        }
        if let Some(packet) = packet.as_ref() {
            let setup = setup(packet);
            if setup != state.setup || state.watched && with_bytes(packet, is_beyond_theirs)? {
                log::debug!("the sound is another from here on: {setup:02x?}");
                state.turn(setup);
            }
        }
        drop(state);
        or_theirs!(self.ProcessInput(stream, packet.as_ref(), flags));
        the(stream)?;
        let packet = packet.ok()?;
        let mut state = self.state();
        let (_, decoder) = state.input.as_mut().ok_or(MF_E_TRANSFORM_TYPE_NOT_SET)?;
        // SAFETY: a plain call on an object that is there.
        let time = unsafe { packet.GetSampleTime() }.ok();
        for sound in with_bytes(packet, |bytes| decoder.decode(bytes, time))? {
            state.gather(sound);
        }
        Ok(())
    }

    fn ProcessOutput(
        &self,
        flags: u32,
        count: u32,
        buffers: *mut MFT_OUTPUT_DATA_BUFFER,
        status: *mut u32,
    ) -> Answer<()> {
        let theirs = self.state().theirs.clone();
        if let Some(theirs) = theirs {
            // SAFETY: what the caller gives goes on as it is.
            let buffers = unsafe { slice::from_raw_parts_mut(buffers, count as usize) };
            // SAFETY: the same.
            let given = unsafe { theirs.ProcessOutput(flags, buffers, status) };
            let mut state = self.state();
            let has_none = |error: &Error| error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT;
            if state.silence.is_empty() || !given.as_ref().is_err_and(has_none) {
                return given;
            }
            // SAFETY: plain calls on an object that is there.
            let kind = unsafe {
                // Some of them would give a little more of the last packet with the next one.
                theirs.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0)?;
                theirs.GetOutputCurrentType(STREAM)?
            };
            let buffer = buffers.first_mut().ok_or(E_INVALIDARG)?;
            // The other said that there is nothing in it.
            buffer.dwStatus = 0;
            // Some of them bring their own samples.
            if buffer.pSample.is_none() {
                buffer.pSample = ManuallyDrop::new(Some(with_room(MOST)?));
            }
            let sample = (*buffer.pSample).as_ref().ok_or(E_INVALIDARG)?;
            return fill(sample, &kind, &mut state.silence);
        }
        if count != 1 {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: the caller's, and there is one.
        let buffer = unsafe {
            status.write(0);
            &mut *buffers
        };
        buffer.dwStatus = 0;
        let mut state = self.state();
        let next = state.ready.front().ok_or(MF_E_TRANSFORM_NEED_MORE_INPUT)?;
        let shape = Shape::of(next);
        let agreed = state.agreed.ok_or(MF_E_TRANSFORM_TYPE_NOT_SET)?;
        // It was offered more, and has two speakers.
        let mixes = agreed.speakers == STEREO && state.coming != state.agreed;
        let sample = if agreed == shape {
            sample(next, state.torn)?
        } else if mixes && agreed.rate == shape.rate {
            sample(&next.stereo(), state.torn)?
        } else {
            // The player asks what it is now, and agrees to that.
            log::debug!("the sound is {shape:x?} from here on");
            state.coming = Some(shape);
            state.agreed = None;
            buffer.dwStatus = MFT_OUTPUT_DATA_BUFFER_FORMAT_CHANGE.0 as u32;
            return Err(MF_E_TRANSFORM_STREAM_CHANGE.into());
        };
        state.ready.pop_front();
        state.torn = false;
        buffer.pSample = ManuallyDrop::new(Some(sample));
        Ok(())
    }
}

/// What comes of the bytes of a sample.
fn with_bytes<T>(sample: &IMFSample, make: impl FnOnce(&[u8]) -> T) -> Result<T, Error> {
    // SAFETY: the buffer is locked while its bytes are read, and has as many as it says.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut bytes, mut length) = (std::ptr::null_mut(), 0);
        buffer.Lock(&mut bytes, None, Some(&mut length))?;
        let made = make(slice::from_raw_parts(bytes, length as usize));
        buffer.Unlock()?;
        Ok(made)
    }
}

/// A sample with room for so many bytes.
fn with_room(bytes: usize) -> Result<IMFSample, Error> {
    // SAFETY: plain calls on objects of our own.
    unsafe {
        let sample = MFCreateSample()?;
        sample.AddBuffer(&MFCreateMemoryBuffer(bytes as u32)?)?;
        Ok(sample)
    }
}

fn sample(sound: &Sound, torn: bool) -> Result<IMFSample, Error> {
    let bytes = size_of_val(&sound.samples[..]);
    let sample = with_room(bytes)?;
    // SAFETY: the buffer is as long as the samples, and locked while they are
    // written.
    unsafe {
        let buffer = sample.GetBufferByIndex(0)?;
        let mut to = std::ptr::null_mut();
        buffer.Lock(&mut to, None, None)?;
        to.copy_from_nonoverlapping(sound.samples.as_ptr().cast(), bytes);
        buffer.Unlock()?;
        buffer.SetCurrentLength(bytes as u32)?;
        sample.SetSampleTime(sound.time)?;
        sample.SetSampleDuration(sound.length())?;
        if torn {
            sample.SetUINT32(&MFSampleExtension_Discontinuity, 1)?;
        }
        Ok(sample)
    }
}
