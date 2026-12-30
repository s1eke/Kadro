//! Films in shared folders, on servers like those people have at home.

mod nfs;
mod relay;
#[cfg(unix)]
mod samba;
#[cfg(unix)]
mod smb;

use std::{
    ops::Range,
    time::{Duration, Instant},
};

use futures_util::StreamExt;
use kadro_origin::made;
use kadro_stream::{Access, Config, Drive, Error, Http, RemoteFile, Role, Session, session::Opening};
use relay::Relay;
use tokio::time::{sleep, timeout};

const MIB: u64 = 1024 * 1024;
/// A name that needs care on the way.
const FILM: &str = "剧集/第 1 季/Tom & Jerry [1080p] #1 100%.mkv";

fn drive(address: &str, access: Access) -> Drive {
    Drive::new(Http::new().unwrap(), address, access).unwrap()
}

async fn all(file: &dyn RemoteFile, range: Range<u64>) -> Result<Vec<u8>, Error> {
    let mut opened = file.open(range).await?;
    let mut data = Vec::new();
    while let Some(part) = opened.body.next().await {
        data.extend_from_slice(&part?);
    }
    Ok(data)
}

async fn session(drive: &Drive, path: &str) -> Session {
    match Session::open(drive.file(path).unwrap(), None, Config::default()).await.unwrap() {
        Opening::Seekable(session) => session,
        Opening::Sequential(info) => panic!("{info:?}"),
    }
}

/// Reads a stretch as a player does.
async fn plays(session: &Session, range: Range<u64>) -> Vec<u8> {
    let mut reader = session.read(range.clone(), Role::Player);
    let mut data = Vec::new();
    while let Some(part) = reader.next().await.unwrap() {
        data.extend_from_slice(&part);
    }
    assert_eq!(data.len() as u64, range.end - range.start);
    data
}

/// What a film is read with has to get over all that lines do to it. The server
/// has the film `made` at `path`, and is reached over the `relay`.
async fn gets_over_breaks(nas: &Drive, relay: &Relay, folder: &str, path: &str, size: u64) {
    let film = made(0..size);
    assert_eq!(nas.list(folder).await.unwrap().len(), 1);
    // Between two looks: nobody notices.
    let file = nas.file(path).unwrap();
    assert!(all(&file, 0..1000).await.unwrap() == film[..1000]);
    relay.hang_up();
    sleep(Duration::from_millis(50)).await;
    assert_eq!(nas.list(folder).await.unwrap().len(), 1);
    assert!(all(&file, 5000..6000).await.unwrap() == film[5000..6000]);

    // In the middle of a film, several times.
    relay.limit(8 * MIB);
    let session = session(nas, path).await;
    let breaks = async {
        for _ in 0..4 {
            sleep(Duration::from_millis(600)).await;
            relay.hang_up();
        }
    };
    let (_, played) = tokio::join!(breaks, plays(&session, 0..size));
    assert!(played == film);

    // While the server restarts, and after that.
    relay.go_down(true);
    let gone = nas.list(folder).await;
    assert!(matches!(gone, Err(Error::Unreachable(_) | Error::Dialect)), "{gone:?}");
    relay.go_down(false);
    assert_eq!(nas.list(folder).await.unwrap().len(), 1);
}

/// Connections that are dead without having ended, as after a change of
/// networks.
async fn gets_over_silence(nas: &Drive, relay: &Relay, path: &str) {
    relay.limit(8 * MIB);
    let session = session(nas, path).await;
    assert!(plays(&session, 0..4 * MIB).await == made(0..4 * MIB));
    relay.fall_silent();
    let begun = Instant::now();
    let played = timeout(Duration::from_secs(20), plays(&session, 24 * MIB..26 * MIB)).await;
    assert!(played.unwrap() == made(24 * MIB..26 * MIB));
    assert!(begun.elapsed() < Duration::from_secs(5), "{:?}", begun.elapsed());
}

/// A jump does not wait for all that was on its way before.
async fn jumps_quickly(nas: &Drive, relay: &Relay, path: &str, size: u64) {
    // As over a middling Wi-Fi.
    relay.limit(4 * MIB);
    let session = session(nas, path).await;
    let mut reader = session.read(0..size, Role::Player);
    let mut waits = Vec::new();
    for jump in 1..6 {
        // It reads for a while, and the read-ahead takes all there is.
        let until = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < until {
            let _ = timeout(Duration::from_millis(100), reader.next()).await;
        }
        let place = jump * (size / 7) + 12345;
        let begun = Instant::now();
        reader = session.read(place..size, Role::Player);
        let first = reader.next().await.unwrap().unwrap();
        assert!(first[..] == made(place..place + first.len() as u64));
        waits.push(begun.elapsed());
    }
    println!("{waits:?}, {} connections", relay.made());
    waits.sort();
    assert!(waits[2] < Duration::from_millis(600), "{waits:?}");
}
