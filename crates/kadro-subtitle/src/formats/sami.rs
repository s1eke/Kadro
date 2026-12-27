//! SAMI, the format of Korean subtitles: text from one `<SYNC>` to the next,
//! often in several languages at once.

use crate::{
    Cue, Track,
    text::{Writer, attribute, write_html},
};

struct Class {
    name: String,
    language: Option<String>,
    cues: Vec<Cue>,
    /// What shows since when.
    open: Option<(f64, String)>,
}

impl Class {
    fn end(&mut self, at: f64) {
        if let Some((start, text)) = self.open.take() {
            let mut writer = Writer::default();
            write_html(&mut writer, &text);
            self.cues.push(Cue::new(start, at, writer.finish()));
        }
    }
}

pub(super) fn parse(text: &str) -> Vec<Track> {
    let mut classes: Vec<Class> = Vec::new();
    let mut time = 0.0;
    // Text goes to the class of the paragraph it is in.
    let mut rest = text;
    while let Some(start) = find_tag(rest, "sync") {
        let sync = &rest[start..];
        let Some(end) = sync.find('>') else { break };
        time = attribute(&sync[1..end], "start")
            .and_then(|start| start.trim_end_matches("ms").parse::<f64>().ok())
            .map_or(time, |ms| ms / 1000.0);
        rest = &sync[end + 1..];
        let stop = [find_tag(rest, "sync"), find_tag(rest, "/body")];
        let stop = stop.into_iter().flatten().min().unwrap_or(rest.len());
        let mut body = &rest[..stop];
        rest = &rest[stop..];

        while let Some(start) = find_tag(body, "p") {
            let paragraph = &body[start..];
            let Some(end) = paragraph.find('>') else { break };
            let name = attribute(&paragraph[1..end], "class").unwrap_or_default();
            body = &paragraph[end + 1..];
            let stop = find_tag(body, "p").unwrap_or(body.len());
            // Line breaks are `<br>`: the file's own mean nothing.
            let words: Vec<&str> = body[..stop].split_whitespace().collect();
            let words = words.join(" ");
            body = &body[stop..];

            let index = classes.iter().position(|class| class.name.eq_ignore_ascii_case(name));
            let index = index.unwrap_or_else(|| {
                classes.push(Class {
                    name: name.to_owned(),
                    language: language(text, name),
                    cues: Vec::new(),
                    open: None,
                });
                classes.len() - 1
            });
            classes[index].end(time);
            // A space on its own takes the text away.
            if !words.replace("&nbsp;", "").trim().is_empty() {
                classes[index].open = Some((time, words));
            }
        }
    }
    for class in &mut classes {
        // Nothing takes the last one away.
        let end = class.open.as_ref().map_or(0.0, |(start, _)| start + 5.0);
        class.end(end);
    }
    // The language with the most to say first: some are nearly empty.
    classes.sort_by_key(|class| std::cmp::Reverse(class.cues.len()));
    classes
        .into_iter()
        .map(|class| Track {
            language: class.language,
            cues: class.cues,
        })
        .collect()
}

/// Where the tag `<name` starts, not one whose name only begins like it.
fn find_tag(text: &str, name: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = text[from..].find('<') {
        let at = from + at;
        let after = &text.as_bytes()[at + 1..];
        if after.len() >= name.len()
            && after[..name.len()].eq_ignore_ascii_case(name.as_bytes())
            && !after.get(name.len()).is_some_and(u8::is_ascii_alphanumeric)
        {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

/// The `lang` of a class in the style sheet: `.KRCC { …; lang: ko-KR; }`.
fn language(text: &str, class: &str) -> Option<String> {
    if class.is_empty() {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    let rule = &lower[lower.find(&format!(".{}", class.to_ascii_lowercase()))?..];
    let rule = &rule[..rule.find('}')?];
    let value = rule[rule.find("lang")? + 4..].trim_start().strip_prefix(':')?;
    let value = value.split(';').next()?.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_language() {
        let tracks = parse(
            "<SAMI><HEAD><STYLE TYPE=\"text/css\"><!--\n\
             P { font-size: 20pt; }\n\
             .KRCC { Name: Korean; lang: ko-KR; SAMIType: CC; }\n\
             .ENCC { Name: English; lang: en-US; }\n--></STYLE></HEAD><BODY>\n\
             <SYNC Start=1000><P Class=KRCC>안녕<br>하세요\n<P Class=ENCC>Hello\n\
             <SYNC Start=2500><P Class=KRCC>&nbsp;\n<P Class=ENCC>&nbsp;\n\
             <SYNC Start=\"4000\"><P Class='KRCC'><font color=yellow>끝</font>\n\
             </BODY></SAMI>",
        );
        assert_eq!(tracks.len(), 2);
        let (korean, english) = (&tracks[0], &tracks[1]);
        assert_eq!(korean.language.as_deref(), Some("ko-kr"));
        assert_eq!(english.language.as_deref(), Some("en-us"));
        let cues: Vec<_> = korean.cues.iter().map(|c| (c.start, c.end, c.text())).collect();
        assert_eq!(
            cues,
            [(1.0, 2.5, "안녕\n하세요".into()), (4.0, 9.0, "끝".into())]
        );
        assert_eq!(korean.cues[1].spans[0].look.color, Some(0xFFFF00));
        assert_eq!(english.cues.len(), 1);
    }

    #[test]
    fn one_text_ends_where_the_next_begins() {
        let tracks = parse("<sync start=0><p>a<sync start=1000><p>b<sync start=bad><p>c");
        let cues: Vec<_> = tracks[0].cues.iter().map(|c| (c.start, c.end)).collect();
        assert_eq!(cues, [(0.0, 1.0), (1.0, 1.0), (1.0, 6.0)]);
    }
}
