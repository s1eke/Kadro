//! The subtitles inside a video. They are read around the moment that plays:
//! out of the file, or out of what of a stream has arrived.

use std::{
    cmp::Reverse,
    collections::{HashMap, hash_map::Entry},
    sync::Mutex,
    time::Duration,
};

use kadro_stream::index::{
    texts::{Coding, Reading, Said, Subtitle},
    tracks::{self, Kind, Track},
};
use kadro_subtitle::{Inside, Text, is_forced, language_by, preference};
use nsh_core::prelude::*;

use crate::{
    player::{contents_of, opened, stream_of},
    subtitles::{Cue, SubtitleFile},
    system::joined,
    values::Failure,
};

/// Stands before the video's number for them in the id of such subtitles.
const INSIDE: &str = "inside:";

/// What is on the screen around a moment.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Around {
    /// In the order they appear.
    pub cues: Vec<Cue>,
    /// None is missing up to this moment, in seconds. `null` once there are no
    /// more.
    #[prop(nullable)]
    pub until: Option<f64>,
}

/// Those of a video that were asked for, by their numbers.
pub type Readers = Mutex<HashMap<u32, Reader>>;

/// One of them, as far as it was read.
pub struct Reader {
    /// What takes them out of a file here. For a stream the core has it.
    reading: Option<Reading>,
    inside: Inside,
}

impl Reader {
    fn new(track: &Subtitle, reading: Option<Reading>) -> Result<Self, Failure> {
        let coding = coding_of(track.coding);
        let coding = coding.ok_or_else(|| Failure::new("pictures", "they are no text"))?;
        Ok(Reader {
            reading,
            inside: Inside::new(coding, &track.setup),
        })
    }

    fn tell(&mut self, said: &Said) -> Around {
        let texts = said.texts.iter().map(|text| Text {
            start: text.start,
            end: text.end,
            data: &text.data,
        });
        let cues = self.inside.cues(&texts.collect::<Vec<_>>());
        Around {
            cues: cues.into_iter().map(Cue::from).collect(),
            until: said.until.is_finite().then_some(said.until),
        }
    }
}

/// How to read what is written like this. `None` for pictures, and for what
/// nobody here knows.
fn coding_of(coding: Coding) -> Option<kadro_subtitle::Coding> {
    use kadro_subtitle::Coding as Known;
    Some(match coding {
        Coding::Srt => Known::Srt,
        Coding::Ass => Known::Ass,
        Coding::WebVtt => Known::WebVtt,
        Coding::WebmVtt => Known::WebmVtt,
        Coding::Mp4Vtt => Known::Mp4Vtt,
        Coding::Timed => Known::Timed,
        Coding::Pgs | Coding::Other => return None,
    })
}

/// The subtitles inside a video, the user's language (`locale`) first.
pub async fn list(video: u32, locale: &str) -> Vec<SubtitleFile> {
    let contents = contents_of(video, Duration::MAX).await.unwrap_or_default();
    found(&contents.tracks, locale)
}

fn found(tracks: &[Track], locale: &str) -> Vec<SubtitleFile> {
    let spoken = tracks::sound(tracks).and_then(|(track, _)| track.language.as_deref());
    // Who understands the film needs only what is not said in their language.
    // What goes by the name of Chinese is many languages to the ear, though,
    // and one to read.
    let understood = spoken.is_some_and(|spoken| {
        !spoken.starts_with("zh") && preference(Some(spoken), locale) > 0
    });
    let mut found: Vec<_> = tracks
        .iter()
        .filter_map(|track| {
            let Kind::Subtitle(subtitle) = &track.kind else {
                return None;
            };
            let title = track.title.as_deref().unwrap_or_default();
            let language = language_by(track.language.as_deref(), title);
            let forced = subtitle.forced || is_forced(title);
            let theirs = preference(language.as_deref(), locale) > 0;
            let readable = coding_of(subtitle.coding).is_some();
            Some(SubtitleFile {
                id: format!("{INSIDE}{}", subtitle.number),
                name: track.format.clone(),
                label: title.to_owned(),
                language,
                matching: readable && theirs && (forced || !understood),
                inside: true,
                forced,
                readable,
            })
        })
        .collect();
    found.sort_by_key(|file| {
        let preference = preference(file.language.as_deref(), locale);
        (!file.readable, Reverse(preference), file.forced)
    });
    found
}

/// What the subtitles `id` inside a video say around `time`, as far as that
/// is here.
pub async fn around(video: u32, id: &str, time: f64) -> Result<Around, Failure> {
    let unknown = || Failure::new("notFound", "no such subtitles");
    let number = id.strip_prefix(INSIDE).and_then(|number| number.parse().ok());
    let number: u32 = number.ok_or_else(unknown)?;
    let open = opened(video).ok_or_else(unknown)?;
    if let Some((core, stream)) = stream_of(video) {
        let asked = core.runtime.spawn({
            let core = core.clone();
            async move { core.streams.texts(stream, number, time).await }
        });
        let asked = asked.await.map_err(|error| Failure::new("closed", error))?;
        let (track, said) = asked.ok_or_else(unknown)?;
        let mut readers = open.readers.lock().unwrap();
        let reader = match readers.entry(number) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(Reader::new(&track, None)?),
        };
        return Ok(reader.tell(&said));
    }
    let read = blocking(move || {
        let path = open.file.as_ref().ok_or_else(unknown)?;
        let mut readers = open.readers.lock().unwrap();
        let reader = match readers.entry(number) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let reading = open.contents().and_then(|contents| Reading::new(contents, number));
                let reading = reading.ok_or_else(unknown)?;
                entry.insert(Reader::new(&reading.track().clone(), Some(reading))?)
            }
        };
        let reading = reader.reading.as_mut().ok_or_else(unknown)?;
        let said = reading.around_in_file(time, path)?;
        Ok(reader.tell(&said))
    });
    joined(read.await)
}

#[cfg(test)]
mod tests {
    use kadro_stream::index::tracks::Sound;

    use super::*;

    fn sound(language: &str) -> Track {
        Track {
            format: "AAC".to_owned(),
            language: Some(language.to_owned()),
            title: None,
            kind: Kind::Sound(Sound::default()),
        }
    }

    /// Subtitles with a title, one with `!` in front of it forced.
    fn texts(number: u32, coding: Coding, language: &str, title: &str) -> Track {
        let mut texts = Subtitle::new(number, coding);
        texts.forced = title.starts_with('!');
        Track {
            format: "ASS".to_owned(),
            language: Some(language.to_owned()).filter(|language| !language.is_empty()),
            title: Some(title.to_owned()),
            kind: Kind::Subtitle(texts),
        }
    }

    /// Their numbers. Those that are shown by themselves have a star.
    fn order(spoken: &str, locale: &str) -> String {
        let tracks = [
            sound(spoken),
            texts(3, Coding::Pgs, "zh", "简体"),
            texts(4, Coding::Ass, "en", "!"),
            texts(5, Coding::Ass, "en", ""),
            texts(6, Coding::Srt, "zh", "繁體"),
            texts(7, Coding::Srt, "zh", "简英双语"),
            texts(8, Coding::Srt, "", "Signs"),
        ];
        let files = found(&tracks, locale).into_iter();
        let told = files.map(|file| {
            let number = file.id.strip_prefix(INSIDE).unwrap().to_owned();
            number + if file.matching { "*" } else { "" }
        });
        told.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn puts_those_first_that_the_user_reads() {
        assert_eq!(order("ja", "zh-CN"), "7* 6* 8* 5 4 3");
        assert_eq!(order("ja", "zh-Hant-TW"), "6* 7* 8* 5 4 3");
        assert_eq!(order("ja", "en-US"), "5* 4* 8* 6 7 3");
    }

    #[test]
    fn shows_only_signs_to_who_understands_the_film() {
        assert_eq!(order("en", "en-US"), "5 4* 8* 6 7 3");
        // Mandarin, Cantonese, Hokkien.
        assert_eq!(order("zh", "zh-CN"), "7* 6* 8* 5 4 3");
    }
}
