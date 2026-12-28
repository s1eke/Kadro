pub(crate) mod ass;
mod frames;
mod lyrics;
mod sami;
pub(crate) mod timed;

use crate::{Hints, Track};

/// VobSub and PGS hold pictures.
pub(crate) fn are_pictures(data: &[u8]) -> bool {
    data.starts_with(&[0, 0, 1, 0xBA]) || data.starts_with(b"PG") && data.get(2) == Some(&0)
}

/// Reads whichever format this is: names lie, the contents do not.
pub(crate) fn parse(text: &str, hints: Hints) -> Vec<Track> {
    let start: String = text.chars().take(4096).collect();
    let lower = start.to_ascii_lowercase();
    if lower.contains("[script info]") || lower.contains("[events]") {
        ass::parse(text)
    } else if lower.contains("<sami") || lower.contains("<sync") {
        sami::parse(text)
    } else if frames::looks_like(&start) {
        frames::parse(text, hints.frame_rate)
    } else if lyrics::looks_like(&start) {
        lyrics::parse(text)
    } else {
        timed::parse(text)
    }
}
