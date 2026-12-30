//! Files whose server gives them from their beginning only: one request brings all of
//! it, and as long as the file is open, nothing of that is lost.

use super::*;

/// Such a server.
async fn plain(size: u64, conditions: Conditions) -> Origin {
    origin(size, Conditions { no_ranges: true, ..conditions }).await
}

async fn until(what: &str, mut is_so: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(start.elapsed() < Duration::from_secs(10), "never {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_in_any_order_what_one_request_brings() {
    let size = 48 * MIB + 77;
    let origin = plain(size, Conditions { total: Some(80 * MIB), ..Conditions::default() }).await;
    // Neither memory nor what the disk may take by itself are enough for it.
    let folder = tempdir().unwrap();
    let disk = Arc::new(Disk::open(folder.path(), 12 * MIB).unwrap());
    let config = Config { memory: 6 * MIB, ..Config::default() };
    let session = open_with(&origin, Some(disk.clone()), config).await;
    assert!(session.comes_in_order());
    assert_eq!(session.size(), size);
    let readers = (1..=3).map(|seed| {
        let session = session.clone();
        tokio::spawn(async move {
            let mut dice = Dice(seed * 7919);
            for _ in 0..25 {
                let start = dice.below(size);
                let end = start + 1 + dice.below(3 * MIB);
                read(&session, start..end.min(size)).await.unwrap();
            }
        })
    });
    for reader in readers.collect::<Vec<_>>() {
        reader.await.unwrap();
    }
    read(&session, 0..size).await.unwrap();
    assert_eq!((origin.sent(), origin.served().len()), (size, 1));
    until("all of it on the disk", || disk.used() == size).await;
    session.close();
    until("back to what the disk may take", || disk.used() <= 12 * MIB).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn begins_again_when_an_answer_breaks_off() {
    let size = 30 * MIB + 5;
    let breaks = |after| Some((1, after));
    let line = Conditions { break_off: breaks(10 * MIB + 12_345), ..Conditions::default() };
    let origin = plain(size, line).await;
    let session = open(&origin).await;
    read(&session, 0..9 * MIB).await.unwrap();
    origin.change(|now| now.break_off = breaks(20 * MIB + 54_321));
    read(&session, 5 * MIB..19 * MIB).await.unwrap();
    origin.change(|now| now.break_off = None);
    read(&session, 0..size).await.unwrap();
    assert_eq!(session.status().failed, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn plays_what_is_here_when_the_rest_never_comes() {
    let size = 30 * MIB;
    let line = Conditions { break_off: Some((1, 10 * MIB)), ..Conditions::default() };
    let origin = plain(size, line).await;
    let session = open(&origin).await;
    // Three more that bring nothing new are enough to see that.
    until("asked again", || origin.served().len() == 4).await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(origin.served().len(), 4);
    let look = session.read(15 * MIB..16 * MIB, Role::Lookup).next().await;
    assert!(look.is_err());
    read(&session, 0..9 * MIB).await.unwrap();
    assert_eq!(session.status().failed, None);
    let error = read(&session, 9 * MIB..12 * MIB).await.unwrap_err();
    assert_eq!((session.status().failed, Some(&error)), (look.err(), Some(&error)));
}

#[tokio::test(flavor = "multi_thread")]
async fn tells_how_long_it_takes_to_get_there() {
    let line = Conditions { total: Some(4 * MIB), ..Conditions::default() };
    let origin = plain(80 * MIB, line).await;
    let session = open(&origin).await;
    read(&session, 0..5 * MIB).await.unwrap();
    let far = 60 * MIB..60 * MIB + 1000;
    let takes = session.takes(far.clone()).expect("measured by now").as_secs_f64();
    assert!((10.0..18.0).contains(&takes), "{takes}");
    assert_eq!(session.takes(MIB..5 * MIB), Some(Duration::ZERO));
    // That is too long for a picture.
    let start = Instant::now();
    let look = session.read(far, Role::Glimpse).next().await;
    assert_eq!(look, Err(Error::Timeout));
    assert!(start.elapsed() < Duration::from_millis(500));
    let near = session.status().buffered[0].end + 2 * MIB;
    let look = session.read(near..near + 1000, Role::Glimpse).next().await;
    assert!(is_made(near, &look.unwrap().unwrap()));
    // Nor is anything fetched for nobody.
    session.close();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let sent = origin.sent();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(origin.sent(), sent);
}

#[tokio::test(flavor = "multi_thread")]
async fn is_there_the_next_time() {
    let size = 40 * MIB + 5;
    let origin = plain(size, Conditions::default()).await;
    let folder = tempdir().unwrap();
    let disk = Arc::new(Disk::open(folder.path(), 100 * MIB).unwrap());
    let config = Config { memory: 6 * MIB, ..Config::default() };
    let session = open_with(&origin, Some(disk.clone()), config.clone()).await;
    read(&session, 0..size).await.unwrap();
    until("all of it on the disk", || disk.used() == size).await;
    session.close();

    origin.change(|now| now.total = Some(MIB));
    let sent = origin.sent();
    let session = open_with(&origin, Some(disk.clone()), config).await;
    read(&session, 0..size).await.unwrap();
    assert!(origin.sent() - sent < 3 * MIB, "{} bytes for nothing", origin.sent() - sent);
    // Unless somebody cleaned up. Then one request brings all of it again.
    origin.change(|now| now.total = None);
    let asked = origin.served().len();
    disk.clear();
    read(&session, 0..size).await.unwrap();
    assert_eq!(origin.served().len() - asked, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn goes_back_for_what_is_gone_meanwhile() {
    let size = 80 * MIB;
    let origin = plain(size, Conditions { total: Some(20 * MIB), ..Conditions::default() }).await;
    let folder = tempdir().unwrap();
    let disk = Arc::new(Disk::open(folder.path(), 100 * MIB).unwrap());
    let config = Config { memory: 6 * MIB, ..Config::default() };
    let session = open_with(&origin, Some(disk.clone()), config).await;
    read(&session, 0..30 * MIB).await.unwrap();
    disk.clear();
    // The request is far beyond this, and would take a while to come to its end.
    let start = Instant::now();
    read(&session, 0..5 * MIB).await.unwrap();
    assert!(start.elapsed() < Duration::from_millis(1500), "{:?}", start.elapsed());
    assert_eq!(origin.served().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn leaves_what_has_no_end_or_no_room() {
    let huge = 2 << 40;
    for (size, config) in
        [(huge, Config::default()), (97 * MIB, Config::default()), (25 * MIB, Config::for_a_look())]
    {
        let origin = plain(size, Conditions { total: Some(MIB), ..Conditions::default() }).await;
        let opening = Session::open(file(&origin, Access::default()), None, config).await;
        assert!(matches!(opening, Ok(Opening::Sequential(info)) if info.size == Some(size)));
    }
}
