//! Subtitles from inside a video: the container has their times, and gives
//! each text by itself.

use std::collections::{HashMap, HashSet};

use crate::{
    Cue, Look,
    formats::{
        ass::{Line, Script, style_name},
        timed,
    },
    pictures::{Disc, Picture},
    text::Writer,
    tidy,
};

/// How long a text is shown that nobody says the end of, in seconds, if no
/// other comes before that.
const SHOWN: f64 = 8.0;

/// How the texts of a track are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coding {
    /// Text with the tags of SRT.
    Srt,
    /// The fields of a line of an ASS or SSA script.
    Ass,
    WebVtt,
    /// WebVTT as WebM has it: a cue's name and its settings in lines before it.
    WebmVtt,
    /// WebVTT as MP4 has it, in boxes.
    Mp4Vtt,
    /// The timed text of MP4 and QuickTime.
    Timed,
    /// The pictures of Blu-ray discs.
    Pgs,
}

/// One text, as the container has it.
#[derive(Clone, Copy, Debug)]
pub struct Text<'a> {
    /// In seconds.
    pub start: f64,
    /// `None` where the container does not say.
    pub end: Option<f64>,
    pub data: &'a [u8],
}

/// Reads the texts of one track, as they come.
pub struct Inside {
    coding: Coding,
    script: Script,
    /// The lines of the script that are taken into account, by their number.
    counted: HashSet<u64>,
    /// The pictures of late, by when they come.
    painted: HashMap<u64, Vec<Picture>>,
}

impl Inside {
    /// `setup` is what the container has for all texts of the track: the head
    /// of an ASS script.
    pub fn new(coding: Coding, setup: &[u8]) -> Self {
        let script = match coding {
            Coding::Ass => Script::read(&String::from_utf8_lossy(setup)).0,
            _ => Script::default(),
        };
        Inside {
            coding,
            script,
            counted: HashSet::new(),
            painted: HashMap::new(),
        }
    }

    /// What `texts` look like on the screen, in the order they appear. None
    /// is missing among them up to the moment `until`.
    pub fn cues(&mut self, texts: &[Text], until: f64) -> Vec<Cue> {
        if self.coding == Coding::Pgs {
            return self.pictures(texts, until);
        }
        let mut cues = Vec::with_capacity(texts.len());
        for (index, text) in texts.iter().enumerate() {
            let next = texts[index + 1..].iter().find(|next| next.start > text.start);
            let end = text.end.unwrap_or_else(|| {
                let latest = text.start + SHOWN;
                next.map_or(latest, |next| next.start.min(latest))
            });
            let (start, data) = (text.start, text.data);
            match self.coding {
                Coding::Srt | Coding::WebVtt => {
                    cues.push(timed::cue(start, end, None, &plain(data)));
                }
                Coding::WebmVtt => {
                    let text = plain(data);
                    let mut parts = text.splitn(3, '\n').skip(1);
                    let align = timed::align(parts.next().unwrap_or_default().split_whitespace());
                    cues.push(timed::cue(start, end, align, parts.next().unwrap_or_default()));
                }
                Coding::Mp4Vtt => vtt_boxes(data, |settings, text| {
                    let align = timed::align(settings.split_whitespace());
                    cues.push(timed::cue(start, end, align, text));
                }),
                Coding::Timed => cues.extend(timed_text(start, end, data)),
                Coding::Ass => cues.extend(self.line(start, end, &plain(data))),
                Coding::Pgs => {}
            }
        }
        tidy(&mut cues);
        cues
    }

    /// Every set of pictures stays until the next one, whatever that shows.
    fn pictures(&mut self, sets: &[Text], until: f64) -> Vec<Cue> {
        let mut disc = Disc::default();
        let mut known = std::mem::take(&mut self.painted);
        let mut cues: Vec<Cue> = Vec::new();
        for (index, set) in sets.iter().enumerate() {
            let composition = disc.take(set.data);
            let key = set.start.to_bits();
            let painted = known.remove(&key).or_else(|| disc.paint(&composition?));
            if let Some(pictures) = &painted {
                self.painted.insert(key, pictures.clone());
            }
            let pictures = painted.unwrap_or_default();
            let end = match sets.get(index + 1) {
                Some(next) => next.start,
                None if until.is_finite() => until,
                None => set.start + SHOWN,
            };
            match cues.last_mut() {
                // It was only said again.
                Some(last) if last.end == set.start && last.pictures == pictures => last.end = end,
                _ if pictures.is_empty() || end <= set.start => {}
                _ => cues.push(Cue {
                    pictures,
                    ..Cue::new(set.start, end, Vec::new())
                }),
            }
        }
        cues
    }

    /// A line of a script without its times: its number, its layer, its style,
    /// a name, three margins, an effect, and the text.
    fn line(&mut self, start: f64, end: f64, line: &str) -> Option<Cue> {
        let mut fields = line.splitn(9, ',');
        let number = fields.next()?.trim().parse();
        let style = style_name(fields.nth(1)?.trim());
        let line = Line {
            start,
            end,
            style,
            text: fields.nth(5)?,
        };
        if number.is_ok_and(|number| self.counted.insert(number)) {
            self.script.count(&line);
        }
        Some(self.script.cue(&line))
    }
}

/// A text without what is put at its end or in place of line breaks.
fn plain(data: &[u8]) -> String {
    let text = String::from_utf8_lossy(data);
    text.trim_end_matches('\0').replace("\r\n", "\n").replace('\r', "\n")
}

/// Splits `len` bytes off as a big-endian number.
pub(crate) fn number(data: &mut &[u8], len: usize) -> Option<usize> {
    let (taken, rest) = data.split_at_checked(len)?;
    *data = rest;
    Some(taken.iter().fold(0, |n, byte| n << 8 | usize::from(*byte)))
}

/// The boxes of MP4 in `data`, by their type.
fn boxes(mut data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let len = number(&mut data, 4)?;
        let (this, rest) = data.split_at_checked(len.checked_sub(4)?)?;
        data = rest;
        this.split_at_checked(4)
    })
}

/// Calls `each` with the settings and the text of every cue in a sample.
fn vtt_boxes(data: &[u8], mut each: impl FnMut(&str, &str)) {
    for (_, cue) in boxes(data).filter(|(kind, _)| *kind == b"vttc") {
        let find = |wanted: &[u8]| {
            let found = boxes(cue).find(|(kind, _)| *kind == wanted);
            found.map(|(_, data)| plain(data)).unwrap_or_default()
        };
        each(&find(b"sttg"), &find(b"payl"));
    }
}

/// A sample of timed text: its length, the text, and boxes that say which
/// characters look different.
fn timed_text(start: f64, end: f64, mut data: &[u8]) -> Option<Cue> {
    let len = number(&mut data, 2)?;
    let (text, more) = data.split_at_checked(len)?;
    let text = match text {
        [0xfe, 0xff, wide @ ..] => encoding_rs::UTF_16BE.decode(wide).0.into_owned(),
        [0xff, 0xfe, wide @ ..] => encoding_rs::UTF_16LE.decode(wide).0.into_owned(),
        _ => plain(text),
    };
    let mut styles = Vec::new();
    for (_, mut list) in boxes(more).filter(|(kind, _)| *kind == b"styl") {
        for _ in 0..number(&mut list, 2)? {
            let characters = number(&mut list, 2)?..number(&mut list, 2)?;
            number(&mut list, 2)?;
            let face = number(&mut list, 1)?;
            // Its size and its colour are what the encoder has by default.
            number(&mut list, 5)?;
            let look = Look {
                bold: face & 1 != 0,
                italic: face & 2 != 0,
                underline: face & 4 != 0,
                ..Look::default()
            };
            styles.push((characters, look));
        }
    }
    let mut writer = Writer::default();
    for (index, character) in text.chars().enumerate() {
        let style = styles.iter().find(|(characters, _)| characters.contains(&index));
        writer.look = style.map_or(Look::default(), |(_, look)| *look);
        writer.push(character.encode_utf8(&mut [0; 4]));
    }
    Some(Cue::new(start, end, writer.finish()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(start: f64, end: impl Into<Option<f64>>, data: &[u8]) -> Text<'_> {
        Text {
            start,
            end: end.into(),
            data,
        }
    }

    fn atom(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        [&(data.len() as u32 + 8).to_be_bytes()[..], kind, data].concat()
    }

    /// What there is to the end of the film.
    fn all(inside: &mut Inside, texts: &[Text]) -> Vec<Cue> {
        inside.cues(texts, f64::INFINITY)
    }

    #[test]
    fn reads_the_texts_of_srt() {
        let mut inside = Inside::new(Coding::Srt, b"");
        let cues = all(&mut inside, &[
            text(1.0, 2.0, "第一行\r\n<i>第二行</i>\0".as_bytes()),
            text(3.0, None, b"{\\an8}Up"),
            text(3.0, None, b"with it"),
            text(5.0, None, b"alone"),
            text(6.0, 7.0, b" "),
        ]);
        let told: Vec<_> = cues.iter().map(|cue| (cue.start, cue.end, cue.text())).collect();
        assert_eq!(
            told,
            [
                (1.0, 2.0, "第一行\n第二行".to_owned()),
                (3.0, 5.0, "Up".to_owned()),
                (3.0, 5.0, "with it".to_owned()),
                (5.0, 6.0, "alone".to_owned()),
            ]
        );
        assert!(cues[0].spans[1].look.italic);
        assert_eq!(cues[1].align, 8);
    }

    const HEAD: &str = "\
[Script Info]
PlayResX: 1000
PlayResY: 500
[V4+ Styles]
Format: Name, Fontsize, PrimaryColour, Bold, Italic, Alignment
Style: Default,20,&H00FFFFFF,0,0,2
Style: Main,60,&H00FFFFFF,0,0,2
Style: Sign,45,&H0000FFFF,-1,0,8
[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
";

    #[test]
    fn reads_the_lines_of_a_script() {
        let mut inside = Inside::new(Coding::Ass, HEAD.as_bytes());
        let first = [
            text(1.0, 2.0, "0,0,Main,Ann,0,0,0,,好, 走吧\\N{\\i1}现在".as_bytes()),
            text(1.5, 90.0, "1,0,Sign,,0,0,0,,{\\pos(500,50)}小心".as_bytes()),
        ];
        let cues = all(&mut inside, &first);
        assert_eq!(cues[0].text(), "好, 走吧\n现在");
        assert_eq!(cues[0].spans[0].look.scale, 1.0);
        assert!(cues[0].spans[1].look.italic);
        assert_eq!((cues[1].align, cues[1].place), (8, Some((0.5, 0.1))));
        assert_eq!(cues[1].spans[0].look.color, Some(0xFFFF00));
        assert_eq!(cues[1].spans[0].look.scale, 0.75);

        // Whatever comes later, the usual size stays what it is.
        let second: Vec<_> = (2..5)
            .map(|n| format!("{n},0,Sign,,0,0,0,,{{\\pos(1,1)}}{n}").into_bytes())
            .collect();
        let mut texts = first.to_vec();
        texts.extend(second.iter().map(|data| text(1.7, 3.0, data)));
        for _ in 0..3 {
            let cues = all(&mut inside, &texts);
            assert_eq!(cues.len(), 5);
            assert_eq!(cues[0].spans[0].look.scale, 1.0);
        }
        assert!(all(&mut inside, &[text(0.0, 1.0, b"0,0,Main")]).is_empty());
    }

    #[test]
    fn reads_webvtt_in_its_containers() {
        let mut inside = Inside::new(Coding::WebmVtt, b"");
        let cues = all(&mut inside, &[text(1.0, 2.0, b"intro\nline:0 align:start\nHi &amp;\n<b>bye</b>")]);
        assert_eq!((cues[0].text().as_str(), cues[0].align), ("Hi &\nbye", 7));

        let first = [atom(b"iden", b"1"), atom(b"sttg", b"line:5%"), atom(b"payl", b"Up <i>there</i>")];
        let sample = [atom(b"vttc", &first.concat()), atom(b"vttc", &atom(b"payl", b"Down"))];
        let mut inside = Inside::new(Coding::Mp4Vtt, b"");
        let cues = all(&mut inside, &[text(1.0, 2.0, &sample.concat()), text(2.0, 3.0, &atom(b"vtte", b""))]);
        let told: Vec<_> = cues.iter().map(|cue| (cue.text(), cue.align)).collect();
        assert_eq!(told, [("Up there".to_owned(), 8), ("Down".to_owned(), 2)]);
    }

    #[test]
    fn reads_timed_text() {
        let words = "你好 world";
        let style = [
            &1u16.to_be_bytes()[..],
            &3u16.to_be_bytes(),
            &8u16.to_be_bytes(),
            &[0, 1, 2, 18, 0xff, 0xff, 0xff, 0xff],
        ];
        let len = (words.len() as u16).to_be_bytes();
        let sample = [&len[..], words.as_bytes(), &atom(b"styl", &style.concat())].concat();
        let wide: Vec<u8> = "\u{feff}宽".encode_utf16().flat_map(u16::to_be_bytes).collect();
        let wide = [&(wide.len() as u16).to_be_bytes()[..], &wide].concat();
        let mut inside = Inside::new(Coding::Timed, b"");
        let cues = all(&mut inside, &[
            text(1.0, 2.0, &sample),
            text(2.0, 3.0, &[0, 0]),
            text(3.0, 4.0, &wide),
            text(4.0, 5.0, &[0, 9, b'x']),
        ]);
        assert_eq!(cues.len(), 2);
        let spans: Vec<_> = cues[0].spans.iter().map(|s| (s.text.as_str(), s.look.italic)).collect();
        assert_eq!(spans, [("你好 ", false), ("world", true)]);
        assert_eq!(cues[1].text(), "宽");
    }

    #[test]
    fn does_not_trip_over_damage() {
        let sample = [atom(b"vttc", &atom(b"payl", b"Down")), atom(b"styl", &[0, 1, 2, 3])].concat();
        for coding in [Coding::Ass, Coding::WebmVtt, Coding::Mp4Vtt, Coding::Timed] {
            let mut inside = Inside::new(coding, &HEAD.as_bytes()[..90]);
            for len in 0..sample.len() {
                all(&mut inside, &[text(1.0, None, &sample[len..]), text(1.0, 2.0, &sample[..len])]);
            }
        }
    }

    /// A set of a disc: what it puts on its canvas, by number and place, and
    /// the segments that go with that.
    fn set(anew: bool, placed: &[(u8, u16, u16)], more: &[Vec<u8>]) -> Vec<u8> {
        let head = [&[0x07, 0x80, 0x04, 0x38, 0x10, 0, 0][..], &[u8::from(anew) << 7, 0, 0]];
        let mut composition = head.concat();
        composition.push(placed.len() as u8);
        for (object, x, y) in placed {
            composition.extend([0, *object, 0, 0]);
            composition.extend([x.to_be_bytes(), y.to_be_bytes()].concat());
        }
        [segment(0x16, &composition), more.concat(), segment(0x80, &[])].concat()
    }

    fn segment(kind: u8, data: &[u8]) -> Vec<u8> {
        [&[kind][..], &(data.len() as u16).to_be_bytes(), data].concat()
    }

    /// White, solid.
    fn palette(cover: u8) -> Vec<u8> {
        segment(0x14, &[0, 0, 1, 235, 128, 128, cover])
    }

    /// Three pixels by two: five of them white.
    fn object(id: u8) -> Vec<u8> {
        let size = [0, 0, 11, 0, 3, 0, 2];
        segment(0x15, &[&[0, id, 0, 0xc0][..], &size, &[0, 0x83, 1, 0, 0, 1, 1, 0, 1, 0, 0]].concat())
    }

    #[test]
    fn shows_pictures_until_others_come() {
        let first = set(true, &[(0, 900, 1000), (1, 30, 40)], &[palette(255), object(0), object(1)]);
        let again = set(false, &[(0, 900, 1000), (1, 30, 40)], &[]);
        let fainter = set(false, &[(0, 900, 1000)], &[palette(99)]);
        let none = set(false, &[], &[]);
        let sets = [
            text(1.0, None, &first),
            text(2.0, None, &again),
            text(3.0, None, &fainter),
            text(3.5, None, &none),
            text(20.0, None, &first),
        ];
        let mut inside = Inside::new(Coding::Pgs, b"");
        let cues = inside.cues(&sets, 25.0);
        let told: Vec<_> = cues.iter().map(|cue| (cue.start, cue.end, cue.pictures.len())).collect();
        assert_eq!(told, [(1.0, 3.0, 2), (3.0, 3.5, 1), (20.0, 25.0, 2)]);
        let picture = &cues[0].pictures[0];
        assert_eq!((picture.x, picture.y, picture.width, picture.height), (900, 1000, 3, 2));
        assert_eq!(picture.canvas, (1920, 1080));
        assert_ne!(picture.data, cues[1].pictures[0].data);
        // It is told as long as it is known to be there.
        assert_eq!(inside.cues(&sets, 31.0)[2].end, 31.0);
        assert_eq!(inside.cues(&sets, f64::INFINITY)[2].end, 28.0);
        // From the middle on: the first of these counts on what was there before.
        let mut inside = Inside::new(Coding::Pgs, b"");
        assert_eq!(inside.cues(&sets[2..], 25.0).len(), 1);
        assert_eq!(inside.cues(&sets, 25.0).len(), 3);
        assert_eq!(inside.cues(&sets[2..], 25.0).len(), 2);
    }

    #[test]
    fn does_not_trip_over_damaged_pictures() {
        let whole = set(true, &[(0, 900, 1000)], &[palette(255), object(0)]);
        for len in 0..whole.len() {
            let mut inside = Inside::new(Coding::Pgs, b"");
            all(&mut inside, &[text(1.0, None, &whole[..len]), text(2.0, None, &whole[len..])]);
            for byte in [0, 0x7f, 0xff] {
                let mut other = whole.clone();
                other[len] = byte;
                let mut inside = Inside::new(Coding::Pgs, b"");
                all(&mut inside, &[text(1.0, None, &other)]);
            }
        }
    }
}
