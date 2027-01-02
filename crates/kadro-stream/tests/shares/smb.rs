//! SMB, with a real Samba.

use std::{
    fs,
    time::{Duration, Instant},
};

use futures_util::future::join_all;
use kadro_origin::made;
use kadro_stream::{Access, Drive, Error};
use tokio::time::sleep;

use crate::{
    FILM, MIB, all, drive, gets_over_breaks, gets_over_silence, jumps_quickly, plays,
    relay::Relay,
    samba::{SECRET, Samba, user},
    session,
};

fn smb(port: u16, path: &str) -> Drive {
    drive(&format!("smb://127.0.0.1:{port}{path}"), Access::default())
}

#[tokio::test(flavor = "multi_thread")]
async fn looks_into_shares_and_plays_from_them() {
    let Some(samba) = Samba::start() else { return };
    let film = made(0..3 * MIB + 17);
    samba.write(&format!("films/{FILM}"), &film);
    samba.write(
        &format!("films/{}", FILM.replace(".mkv", ".zh.srt")),
        b"1\n00:00:01,000 --> 00:00:02,000\nHi\n",
    );
    samba.write("films/.DS_Store", b"x");
    for number in 0..1500 {
        samba.write(&format!("films/many/{number}.mkv"), b"x");
    }

    let nas = smb(samba.port, "");
    if samba.tells_shares {
        let shares = nas.list("/").await.unwrap();
        let shares: Vec<_> = shares.iter().map(|share| (share.path.as_str(), share.folder)).collect();
        assert_eq!(shares, [("/films/", true), ("/own/", true), ("/others/", true), ("/sealed/", true)]);
    } else {
        assert_eq!(nas.list("/").await, Err(Error::Unlisted));
    }
    let top = nas.list("/films/").await.unwrap();
    let mut names: Vec<_> = top.iter().map(|entry| (entry.name.as_str(), entry.folder)).collect();
    names.sort();
    assert_eq!(names, [("many", true), ("剧集", true)]);
    assert_eq!(nas.list("/films/many").await.unwrap().len(), 1500);

    // An address may lead further down.
    let nas = smb(samba.port, "/films/剧集");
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
    assert!(nas.read(&named(".srt").path, 10).await.is_err());

    let file = nas.file(&entry.path).unwrap();
    assert!(all(&file, 0..u64::MAX).await.unwrap() == film);
    assert!(all(&file, MIB + 5..2 * MIB + 7).await.unwrap() == film[MIB as usize + 5..2 * MIB as usize + 7]);
    let session = session(&nas, &entry.path).await;
    assert_eq!(session.size(), 3 * MIB + 17);
    assert_eq!(session.info().name, Some(entry.name.clone()));
    assert!(plays(&session, 0..session.size()).await == film);

    // One that was replaced is another film. A new file takes the old one's place, as programs do it: as
    // long as anybody has a file open, older Sambas tell the time it had when it was opened.
    let before = file.open(0..10).await.unwrap().info;
    sleep(Duration::from_millis(20)).await;
    samba.write("films/new.mkv", &film[..2000]);
    fs::rename(samba.at("films/new.mkv"), samba.at(&format!("films/{FILM}"))).unwrap();
    let after = nas.file(&entry.path).unwrap().open(0..10).await.unwrap().info;
    assert_ne!(before.tag, after.tag);
    assert_eq!(after.size, Some(2000));

    let missing = nas.file("/films/none.mkv").unwrap().open(0..10).await;
    assert_eq!(missing.err(), Some(Error::NotFound));
    assert_eq!(nas.list("/films/none/").await, Err(Error::NotFound));
    assert_eq!(nas.list("/none/").await, Err(Error::NotFound));
    assert_eq!(nas.file("/films/").err(), Some(Error::NotFound));
}

#[tokio::test(flavor = "multi_thread")]
async fn looks_into_many_folders_at_once() {
    let Some(samba) = Samba::start() else { return };
    for number in 0..64 {
        samba.write(&format!("films/{number}/film.mkv"), b"x");
    }
    let relay = Relay::to(samba.port, Duration::from_millis(10)).await;
    let nas = smb(relay.port, "/films");
    let look = async |number| assert_eq!(nas.list(&format!("/films/{number}/")).await.unwrap().len(), 1);
    look(0).await;
    let begun = Instant::now();
    for number in 0..8 {
        look(number).await;
    }
    let one = begun.elapsed() / 8;
    let begun = Instant::now();
    join_all((0..64).map(look)).await;
    println!("one in {one:?}, 64 in {:?}", begun.elapsed());
    assert!(begun.elapsed() < one * 16);
    // All of that goes over one connection. When it ends, they have one new one.
    assert_eq!(relay.made(), 1);
    let breaks = async {
        sleep(Duration::from_millis(30)).await;
        relay.hang_up();
    };
    tokio::join!(join_all((0..64).map(look)), breaks);
    assert_eq!(relay.made(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn opens_what_a_login_opens() {
    let Some(samba) = Samba::start() else { return };
    samba.write("own/a.mkv", &made(0..MIB));
    samba.write("films/a.mkv", &made(0..MIB));
    let nobody = smb(samba.port, "");
    // Asked for a login where one may help.
    assert_eq!(nobody.list("/own/").await, Err(Error::Unauthorized));
    assert_eq!(nobody.list("/others/").await, Err(Error::Unauthorized));
    // What a wrong one would open is not what was asked for.
    let wrong = drive(&format!("smb://127.0.0.1:{}", samba.port), Access::with_login(&user(), "wrong"));
    assert_eq!(wrong.list("/films/").await, Err(Error::Unauthorized));

    let me = Access::with_login(&format!(r"WORKGROUP\{}", user()), SECRET);
    let nas = drive(&format!("smb://127.0.0.1:{}", samba.port), me);
    assert_eq!(nas.list("/others/").await, Err(Error::Forbidden));
    // The last one is encrypted on its way.
    for path in ["/own/", "/films/", "/secret%24/", "/sealed/"] {
        let entries = nas.list(path).await.unwrap();
        assert_eq!(entries[0].name, "a.mkv", "{path}");
        let file = nas.file(&entries[0].path).unwrap();
        assert!(all(&file, 0..u64::MAX).await.unwrap() == made(0..MIB), "{path}");
        assert!(!file.key().contains(SECRET));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn tells_who_is_no_server_for_shares() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        // Hangs up on everybody, as one does that knows only the first version.
        while listener.accept().await.is_ok() {}
    });
    // Whether it does before or after it was greeted is up to chance.
    for _ in 0..50 {
        assert_eq!(smb(port, "/films").list("/films/").await, Err(Error::Dialect));
    }
    let nobody = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let gone = smb(nobody, "/films").list("/films/").await;
    assert!(matches!(gone, Err(Error::Unreachable(_))), "{gone:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn plays_over_lines_that_go_bad() {
    let Some(samba) = Samba::start() else { return };
    samba.write("films/a.mkv", &made(0..24 * MIB));
    let relay = Relay::to(samba.port, Duration::from_millis(5)).await;
    gets_over_breaks(&smb(relay.port, "/films"), &relay, "/films/", "/films/a.mkv", 24 * MIB).await;
    samba.write("films/b.mkv", &made(0..32 * MIB));
    gets_over_silence(&smb(relay.port, "/films"), &relay, "/films/b.mkv").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jump_does_not_wait_for_what_came_before() {
    let Some(samba) = Samba::start() else { return };
    samba.write("films/a.mkv", &made(0..200 * MIB));
    let relay = Relay::to(samba.port, Duration::from_millis(5)).await;
    jumps_quickly(&smb(relay.port, "/films"), &relay, "/films/a.mkv", 200 * MIB).await;
}
