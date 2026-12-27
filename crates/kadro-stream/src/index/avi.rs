//! The length of AVI files (Microsoft's RIFF, 1992).

use super::Source;
use crate::Result;

/// How long the film is, in seconds: its frames, times how long each is.
pub async fn length(source: &Source<'_>) -> Result<Option<f64>> {
    // `RIFF`, its length, `AVI `, `LIST`, its length, `hdrl`, `avih`, its length.
    let head = source.bytes(0, 88).await?;
    if head.get(12..16) != Some(b"LIST") || head.get(20..28) != Some(b"hdrlavih") {
        return Ok(None);
    }
    let number = |at: usize| {
        let bytes = head.get(at..at + 4)?.try_into().ok()?;
        Some(f64::from(u32::from_le_bytes(bytes)))
    };
    let micros = number(32);
    let frames = number(48);
    Ok(micros.zip(frames).map(|(micros, frames)| micros * frames / 1e6))
}
