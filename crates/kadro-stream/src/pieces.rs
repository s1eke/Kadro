//! A file read over one connection that takes several questions at once, as
//! SMB and NFS have it.
//!
//! Over HTTP a request nobody needs any more ends with its connection. Here
//! what was asked for still comes, and all that is asked for next waits behind
//! it. So a file is asked for in pieces, and no more of them at once than keep
//! the line busy.

use std::{
    ops::Range,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use bytes::Bytes;
use futures_util::{
    StreamExt,
    future::BoxFuture,
    stream::{self, BoxStream, FuturesOrdered},
};

use crate::{Error, Result};

/// The bytes one question is about.
pub const PIECE: u64 = 128 * 1024;
/// The most pieces of one request that are under way at once.
const MOST: f64 = 16.0;
/// How much longer than the quickest a piece may take, as others are before it
/// on the line: with less there may be more of them, with more there are fewer.
const ROOM: Duration = Duration::from_millis(80);
const CROWDED: Duration = Duration::from_millis(240);

/// How many pieces to ask for at once, by how long they take. All requests for
/// a file share it.
pub struct Flight(Mutex<State>);

struct State {
    pieces: f64,
    /// How long the quickest took. It is never forgotten: on a narrow line all
    /// of them wait after a while, and the wait would pass for its length.
    quickest: Duration,
    /// When there were fewer the last time: pieces asked for before that say
    /// nothing about it.
    fewer: Option<Instant>,
}

impl Default for Flight {
    fn default() -> Self {
        Flight(Mutex::new(State { pieces: 2.0, quickest: Duration::MAX, fewer: None }))
    }
}

impl Flight {
    /// How many pieces a request may have under way.
    fn pieces(&self) -> usize {
        self.0.lock().unwrap().pieces as usize
    }

    /// A piece came that was asked for at `asked`.
    fn came(&self, asked: Instant, now: Instant) {
        let mut state = self.0.lock().unwrap();
        let took = now - asked;
        state.quickest = state.quickest.min(took);
        let waited = took - state.quickest;
        if waited < ROOM {
            state.pieces = (state.pieces + 1.0).min(MOST);
        } else if waited > CROWDED && state.fewer.is_none_or(|fewer| asked > fewer) {
            state.pieces = (state.pieces * 0.6).max(1.0);
            state.fewer = Some(now);
        }
    }
}

/// What a source gives for a piece: all of it.
pub type Piece = BoxFuture<'static, Result<Bytes>>;

struct Body {
    read: Box<dyn Fn(Range<u64>) -> Piece + Send>,
    flight: Arc<Flight>,
    /// What was not asked for yet.
    rest: Range<u64>,
    coming: FuturesOrdered<Piece>,
}

/// The bytes in `range`, in order, asked for with `read`.
pub fn body(
    range: Range<u64>,
    flight: Arc<Flight>,
    read: impl Fn(Range<u64>) -> Piece + Send + 'static,
) -> BoxStream<'static, Result<Bytes>> {
    let body = Body { read: Box::new(read), flight, rest: range, coming: FuturesOrdered::new() };
    let next = |mut body: Body| async move {
        while !body.rest.is_empty() && body.coming.len() < body.flight.pieces() {
            // On the borders of pieces, which are those of blocks on a disk.
            let end = (body.rest.start / PIECE + 1) * PIECE;
            let range = body.rest.start..end.min(body.rest.end);
            body.rest.start = range.end;
            let (flight, asked, len) = (body.flight.clone(), Instant::now(), range.end - range.start);
            let piece = (body.read)(range);
            body.coming.push_back(Box::pin(async move {
                let data = piece.await?;
                flight.came(asked, Instant::now());
                // The file got shorter meanwhile.
                if data.len() as u64 == len { Ok(data) } else { Err(Error::Changed) }
            }));
        }
        let piece = body.coming.next().await?;
        Some((piece, body))
    };
    stream::unfold(body, next).boxed()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// A line with a delay, that takes one piece at a time.
    async fn over(delay: u64, each: u64, pieces: u64) -> (usize, usize, Duration) {
        let line = Arc::new(tokio::sync::Mutex::new(()));
        let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let flight = Arc::new(Flight::default());
        let read = {
            let most = most.clone();
            move |range: Range<u64>| -> Piece {
                let (line, now, most) = (line.clone(), now.clone(), most.clone());
                let begun = tokio::time::Instant::now();
                Box::pin(async move {
                    most.fetch_max(now.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
                    if each > 0 {
                        // Not for no time either: on Windows that may be 15 ms.
                        let _turn = line.lock().await;
                        tokio::time::sleep(Duration::from_millis(each)).await;
                    }
                    tokio::time::sleep_until(begun + Duration::from_millis(delay)).await;
                    now.fetch_sub(1, Ordering::Relaxed);
                    Ok(vec![(range.start / PIECE) as u8; (range.end - range.start) as usize].into())
                })
            }
        };
        let begun = Instant::now();
        let mut body = body(PIECE / 2..pieces * PIECE + 5, flight.clone(), read);
        let mut at = PIECE / 2;
        while let Some(piece) = body.next().await {
            let piece = piece.unwrap();
            assert_eq!(piece[0] as u64, at / PIECE);
            at += piece.len() as u64;
        }
        assert_eq!(at, pieces * PIECE + 5);
        (most.load(Ordering::Relaxed), flight.pieces(), begun.elapsed())
    }

    #[tokio::test]
    async fn asks_for_as_much_as_the_line_takes() {
        // A long and wide one: as much as may be.
        let (most, _, took) = over(40, 0, 100).await;
        assert_eq!(most, MOST as usize);
        assert!(took < Duration::from_millis(1200), "{took:?}");
        // A narrow one: what waits on it takes no longer than it has to.
        let (most, last, _) = over(5, 30, 100).await;
        assert!((3..=12).contains(&most) && last <= 9, "{most} and {last}");
    }

    #[tokio::test]
    async fn notices_a_file_that_got_shorter() {
        let read = |range: Range<u64>| -> Piece {
            let len = if range.start == 0 { PIECE } else { 7 };
            Box::pin(async move { Ok(vec![0; len as usize].into()) })
        };
        let mut body = body(0..3 * PIECE, Arc::default(), read);
        assert_eq!(body.next().await.unwrap().unwrap().len(), PIECE as usize);
        assert_eq!(body.next().await.unwrap(), Err(Error::Changed));
    }
}
