//! Text, from bytes to spans.

use std::borrow::Cow;

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};

use crate::{Look, Span};

/// Bytes as text, and the name of the encoding they turned out to be in.
pub fn decode<'a>(data: &'a [u8], locale: Option<&str>) -> (Cow<'a, str>, &'static str) {
    let encoding = encoding_of(data, locale);
    // This takes a byte order mark off, and goes by it.
    let (text, encoding, _) = encoding.decode(data);
    (text, encoding.name())
}

fn encoding_of(data: &[u8], locale: Option<&str>) -> &'static Encoding {
    if let Some((encoding, _)) = Encoding::for_bom(data) {
        return encoding;
    }
    // UTF-16 without a mark: line breaks and digits have a zero byte, which no
    // other text has.
    let sample = &data[..data.len().min(4096) & !1];
    let zeros = |offset: usize| {
        let bytes = sample.iter().skip(offset).step_by(2);
        bytes.filter(|byte| **byte == 0).count() * 10
    };
    if zeros(1) > sample.len() {
        return UTF_16LE;
    }
    if zeros(0) > sample.len() {
        return UTF_16BE;
    }
    // A cut or damaged character does not make a file something else.
    match std::str::from_utf8(data) {
        Ok(_) => return UTF_8,
        Err(error) if data.len() - error.valid_up_to() < 4 => return UTF_8,
        Err(_) => {}
    }
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(data, true);
    detector.guess(country_of(locale), Utf8Detection::Allow)
}

/// The country code that tells encodings of the same script apart.
fn country_of(locale: Option<&str>) -> Option<&'static [u8]> {
    let locale = locale?.to_ascii_lowercase();
    let traditional = ["hant", "tw", "hk", "mo"];
    let country: &[u8] = match locale.split(['-', '_']).next()? {
        "zh" if locale.split(['-', '_']).any(|part| traditional.contains(&part)) => b"tw",
        "zh" => b"cn",
        "ja" => b"jp",
        "ko" => b"kr",
        "ru" => b"ru",
        "th" => b"th",
        "el" => b"gr",
        "tr" => b"tr",
        "he" => b"il",
        "vi" => b"vn",
        _ => return None,
    };
    Some(country)
}

/// Collects text as it is styled.
#[derive(Default)]
pub(crate) struct Writer {
    spans: Vec<Span>,
    pub look: Look,
}

impl Writer {
    pub fn new(look: Look) -> Self {
        Writer {
            spans: Vec::new(),
            look,
        }
    }

    pub fn push(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        match self.spans.last_mut() {
            Some(last) if last.look == self.look => last.text.push_str(text),
            _ => self.spans.push(Span {
                text: text.to_owned(),
                look: self.look,
            }),
        }
    }

    /// The spans, without space and empty lines around them.
    pub fn finish(mut self) -> Vec<Span> {
        while let Some(first) = self.spans.first_mut() {
            first.text = first.text.trim_start().to_owned();
            if !first.text.is_empty() {
                break;
            }
            self.spans.remove(0);
        }
        while let Some(last) = self.spans.last_mut() {
            last.text.truncate(last.text.trim_end().len());
            if !last.text.is_empty() {
                break;
            }
            self.spans.pop();
        }
        self.spans
    }
}

/// Writes text with the HTML-like tags of SRT, WebVTT and SAMI.
pub(crate) fn write_html(writer: &mut Writer, text: &str) {
    // The look each open tag found, to go back to.
    let mut open: Vec<(String, Look)> = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['<', '&']) {
        writer.push(&rest[..at]);
        rest = &rest[at..];
        if rest.starts_with('&') {
            let (character, len) = entity(rest);
            writer.push(character.encode_utf8(&mut [0; 4]));
            rest = &rest[len..];
            continue;
        }
        let tag = rest[1..]
            .starts_with(|c: char| c.is_ascii_alphanumeric() || "/!?".contains(c))
            .then(|| rest.find('>'))
            .flatten();
        let Some(end) = tag else {
            // "I <3 you".
            writer.push("<");
            rest = &rest[1..];
            continue;
        };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '.' || c == '/')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if tag.starts_with('/') {
            if let Some(index) = open.iter().rposition(|(other, _)| *other == name) {
                writer.look = open[index].1;
                open.truncate(index);
            }
            continue;
        }
        let before = writer.look;
        match name.as_str() {
            "br" => writer.push("\n"),
            "b" | "strong" => writer.look.bold = true,
            "i" | "em" => writer.look.italic = true,
            "u" => writer.look.underline = true,
            "font" => {
                if let Some(color) = attribute(tag, "color").and_then(color) {
                    writer.look.color = Some(color);
                }
            }
            _ => {}
        }
        if name != "br" {
            open.push((name, before));
        }
    }
    writer.push(rest);
}

/// The value of an attribute in a tag, with or without quotes.
pub(crate) fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    loop {
        let at = from + lower[from..].find(name)?;
        let value = tag[at + name.len()..].trim_start();
        let apart = lower[..at].ends_with(|c: char| c.is_whitespace() || c == ';');
        if let Some(value) = value.strip_prefix('=').filter(|_| apart) {
            let value = value.trim_start();
            return match value.chars().next()? {
                quote @ ('"' | '\'') => value[1..].split(quote).next(),
                _ => value.split(|c: char| c.is_whitespace() || c == '>').next(),
            };
        }
        from = at + name.len();
    }
}

/// `#rrggbb`, `rrggbb` or a name.
fn color(text: &str) -> Option<u32> {
    let text = text.trim();
    let digits = text.trim_start_matches('#');
    if digits.len() == 6
        && let Ok(color) = u32::from_str_radix(digits, 16)
    {
        return Some(color);
    }
    Some(match text.to_ascii_lowercase().as_str() {
        "white" => 0xFFFFFF,
        "yellow" => 0xFFFF00,
        "red" => 0xFF0000,
        "lime" => 0x00FF00,
        "green" => 0x008000,
        "blue" => 0x0000FF,
        "cyan" | "aqua" => 0x00FFFF,
        "magenta" | "fuchsia" => 0xFF00FF,
        "orange" => 0xFFA500,
        "pink" => 0xFFC0CB,
        "gray" | "grey" => 0x808080,
        "silver" => 0xC0C0C0,
        _ => return None,
    })
}

/// The character an entity at the start of `text` stands for, and its length.
fn entity(text: &str) -> (char, usize) {
    let plain = ('&', 1);
    let Some(end) = text.find(';').filter(|end| *end < 10) else {
        return plain;
    };
    let name = &text[1..end];
    let character = match name.to_ascii_lowercase().as_str() {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{a0}'),
        "lrm" => Some('\u{200e}'),
        "rlm" => Some('\u{200f}'),
        other => {
            let number = other.strip_prefix('#');
            let code = number.and_then(|number| match number.strip_prefix('x') {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => number.parse().ok(),
            });
            code.and_then(char::from_u32)
        }
    };
    character.map_or(plain, |character| (character, end + 1))
}

/// Seconds from `H:MM:SS.mmm`, `MM:SS,mmm` and the like.
pub(crate) fn time(text: &str) -> Option<f64> {
    let mut seconds = 0.0;
    let mut parts = 0;
    for part in text.trim().split(':') {
        let part = part.trim().replace(',', ".");
        if !part.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
        parts += 1;
    }
    (2..=3).contains(&parts).then_some(seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(text: &str) -> Vec<(String, Look)> {
        let mut writer = Writer::default();
        write_html(&mut writer, text);
        let spans = writer.finish().into_iter();
        spans.map(|span| (span.text, span.look)).collect()
    }

    #[test]
    fn tells_encodings_apart() {
        let chinese = "1\n00:00:01,000 --> 00:00:02,000\n你好,世界。这是一个字幕文件,我们在这里。\n";
        let japanese = "1\n00:00:01,000 --> 00:00:02,000\nこんにちは、世界。これは字幕です。\n";
        let korean = "1\n00:00:01,000 --> 00:00:02,000\n안녕하세요. 이것은 자막 파일입니다.\n";
        let traditional = "1\n00:00:01,000 --> 00:00:02,000\n這是一個繁體中文的字幕檔,我們會在這裡說話。\n";
        let russian = "1\n00:00:01,000 --> 00:00:02,000\nПривет, мир. Это файл субтитров.\n";
        for (text, encoding, name) in [
            (chinese, encoding_rs::GBK, "GBK"),
            (japanese, encoding_rs::SHIFT_JIS, "Shift_JIS"),
            (korean, encoding_rs::EUC_KR, "EUC-KR"),
            (traditional, encoding_rs::BIG5, "Big5"),
            (russian, encoding_rs::WINDOWS_1251, "windows-1251"),
        ] {
            let (bytes, _, lossy) = encoding.encode(text);
            assert!(!lossy, "{name}");
            let (decoded, found) = decode(&bytes, None);
            assert_eq!((decoded.as_ref(), found), (text, name));
            assert_eq!(decode(text.as_bytes(), None), (text.into(), "UTF-8"));
            let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            assert_eq!(decode(&wide, None).0, text, "UTF-16 without a mark");
            let mut marked = vec![0xFE, 0xFF];
            marked.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
            assert_eq!(decode(&marked, None).0, text, "UTF-16 with one");
        }
        assert_eq!(decode("\u{feff}hi".as_bytes(), None).0, "hi");
        // Cut in the middle of a character.
        assert_eq!(decode(&"你好".as_bytes()[..5], None).1, "UTF-8");
    }

    #[test]
    fn styles_text_by_its_tags() {
        let plain = Look::default();
        let italic = Look {
            italic: true,
            ..plain
        };
        let red = Look {
            color: Some(0xFF0000),
            ..plain
        };
        assert_eq!(
            spans("<i>Hello</i> there,\n<font color=\"#ff0000\">you <b>two</b></font>!"),
            [
                ("Hello".into(), italic),
                (" there,\n".into(), plain),
                ("you ".into(), red),
                ("two".into(), Look { bold: true, ..red }),
                ("!".into(), plain),
            ]
        );
        assert_eq!(spans("<FONT size=3 COLOR=yellow>a")[0].1.color, Some(0xFFFF00));
        assert_eq!(spans("I <3 you & 5 < 6"), [("I <3 you & 5 < 6".into(), plain)]);
        assert_eq!(spans("a &amp; b&#39;s &lt;c&gt;"), [("a & b's <c>".into(), plain)]);
        assert_eq!(spans("<v Ann>one<br/>two</v>"), [("one\ntwo".into(), plain)]);
        assert_eq!(spans("</i>odd<i>"), [("odd".into(), plain)]);
    }

    #[test]
    fn reads_times() {
        assert_eq!(time("00:01:02,500"), Some(62.5));
        assert_eq!(time(" 1:00:00.04 "), Some(3600.04));
        assert_eq!(time("01:02.5"), Some(62.5));
        for wrong in ["", "5", "a:b:c", "-1:02", "1:2:3:4"] {
            assert_eq!(time(wrong), None, "{wrong}");
        }
    }
}
