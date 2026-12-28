//! Subtitles from inside a video: the container has their times, and gives
//! each text by itself.

use std::collections::HashSet;

use crate::{
    Cue, Look,
    formats::{
        ass::{Line, Script, style_name},
        timed,
    },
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
        }
    }

    /// What `texts` look like on the screen, in the order they appear.
    pub fn cues(&mut self, texts: &[Text]) -> Vec<Cue> {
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
            }
        }
        tidy(&mut cues);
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
fn number(data: &mut &[u8], len: usize) -> Option<usize> {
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

    #[test]
    fn reads_the_texts_of_srt() {
        let mut inside = Inside::new(Coding::Srt, b"");
        let cues = inside.cues(&[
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
        let cues = inside.cues(&first);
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
            let cues = inside.cues(&texts);
            assert_eq!(cues.len(), 5);
            assert_eq!(cues[0].spans[0].look.scale, 1.0);
        }
        assert!(inside.cues(&[text(0.0, 1.0, b"0,0,Main")]).is_empty());
    }

    #[test]
    fn reads_webvtt_in_its_containers() {
        let mut inside = Inside::new(Coding::WebmVtt, b"");
        let cues = inside.cues(&[text(1.0, 2.0, b"intro\nline:0 align:start\nHi &amp;\n<b>bye</b>")]);
        assert_eq!((cues[0].text().as_str(), cues[0].align), ("Hi &\nbye", 7));

        let first = [atom(b"iden", b"1"), atom(b"sttg", b"line:5%"), atom(b"payl", b"Up <i>there</i>")];
        let sample = [atom(b"vttc", &first.concat()), atom(b"vttc", &atom(b"payl", b"Down"))];
        let mut inside = Inside::new(Coding::Mp4Vtt, b"");
        let cues = inside.cues(&[text(1.0, 2.0, &sample.concat()), text(2.0, 3.0, &atom(b"vtte", b""))]);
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
        let cues = inside.cues(&[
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
                inside.cues(&[text(1.0, None, &sample[len..]), text(1.0, 2.0, &sample[..len])]);
            }
        }
    }
}
