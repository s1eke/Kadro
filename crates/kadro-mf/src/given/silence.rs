//! What a player gets of a sound while there is nothing in it.
//!
//! The clock of a player goes by its sound. Where that has a gap, the clock leaps over it, or
//! stands still. Media Foundation has a word for a gap (`MEStreamTick`), but goes on evenly only
//! if it gets what comes behind right away, however long the gap is. So there are none: what is
//! missing is made up.

use std::ops::Range;

use windows::{
    Win32::Media::MediaFoundation::{
        IMFMediaType, IMFSample, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
        MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_SUBTYPE, MFAudioFormat_Float, MFAudioFormat_PCM,
    },
    core::Result as Answer,
};

use super::ours::made;
use crate::sound::{self, SILENCE};

/// How silence is told in a sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Silence {
    /// It is not coded. It has so many samples a second, and in each so many bytes for all of
    /// its channels, which are all this one.
    Plain { rate: u32, size: u32, byte: u8 },
    /// Kadro's decoder makes it.
    Told,
}

impl Silence {
    /// None for a sound of which Kadro knows too little for that.
    pub fn of(form: &IMFMediaType) -> Option<Self> {
        // SAFETY: plain calls on an object that is there.
        unsafe {
            let subtype = form.GetGUID(&MF_MT_SUBTYPE).ok()?;
            if ![MFAudioFormat_PCM, MFAudioFormat_Float].contains(&subtype) {
                return sound::decodes(form).then_some(Silence::Told);
            }
            let number = |key| form.GetUINT32(key).ok().filter(|number| *number > 0);
            // With eight bits they are numbers from 0 to 255.
            let byte = if number(&MF_MT_AUDIO_BITS_PER_SAMPLE)? == 8 { 0x80 } else { 0 };
            let (rate, size) =
                (number(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?, number(&MF_MT_AUDIO_BLOCK_ALIGNMENT)?);
            Some(Silence::Plain { rate, size, byte })
        }
    }

    /// A sample with nothing to be heard.
    pub fn sample(self, when: &Range<i64>) -> Answer<IMFSample> {
        let lasts = when.end - when.start;
        match self {
            Silence::Plain { rate, size, byte } => {
                // Counted from the beginning, so that nothing is lost between two of them.
                let count = |time: i64| time.max(0) as u64 * u64::from(rate) / SECOND;
                let samples = count(when.end) - count(when.start);
                made(&vec![byte; samples as usize * size as usize], when.start, lasts)
            }
            Silence::Told => {
                let sample = made(&[0], when.start, lasts)?;
                // SAFETY: a plain call on an object that is there.
                unsafe { sample.SetUINT32(&SILENCE, 1)? };
                Ok(sample)
            }
        }
    }
}

/// Media Foundation counts in parts of 100 ns.
const SECOND: u64 = 10_000_000;
