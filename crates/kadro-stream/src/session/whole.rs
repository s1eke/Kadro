//! Files whose server gives them from their beginning only.
//!
//! Plain servers ignore which part of a file they are asked for: one request
//! brings all of it, in order. What has come can be read in any order all the
//! same, as nothing of it goes while the file is open. What has not has to be
//! waited for, together with everything before it.
//!
//! When the request breaks off, the next one begins with the first byte again.
//! What is here already goes by.

use std::{
    pin::pin,
    sync::Arc,
    time::{Duration, Instant},
};

use bytes::Bytes;
use futures_util::stream::BoxStream;

use super::{Cursor, Inner, PART, Role, State, block_of, start_of};
use crate::{Error, Result, plan::BLOCK};

/// A server that says so of the length of a file has a live stream: 1 TiB.
pub(super) const ENDLESS: u64 = 1 << 40;
/// The megabytes on their way to the disk, at the most. For one that is slower
/// than the line, the server has to wait.
const STORING: usize = 32;
/// How many requests one after the other may end with less than this that is new,
/// until it is plain that the rest never comes.
const IN_VAIN: u32 = 3;
const NEW: u64 = PART as u64 * BLOCK;
/// How long a picture may have to wait, in seconds. It is not worth more.
const LOOKS_FOR: f64 = 2.0;

impl Inner {
    /// Goes on with the `body` of the answer that told what the file is.
    pub(super) fn begin_whole(self: &Arc<Self>, state: &mut State, body: BoxStream<'static, Result<Bytes>>) {
        if state.lacks_something() {
            self.spawn(state, 0..self.size, move |inner, id| async move { inner.drain(id, body).await });
        }
    }

    /// Sees to it that what is missing is on its way.
    pub(super) fn go_on(self: &Arc<Self>, state: &mut State, now: Instant) {
        if state.jobs.first().is_some_and(|job| self.lost(state, block_of(job.next))) {
            log::debug!("some of the file is gone: it comes anew");
            state.stop(0);
        }
        let rests = state.trouble.as_ref().is_some_and(|trouble| now < trouble.until);
        if !state.jobs.is_empty() || rests || state.over.is_some() || !state.lacks_something() {
            return;
        }
        state.fresh = 0;
        self.spawn(state, 0..self.size, |inner, id| async move {
            let opened = inner.file.open(0..u64::MAX).await?;
            inner.check(&opened, 0)?;
            inner.drain(id, opened.body).await
        });
    }

    /// Whether somebody waits for a block before the one with the number `at`, which
    /// the request under way has come to. It was here, and the system cleaned up.
    fn lost(&self, state: &State, at: u32) -> bool {
        let readers = state.readers.values().filter(|cursor| cursor.waiting.is_some());
        let readers = readers.map(|cursor| block_of(cursor.pos)).filter(|block| !state.have.contains(*block));
        let goals = self.awaited(state).into_iter().filter_map(|blocks| state.have.next_clear(blocks));
        readers.chain(goals).any(|block| block < at)
    }

    /// Waits until the disk has taken enough of what came.
    pub(super) async fn rest(&self) {
        loop {
            let mut changed = pin!(self.changed.notified());
            changed.as_mut().enable();
            if self.lock().storing.len() < STORING {
                return;
            }
            changed.await;
        }
    }

    /// How long a player has to wait for what it needs.
    pub(super) fn wait(&self, state: &State) -> Option<Duration> {
        let waits = |cursor: &&Cursor| cursor.role == Role::Player && cursor.waiting.is_some();
        let needed = state.readers.values().filter(waits).map(|cursor| cursor.pos..cursor.pos + 1);
        let goals =
            self.awaited(state).into_iter().map(|blocks| start_of(blocks.start)..start_of(blocks.end));
        let missing = needed.chain(goals).map(|range| self.missing(state, range)).max();
        let missing = missing.filter(|missing| self.in_order && *missing > 0)?;
        Duration::try_from_secs_f64(missing as f64 / state.speed()).ok()
    }

    /// How many bytes have to come until the block with the number `last` is here.
    pub(super) fn up_to(&self, state: &State, last: u32) -> u64 {
        let end = start_of(last + 1).min(self.size);
        let next = state.jobs.first().map_or(0, |job| job.next);
        // What it has passed comes with the next request.
        if next < end { end - next } else { end }
    }

    /// Refuses a reader who is after something small, when that is far off.
    pub(super) fn puts_off(&self, state: &State, reader: u64) -> Result<()> {
        let Some(cursor) = state.readers.get(&reader).filter(|cursor| self.in_order && cursor.role.looks())
        else {
            return Ok(());
        };
        match self.missing(state, cursor.pos..cursor.pos + 1) as f64 > state.speed() * LOOKS_FOR {
            true => Err(Error::Timeout),
            false => Ok(()),
        }
    }
}

impl State {
    fn lacks_something(&self) -> bool {
        self.have.next_clear(0..self.have.len()).is_some()
    }

    /// The request under way ended early. Whether it is of no use to go on like that.
    pub(super) fn gets_nowhere(&mut self) -> bool {
        self.vain = if self.fresh >= NEW { 0 } else { self.vain + 1 };
        self.vain >= IN_VAIN
    }
}
