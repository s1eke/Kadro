//! MicroDVD: `{25}{75}Text|on two lines`, in frames.

use crate::{Cue, Track, text::Writer};

/// Films, for want of anything better.
const USUAL: f64 = 24_000.0 / 1001.0;

pub(super) fn looks_like(start: &str) -> bool {
    let mut lines = start.lines().map(str::trim).filter(|line| !line.is_empty());
    lines.next().is_some_and(|line| line_of(line).is_some())
}

/// The two numbers and the text of a line.
fn line_of(line: &str) -> Option<(u32, Option<u32>, &str)> {
    let (start, rest) = line.strip_prefix('{')?.split_once('}')?;
    let (end, text) = rest.strip_prefix('{')?.split_once('}')?;
    let end = match end {
        "" => None,
        end => Some(end.parse().ok()?),
    };
    Some((start.parse().ok()?, end, text))
}

pub(super) fn parse(text: &str, frame_rate: Option<f64>) -> Vec<Track> {
    let lines: Vec<_> = text.lines().map(str::trim).filter_map(line_of).collect();
    // The first line may say the frame rate the file was made for.
    let said = lines.first().and_then(|(start, _, text)| {
        let rate = text.trim().replace(',', ".").parse::<f64>().ok()?;
        (*start <= 1 && (10.0..=130.0).contains(&rate)).then_some(rate)
    });
    let rate = said
        .or(frame_rate.filter(|rate| *rate > 1.0))
        .unwrap_or(USUAL);
    let lines = &lines[usize::from(said.is_some())..];
    let cues = lines.iter().enumerate().map(|(index, (start, end, text))| {
        let next = lines.get(index + 1).map(|(start, _, _)| *start);
        let seconds = |frame: u32| f64::from(frame) / rate;
        let end = end.or(next).map_or(seconds(*start) + 5.0, seconds);
        Cue::new(seconds(*start), end, spans(text))
    });
    vec![Track {
        language: None,
        cues: cues.collect(),
    }]
}

/// `{y:i}` styles its line, `{Y:i}` all that follow, `|` divides lines.
fn spans(text: &str) -> Vec<crate::Span> {
    let mut writer = Writer::default();
    let mut whole = writer.look;
    for (index, mut line) in text.split('|').enumerate() {
        if index > 0 {
            writer.push("\n");
        }
        writer.look = whole;
        while let Some((tag, rest)) = line.strip_prefix('{').and_then(|l| l.split_once('}')) {
            line = rest;
            let Some((key, value)) = tag.split_once(':') else {
                continue;
            };
            let mut look = writer.look;
            match key {
                "y" | "Y" => {
                    look.italic |= value.contains('i');
                    look.bold |= value.contains('b');
                    look.underline |= value.contains('u');
                }
                "c" | "C" => {
                    // `$BBGGRR`.
                    let digits = value.trim_start_matches('$');
                    if let Ok(color) = u32::from_str_radix(digits, 16) {
                        look.color =
                            Some((color & 0xFF) << 16 | color & 0xFF00 | color >> 16 & 0xFF);
                    }
                }
                _ => {}
            }
            writer.look = look;
            if key.starts_with(|c: char| c.is_ascii_uppercase()) {
                whole = look;
            }
        }
        // A slash in front is an older way to say italics.
        if let Some(rest) = line.strip_prefix('/') {
            writer.look.italic = true;
            line = rest;
        }
        writer.push(line);
    }
    writer.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_frames() {
        let text = "{1}{1}25.000\n{25}{75}One|{y:i}two\n{100}{}{Y:b}{c:$0000FF}Red\n{200}{250}End";
        assert!(looks_like(text));
        let cues = parse(text, Some(50.0)).remove(0).cues;
        assert_eq!(cues.len(), 3);
        assert_eq!((cues[0].start, cues[0].end), (1.0, 3.0));
        assert_eq!(cues[0].text(), "One\ntwo");
        assert!(cues[0].spans[1].look.italic);
        assert_eq!((cues[1].start, cues[1].end), (4.0, 8.0), "until the next");
        assert!(cues[1].spans[0].look.bold);
        assert_eq!(cues[1].spans[0].look.color, Some(0xFF0000));
        let cues = parse("{50}{100}a", Some(50.0)).remove(0).cues;
        assert_eq!(cues[0].start, 1.0, "the video's frame rate");
        assert!(!looks_like("1\n00:00:01,000 --> 00:00:02,000\n{a}{b}"));
    }
}
