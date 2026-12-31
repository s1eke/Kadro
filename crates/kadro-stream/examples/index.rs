//! Prints what a remote file, or one on this device, says of itself: `cargo run
//! -p kadro-stream --example index -- <URL or path>`. Its tracks first, then one
//! keyframe a line, its time and its place.

use std::{fs::File, sync::Arc};

use kadro_stream::{Access, Config, Contents, Http, HttpFile, Opening, Session};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let address = std::env::args().nth(1).ok_or("which address?")?;
    let contents = if address.contains("://") {
        let file = HttpFile::new(Http::new()?, address.parse()?, Access::default())?;
        let opening = Session::open(Arc::new(file), None, Config::default()).await?;
        let Opening::Seekable(session) = opening else {
            return Err("the server gives no ranges".into());
        };
        Contents::read(&session).await?
    } else {
        Contents::of_file(File::open(address)?)?
    };
    for track in &contents.tracks {
        eprintln!("{track:?}");
    }
    let Some(index) = contents.index else {
        return Err("no index".into());
    };
    eprintln!(
        "{:.3} s, {} bytes, {:?} frames a second, {} keyframes",
        index.duration,
        index.size,
        contents.frame_rate,
        index.points().len()
    );
    for point in index.points() {
        println!("{:.3} {}", point.time, point.pos);
    }
    Ok(())
}
