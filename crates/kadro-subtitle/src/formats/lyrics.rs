//! LRC: `[01:02.50]A line`, until the next.

use crate::{
    Cue, Track,
    text::{Writer, time},
};

pub(super) fn looks_like(start: &str) -> bool {
    start.lines().any(|line| !stamps(line).0.is_empty())
}

/// The times in front of a line, and the line.
fn stamps(line: &str) -> (Vec<f64>, &str) {
    let mut times = Vec::new();
    let mut rest = line.trim();
    while let Some((stamp, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
        let Some(time) = time(stamp) else { break };
        times.push(time);
        rest = after.trim_start();
    }
    (times, rest)
}

pub(super) fn parse(text: &str) -> Vec<Track> {
    // `[offset:+500]`: this many milliseconds earlier.
    let offset = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("[offset:")?.strip_suffix(']'))
        .and_then(|offset| offset.trim().parse::<f64>().ok())
        .unwrap_or(0.0)
        / 1000.0;
    let mut lines: Vec<(f64, &str)> = text
        .lines()
        .flat_map(|line| {
            let (times, words) = stamps(line);
            times.into_iter().map(move |time| ((time - offset).max(0.0), words))
        })
        .collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let cues = lines.iter().enumerate().map(|(index, (start, words))| {
        let end = lines.get(index + 1).map_or(start + 5.0, |(next, _)| *next);
        let mut writer = Writer::default();
        // Word-by-word times, `<01:02.50>`, are left out.
        let mut rest = *words;
        while let Some((before, after)) = rest.split_once('<') {
            writer.push(before);
            rest = match after.split_once('>') {
                Some((stamp, after)) if time(stamp).is_some() => after,
                _ => {
                    writer.push("<");
                    after
                }
            };
        }
        writer.push(rest);
        Cue::new(*start, end, writer.finish())
    });
    vec![Track {
        language: None,
        cues: cues.collect(),
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_a_line_until_the_next() {
        let text = "[ti:Song]\n[offset:500]\n[00:01.50][00:10.50]Chorus\n\
                    [00:05.50]<00:05.50>Ver<00:05.80>se\n[00:07.50]\n";
        assert!(looks_like(text));
        let cues = parse(text).remove(0).cues;
        let cues: Vec<_> = cues.iter().map(|c| (c.start, c.end, c.text())).collect();
        assert_eq!(
            cues,
            [
                (1.0, 5.0, "Chorus".into()),
                (5.0, 7.0, "Verse".into()),
                (7.0, 10.0, String::new()),
                (10.0, 15.0, "Chorus".into()),
            ]
        );
        assert!(!looks_like("[Script Info]\n[x]"));
    }
}
