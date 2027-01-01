//! Which streams of a film are played, and which of them cannot be.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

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
#[derive(Clone, Default)]
pub(crate) struct Choice(Arc<Mutex<Chosen>>);

#[derive(Default)]
struct Chosen {
    sound: Option<usize>,
    /// The pipeline is open, and before that: what it was told.
    open: bool,
    told: Option<Option<usize>>,
}

impl Choice {
    pub(crate) fn set(&self, sound: usize) {
        self.lock().sound = Some(sound);
    }

    pub(crate) fn get(&self) -> Option<usize> {
        self.lock().sound
    }

    /// What to answer the pipeline. While it opens it asks about one stream
    /// after the other, several times over. Were another sound chosen in the
    /// middle of that, it would hear yes for both, and GStreamer 1.24 then
    /// waits for ever. So that one has to wait until the pipeline is open.
    fn answer(&self) -> Option<usize> {
        let mut chosen = self.lock();
        let sound = chosen.sound;
        if chosen.open { sound } else { *chosen.told.get_or_insert(sound) }
    }

    /// The pipeline is open now, or begins to open anew.
    pub(crate) fn set_open(&self, open: bool) {
        let mut chosen = self.lock();
        chosen.open = open;
        chosen.told = None;
    }

    fn lock(&self) -> MutexGuard<'_, Chosen> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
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
        Some(i32::from(is_wanted(&all, &stream, choice.as_ref().map(Choice::answer))).to_value())
    });
}

/// Whether to ask for `stream` of `all`.
///
/// Not when nothing here decodes it: GStreamer finds that out by itself, but
/// asks once more in the meantime, and version 1.24 then waits for it for good.
/// Where there is nothing else to play, it is the one to fail with.
fn is_wanted(all: &[gst::Stream], stream: &gst::Stream, sound: Option<Option<usize>>) -> bool {
    if !stream.stream_type().intersects(gst::StreamType::VIDEO | gst::StreamType::AUDIO) {
        return false;
    }
    let best = best(all, sound);
    if best.iter().any(can_decode) {
        best.contains(stream) && can_decode(stream)
    } else {
        best.first() == Some(stream)
    }
}

/// The picture of `all` that is to be played, if it can be, and the sound with
/// this number where one is wanted at all.
fn best(all: &[gst::Stream], sound: Option<Option<usize>>) -> Vec<gst::Stream> {
    let first = |kind| {
        let same = || all.iter().filter(|stream| stream.stream_type().contains(kind));
        // Where nothing plays any of them, the first is the one to complain about.
        same().find(|stream| can_decode(stream)).or_else(|| same().next()).cloned()
    };
    let sound = sound.and_then(|number| {
        let chosen = number.and_then(|number| in_file_order(all).into_iter().nth(number));
        chosen.filter(can_decode).or_else(|| first(gst::StreamType::AUDIO))
    });
    first(gst::StreamType::VIDEO).into_iter().chain(sound).collect()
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
            language: tags
                .as_ref()
                .and_then(|tags| tags.get::<gst::tags::LanguageCode>().map(|tag| tag.get().to_owned())),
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
pub(crate) fn can_decode(stream: &gst::Stream) -> bool {
    let Some(caps) = stream.caps() else {
        // Nobody knows yet.
        return true;
    };
    let raw = caps.structure(0).is_some_and(|format| format.name().ends_with("/x-raw"));
    raw || gst::ElementFactory::factories_with_type(gst::ElementFactoryType::DECODER, gst::Rank::MARGINAL)
        .iter()
        .any(|decoder| decoder.can_sink_any_caps(&caps))
}

/// What of a film cannot be played here.
#[derive(Default)]
pub(crate) struct Lacking(Vec<gst::Caps>);

impl Lacking {
    /// Goes through the streams of a film for what [`pick`] had to leave out.
    pub(crate) fn look_through(&mut self, all: &[gst::Stream], choice: &Choice) {
        for stream in best(all, Some(choice.get())) {
            if let Some(format) = stream.caps()
                && !can_decode(&stream)
            {
                self.add(format);
            }
        }
    }

    /// Takes in a message of the pipeline, which may tell of a stream that no
    /// decoder took in the end.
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
            self.add(format);
        }
    }

    fn add(&mut self, format: gst::Caps) {
        let name = name_of(&format);
        if self.0.iter().all(|known| name_of(known) != name) {
            log::warn!("nothing here decodes {name}: {format}");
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A film with streams of these formats.
    fn film(formats: &[&str]) -> Vec<gst::Stream> {
        gst::init().unwrap();
        let stream = |(number, format): (usize, &&str)| {
            let kind = match format.split_once('/').unwrap().0 {
                "video" => gst::StreamType::VIDEO,
                "audio" => gst::StreamType::AUDIO,
                _ => gst::StreamType::TEXT,
            };
            let caps = gst::Caps::new_empty_simple(*format);
            let flags = gst::StreamFlags::empty();
            gst::Stream::new(Some(&format!("{number:03}")), Some(&caps), kind, flags)
        };
        formats.iter().enumerate().map(stream).collect()
    }

    fn asked_for(film: &[gst::Stream], choice: Option<&Choice>) -> Vec<bool> {
        film.iter().map(|stream| is_wanted(film, stream, choice.map(Choice::get))).collect()
    }

    fn lacking(film: &[gst::Stream], choice: &Choice) -> Vec<String> {
        let mut lacking = Lacking::default();
        lacking.look_through(film, choice);
        lacking.0.iter().map(name_of).collect()
    }

    // `x-raw` needs no decoder: it plays whatever is installed.

    #[test]
    fn a_picture_and_a_sound_are_asked_for() {
        let film = film(&["video/x-raw", "audio/x-raw", "audio/x-raw", "text/x-raw"]);
        let choice = Choice::default();
        assert_eq!(asked_for(&film, Some(&choice)), [true, true, false, false]);
        assert_eq!(asked_for(&film, None), [true, false, false, false]);
        choice.set(1);
        assert_eq!(asked_for(&film, Some(&choice)), [true, false, true, false]);
        assert!(lacking(&film, &choice).is_empty());
    }

    #[test]
    fn a_sound_chosen_while_a_film_opens_waits_until_it_is_open() {
        let film = film(&["video/x-raw", "audio/x-raw", "audio/x-raw"]);
        let choice = Choice::default();
        let ask = |stream: &gst::Stream| is_wanted(&film, stream, Some(choice.answer()));
        let ask_all = || film.iter().map(ask).collect::<Vec<_>>();
        assert!(ask(&film[1]));
        choice.set(1);
        assert!(!ask(&film[2]), "both at once");
        assert_eq!(ask_all(), [true, true, false]);
        choice.set_open(true);
        assert_eq!(ask_all(), [true, false, true]);
        // Opened anew, it begins with the last one.
        choice.set_open(false);
        assert_eq!(ask_all(), [true, false, true]);
        choice.set(0);
        assert_eq!(ask_all(), [true, false, true]);
    }

    #[test]
    fn what_nothing_decodes_is_told_of_and_not_asked_for() {
        let choice = Choice::default();
        let unheard = film(&["video/x-raw", "audio/x-kadro", "audio/x-other"]);
        assert_eq!(asked_for(&unheard, Some(&choice)), [true, false, false]);
        assert_eq!(lacking(&unheard, &choice), ["KADRO"]);
        let unseen = film(&["video/x-kadro", "audio/x-kadro", "audio/x-raw"]);
        assert_eq!(asked_for(&unseen, Some(&choice)), [false, false, true]);
        assert_eq!(lacking(&unseen, &choice), ["KADRO"]);
        // A choice of what cannot be heard is none.
        choice.set(0);
        assert_eq!(asked_for(&unseen, Some(&choice)), [false, false, true]);
    }

    #[test]
    fn a_film_of_which_nothing_plays_fails_with_one_of_its_streams() {
        let film = film(&["audio/x-kadro", "video/x-other", "video/x-kadro"]);
        let choice = Choice::default();
        assert_eq!(asked_for(&film, Some(&choice)), [false, true, false]);
        assert_eq!(asked_for(&film, None), [false, true, false]);
        assert_eq!(lacking(&film, &choice), ["OTHER", "KADRO"]);
    }
}
