//! The core of DTS, frame after frame.
//!
//! `oxideav-dts` reads and filters what a frame is made of. How its parts follow each
//! other is as in the crate's own `CoreStreamDecoder`, but for the codes of the samples
//! ([`codes`](super::codes)), which take three quarters of its time, and for how loud
//! it is: some films tell how to make loud places quieter and quiet ones louder for
//! listening at night (`RANGE`), and players leave a film as it was made.

use oxideav_dts::{
    AdpcmHistory, AmodeArrangement, AudioCodingHeader, DSYNC_WIRE_BITS, DSYNC_WORD, DtsFrameHeader,
    FrameType, LfeChannel, MultiChannelQmf, NUM_ADPCM_COEFF, NUM_SUBBAND, OUTPUT_LEVEL_CALIBRATION,
    OUTPUT_R_SCALE, PCM_PER_SUBBAND_ROW, PrimarySideInfo, SAMPLES_PER_SUBSUBFRAME, StepSizeTable,
    SubbandSampleMatrix, VqCodebooks, decode_audio_coding_header_at, decode_lfe_phase_at,
    decode_primary_side_info_at, decode_primary_side_info_tail_at, inverse_adpcm_decode_f64,
    joint_source_channel, scan_hf_vq_indices_at, transient_scale_index,
};

use super::codes;
use crate::bits::Bits;

type Failed = Box<dyn std::error::Error>;

/// What goes on from frame to frame.
pub struct Core {
    filters: MultiChannelQmf,
    low: LfeChannel,
    books: VqCodebooks,
    history: AdpcmHistory,
}

impl Core {
    pub fn new(channels: usize) -> Core {
        Core {
            filters: MultiChannelQmf::new(channels),
            low: LfeChannel::new(),
            books: VqCodebooks::builtin(),
            history: AdpcmHistory::new(channels),
        }
    }

    /// How many channels it is for, without the low one.
    pub fn channels(&self) -> usize {
        self.filters.channel_count()
    }

    /// The samples of each channel, with 32 bits. The low one's are the last.
    pub fn decode(&mut self, bytes: &[u8], header: &DtsFrameHeader) -> Result<Vec<Vec<i32>>, Failed> {
        let start = header.header_bit_length() as usize;
        let (coding, len) = decode_audio_coding_header_at(bytes, start, header.crc_present)?;
        if coding.n_pchs != self.channels() {
            return Err(format!("{} channels instead of {}", coding.n_pchs, self.channels()).into());
        }
        if !header.predictor_history {
            self.history.clear();
        }
        let mut subbands = coding.n_subs();
        let low = header.lfe.is_present();
        let mut samples = vec![Vec::new(); coding.n_pchs + usize::from(low)];
        let mut at = start + len;
        for _ in 0..coding.n_subframes {
            let (side, len) = decode_primary_side_info_at(bytes, at, &coding.channel_params)?;
            at += len;
            let (joint, checked) = (&coding.joinx, header.crc_present);
            let (tail, len) = decode_primary_side_info_tail_at(
                bytes,
                at,
                joint,
                &coding.n_subs(),
                header.dynamic_range,
                checked,
            )?;
            at += len;
            let mut bands =
                self.subframe(bytes, &mut at, header, &coding, &side, samples.last_mut().filter(|_| low))?;
            // Subbands that are another channel's, but for their loudness.
            for (channel, scales) in
                tail.join_scales.iter().enumerate().filter(|(_, scales)| !scales.is_empty())
            {
                let own = coding.channel_params[channel].n_subs;
                let source = joint.get(channel).and_then(|&joint| joint_source_channel(joint));
                let source =
                    source.map(usize::from).filter(|&source| source < bands.len() && source != channel);
                let source = source.ok_or("a subband of no channel")?;
                if own + scales.len() > NUM_SUBBAND {
                    return Err("too many subbands".into());
                }
                for row in 0..bands[channel].len().min(bands[source].len()) {
                    for (band, scale) in (own..).zip(scales) {
                        bands[channel][row][band] = scale * bands[source][row][band];
                    }
                }
                subbands[channel] = subbands[channel].max(coding.channel_params[source].n_subs);
            }
            // Two channels as what they have in common, and what not.
            let arrangement = header.amode_arrangement();
            let front = header.front_sum || matches!(arrangement, AmodeArrangement::SumDifference);
            let pairs = [
                arrangement.front_lr_channels().filter(|_| front),
                arrangement.surround_lr_channels().filter(|_| header.surround_sum),
            ];
            for (left, right) in pairs.into_iter().flatten() {
                if left.max(right) >= bands.len() {
                    return Err("a pair of channels that are not there".into());
                }
                for row in 0..bands[left].len().min(bands[right].len()) {
                    for band in 0..subbands[left].min(subbands[right]) {
                        let (sum, difference) = (bands[left][row][band], bands[right][row][band]);
                        bands[left][row][band] = sum + difference;
                        bands[right][row][band] = sum - difference;
                    }
                }
            }
            let (filter, scale) = (header.filter_bank_selection(), OUTPUT_R_SCALE * OUTPUT_LEVEL_CALIBRATION);
            let bands: Vec<&[[f64; NUM_SUBBAND]]> = bands.iter().map(Vec::as_slice).collect();
            let channels = &mut samples[..bands.len()];
            self.filters.synthesize_planar(&bands, &subbands, filter, scale, channels)?;
        }
        Ok(samples)
    }

    /// The subbands of each channel, from the place `at` on, and the samples of the low
    /// channel.
    fn subframe(
        &mut self,
        bytes: &[u8],
        at: &mut usize,
        header: &DtsFrameHeader,
        coding: &AudioCodingHeader,
        side: &PrimarySideInfo,
        low: Option<&mut Vec<i32>>,
    ) -> Result<Vec<SubbandSampleMatrix>, Failed> {
        const EACH: usize = SAMPLES_PER_SUBSUBFRAME;
        let parts = usize::from(side.subsubframe_count.n_ssc());
        let last = match usize::from(side.subsubframe_count.psc) {
            0 => EACH,
            // The film's last frame may end early.
            few if header.frame_type == FrameType::Termination => few,
            _ => return Err("a frame that ends early".into()),
        };
        let rows = (parts - 1) * EACH + last;
        let mut bands = vec![vec![[0.0; NUM_SUBBAND]; rows]; side.channels.len()];
        let coded = coding.n_vqsub();

        // The high subbands: patterns out of a book.
        let (patterns, len) = scan_hf_vq_indices_at(bytes, *at, &coded, &coding.n_subs())?;
        *at += len;
        let book = self.books.hfreq.as_ref().ok_or("no patterns")?;
        for (channel, patterns) in patterns.iter().enumerate() {
            for (band, &pattern) in (coded[channel]..).zip(patterns) {
                let scale = f64::from(side.channels[channel].scales[band][0]);
                for (row, value) in bands[channel].iter_mut().zip(book.vector(pattern)) {
                    row[band] = scale * value;
                }
            }
        }

        if let Some(low) = low {
            let (samples, len) = decode_lfe_phase_at(bytes, *at, header.lfe.code(), parts, &mut self.low)?;
            *at += len;
            low.extend(samples.iter().take(rows * PCM_PER_SUBBAND_ROW));
        }

        let steps = StepSizeTable::for_rate(header.rate_index);
        let foretold = self.books.adpcm.as_ref().ok_or("no predictions")?;
        let mut bits = Bits::new(bytes, *at);
        for part in 0..parts {
            let first = part * EACH;
            let count = EACH.min(rows - first);
            for (channel, side) in side.channels.iter().enumerate() {
                let rows = &mut bands[channel];
                for band in 0..coded[channel] {
                    let (size, predicted) = (side.abits[band], side.pmode[band] != 0);
                    if size == 0 && !predicted {
                        continue;
                    }
                    let mut levels = [0; EACH];
                    codes::read(&mut bits, size, coding.sel(channel, size), &mut levels[..count])
                        .ok_or("a code that is none")?;
                    let scale = side.scales[band][transient_scale_index(side.tmode[band], parts, part)];
                    let scale = steps.step_size(size)?
                        * f64::from(scale)
                        * coding.adj(channel, size).multiplier_f64();
                    let mut samples = levels.map(|level| scale * f64::from(level));
                    // Only what is not as the last four samples let expect.
                    if predicted {
                        let before = std::array::from_fn::<_, NUM_ADPCM_COEFF, _>(|at| {
                            match (first + at).checked_sub(NUM_ADPCM_COEFF) {
                                Some(row) => rows[row][band],
                                None => self.history.subband(channel, band)[at],
                            }
                        });
                        let how = foretold.coefficients(side.pvq_index[band].ok_or("no prediction")?);
                        inverse_adpcm_decode_f64(&before, how, &mut samples[..count])?;
                    }
                    for (row, sample) in rows[first..].iter_mut().zip(&samples[..count]) {
                        row[band] = *sample;
                    }
                }
            }
            if (part + 1 == parts || header.aspf) && bits.take(DSYNC_WIRE_BITS) != u32::from(DSYNC_WORD) {
                return Err("a part that does not end where it should".into());
            }
        }
        *at = bits.place().ok_or("a frame that is not all there")?;
        self.history.absorb_matrices(&bands);
        Ok(bands)
    }
}
