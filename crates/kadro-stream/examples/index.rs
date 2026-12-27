//! Prints the index of a remote file: `cargo run -p kadro-stream --example
//! index -- <URL>`. One keyframe a line, its time and its place.

use std::sync::Arc;

use kadro_stream::{Access, Config, Http, HttpFile, Index, Opening, Session};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::args().nth(1).ok_or("which address?")?.parse()?;
    let file = HttpFile::new(Http::new()?, url, Access::default())?;
    let opening = Session::open(Arc::new(file), None, Config::default()).await?;
    let Opening::Seekable(session) = opening else {
        return Err("the server gives no ranges".into());
    };
    let Some(index) = Index::read(&session).await? else {
        return Err("no index".into());
    };
    eprintln!(
        "{:.3} s, {} bytes, {:?} frames a second, {} keyframes",
        index.duration,
        index.size,
        index.frame_rate,
        index.points().len()
    );
    for point in index.points() {
        println!("{:.3} {}", point.time, point.pos);
    }
    Ok(())
}
