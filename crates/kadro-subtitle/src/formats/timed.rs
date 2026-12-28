//! SRT and WebVTT: a line with two times, then text.

use crate::{
    Cue, Track,
    formats::ass,
    text::{Writer, time, write_html},
};

pub(super) fn parse(text: &str) -> Vec<Track> {
    let web = text.trim_start().starts_with("WEBVTT");
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    // The lines with times say where cues are, whatever is between them:
    // files with missing numbers or empty lines are common.
    let heads: Vec<(usize, Head)> = lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| Some((index, head(line)?)))
        .collect();
    let mut cues = Vec::with_capacity(heads.len());
    for (nth, (index, head)) in heads.iter().enumerate() {
        let next = heads.get(nth + 1).map_or(lines.len(), |(next, _)| *next);
        let mut body = &lines[index + 1..next];
        if web {
            // A cue ends at an empty line; notes and the next cue's name
            // follow it.
            let end = body.iter().position(|line| line.is_empty());
            body = &body[..end.unwrap_or(body.len())];
        } else if nth + 1 < heads.len() {
            body = without_number(body, nth + 2);
        }
        cues.push(cue(head.start, head.end, head.align, &body.join("\n")));
    }
    let language = web
        .then(|| {
            let mut head = lines.iter().take_while(|line| !line.is_empty());
            head.find_map(|line| line.strip_prefix("Language:"))
        })
        .flatten()
        .map(|language| language.trim().to_owned());
    vec![Track { language, cues }]
}

/// Leaves out the number of the next cue, which would be `next`, at the end of
/// `body`.
fn without_number<'a, 'b>(body: &'a [&'b str], next: usize) -> &'a [&'b str] {
    let end = body.iter().rposition(|line| !line.trim().is_empty());
    let Some(end) = end else {
        return body;
    };
    let (before, number) = (&body[..end], body[end].trim());
    if !number.chars().all(|c| c.is_ascii_digit()) {
        return body;
    }
    // Some files have an empty line after the number too. A number there may
    // as well be all that somebody says.
    let apart = end + 1 < body.len();
    let after_text = before.last().is_some_and(|line| line.trim().is_empty())
        && before.iter().any(|line| !line.trim().is_empty());
    if !apart || after_text || number.parse() == Ok(next) {
        before
    } else {
        body
    }
}

struct Head {
    start: f64,
    end: f64,
    align: Option<u8>,
}

/// Reads `00:00:01,000 --> 00:00:02,000`, and what WebVTT puts after it.
fn head(line: &str) -> Option<Head> {
    let (start, rest) = line.split_once("-->")?;
    let mut rest = rest.split_whitespace();
    Some(Head {
        start: time(start)?,
        end: time(rest.next()?)?,
        align: align(rest),
    })
}

/// WebVTT settings as a place on the number pad.
pub(crate) fn align<'a>(settings: impl Iterator<Item = &'a str>) -> Option<u8> {
    let (mut row, mut column) = (0, 2);
    let mut given = false;
    for setting in settings {
        match setting.split_once(':') {
            Some(("line", line)) => {
                let line = line.split(',').next().unwrap_or(line);
                let place = match line.strip_suffix('%') {
                    Some(share) => share.parse().unwrap_or(100.0),
                    // Lines from the top, or with a minus from the bottom.
                    None => match line.parse::<f64>() {
                        Ok(line) if line >= 0.0 => line * 7.0,
                        _ => 100.0,
                    },
                };
                row = if place < 34.0 { 6 } else { 0 };
                given = true;
            }
            Some(("align", "start" | "left")) => (column, given) = (1, true),
            Some(("align", "end" | "right")) => (column, given) = (3, true),
            _ => {}
        }
    }
    given.then_some(row + column)
}

/// A cue with the tags of these formats in its text.
pub(crate) fn cue(start: f64, end: f64, align: Option<u8>, body: &str) -> Cue {
    let mut writer = Writer::default();
    // Some SRT files borrow `{\an8}` and more from ASS.
    let (body, borrowed) = ass::take_overrides(body);
    write_html(&mut writer, &body);
    let mut cue = Cue::new(start, end, writer.finish());
    if let Some(align) = borrowed.or(align) {
        cue.align = align;
    }
    cue
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cues(text: &str) -> Vec<Cue> {
        parse(text).remove(0).cues
    }

    #[test]
    fn reads_srt() {
        let cues = cues(
            "1\r\n00:00:01,000 --> 00:00:02,500\r\n第一行\r\n<i>第二行</i>\r\n\r\n\
             2\r\n00:01:00.000 --> 00:01:03.000 X1:40 X2:600\r\n{\\an8}Top\r\n\r\n",
        );
        assert_eq!(cues.len(), 2);
        assert_eq!((cues[0].start, cues[0].end), (1.0, 2.5));
        assert_eq!(cues[0].text(), "第一行\n第二行");
        assert!(cues[0].spans[1].look.italic);
        assert_eq!((cues[1].start, cues[1].align), (60.0, 8));
        assert_eq!(cues[1].text(), "Top");
    }

    #[test]
    fn copes_with_careless_srt() {
        // No numbers, no empty lines, empty lines inside, a number as text.
        let cues = cues(
            "00:00:01,000 --> 00:00:02,000\nOne\n\nstill one\n\
             2\n00:00:03,000-->00:00:04,000\n1984\n\n3\n00:00:05,000 --> 00:00:06,000\n42",
        );
        let texts: Vec<_> = cues.iter().map(Cue::text).collect();
        assert_eq!(texts, ["One\n\nstill one", "1984", "42"]);
    }

    #[test]
    fn copes_with_empty_lines_everywhere() {
        // As in a file that goes around: the times stand apart from the text,
        // and the numbers from the times.
        let cues = cues(
            "00:00:04,000 --> 00:00:06\n\n主引擎开始启动\n\n\n\n1\n\n\
             00:00:23,000 --> 00:00:24,500\n\n你太无耻了, Thom.\n\n \n\n2\n\n\
             00:00:25,000 --> 00:00:27,000\n42\n\n\
             00:00:28,000 --> 00:00:29,000\n\n\n5\n\n\
             00:00:30,000 --> 00:00:31,000\n\n完\n\n",
        );
        let texts: Vec<_> = cues.iter().map(Cue::text).collect();
        assert_eq!(texts, ["主引擎开始启动", "你太无耻了, Thom.", "42", "", "完"]);
        assert_eq!((cues[0].start, cues[0].end), (4.0, 6.0));
    }

    #[test]
    fn reads_webvtt() {
        let track = parse(
            "WEBVTT - made up\nLanguage: en-GB\n\nSTYLE\n::cue { color: red }\n\n\
             NOTE nothing\n\nintro\n00:01.000 --> 00:02.000 line:0 align:start\n\
             <v Ann>Hi &amp; <c.loud>bye</c></v>\n\nNOTE between\n\n\
             01:00:00.000 --> 01:00:01.000\n- One\n- Two\n",
        )
        .remove(0);
        assert_eq!(track.language.as_deref(), Some("en-GB"));
        let cues = track.cues;
        assert_eq!(cues.len(), 2);
        assert_eq!((cues[0].text().as_str(), cues[0].align), ("Hi & bye", 7));
        assert_eq!((cues[1].start, cues[1].align), (3600.0, 2));
        assert_eq!(cues[1].text(), "- One\n- Two");
    }

    #[test]
    fn keeps_line_places() {
        let of = |settings: &str| align(settings.split_whitespace());
        assert_eq!(of("line:90%"), Some(2));
        assert_eq!(of("line:-1 align:end"), Some(3));
        assert_eq!(of("line:5%,start"), Some(8));
        assert_eq!(of("position:50%"), None);
    }
}
