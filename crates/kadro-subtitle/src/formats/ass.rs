//! ASS and SSA.

use std::collections::HashMap;

use crate::{
    Cue, Look, Track,
    text::{Writer, time},
};

#[derive(Clone, Debug)]
struct Style {
    look: Look,
    size: f32,
    align: u8,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            look: Look::default(),
            size: 0.0,
            align: 2,
        }
    }
}

/// A line of a script.
pub(crate) struct Line<'a> {
    pub start: f64,
    pub end: f64,
    pub style: &'a str,
    pub text: &'a str,
}

/// What goes for all lines of a script.
#[derive(Default)]
pub(crate) struct Script {
    styles: HashMap<String, Style>,
    /// The size of the canvas that places are given on.
    canvas: (f32, f32),
    /// How many lines have each style, see [`count`](Self::count).
    uses: HashMap<String, usize>,
}

pub(super) fn parse(text: &str) -> Vec<Track> {
    let (mut script, lines) = Script::read(text);
    for line in &lines {
        script.count(line);
    }
    vec![Track {
        language: None,
        cues: lines.iter().map(|line| script.cue(line)).collect(),
    }]
}

impl Script {
    /// Reads a script, or only the head of one. It has yet to be told which
    /// lines [count](Self::count).
    pub fn read(text: &str) -> (Self, Vec<Line<'_>>) {
        let mut section = String::new();
        let mut fields: Vec<String> = Vec::new();
        let mut styles: HashMap<String, Style> = HashMap::new();
        let mut lines = Vec::new();
        let mut canvas = (None, None);
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line.to_ascii_lowercase();
                fields.clear();
                continue;
            }
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            let old = section.starts_with("[v4 ");
            if key.eq_ignore_ascii_case("playresx") {
                canvas.0 = value.parse::<f32>().ok().filter(|x| *x > 0.0);
            } else if key.eq_ignore_ascii_case("playresy") {
                canvas.1 = value.parse::<f32>().ok().filter(|y| *y > 0.0);
            } else if key.eq_ignore_ascii_case("format") {
                let names = value.split(',').map(|name| name.trim().to_ascii_lowercase());
                fields = names.collect();
            } else if key.eq_ignore_ascii_case("style") {
                if let Some((name, style)) = read_style(&fields, value, old) {
                    styles.insert(name, style);
                }
            } else if key.eq_ignore_ascii_case("dialogue") {
                lines.extend(read_line(&fields, value));
            }
        }
        // One of the two may be left out; the format has rules for that.
        let canvas = match canvas {
            (Some(x), Some(y)) => (x, y),
            (Some(x), None) => (x, x * 3.0 / 4.0),
            (None, Some(y)) => (y * 4.0 / 3.0, y),
            (None, None) => (384.0, 288.0),
        };
        let script = Script {
            styles,
            canvas,
            uses: HashMap::new(),
        };
        (script, lines)
    }

    /// Takes a line into account for what is the usual size of type.
    pub fn count(&mut self, line: &Line) {
        // Signs and songs come in hundreds of pieces, each in its place: they
        // count only when there is nothing else.
        let placed = line.text.contains("\\pos(") || line.text.contains("\\move(");
        let counts = if placed { 1 } else { 10_000 };
        *self.uses.entry(line.style.to_owned()).or_default() += counts;
    }

    /// The size most lines have. It is 0 when none says one.
    fn usual(&self) -> f32 {
        let used = |(name, uses): (&String, &usize)| Some((*uses, self.styles.get(name)?.size));
        let most = self.uses.iter().filter_map(used);
        // Of two that are as common, the larger.
        let most = most.max_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        most.map_or(0.0, |(_, size)| size)
    }

    pub fn cue(&self, line: &Line) -> Cue {
        let style = self.styles.get(line.style).cloned().unwrap_or_default();
        cue(line, &style, &self.styles, self.usual(), self.canvas)
    }
}

/// The values of a line by the names its section's `Format` gives them. The
/// last may contain commas.
fn values<'f, 'a>(fields: &'f [String], value: &'a str) -> HashMap<&'f str, &'a str> {
    let parts = value.splitn(fields.len().max(1), ',');
    let names = fields.iter().map(String::as_str);
    names.zip(parts.map(str::trim)).collect()
}

fn read_style(fields: &[String], value: &str, old: bool) -> Option<(String, Style)> {
    let values = values(fields, value);
    let on = |name| values.get(name).is_some_and(|value| !matches!(*value, "0" | ""));
    let color = values.get("primarycolour").and_then(|value| color(value));
    let align: u8 = values.get("alignment")?.parse().unwrap_or(2);
    let style = Style {
        look: Look {
            bold: on("bold"),
            italic: on("italic"),
            underline: on("underline"),
            color: unusual(color),
            scale: 1.0,
        },
        size: values.get("fontsize").and_then(|v| v.parse().ok()).unwrap_or(0.0),
        align: if old { from_old(align) } else { align },
    };
    Some((style_name(values.get("name")?).to_owned(), style))
}

pub(crate) fn style_name(name: &str) -> &str {
    name.trim_start_matches('*')
}

fn read_line<'a>(fields: &[String], value: &'a str) -> Option<Line<'a>> {
    let values = values(fields, value);
    Some(Line {
        start: time(values.get("start")?)?,
        end: time(values.get("end")?)?,
        style: style_name(values.get("style").copied().unwrap_or("Default")),
        text: values.get("text")?,
    })
}

/// `&HAABBGGRR`, `&HBBGGRR&`, or a decimal number, as `0xRRGGBB`.
fn color(text: &str) -> Option<u32> {
    let text = text.trim().trim_end_matches('&').trim_start_matches('&');
    let value = match text.strip_prefix(['H', 'h']) {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => text.parse::<i64>().ok()? as u32,
    };
    Some((value & 0xFF) << 16 | value & 0xFF00 | value >> 16 & 0xFF)
}

/// White is what subtitles are anyway.
fn unusual(color: Option<u32>) -> Option<u32> {
    color.filter(|color| *color != 0xFFFFFF)
}

/// SSA counts 1–3 at the bottom, 5–7 at the top and 9–11 in the middle.
fn from_old(align: u8) -> u8 {
    match align {
        5..=7 => align + 2,
        9..=11 => align - 5,
        _ => align.clamp(1, 3),
    }
}

fn cue(
    line: &Line,
    style: &Style,
    styles: &HashMap<String, Style>,
    usual: f32,
    canvas: (f32, f32),
) -> Cue {
    let scale = |size: f32| {
        if usual > 0.0 && size > 0.0 {
            // Tiny and huge type would not be read, or cover the picture.
            (size / usual).clamp(0.6, 1.6)
        } else {
            1.0
        }
    };
    let base = Look {
        scale: scale(style.size),
        ..style.look
    };
    let mut writer = Writer::new(base);
    let mut align = style.align;
    let mut place = None;
    let mut drawing = false;
    pieces(line.text, |piece| match piece {
        Piece::Text(text) if !drawing => writer.push(text),
        Piece::Text(_) => {}
        Piece::Tag(tag) => match read_tag(tag) {
            Tag::Align(to) => align = to,
            Tag::Place(x, y) => place = Some((x / canvas.0, y / canvas.1)),
            Tag::Bold(on) => writer.look.bold = on.unwrap_or(base.bold),
            Tag::Italic(on) => writer.look.italic = on.unwrap_or(base.italic),
            Tag::Underline(on) => writer.look.underline = on.unwrap_or(base.underline),
            Tag::Color(color) => {
                writer.look.color = match color {
                    Some(color) => unusual(Some(color)),
                    None => base.color,
                }
            }
            Tag::Size(size) => writer.look.scale = size.map_or(base.scale, scale),
            Tag::Reset(name) => {
                let to = styles.get(style_name(name)).unwrap_or(style);
                writer.look = Look {
                    scale: scale(to.size),
                    ..to.look
                };
            }
            Tag::Drawing(on) => drawing = on,
            Tag::Other => {}
        },
    });
    let inside = |(x, y): &(f32, f32)| (0.0..=1.0).contains(x) && (0.0..=1.0).contains(y);
    Cue {
        align,
        place: place.filter(inside),
        ..Cue::new(line.start, line.end, writer.finish())
    }
}

enum Piece<'a> {
    Text(&'a str),
    /// One override, without its backslash.
    Tag(&'a str),
}

/// Goes through a line's text and the overrides in it.
fn pieces<'a>(text: &'a str, mut each: impl FnMut(Piece<'a>)) {
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(block) = rest.strip_prefix('{')
            && let Some(end) = block.find('}')
        {
            tags(&block[..end], &mut each);
            rest = &block[end + 1..];
            continue;
        }
        if let Some(escaped) = rest.strip_prefix('\\') {
            let space = match escaped.chars().next() {
                Some('N') => "\n",
                Some('n') => " ",
                Some('h') => "\u{a0}",
                _ => "",
            };
            if !space.is_empty() {
                each(Piece::Text(space));
                rest = &escaped[1..];
                continue;
            }
        }
        let first = rest.chars().next().map_or(1, char::len_utf8);
        let next = rest[first..].find(['{', '\\']);
        let end = next.map_or(rest.len(), |next| next + first);
        each(Piece::Text(&rest[..end]));
        rest = &rest[end..];
    }
}

/// Divides `\an8\t(0,500,\fs20)` where it is not in parentheses.
fn tags<'a>(block: &'a str, each: &mut impl FnMut(Piece<'a>)) {
    let mut depth = 0;
    let mut start = None;
    for (at, c) in block.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            '\\' if depth <= 0 => {
                if let Some(start) = start {
                    each(Piece::Tag(&block[start..at]));
                }
                start = Some(at + 1);
            }
            _ => {}
        }
    }
    if let Some(start) = start {
        each(Piece::Tag(&block[start..]));
    }
}

enum Tag<'a> {
    Align(u8),
    Place(f32, f32),
    /// `None` goes back to the style.
    Bold(Option<bool>),
    Italic(Option<bool>),
    Underline(Option<bool>),
    Color(Option<u32>),
    Size(Option<f32>),
    Reset(&'a str),
    Drawing(bool),
    Other,
}

fn read_tag(tag: &str) -> Tag<'_> {
    let tag = tag.trim();
    let after = |name: &str| tag.strip_prefix(name);
    /// A number, or nothing at all.
    fn number(text: &str) -> Option<Option<f32>> {
        match text.trim() {
            "" => Some(None),
            text => text.parse().ok().map(Some),
        }
    }
    let on = |name| Some(number(after(name)?)?.map(|value| value != 0.0));
    if let Some(place) = after("pos(").or(after("move(")) {
        let mut numbers = place.trim_end_matches(')').split(',').map(|n| n.trim().parse());
        if let (Some(Ok(x)), Some(Ok(y))) = (numbers.next(), numbers.next()) {
            return Tag::Place(x, y);
        }
    }
    if let Some(Ok(align @ 1..=9)) = after("an").map(str::parse) {
        return Tag::Align(align);
    }
    if let Some(Ok(align)) = after("a").map(str::parse) {
        return Tag::Align(from_old(align));
    }
    if let Some(on) = on("b") {
        return Tag::Bold(on);
    }
    if let Some(on) = on("i") {
        return Tag::Italic(on);
    }
    if let Some(on) = on("u") {
        return Tag::Underline(on);
    }
    if let Some(value) = after("1c").or(after("c"))
        && (value.is_empty() || value.starts_with('&'))
    {
        return Tag::Color(color(value));
    }
    if let Some(size) = after("fs").and_then(number) {
        return Tag::Size(size);
    }
    if let Some(value) = after("p").and_then(number) {
        return Tag::Drawing(value.is_some_and(|value| value > 0.0));
    }
    match after("r") {
        Some(name) => Tag::Reset(name),
        None => Tag::Other,
    }
}

/// Takes the overrides out of another format's text; of what they say, the
/// alignment is kept.
pub(super) fn take_overrides(text: &str) -> (String, Option<u8>) {
    let mut align = None;
    let mut rest = text;
    let mut left = String::with_capacity(text.len());
    while let Some(at) = rest.find("{\\") {
        left.push_str(&rest[..at]);
        let Some(end) = rest[at..].find('}') else {
            rest = &rest[at..];
            break;
        };
        tags(&rest[at + 1..at + end], &mut |piece| {
            if let Piece::Tag(tag) = piece
                && let Tag::Align(to) = read_tag(tag)
            {
                align = Some(to);
            }
        });
        rest = &rest[at + end + 1..];
    }
    left.push_str(rest);
    (left, align)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\
[Script Info]
; made up
PlayResX: 1920
PlayResY: 1080

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, Bold, Italic, Underline, Alignment
Style: Default,Arial,60,&H00FFFFFF,0,0,0,2
Style: Note,Arial,40,&H0000FFFF,-1,0,0,8

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Comment: 0,0:00:00.00,0:00:01.00,Default,,0,0,0,,not shown
Dialogue: 0,0:00:01.50,0:00:03.00,Default,Ann,0,0,0,,Well, yes{a remark}\\N{\\fs30\\i1}中文{\\r} again
Dialogue: 0,0:00:02.00,0:00:04.00,*Note,,0,0,0,,{\\pos(960,108)\\t(0,500,\\fs90\\c&H0000FF&)}Sign
Dialogue: 0,0:00:05.00,0:00:06.00,Default,,0,0,0,,{\\p1}m 0 0 l 100 0{\\p0}after\\hit
Dialogue: 0,0:00:07.00,0:00:08.00,Default,,0,0,0,,{\\c&H0000FF&\\b1}red{\\c\\b0} plain {\\an5}
";

    fn cues(text: &str) -> Vec<Cue> {
        parse(text).remove(0).cues
    }

    #[test]
    fn reads_lines_and_their_styles() {
        let cues = cues(FILE);
        assert_eq!(cues.len(), 4);
        let first = &cues[0];
        assert_eq!((first.start, first.end, first.align), (1.5, 3.0, 2));
        assert_eq!(first.text(), "Well, yes\n中文 again");
        let looks: Vec<_> = first.spans.iter().map(|s| (s.look.italic, s.look.scale)).collect();
        assert_eq!(looks, [(false, 1.0), (true, 0.6), (false, 1.0)]);

        let sign = &cues[1];
        assert_eq!((sign.align, sign.place), (8, Some((0.5, 0.1))));
        let look = sign.spans[0].look;
        assert!(look.bold);
        assert_eq!(look.color, Some(0xFFFF00), "the style's, not the animation's");
        assert!((look.scale - 2.0 / 3.0).abs() < 1e-3);

        assert_eq!(cues[2].text(), "after\u{a0}it", "no drawing commands");
        let red = &cues[3];
        assert_eq!((red.spans[0].look.color, red.spans[0].look.bold), (Some(0xFF0000), true));
        assert_eq!((red.spans[1].look.color, red.spans[1].look.bold), (None, false));
        assert_eq!(red.align, 5);
    }

    #[test]
    fn reads_ssa() {
        let cues = cues(
            "[Script Info]\nScriptType: v4.00\n[V4 Styles]\n\
             Format: Name, Fontsize, PrimaryColour, Bold, Italic, Alignment\n\
             Style: Top,20,65535,0,-1,6\n[Events]\n\
             Format: Marked, Start, End, Style, Text\n\
             Dialogue: Marked=0,0:00:01.00,0:00:02.00,Top,Up here{\\a2}\n\
             Dialogue: Marked=0,0:00:03.00,0:00:04.00,Top,{\\a10}Middle\n",
        );
        assert_eq!(cues[0].align, 2);
        assert_eq!(cues[0].spans[0].look.color, Some(0xFFFF00));
        assert!(cues[0].spans[0].look.italic);
        assert_eq!(cues[1].align, 5);
    }

    #[test]
    fn copes_with_broken_lines() {
        assert!(cues("[Events]\nDialogue: 0,0:00:01.00").is_empty());
        let cues = cues(
            "[Events]\nFormat: Start, End, Text\n\
             Dialogue: 0:00:01.00,0:00:02.00,open {brace \\ and\\N\n\
             Dialogue: x,0:00:02.00,no time\n",
        );
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text(), "open {brace \\ and");
    }

    #[test]
    fn lends_its_overrides_to_srt() {
        let (text, align) = take_overrides("{\\an8\\b1}Up{note} {\\i1}there {\\");
        assert_eq!((text.as_str(), align), ("Up{note} there {\\", Some(8)));
    }
}
