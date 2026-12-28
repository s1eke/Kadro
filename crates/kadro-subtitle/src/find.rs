//! Which subtitle files belong to a video, by their names.

use std::cmp::Reverse;

/// A file that belongs to the video.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    /// Its place in the list asked about.
    pub index: usize,
    /// A BCP 47 tag, when the name tells.
    pub language: Option<&'static str>,
    /// What its name says beyond the video's: `chs`, `director's cut`.
    pub label: String,
}

/// Whether a file is one [`read`](crate::read) understands, by its name.
pub fn is_subtitle(name: &str) -> bool {
    let kinds = ["srt", "ass", "ssa", "vtt", "smi", "sami", "sub", "lrc"];
    let kind = name.rsplit_once('.').map(|(_, kind)| kind.to_ascii_lowercase());
    kind.is_some_and(|kind| kinds.contains(&kind.as_str()))
}

/// The files in `names` that belong to `video`, the best first. `locale` is
/// the user's language.
pub fn matching(video: &str, names: &[impl AsRef<str>], locale: &str) -> Vec<Match> {
    let video = stem(video).to_lowercase();
    let mut found: Vec<_> = names
        .iter()
        .enumerate()
        .filter(|(_, name)| is_subtitle(name.as_ref()))
        .filter_map(|(index, name)| {
            let stem = stem(name.as_ref());
            let (closeness, label) = compare(&video, stem)?;
            let label = label.trim_matches(|c: char| !c.is_alphanumeric() && c != ')' && c != ']');
            let found = Match {
                index,
                language: language_of(label),
                label: label.to_owned(),
            };
            Some((closeness, found))
        })
        .collect();
    // The user's language, then all that is said before signs alone, then the
    // closest name, then a stable order.
    found.sort_by_key(|(closeness, found)| {
        (
            Reverse(preference(found.language, locale)),
            is_forced(&found.label),
            Reverse(*closeness),
            found.index,
        )
    });
    found.into_iter().map(|(_, found)| found).collect()
}

/// How close a subtitle's name is to the video's, and what it adds to it.
fn compare<'a>(video: &str, subtitle: &'a str) -> Option<(u8, &'a str)> {
    let lower = subtitle.to_lowercase();
    if lower == *video {
        return Some((3, ""));
    }
    if let Some(rest) = lower.strip_prefix(video)
        && rest.starts_with(|c: char| !c.is_alphanumeric())
    {
        // Lower case can be longer than upper: count characters.
        let skip = lower.chars().count() - rest.chars().count();
        let at = subtitle.char_indices().nth(skip).map_or(subtitle.len(), |(at, _)| at);
        return Some((2, &subtitle[at..]));
    }
    // The same episode of the same series, released by someone else.
    let (ours, theirs) = (episode(video)?, episode(&lower)?);
    let same_series = {
        let title = |name: &str, end: usize| -> String {
            name[..end].chars().filter(|c| c.is_alphanumeric()).collect()
        };
        let (ours, theirs) = (title(video, ours.1), title(&lower, theirs.1));
        ours.starts_with(&theirs) || theirs.starts_with(&ours)
    };
    let label = subtitle.rsplit_once('.').map_or("", |(_, label)| label);
    let label = if language_of(label).is_some() { label } else { "" };
    (ours.0 == theirs.0 && same_series).then_some((1, label))
}

/// Season and episode, and where in the name they start: `S01E02`, `1x02`,
/// `EP02`, `第02集`.
fn episode(name: &str) -> Option<((u32, u32), usize)> {
    let number = |text: &str| -> Option<(u32, usize)> {
        let len = text.bytes().take_while(u8::is_ascii_digit).count();
        (1..=3).contains(&len).then(|| Some((text[..len].parse().ok()?, len)))?
    };
    let starts = |at: usize| !name[..at].ends_with(|c: char| c.is_ascii_alphanumeric());
    for (at, c) in name.char_indices() {
        let rest = &name[at..];
        if c == 's'
            && starts(at)
            && let Some((season, len)) = number(&rest[1..])
            && let after = rest[1 + len..].trim_start_matches(['.', ' ', '_'])
            && let Some(after) = after.strip_prefix('e')
            && let Some((episode, _)) = number(after.trim_start_matches('p'))
        {
            return Some(((season, episode), at));
        }
        if c.is_ascii_digit()
            && starts(at)
            && let Some((season, len)) = number(rest)
            && let Some(after) = rest[len..].strip_prefix('x')
            && let Some((episode, len)) = number(after)
            && len >= 2
            && !after[len..].starts_with(|c: char| c.is_ascii_digit())
        {
            return Some(((season, episode), at));
        }
        if let Some(after) = rest.strip_prefix("ep").filter(|_| starts(at))
            && let Some((episode, _)) = number(after)
        {
            return Some(((1, episode), at));
        }
        if let Some(after) = rest.strip_prefix('第')
            && let Some((episode, len)) = number(after.trim_start())
            && after.trim_start()[len..].trim_start().starts_with(['集', '话', '話', '回'])
        {
            return Some(((1, episode), at));
        }
    }
    None
}

fn stem(name: &str) -> &str {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// The language a label like `chs&eng` or `zh-Hans.forced` names.
pub fn language_of(label: &str) -> Option<&'static str> {
    let lower = label.to_lowercase();
    // Marks that stand alone in names, with or without anything around them.
    for (mark, language) in [
        ("简", "zh-Hans"),
        ("繁", "zh-Hant"),
        ("中", "zh-Hans"),
        ("英", "en"),
        ("日", "ja"),
        ("韩", "ko"),
        ("韓", "ko"),
    ] {
        if lower.contains(mark) {
            return Some(language);
        }
    }
    let whole = lower.replace('_', "-");
    if whole.contains("zh-hant") || whole.contains("zh-tw") || whole.contains("zh-hk") {
        return Some("zh-Hant");
    }
    lower
        .split(|c: char| !c.is_alphanumeric())
        .find_map(|word| {
            Some(match word {
                "zh" | "chs" | "sc" | "gb" | "gbk" | "chi" | "zho" | "cn" | "chinese" | "hans" => {
                    "zh-Hans"
                }
                "cht" | "tc" | "big5" | "tw" | "hant" => "zh-Hant",
                "en" | "eng" | "english" => "en",
                "ja" | "jp" | "jpn" | "japanese" => "ja",
                "ko" | "kr" | "kor" | "korean" => "ko",
                "fr" | "fre" | "fra" | "french" => "fr",
                "de" | "ger" | "deu" | "german" => "de",
                "es" | "spa" | "spanish" => "es",
                "pt" | "por" | "portuguese" => "pt",
                "it" | "ita" | "italian" => "it",
                "ru" | "rus" | "russian" => "ru",
                "th" | "tha" | "thai" => "th",
                "vi" | "vie" | "vietnamese" => "vi",
                "ar" | "ara" | "arabic" => "ar",
                _ => return None,
            })
        })
}

/// Whether subtitles are only for what everybody has to read, signs and
/// speech in a foreign language, by what they are called.
pub fn is_forced(label: &str) -> bool {
    let lower = label.to_lowercase();
    lower.split(|c: char| !c.is_alphanumeric()).any(|word| matches!(word, "forced" | "signs"))
}

/// The language of subtitles inside a video, by what that says and by their
/// title: which way of writing Chinese it is only that says, as a rule.
pub fn language_by(told: Option<&str>, title: &str) -> Option<String> {
    let Some(told) = told else {
        return language_of(title).map(str::to_owned);
    };
    let title = title.to_lowercase();
    let says = |parts: &[&str], words: &[&str]| {
        let mut all = title.split(|c: char| !c.is_alphanumeric());
        parts.iter().any(|part| title.contains(part)) || all.any(|word| words.contains(&word))
    };
    let told = match told {
        "zh" if says(&["简", "簡", "simplified"], &["chs", "hans", "sc", "gb"]) => "zh-Hans",
        "zh" if says(&["繁", "正體", "traditional"], &["cht", "hant", "tc", "big5"]) => "zh-Hant",
        told => told,
    };
    Some(told.to_owned())
}

/// How well subtitles in `language` suit a user of `locale`: 2 when it is
/// theirs, 1 when it is another way to write it, or not known, 0 when it is
/// another.
pub fn preference(language: Option<&str>, locale: &str) -> u8 {
    let Some(language) = language else { return 1 };
    let locale = locale.to_ascii_lowercase();
    let base = |tag: &str| tag.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
    if base(language) != base(&locale) {
        return 0;
    }
    let traditional = ["hant", "tw", "hk", "mo"];
    let theirs = locale.split(['-', '_']).any(|part| traditional.contains(&part));
    if base(language) == "zh" && theirs != (language == "zh-Hant") {
        return 1;
    }
    2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(video: &str, names: &[&str], locale: &str) -> Vec<String> {
        matching(video, names, locale)
            .into_iter()
            .map(|found| names[found.index].to_owned())
            .collect()
    }

    #[test]
    fn finds_what_belongs_to_a_video() {
        let names = [
            "Movie.2019.1080p.en.srt",
            "Movie.2019.1080p.chs&eng.ass",
            "Movie.2019.1080p.cht.ass",
            "Movie.2019.1080p.mkv",
            "Movie.2019.1080p2.srt",
            "Other.srt",
            "movie.2019.1080P.srt",
        ];
        assert_eq!(
            found("Movie.2019.1080p.mkv", &names, "zh-CN"),
            [
                "Movie.2019.1080p.chs&eng.ass",
                "movie.2019.1080P.srt",
                "Movie.2019.1080p.cht.ass",
                "Movie.2019.1080p.en.srt",
            ]
        );
        assert_eq!(found("Movie.2019.1080p.mkv", &names, "en")[0], names[0]);
        assert_eq!(found("Movie.2019.1080p.mkv", &names, "zh-Hant-HK")[0], names[2]);
        let matches = matching("Movie.2019.1080p.mkv", &names, "zh-CN");
        assert_eq!(matches[0].label, "chs&eng");
        assert_eq!(matches[0].language, Some("zh-Hans"));
    }

    #[test]
    fn finds_the_same_episode_under_another_name() {
        let names = [
            "Show.S01E01.WEB.chs.srt",
            "Show.S01E02.WEB.chs.srt",
            "Show.1x02.srt",
            "Different.S01E02.srt",
        ];
        assert_eq!(
            found("Show - s01e02 - Title [BluRay].mkv", &names, "zh-CN"),
            ["Show.S01E02.WEB.chs.srt", "Show.1x02.srt"]
        );
        assert_eq!(found("繁花 第02集.mp4", &["繁花.EP02.ass", "繁花 第03集.ass"], "zh"), ["繁花.EP02.ass"]);
        assert!(found("Movie 1920x1080.mkv", &["Movie 1x08.srt"], "en").is_empty());
    }

    #[test]
    fn knows_languages_by_many_names() {
        for (label, language) in [
            ("zh-CN", "zh-Hans"),
            ("zh_TW", "zh-Hant"),
            ("简体", "zh-Hans"),
            ("繁體中文", "zh-Hant"),
            ("中英双语", "zh-Hans"),
            ("ENG.forced", "en"),
            ("jpn", "ja"),
        ] {
            assert_eq!(language_of(label), Some(language), "{label}");
        }
        assert_eq!(language_of("forced"), None);
        assert_eq!(language_of(""), None);
        assert_eq!(language_of("scene"), None, "words only, not parts of them");
    }

    #[test]
    fn puts_signs_behind_all_that_is_said() {
        let names = ["Movie.en.forced.srt", "Movie.en.srt", "Movie.ja.srt"];
        let order = ["Movie.en.srt", "Movie.en.forced.srt", "Movie.ja.srt"];
        assert_eq!(found("Movie.mkv", &names, "en-US"), order);
        assert!(is_forced("Signs & Songs"));
        assert!(!is_forced("Enforced designs"));
    }

    #[test]
    fn knows_the_ways_to_write_chinese_by_titles() {
        for (told, title, language) in [
            (Some("zh"), "简体中文", "zh-Hans"),
            (Some("zh"), "Chinese (Traditional)", "zh-Hant"),
            (Some("zh"), "CHT&JPN", "zh-Hant"),
            (Some("zh"), "中文", "zh"),
            (Some("zh"), "", "zh"),
            (Some("ja"), "繁體", "ja"),
            (None, "English [SDH]", "en"),
        ] {
            assert_eq!(language_by(told, title).as_deref(), Some(language), "{title}");
        }
        assert_eq!(language_by(None, "Director's cut"), None);
    }

    #[test]
    fn copes_with_odd_names() {
        // Lower case of İ is two characters.
        assert_eq!(found("İ.mkv", &["İ.en.srt"], "en"), ["İ.en.srt"]);
        assert!(found("", &["", ".", ".srt", "a"], "").len() <= 1);
        assert!(!is_subtitle("srt"));
        assert!(is_subtitle("a.SRT"));
    }
}
