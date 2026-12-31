//! What Kadro takes out of a film by itself, for Windows' decoders.
//!
//! Their samples are what a Matroska has in it, but for H.264 and H.265. There every unit begins
//! with a mark instead of its length (Annex B of both), and in front of each keyframe stands
//! what is said of all pictures. Windows' own source of such files gives the same, bit by bit.

use std::{mem, ptr, slice, sync::Arc};

use windows::{
    Win32::Media::MediaFoundation::{
        IMFSample, MF_E_NET_READ, MF_NALU_LENGTH_INFORMATION, MFCreateMemoryBuffer, MFCreateSample,
        MFSampleExtension_CleanPoint, MFSampleExtension_Discontinuity,
    },
    core::Result as Answer,
};

use super::{
    Packet, Packets,
    film::{Film, Told},
};
use crate::sound::SETUP;

/// What a unit begins with.
const MARK: [u8; 4] = [0, 0, 0, 1];

/// Brings the player what it wants in a turn, as long as that is the one.
pub fn bring(film: &Arc<Film>, turn: u64, packets: &dyn Packets) -> Answer<()> {
    let Some(chosen) = film.chosen(turn) else {
        return Ok(());
    };
    let chosen = film.tracks.iter().zip(chosen).filter(|(_, chosen)| *chosen);
    let chosen: Vec<_> = chosen.map(|(track, _)| track.id).collect();
    let mut first = vec![true; film.tracks.len()];
    while film.wants(turn).is_some() {
        let Some(packet) = packets.next(&chosen).map_err(|_| MF_E_NET_READ)? else {
            let tracks = 0..film.tracks.len();
            let mut tracks = tracks.filter(|at| chosen.contains(&film.tracks[*at].id));
            return tracks.try_for_each(|at| film.take(turn, at, Told::End));
        };
        if let Some(at) = film.tracks.iter().position(|track| track.id == packet.track) {
            let when = packet.time..packet.time + packet.lasts.unwrap_or(0);
            let sample = sample(packet, &film.tracks[at].setup, mem::take(&mut first[at]))?;
            film.take(turn, at, Told::Sample(sample, Some(when)))?;
        }
    }
    Ok(())
}

/// A sample with these bytes.
pub fn made(data: &[u8], time: i64, lasts: i64) -> Answer<IMFSample> {
    // SAFETY: the buffer is as large as what is written to it.
    unsafe {
        let buffer = MFCreateMemoryBuffer(data.len() as u32)?;
        let mut into = ptr::null_mut();
        buffer.Lock(&mut into, None, None)?;
        slice::from_raw_parts_mut(into, data.len()).copy_from_slice(data);
        buffer.Unlock()?;
        buffer.SetCurrentLength(data.len() as u32)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(time)?;
        sample.SetSampleDuration(lasts)?;
        Ok(sample)
    }
}

/// A packet for a decoder, with what the track `begins` with where one can begin with it. The
/// `first` one of a track does not go on from another.
fn sample(packet: Packet, begins: &[u8], first: bool) -> Answer<IMFSample> {
    let Packet { track: _, time, lasts, key, units, setup, data } = packet;
    let (data, units) = match units {
        Some(len) => marked(&data, len, if key { begins } else { &[] }),
        None => (data, Vec::new()),
    };
    let sample = made(&data, time, lasts.unwrap_or(0))?;
    // SAFETY: plain calls on an object that is there.
    unsafe {
        if key {
            sample.SetUINT32(&MFSampleExtension_CleanPoint, 1)?;
        }
        if first {
            sample.SetUINT32(&MFSampleExtension_Discontinuity, 1)?;
        }
        if !units.is_empty() {
            sample.SetBlob(&MF_NALU_LENGTH_INFORMATION, &units)?;
        }
        if let Some(setup) = setup {
            sample.SetBlob(&SETUP, &setup)?;
        }
        Ok(sample)
    }
}

/// Puts a mark in front of each of the units in `data`, which have their length there in `len`
/// bytes, and all of them behind the `setup`, which has its marks. With them comes how long
/// they are, for decoders.
fn marked(data: &[u8], len: usize, setup: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut made = Vec::with_capacity(setup.len() + data.len() + 16);
    let mut lengths = Vec::new();
    let mut add = |unit: &[u8]| {
        made.extend(MARK);
        made.extend(unit);
        lengths.extend(((MARK.len() + unit.len()) as u32).to_le_bytes());
    };
    let mut rest = setup;
    while let Some(behind) = rest.strip_prefix(&MARK) {
        let end = behind.windows(MARK.len()).position(|bytes| bytes == MARK).unwrap_or(behind.len());
        add(&behind[..end]);
        rest = &behind[end..];
    }
    let mut rest = data;
    while let Some((told, behind)) = rest.split_at_checked(len) {
        let told = told.iter().fold(0, |told, byte| told << 8 | usize::from(*byte));
        // What is damaged goes as far as there is something.
        let (unit, others) = behind.split_at(told.min(behind.len()));
        add(unit);
        rest = others;
    }
    (made, lengths)
}
