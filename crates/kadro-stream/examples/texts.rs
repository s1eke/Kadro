//! Prints the subtitles inside a film on this device: `cargo run -p
//! kadro-stream --example texts -- <path> [<track> [<second>]]`. Without a track
//! it lists them; without a second, all it says from the start on.

use std::path::Path;

use kadro_stream::index::{Contents, texts::Reading, tracks::Kind};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("which film?")?;
    let path = Path::new(&path);
    let contents = Contents::of_file(path)?;
    let Some(number) = args.next() else {
        for track in &contents.tracks {
            if let Kind::Subtitle(subtitle) = &track.kind {
                let (language, title) = (track.language.as_deref(), track.title.as_deref());
                println!(
                    "{} {} {} {}",
                    subtitle.number,
                    track.format,
                    language.unwrap_or("-"),
                    title.unwrap_or("-")
                );
            }
        }
        return Ok(());
    };
    let mut reading = Reading::new(&contents, number.parse()?).ok_or("no such subtitles")?;
    let once: Option<f64> = args.next().map(|second| second.parse()).transpose()?;
    let mut time = once.unwrap_or(0.0);
    let mut told = -1.0;
    loop {
        let begun = std::time::Instant::now();
        let said = reading.around_in_file(time, path)?;
        eprintln!("{} at {time:.1} s, up to {:.1}, in {:?}", said.texts.len(), said.until, begun.elapsed());
        for text in said.texts.iter().filter(|text| text.start > told) {
            let end = text.end.map_or("…".into(), |end| format!("{end:.2}"));
            println!("{:.2} {end} {}", text.start, String::from_utf8_lossy(&text.data).replace('\n', "|"));
        }
        told = said.texts.last().map_or(told, |text| text.start);
        if once.is_some() || !said.until.is_finite() {
            return Ok(());
        }
        time = said.until.max(time + 1.0);
    }
}
