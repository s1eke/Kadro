//! A Matroska as it is, with an index in front of it.
//!
//! GStreamer reads a film from the network in one piece, and jumps only by its cues. It goes
//! for those when somebody wants to jump for the first time. Where there are none, it stays
//! where it is and says nothing. From a server that gives a file from its beginning only they
//! are the last to come. Another speed or another sound is a jump as well.
//!
//! Cues that stand in front of the film are taken in as they come by. So this is what it gets:
//! a beginning made for it, with cues for moments that are equally far apart, long before
//! anybody knows where those are. When it asks for one, the place is looked for, and the
//! answer is the film as it is from the cluster there to the end.
//!
//! Each moment needs an address for that. A player goes to none behind the end that it was told
//! last, and the later the moment, the less there is to come. So the addresses are close
//! together right behind the beginning. What is at one of them overlaps with what is at the
//! next, but nobody sees both: who comes to one by a jump reads on from there.

use std::{
    ops::Range,
    sync::{Arc, Mutex},
};

use bytes::Bytes;

use super::{Film, Remux};
use crate::{Result, Role};

/// How far the addresses of two moments are apart.
const STEP: u64 = 16;

/// The film with its index, for players that read it from an address.
pub struct Front {
    film: Arc<Remux>,
    /// What comes before the first cluster.
    head: Bytes,
    /// Where the player was sent last: the address, and the place in the film that is there.
    /// It may have to go on after its connection broke.
    way: Mutex<(u64, u64)>,
}

/// What there is from an address on.
#[derive(Debug, PartialEq)]
pub struct Stretch {
    /// First some of the beginning,
    pub head: Bytes,
    /// and then the film from one place in the file to another.
    pub film: Range<u64>,
}

impl Stretch {
    pub fn size(&self) -> u64 {
        self.head.len() as u64 + self.film.end - self.film.start
    }

    /// Leaves out what is behind the first `len` bytes.
    pub fn cut(&mut self, len: u64) {
        self.head.truncate(len.min(self.head.len() as u64) as usize);
        let left = len - self.head.len() as u64;
        self.film.end = self.film.end.min(self.film.start + left);
    }
}

impl Front {
    /// That of a `film` in which the moments have to be looked for.
    pub(crate) async fn of(film: Arc<Remux>) -> Result<Option<Self>> {
        let mkv = match &film.film {
            Film::Mkv(mkv) if mkv.is_sought() => mkv,
            _ => return Ok(None),
        };
        let source = film.place.source(film.place.guide())?;
        let Some(head) = mkv.front(&source, STEP).await? else {
            return Ok(None);
        };
        let first = mkv.start(&source, 0).await?.pos;
        Ok(Some(Front { way: Mutex::new((head.len() as u64, first)), head: head.into(), film }))
    }

    /// The film itself, for what it knows of its moments.
    pub(crate) fn film(&self) -> &Arc<Remux> {
        &self.film
    }

    /// No address is as far as this.
    pub fn size(&self) -> u64 {
        self.head.len() as u64 + self.film.ways * STEP + self.film.place.size()
    }

    /// What there is from `pos` on, up to the end of the film. `None` where there is nothing.
    pub async fn from(&self, pos: u64, role: Role) -> Result<Option<Stretch>> {
        let begins = self.head.len() as u64;
        let head = self.head.slice(pos.min(begins) as usize..);
        // Where the film begins of which it gets the rest.
        let address = pos.max(begins);
        let (way, within) = ((address - begins) / STEP, (address - begins) % STEP);
        let place = if within == 0 && way < self.film.ways {
            let looks = if role == Role::Player { self.film.place.guide() } else { role };
            let source = self.film.place.source(looks)?;
            let place = self.film.film.start(&source, way, role).await?.pos;
            if role == Role::Player {
                *self.lock() = (address, place);
            }
            place
        } else {
            let (from, place) = *self.lock();
            match address.checked_sub(from) {
                Some(read) if role == Role::Player => place + read,
                _ => return Ok(None),
            }
        };
        let end = self.film.place.size();
        Ok((place < end).then_some(Stretch { head, film: place..end }))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, (u64, u64)> {
        self.way.lock().unwrap_or_else(|e| e.into_inner())
    }
}
