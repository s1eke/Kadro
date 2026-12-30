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

/// The sounds of a video, each with its place among those the system tells
/// of. It leaves out what it has no name for, and calls the rest what it
/// likes: what the video says of itself goes first.
pub fn sounds(contents: &Contents, told: Vec<Told>) -> Vec<(SoundTrack, Option<usize>)> {
    let own: Vec<(&Track, Sound)> = contents
        .tracks
        .iter()
        .filter_map(|track| match track.kind {
            Kind::Sound(sound) => Some((track, sound)),
            _ => None,
        })
        .collect();
    let formats: Vec<_> = own.iter().map(|(track, _)| track.format.as_str()).collect();
    let mut found: Vec<_> = match places(&formats, &told) {
        Some(places) => own
            .iter()
            .zip(places)
            .map(|((track, sound), place)| {
                let told = place.map(|place| &told[place]);
                let channels = Some(sound.channels).filter(|count| *count > 0);
                let track = SoundTrack {
                    number: 0,
                    codec: track.format.clone(),
                    channels: channels.or_else(|| told?.channels),
                    language: track.language.clone(),
                    title: track.title.clone(),
                    playable: told.is_some_and(|told| told.playable),
                    on: told.is_some_and(|told| told.on),
                };
                (track, place)
            })
            .collect(),
        // It says nothing, or something else.
        None => told
            .into_iter()
            .enumerate()
            .map(|(place, told)| {
                let track = SoundTrack {
                    number: 0,
                    codec: told.codec,
                    channels: told.channels,
                    language: told.language,
                    title: told.title,
                    playable: told.playable,
                    on: told.on,
                };
                (track, Some(place))
            })
            .collect(),
    };
    for (number, (track, _)) in found.iter_mut().enumerate() {
        track.number = number as u32;
    }
    found
}

/// How many sounds a video says it has.
pub fn count(contents: &Contents) -> usize {
    contents.tracks.iter().filter(|track| matches!(track.kind, Kind::Sound(_))).count()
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
    let places = own.iter().map(|format| {
        left.next_if(|(_, told)| told.codec == *format).map(|(place, _)| place)
    });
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
            kind: Kind::Sound(Sound {
                channels: 6,
                sample_rate: 48_000,
                packet: None,
            }),
        };
        let mut contents = Contents::default();
        contents.tracks = formats.iter().map(track).collect();
        contents
    }

    fn told(formats: &[&str]) -> Vec<Told> {
        let told = |format: &&str| Told {
            codec: format.to_string(),
            playable: true,
            ..Told::default()
        };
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
    fn takes_the_systems_word_where_there_is_no_other() {
        let sounds = sounds(&film(&[]), told(&["AAC", "AC-3"]));
        assert_eq!((sounds.len(), sounds[1].0.number, sounds[1].1), (2, 1, Some(1)));
        assert_eq!(sounds[0].0.language, None);
        // Nothing fits: it is not the same film that they tell of.
        assert_eq!(found(&["DTS", "AAC"], &["Opus"]), [("Opus".to_owned(), true, Some(0))]);
        assert!(found(&[], &[]).is_empty());
    }
}
