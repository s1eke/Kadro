//! NFS, with a server that has its files in memory.

use std::time::Duration;

use kadro_origin::made;
use kadro_stream::{Access, Drive, Error};
use nfs3_server::{
    memfs::{MemFs, MemFsConfig},
    tcp::{Builder, NFSTcp},
};
use tokio::time::sleep;

use crate::{
    FILM, MIB, all, drive, gets_over_breaks, gets_over_silence, jumps_quickly, plays, relay::Relay, session,
};

/// Shares `files` as `/volume1/films`, with handles that are good for as long as
/// its `generation` lasts. Tells the port.
async fn share(files: MemFsConfig, generation: u64) -> u16 {
    let films = MemFs::new(files).unwrap();
    let server = Builder::new().read_only_filesystem(films).export_name("volume1/films");
    let server = server.generation_number(generation).bind(([127, 0, 0, 1], 0).into()).await.unwrap();
    let port = server.get_listen_port();
    tokio::spawn(async move { server.handle_forever().await });
    port
}

fn nfs(port: u16, path: &str) -> Drive {
    drive(&format!("nfs://127.0.0.1:{port}{path}"), Access::default())
}

fn one(size: u64) -> MemFsConfig {
    let mut files = MemFsConfig::default();
    files.add_file("/a.mkv", made(0..size));
    files
}

#[tokio::test(flavor = "multi_thread")]
async fn looks_into_exports_and_plays_from_them() {
    let film = made(0..3 * MIB + 17);
    let mut files = MemFsConfig::default();
    for folder in ["/剧集", "/剧集/第 1 季", "/many", "/@eaDir"] {
        files.add_dir(folder);
    }
    files.add_file(&format!("/{FILM}"), film.clone());
    files.add_file(
        &format!("/{}", FILM.replace(".mkv", ".zh.srt")),
        b"1\n00:00:01,000 --> 00:00:02,000\nHi\n",
    );
    files.add_file("/.DS_Store", b"x");
    for number in 0..1500 {
        files.add_file(&format!("/many/{number}.mkv"), b"x");
    }
    let port = share(files, 1).await;

    let nas = nfs(port, "");
    // Whatever is above it, a folder that is shared is what there is to see.
    for above in ["/", "/volume1/"] {
        let shares = nas.list(above).await.unwrap();
        let shares: Vec<_> = shares.iter().map(|share| (&*share.name, &*share.path, share.folder)).collect();
        assert_eq!(shares, [("films", "/volume1/films/", true)]);
    }
    let top = nas.list("/volume1/films/").await.unwrap();
    let mut names: Vec<_> = top.iter().map(|entry| (entry.name.as_str(), entry.folder)).collect();
    names.sort();
    assert_eq!(names, [("many", true), ("剧集", true)]);
    assert_eq!(nas.list("/volume1/films/many/").await.unwrap().len(), 1500);

    // An address may lead further down.
    let nas = nfs(port, "/volume1/films/剧集");
    let season = nas.list(nas.root()).await.unwrap();
    assert_eq!(season[0].name, "第 1 季");
    let files = nas.list(&season[0].path).await.unwrap();
    let named = |end: &str| files.iter().find(|file| file.name.ends_with(end)).unwrap();
    let entry = named(".mkv");
    assert_eq!(
        (entry.name.as_str(), entry.size),
        (&FILM[FILM.rfind('/').unwrap() + 1..], Some(3 * MIB + 17))
    );
    assert!(entry.modified.unwrap() > 1_700_000_000_000);
    assert!(nas.read(&named(".srt").path, 1000).await.unwrap().ends_with(b"Hi\n"));

    let file = nas.file(&entry.path).unwrap();
    assert!(all(&file, 0..u64::MAX).await.unwrap() == film);
    assert!(all(&file, MIB + 5..2 * MIB + 7).await.unwrap() == film[MIB as usize + 5..2 * MIB as usize + 7]);
    let session = session(&nas, &entry.path).await;
    assert_eq!(session.info().name, Some(entry.name.clone()));
    assert!(plays(&session, 0..session.size()).await == film);

    let missing = nas.file("/volume1/films/none.mkv").unwrap().open(0..10).await;
    assert_eq!(missing.err(), Some(Error::NotFound));
    assert_eq!(nas.list("/volume1/films/none/").await, Err(Error::NotFound));
    assert_eq!(nas.list("/volume2/").await, Err(Error::NotFound));
    // Neither is a folder a film, nor the other way round.
    assert_eq!(nas.file("/volume1/films/many").unwrap().open(0..10).await.err(), Some(Error::NotFound));
    assert_eq!(nas.list(&entry.path).await, Err(Error::NotFound));
}

#[tokio::test(flavor = "multi_thread")]
async fn plays_over_lines_that_go_bad() {
    let relay = Relay::to(share(one(32 * MIB), 1).await, Duration::from_millis(5)).await;
    let nas = nfs(relay.port, "/volume1/films");
    gets_over_breaks(&nas, &relay, "/volume1/films/", "/volume1/films/a.mkv", 32 * MIB).await;
    gets_over_silence(&nas, &relay, "/volume1/films/a.mkv").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jump_does_not_wait_for_what_came_before() {
    let relay = Relay::to(share(one(200 * MIB), 1).await, Duration::from_millis(5)).await;
    jumps_quickly(&nfs(relay.port, "/volume1/films"), &relay, "/volume1/films/a.mkv", 200 * MIB).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn finds_a_film_again_whose_handle_is_no_good() {
    let relay = Relay::to(share(one(4 * MIB), 1).await, Duration::ZERO).await;
    let nas = nfs(relay.port, "/volume1/films");
    let file = nas.file("/volume1/films/a.mkv").unwrap();
    let before = file.open(0..10).await.unwrap().info;
    // Like a server that has forgotten all it gave out.
    sleep(Duration::from_millis(20)).await;
    relay.lead_to(share(one(4 * MIB), 2).await);
    sleep(Duration::from_millis(50)).await;
    assert_eq!(nas.list("/volume1/films/").await.unwrap().len(), 1);
    let after = file.open(MIB..MIB + 10).await.unwrap().info;
    // It was written anew as well: that is another film.
    assert_ne!(before.tag, after.tag);
    assert!(all(&file, MIB..2 * MIB).await.unwrap() == made(MIB..2 * MIB));
}
