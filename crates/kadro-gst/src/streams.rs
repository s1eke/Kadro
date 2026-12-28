//! Which streams of a film are played, and which of them cannot be.

use gst::prelude::*;

use crate::{decoders, facts::name_of};

/// Has `playbin` take streams that can be decoded here.
///
/// By itself it takes the first of each kind: a film whose first sound has a
/// format nothing here knows plays in silence, whatever other sound it has.
pub(crate) fn pick(playbin: &gst::Element) {
    // The element that asks is in there from the start.
    let source = decoders::find(playbin, |element| {
        element.factory().is_some_and(|factory| factory.name() == "uridecodebin3")
    });
    let Some(source) = source else {
        log::warn!("the first streams play, whatever they are");
        return;
    };
    source.connect("select-stream", false, |args| {
        let collection = args.get(1)?.get::<gst::StreamCollection>().ok()?;
        let stream = args.get(2)?.get::<gst::Stream>().ok()?;
        let answer = match wanted(&collection.iter().collect::<Vec<_>>(), &stream) {
            Some(true) => 1,
            Some(false) => 0,
            None => -1,
        };
        Some(answer.to_value())
    });
}

/// Whether `stream` is one to play of `all`. `None` leaves it to GStreamer.
fn wanted(all: &[gst::Stream], stream: &gst::Stream) -> Option<bool> {
    let kind = stream.stream_type();
    let same = || all.iter().filter(|other| other.stream_type() == kind);
    let first = same().next()?;
    if same().nth(1).is_none() || can_decode(first) {
        return None;
    }
    // Nothing plays any of them: the first is the one to complain about.
    let best = same().find(|stream| can_decode(stream))?;
    Some(best == stream)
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
