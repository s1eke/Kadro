//! The sounds of a video: which there are, and which of them plays.
//!
//! `Video` knows of none of this. On Linux the player behind it is Kadro's, on
//! Android and Windows the system's lets itself be asked. On Apple's systems there is
//! no way to it, and the list stays empty.

use kadro_stream::{
    Contents,
    index::tracks::{Kind, Sound, Track},
};
use nsh_core::prelude::*;

use crate::facts::SoundFacts;

/// One of the sounds of a video.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct SoundTrack {
    /// Its place among them: for `Player.chooseSound`, and to remember the
    /// choice by.
    pub number: u32,
    /// The name of its format: `AC-3`.
    pub codec: String,
    #[prop(nullable)]
    pub channels: Option<u32>,
    /// A BCP 47 tag, when the video tells.
    #[prop(nullable)]
    pub language: Option<String>,
    /// What its maker called it.
    #[prop(nullable)]
    pub title: Option<String>,
    /// Something on this device decodes it.
    pub playable: bool,
    /// It is the one that plays.
    pub on: bool,
}

/// A sound as the system tells of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    pub codec: String,
    pub channels: Option<u32>,
    /// Samples a second.
    pub sample_rate: Option<u32>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub playable: bool,
    pub on: bool,
}

impl From<Told> for SoundFacts {
    fn from(told: Told) -> Self {
        SoundFacts {
            codec: told.codec,
            channels: told.channels.unwrap_or_default(),
            sample_rate: told.sample_rate.unwrap_or_default(),
        }
    }
}

/// The sounds of a video, by what it says itself.
fn own(contents: &Contents) -> impl Iterator<Item = (&Track, Sound)> {
    contents.tracks.iter().filter_map(|track| match track.kind {
        Kind::Sound(sound) => Some((track, sound)),
        _ => None,
    })
}

/// The sounds of a video, each with its place among those the system tells
/// of. It leaves out what it has no name for, and calls the rest what it
/// likes: what the video says of itself goes first.
pub fn sounds(contents: &Contents, told: Vec<Told>) -> Vec<(SoundTrack, Option<usize>)> {
    let formats: Vec<_> = own(contents).map(|(track, _)| track.format.as_str()).collect();
    if let Some(places) = places(&formats, &told) {
        return placed(contents, places, &told);
    }
    // It says nothing, or something else.
    let track = |(place, told): (usize, Told)| {
        let track = SoundTrack {
            number: place as u32,
            codec: told.codec,
            channels: told.channels,
            language: told.language,
            title: told.title,
            playable: told.playable,
            on: told.on,
        };
        (track, Some(place))
    };
    told.into_iter().enumerate().map(track).collect()
}

/// The sounds of a video that the player gets in another wrapping, where only those are
/// that come `along`. Some are decoded for it: it calls them all the same, and plays the
/// one at the place `on`.
#[cfg(any(target_os = "android", test))]
pub fn wrapped(contents: &Contents, along: &[bool], on: Option<usize>) -> Vec<(SoundTrack, Option<usize>)> {
    let mut all = 0..;
    let places: Vec<_> = along.iter().map(|along| if *along { all.next() } else { None }).collect();
    let told = |place| Told { playable: true, on: on == Some(place), ..Told::default() };
    let told: Vec<_> = places.iter().flatten().copied().map(told).collect();
    placed(contents, places, &told)
}

/// What the one of them is that is heard: the first one, as long as the player does not
/// say.
#[cfg(any(target_os = "android", test))]
pub fn heard(contents: &Contents, along: &[bool], on: Option<usize>) -> Option<SoundFacts> {
    let along = own(contents).zip(along).filter(|(_, along)| **along);
    let (track, sound) = along.map(|(own, _)| own).nth(on.unwrap_or(0))?;
    Some(SoundFacts { codec: track.format.clone(), channels: sound.channels, sample_rate: sound.sample_rate })
}

/// The sounds of a video by what it says itself, and what the system tells of them at
/// their places.
fn placed(
    contents: &Contents,
    places: Vec<Option<usize>>,
    told: &[Told],
) -> Vec<(SoundTrack, Option<usize>)> {
    let track = |(number, ((track, sound), place)): (usize, ((&Track, Sound), Option<usize>))| {
        let told = place.map(|place| &told[place]);
        let channels = Some(sound.channels).filter(|count| *count > 0);
        let track = SoundTrack {
            number: number as u32,
            codec: track.format.clone(),
            channels: channels.or_else(|| told?.channels),
            language: track.language.clone(),
            title: track.title.clone(),
            playable: told.is_some_and(|told| told.playable),
            on: told.is_some_and(|told| told.on),
        };
        (track, place)
    };
    own(contents).zip(places).enumerate().map(track).collect()
}

/// How many sounds a video says it has.
pub fn count(contents: &Contents) -> usize {
    own(contents).count()
}

/// Where each of a video's own sounds is among those the system tells of, by
/// their formats. `None` when they cannot be the same.
fn places(own: &[&str], told: &[Told]) -> Option<Vec<Option<usize>>> {
    if told.is_empty() || own.len() < told.len() {
        return None;
    }
    if own.len() == told.len() {
        return Some((0..own.len()).map(Some).collect());
    }
    let mut left = told.iter().enumerate().peekable();
    let places =
        own.iter().map(|format| left.next_if(|(_, told)| told.codec == *format).map(|(place, _)| place));
    let places = places.collect();
    left.peek().is_none().then_some(places)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn film(formats: &[&str]) -> Contents {
        let track = |format: &&str| Track {
            format: format.to_string(),
            language: Some("ja".to_owned()),
            title: None,
            kind: Kind::Sound(Sound { channels: 6, sample_rate: 48_000, packet: None }),
        };
        let mut contents = Contents::default();
        contents.tracks = formats.iter().map(track).collect();
        contents
    }

    fn told(formats: &[&str]) -> Vec<Told> {
        let told = |format: &&str| Told { codec: format.to_string(), playable: true, ..Told::default() };
        formats.iter().map(told).collect()
    }

    fn found(own: &[&str], system: &[&str]) -> Vec<(String, bool, Option<usize>)> {
        let sounds = sounds(&film(own), told(system)).into_iter();
        sounds.map(|(track, place)| (track.codec, track.playable, place)).collect()
    }

    #[test]
    fn knows_the_sounds_the_system_leaves_out() {
        let row = |codec: &str, playable, place| (codec.to_owned(), playable, place);
        assert_eq!(
            found(&["DTS", "AAC", "TrueHD", "AAC"], &["AAC", "AAC"]),
            [
                row("DTS", false, None),
                row("AAC", true, Some(0)),
                row("TrueHD", false, None),
                row("AAC", true, Some(1)),
            ]
        );
        // It has other names for as many.
        assert_eq!(found(&["AAC", "MP2"], &["MPEG-4 AAC", "MPEG-1 Layer 2"])[1], row("MP2", true, Some(1)));
    }

    #[test]
    fn knows_which_ones_come_along() {
        let film = film(&["AAC", "AC-4", "AAC", "DTS"]);
        // The first one is damaged, say.
        let along = [false, false, true, true];
        let sounds = wrapped(&film, &along, Some(1));
        let told: Vec<_> =
            sounds.iter().map(|(track, place)| (track.number, track.playable, track.on, *place)).collect();
        assert_eq!(
            told,
            [
                (0, false, false, None),
                (1, false, false, None),
                (2, true, false, Some(0)),
                (3, true, true, Some(1))
            ]
        );
        let codec = |on| heard(&film, &along, on).map(|sound| sound.codec);
        assert_eq!((codec(Some(1)).as_deref(), codec(None).as_deref()), (Some("DTS"), Some("AAC")));
        assert_eq!(heard(&film, &[false; 4], None), None);
    }

    #[test]
    fn takes_the_systems_word_where_there_is_no_other() {
        let sounds = sounds(&film(&[]), told(&["AAC", "AC-3"]));
        assert_eq!((sounds.len(), sounds[1].0.number, sounds[1].1), (2, 1, Some(1)));
        assert_eq!(sounds[0].0.language, None);
        // Nothing fits: it is not the same film that they tell of.
        assert_eq!(found(&["DTS", "AAC"], &["Opus"]), [("Opus".to_owned(), true, Some(0))]);
        assert!(found(&[], &[]).is_empty());
    }
}
