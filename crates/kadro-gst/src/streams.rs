//! Which streams of a film are played, and which of them cannot be.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use gst::prelude::*;

use crate::{decoders, facts::name_of};

/// One of the sounds of a film.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sound {
    /// The name of its format: `AAC`.
    pub codec: String,
    /// How many channels it has, where that is known before it plays.
    pub channels: Option<u32>,
    /// As the file has it: `jpn`, `en`.
    pub language: Option<String>,
    /// What its maker called it.
    pub title: Option<String>,
    /// Something here decodes it.
    pub playable: bool,
    /// It is the one that plays.
    pub on: bool,
}

/// The sound to play, by its number among those of the film. Threads of the
/// pipeline ask for it.
#[derive(Clone)]
pub(crate) struct Choice(Arc<AtomicUsize>);

impl Default for Choice {
    fn default() -> Self {
        Choice(Arc::new(AtomicUsize::new(usize::MAX)))
    }
}

impl Choice {
    pub(crate) fn set(&self, sound: usize) {
        self.0.store(sound, Ordering::Relaxed);
    }

    pub(crate) fn get(&self) -> Option<usize> {
        Some(self.0.load(Ordering::Relaxed)).filter(|sound| *sound != usize::MAX)
    }
}

/// Has `playbin` take a picture and a sound, and nothing else: the sound of
/// `choice`, and otherwise the first of each that can be decoded here. Without
/// a `choice` only the picture is wanted.
///
/// By itself it takes the first of each kind, whether or not anything here
/// knows its format, and a text among them. Kadro reads texts itself, and a
/// film can wait for ever for one: nothing plays before each stream has begun,
/// a text may begin after half a minute, and until then the sound and the
/// picture fill the queues that come before it.
pub(crate) fn pick(playbin: &gst::Element, choice: Option<&Choice>) {
    // The element that asks is in there from the start.
    let source = decoders::find(playbin, |element| {
        element.factory().is_some_and(|factory| factory.name() == "uridecodebin3")
    });
    let Some(source) = source else {
        log::warn!("the first streams play, whatever they are");
        return;
    };
    let choice = choice.cloned();
    // It goes by the answers only when there is one for every stream.
    source.connect("select-stream", false, move |args| {
        let collection = args.get(1)?.get::<gst::StreamCollection>().ok()?;
        let stream = args.get(2)?.get::<gst::Stream>().ok()?;
        let all: Vec<_> = collection.iter().collect();
        Some(i32::from(is_wanted(&all, &stream, choice.as_ref())).to_value())
    });
}

/// Whether `stream` is one to play of `all`.
fn is_wanted(all: &[gst::Stream], stream: &gst::Stream, choice: Option<&Choice>) -> bool {
    let kind = stream.stream_type();
    if kind.contains(gst::StreamType::AUDIO) {
        let Some(choice) = choice else {
            return false;
        };
        let chosen = choice.get().and_then(|sound| in_file_order(all).into_iter().nth(sound));
        if let Some(chosen) = chosen {
            return &chosen == stream;
        }
    } else if !kind.contains(gst::StreamType::VIDEO) {
        return false;
    }
    let same = || all.iter().filter(|other| other.stream_type() == kind);
    // Where nothing plays any of them, the first is the one to complain about.
    let best = same().find(|stream| can_decode(stream)).or_else(|| same().next());
    best == Some(stream)
}

/// The sounds among `all` as the file has them. GStreamer puts those first
/// that are to play unless the user wants another.
pub(crate) fn in_file_order(all: &[gst::Stream]) -> Vec<gst::Stream> {
    let sounds = all.iter().filter(|stream| stream.stream_type().contains(gst::StreamType::AUDIO));
    let mut sounds: Vec<_> = sounds.cloned().collect();
    sounds.sort_by_key(|stream| stream.stream_id());
    sounds
}

/// What there is to hear, where `playing` are the streams that play.
pub(crate) fn sounds(all: &[gst::Stream], playing: &[gst::Stream]) -> Vec<Sound> {
    let told = |stream: gst::Stream| {
        let tags = stream.tags();
        let caps = stream.caps();
        let channels = caps.as_ref().and_then(|caps| caps.structure(0)?.get::<i32>("channels").ok());
        Sound {
            codec: caps.as_ref().map(name_of).unwrap_or_default(),
            channels: channels.and_then(|channels| u32::try_from(channels).ok()),
            language: tags.as_ref().and_then(|tags| {
                tags.get::<gst::tags::LanguageCode>().map(|tag| tag.get().to_owned())
            }),
            title: tags
                .as_ref()
                .and_then(|tags| tags.get::<gst::tags::Title>().map(|tag| tag.get().to_owned())),
            playable: can_decode(&stream),
            on: playing.contains(&stream),
        }
    };
    in_file_order(all).into_iter().map(told).collect()
}

/// Whether anything here takes what is in `stream`.
fn can_decode(stream: &gst::Stream) -> bool {
    let Some(caps) = stream.caps() else {
        // Nobody knows yet.
        return true;
    };
    let raw = caps.structure(0).is_some_and(|format| format.name().ends_with("/x-raw"));
    raw || gst::ElementFactory::factories_with_type(
        gst::ElementFactoryType::DECODER,
        gst::Rank::MARGINAL,
    )
    .iter()
    .any(|decoder| decoder.can_sink_any_caps(&caps))
}

/// What of a film cannot be played here.
#[derive(Default)]
pub(crate) struct Lacking(Vec<gst::Caps>);

impl Lacking {
    /// Takes in a message of the pipeline, which may tell of such a stream.
    pub(crate) fn hear(&mut self, message: &gst::Message) {
        if !gst_pbutils::MissingPluginMessage::is(message) {
            return;
        }
        let Some(told) = message.structure() else {
            return;
        };
        if told.get::<&str>("type") == Ok("decoder")
            && let Ok(format) = told.get::<gst::Caps>("detail")
        {
            log::warn!("nothing here decodes {format}");
            self.0.push(format);
        }
    }

    /// The name of the first format whose kind is one of `kinds`.
    pub(crate) fn name(&self, kinds: &[&str]) -> Option<String> {
        let of_kind = |format: &&gst::Caps| {
            let name = format.structure(0).map(|format| format.name().as_str());
            name.is_some_and(|name| kinds.iter().any(|kind| name.starts_with(kind)))
        };
        self.0.iter().find(of_kind).map(name_of)
    }
}
