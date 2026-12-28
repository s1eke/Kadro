//! Subtitle files, as cues to draw.
//!
//! [`read`] takes a file in any encoding and any of the formats people have
//! lying around (SRT, WebVTT, ASS and SSA, SAMI, MicroDVD, LRC) and gives the
//! same thing for all of them: [`Track`]s of [`Cue`]s with the little styling
//! that matters. What an ASS file says about fonts, borders and animation is
//! left out on purpose: Kadro draws subtitles in its own hand, readable over
//! any picture.
//!
//! [`matching`] finds the files that belong to a video. [`Inside`] does what
//! `read` does for what a video has inside, as its container gives it. That
//! may also be pictures of texts ([`Picture`]), as Blu-ray discs have them.

mod find;
mod formats;
mod inside;
mod pictures;
mod text;

pub use find::{Match, is_forced, is_subtitle, language_by, language_of, matching, preference};
pub use inside::{Coding, Inside, Text};
pub use pictures::Picture;
pub use text::decode;

/// One language or version of the subtitles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    /// A BCP 47 tag, where the file says one.
    pub language: Option<String>,
    /// In the order they appear.
    pub cues: Vec<Cue>,
}

/// Something on the screen for a while.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    /// Seconds.
    pub start: f64,
    pub end: f64,
    pub spans: Vec<Span>,
    /// Where it is anchored, as on a number pad: 2 is the middle of the
    /// bottom, 8 of the top.
    pub align: u8,
    /// The place of the anchor, as shares of the picture's width and height.
    pub place: Option<(f32, f32)>,
    /// What it shows in place of text.
    pub pictures: Vec<Picture>,
}

impl Cue {
    fn new(start: f64, end: f64, spans: Vec<Span>) -> Self {
        Cue {
            start,
            end,
            spans,
            align: 2,
            place: None,
            pictures: Vec::new(),
        }
    }

    /// Its words without the styling.
    pub fn text(&self) -> String {
        self.spans.iter().map(|span| span.text.as_str()).collect()
    }
}

/// A stretch of text that looks the same.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    /// Lines are divided by `\n`.
    pub text: String,
    pub look: Look,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// `0xRRGGBB`, where it is not the usual one.
    pub color: Option<u32>,
    /// The size, against the file's usual one.
    pub scale: f32,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            bold: false,
            italic: false,
            underline: false,
            color: None,
            scale: 1.0,
        }
    }
}

/// Why a file gives no subtitles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The subtitles are pictures (VobSub, PGS).
    Pictures,
    /// No cue was found.
    Empty,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::Pictures => "the subtitles are pictures, not text",
            Error::Empty => "no subtitles were found in the file",
        })
    }
}

impl std::error::Error for Error {}

/// What helps with files that leave things out.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hints<'a> {
    /// The video's frames a second, for formats that count frames.
    pub frame_rate: Option<f64>,
    /// The user's language (`zh-CN`), for files that could be in more than
    /// one encoding.
    pub locale: Option<&'a str>,
}

/// Reads a subtitle file. Its first track is the one to show.
pub fn read(data: &[u8], hints: Hints) -> Result<Vec<Track>, Error> {
    if formats::are_pictures(data) {
        return Err(Error::Pictures);
    }
    let (text, _) = decode(data, hints.locale);
    let mut tracks = formats::parse(&text, hints);
    for track in &mut tracks {
        tidy(&mut track.cues);
    }
    tracks.retain(|track| !track.cues.is_empty());
    if tracks.is_empty() {
        return Err(Error::Empty);
    }
    Ok(tracks)
}

/// Puts cues in order and drops what cannot be seen.
fn tidy(cues: &mut Vec<Cue>) {
    cues.retain(|cue| {
        cue.start.is_finite()
            && cue.end > cue.start
            && cue.spans.iter().any(|span| !span.text.trim().is_empty())
    });
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    // Files made for looks draw the same words several times, one on top of
    // the other, for a glow or a shadow.
    let mut kept: Vec<Cue> = Vec::with_capacity(cues.len());
    for cue in cues.drain(..) {
        let same_time = kept.iter().rev().take_while(|other| other.start == cue.start);
        let drawn = same_time.into_iter().any(|other| {
            other.end == cue.end && other.place == cue.place && other.text() == cue.text()
        });
        if !drawn {
            kept.push(cue);
        }
    }
    *cues = kept;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_cues_in_order_without_doubles() {
        let cue = |start, end, text: &str| {
            let span = Span {
                text: text.into(),
                look: Look::default(),
            };
            Cue::new(start, end, vec![span])
        };
        let mut cues = vec![
            cue(5.0, 6.0, "late"),
            cue(1.0, 2.0, "early"),
            cue(1.0, 2.0, "early"),
            cue(1.0, 2.0, "with it"),
            cue(3.0, 3.0, "no time"),
            cue(3.0, 4.0, " \n "),
            cue(f64::NAN, 4.0, "never"),
        ];
        tidy(&mut cues);
        let texts: Vec<_> = cues.iter().map(Cue::text).collect();
        assert_eq!(texts, ["early", "with it", "late"]);
    }

    #[test]
    fn says_why_there_is_nothing_to_show() {
        assert_eq!(read(b"", Hints::default()), Err(Error::Empty));
        assert_eq!(read(b"hello\nworld", Hints::default()), Err(Error::Empty));
        let vobsub = [0, 0, 1, 0xBA, 0x44, 0, 4];
        assert_eq!(read(&vobsub, Hints::default()), Err(Error::Pictures));
        assert_eq!(read(b"PG\x00\x01\x02", Hints::default()), Err(Error::Pictures));
    }
}
