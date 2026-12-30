//! AAC of low complexity, which is what films have, frame after frame.
//!
//! `oxideav-aac` reads what a frame is made of, and has the tools of the standard
//! (ISO/IEC 14496-3, 4.6). How they follow each other is as in the crate's own decoder,
//! but for what that makes anew for every channel of every frame, windows above all:
//! three quarters of its time. Whatever low complexity does not have is left to it.

use std::{borrow::Cow, sync::LazyLock};

use kadro_aac::{Head, RATES};
use oxideav_aac::{
    Error,
    asc::{AudioSpecificConfig, FrameLength},
    channel_map::{
        PceElementKind, apply_permutation, output_positions, pce_reorder_permutation, reorder_channels,
    },
    dequant::{inverse_quantize, scale_factor_gain},
    element_decode::CpeJointStereo,
    ics_body::IcsBody,
    ics_info::IcsInfo,
    intensity_stereo::{IntensityPairSpectra, apply_intensity_stereo},
    ms_stereo::{ChannelPairSpectra, MsMaskPresent, apply_ms_stereo},
    pce::Pce,
    pns::{
        PnsChannel, apply_pns, apply_pns_pair_channels, element_pns_seed, frame_pns_seed, gen_rand_vector,
    },
    raw_data_block::{Element, IdSynEle, Walker},
    scale_factor_data::{AbsoluteScaleFactorEntry, AbsoluteScaleFactors, accumulate},
    section_data::{Codebook, ZERO_HCB},
    spectral_data::SpectralData,
    swb_offset::apply_pulse_data,
    tns_frame::tns_decode_frame,
};
use oxideav_core::{ChannelPosition, bits::BitReader};

use super::filter::{Channel, LINES};

/// The number low complexity has among the kinds of AAC.
const KIND: u8 = 2;

pub enum Failed {
    /// There is something in it that low complexity does not have.
    Other,
    Damaged(Error),
}

impl From<Error> for Failed {
    fn from(error: Error) -> Failed {
        Failed::Damaged(error)
    }
}

/// What a frame has for each channel, and whose it is where that is known.
pub struct Frame {
    pub channels: Vec<Vec<f64>>,
    pub positions: Option<Vec<ChannelPosition>>,
}

/// What goes on from frame to frame.
pub struct Core {
    /// Samples a second, by their number.
    rate: u8,
    /// The number for its speakers, or 0 and a list of them.
    setting: u8,
    speakers: Option<Pce>,
    /// Those of each element, which has a kind and a number.
    channels: Vec<((u8, u8), [Channel; 2])>,
}

/// One channel of an element, as it is in a frame.
struct Coded {
    info: IcsInfo,
    body: IcsBody,
    spectrum: SpectralData,
}

/// An element of a frame.
enum Part {
    Single(Box<Coded>),
    Pair(Box<[Coded; 2]>, CpeJointStereo),
}

impl Core {
    /// For frames without heads, by what their file says of them.
    pub fn by_setup(setup: &[u8]) -> Option<Core> {
        let (known, _) = AudioSpecificConfig::parse(setup).ok()?;
        let plain = known.outer_aot == KIND
            && !known.sbr_present
            && !known.ps_present
            && known.ga_body.frame_length == FrameLength::Long1024
            && usize::from(known.sampling_frequency_index) < RATES.len();
        let (rate, setting) = (known.sampling_frequency_index, known.channel_configuration);
        plain.then(|| Core { rate, setting, speakers: known.ga_body.pce, channels: Vec::new() })
    }

    /// For frames with heads like this one.
    pub fn by_head(head: &Head) -> Option<Core> {
        let (rate, setting) = (head.rate, head.setting);
        (head.kind == KIND).then(|| Core { rate, setting, speakers: None, channels: Vec::new() })
    }

    /// What follows does not go on with the frames before it.
    pub fn forget(&mut self) {
        self.channels.clear();
    }

    /// Samples a second.
    pub fn rate(&self) -> u32 {
        RATES[usize::from(self.rate)]
    }

    /// The number for its speakers. 0 when it has a list of them.
    pub fn setting(&self) -> u8 {
        self.setting
    }

    /// Decodes a frame, without its head.
    pub fn decode(&mut self, frame: &[u8]) -> Result<Frame, Failed> {
        let parts = self.read(frame)?;
        // Its noise is made up, and is the same whenever it is decoded.
        let noise = frame_pns_seed(frame);
        let mut channels = Vec::new();
        let mut order = Vec::new();
        for (kind, number, part) in parts {
            let id = (kind as u8, number);
            let place = self.channels.iter().position(|(other, _)| *other == id).unwrap_or_else(|| {
                self.channels.push((id, Default::default()));
                self.channels.len() - 1
            });
            let [first, second] = &mut self.channels[place].1;
            let mut noise = element_pns_seed(noise, 0, id.0, id.1);
            let kind = match part {
                Part::Single(coded) => {
                    let mut lines = coded.lines(self.rate)?;
                    coded.fill(&mut lines, self.rate, &mut noise)?;
                    channels.push(coded.samples(lines.0, self.rate, first)?);
                    if kind == IdSynEle::Lfe { PceElementKind::Lfe } else { PceElementKind::Sce }
                }
                Part::Pair(pair, joint) => {
                    let [left, right] = apart(&pair, &joint, self.rate, &mut noise)?;
                    channels.push(pair[0].samples(left, self.rate, first)?);
                    channels.push(pair[1].samples(right, self.rate, second)?);
                    PceElementKind::Cpe
                }
            };
            order.push((kind, number, if kind == PceElementKind::Cpe { 2 } else { 1 }));
        }
        let speakers = self.speakers.as_ref();
        if self.setting != 0 {
            channels = reorder_channels(self.setting, channels);
        } else if let Some(order) = speakers.and_then(|list| pce_reorder_permutation(list, &order)) {
            channels = apply_permutation(&order, channels);
        } else {
            return Ok(Frame { channels, positions: None });
        }
        let positions = output_positions(self.setting, speakers, channels.len());
        Ok(Frame { channels, positions })
    }

    /// What a frame is made of.
    fn read(&mut self, frame: &[u8]) -> Result<Vec<(IdSynEle, u8, Part)>, Failed> {
        let mut parts = Vec::new();
        let mut reader = BitReader::new(frame);
        while let Some(element) = Walker::new(&mut reader).next_element_keep_fill()? {
            match element {
                Element::ChannelElement { kind: IdSynEle::Cpe, element_instance_tag } => {
                    let part = self.pair(&mut reader)?;
                    parts.push((IdSynEle::Cpe, element_instance_tag, part));
                }
                Element::ChannelElement {
                    kind: kind @ (IdSynEle::Sce | IdSynEle::Lfe),
                    element_instance_tag,
                } => {
                    let part = Part::Single(Box::new(self.coded(&mut reader, None)?));
                    parts.push((kind, element_instance_tag, part));
                }
                // One that is mixed into others.
                Element::ChannelElement { .. } => return Err(Failed::Other),
                Element::Fill { payload_bytes } => {
                    // What makes HE-AAC of it is in here.
                    let mut ahead = reader;
                    if payload_bytes > 0 && matches!(ahead.read_u32(4), Ok(13 | 14)) {
                        return Err(Failed::Other);
                    }
                    reader.skip(payload_bytes * 8).map_err(|_| Error::UnexpectedEnd)?;
                }
                Element::ProgramConfig(list) => self.speakers = Some(list),
                Element::Data { .. } => {}
                Element::End => break,
            }
        }
        Ok(parts)
    }

    /// A channel, with windows of its own or those it shares.
    fn coded(&self, reader: &mut BitReader, shared: Option<&IcsInfo>) -> Result<Coded, Failed> {
        let (info, body) = match shared {
            Some(info) => (info.clone(), IcsBody::parse_with_ics_info(reader, info, KIND, false)?),
            None => {
                let mut body = IcsBody::parse(reader, KIND, self.rate, false)?;
                (body.ics_info.take().ok_or(Error::ElementDecodeInvalid)?, body)
            }
        };
        if info.predictor_data_present || body.gain_control_data_present {
            return Err(Failed::Other);
        }
        let spectrum = SpectralData::parse(reader, &info, &body.section_data, self.rate)?;
        Ok(Coded { info, body, spectrum })
    }

    fn pair(&self, reader: &mut BitReader) -> Result<Part, Failed> {
        let bits = |reader: &mut BitReader, count| reader.read_u32(count).map_err(|_| Error::UnexpectedEnd);
        if bits(reader, 1)? == 0 {
            let pair = [self.coded(reader, None)?, self.coded(reader, None)?];
            return Ok(Part::Pair(Box::new(pair), CpeJointStereo::default()));
        }
        let info = IcsInfo::parse(reader, KIND, self.rate, true)?;
        let ms_mask_present = MsMaskPresent::from_bits(bits(reader, 2)? as u8)?;
        let mut ms_used = Vec::new();
        if ms_mask_present == MsMaskPresent::Mask {
            for _ in 0..info.num_window_groups {
                let bands = (0..info.max_sfb).map(|_| Ok(bits(reader, 1)? == 1));
                ms_used.push(bands.collect::<Result<_, Error>>()?);
            }
        }
        let pair = [self.coded(reader, Some(&info))?, self.coded(reader, Some(&info))?];
        Ok(Part::Pair(Box::new(pair), CpeJointStereo { ms_mask_present, ms_used }))
    }
}

/// The lines of a channel, one window's behind the other's, and how loud its bands are.
type Lines = (Vec<f64>, AbsoluteScaleFactors);

impl Coded {
    fn books(&self) -> &[Vec<u8>] {
        &self.body.section_data.sfb_cb
    }

    fn has(&self, kind: fn(Codebook) -> bool) -> bool {
        self.books().iter().flatten().any(|&book| kind(Codebook::from_value(book)))
    }

    /// What its numbers stand for.
    fn lines(&self, rate: u8) -> Result<Lines, Error> {
        let Coded { info, body, spectrum } = self;
        let scales = accumulate(&body.scale_factor_data, self.books(), body.global_gain)?;
        let mut groups = Cow::Borrowed(&spectrum.x_quant);
        if let Some(pulses) = &body.pulse_data {
            let first = groups.to_mut().first_mut().ok_or(Error::DequantInvalid)?;
            apply_pulse_data(first, rate, pulses)?;
        }
        let (edges, len) = (info.swb_offsets(rate)?, info.window_len()?);
        let mut lines = vec![0.0; LINES];
        let mut begins = 0;
        for (group, values) in groups.iter().enumerate() {
            let windows = usize::from(info.window_group_length[group]);
            let mut scales = scales.entries[group].iter();
            for (band, &book) in self.books()[group].iter().enumerate().filter(|(_, book)| **book != ZERO_HCB)
            {
                // The others have no numbers: they are noise, or another channel's.
                let AbsoluteScaleFactorEntry::Sf(scale) = scales.next().ok_or(Error::DequantInvalid)? else {
                    continue;
                };
                if Codebook::from_value(book) == Codebook::Reserved12 {
                    return Err(Error::DequantInvalid);
                }
                let loud = TABLES.scales[usize::from(*scale)];
                let (from, to) = (usize::from(edges[band]), usize::from(edges[band + 1]));
                // The windows of a group have their numbers for a band side by side.
                for (window, values) in
                    values[from * windows..to * windows].chunks_exact(to - from).enumerate()
                {
                    let made = &mut lines[begins + window * len..][from..to];
                    for (line, value) in made.iter_mut().zip(values) {
                        *line = TABLES.power(*value) * loud;
                    }
                }
            }
            begins += windows * len;
        }
        Ok((lines, scales))
    }

    /// Puts noise where there is nothing but its loudness.
    fn fill(&self, (lines, scales): &mut Lines, rate: u8, noise: &mut u32) -> Result<(), Error> {
        if !self.has(Codebook::is_noise) {
            return Ok(());
        }
        let mut channel =
            PnsChannel { spec: lines, sfb_cb: self.books(), noise_nrg: &self.track(scales, noise_of) };
        apply_pns(&mut channel, &self.info, rate, |lines| gen_rand_vector(lines, noise))
    }

    /// A number for each band, or 0.
    fn track(
        &self,
        scales: &AbsoluteScaleFactors,
        of: fn(&AbsoluteScaleFactorEntry) -> i32,
    ) -> Vec<Vec<i32>> {
        let groups = self.books().iter().zip(&scales.entries).map(|(books, scales)| {
            let mut scales = scales.iter();
            let band = |&book: &u8| if book == ZERO_HCB { 0 } else { scales.next().map_or(0, of) };
            books.iter().map(band).collect()
        });
        groups.collect()
    }

    fn samples(&self, mut lines: Vec<f64>, rate: u8, channel: &mut Channel) -> Result<Vec<f64>, Error> {
        if let Some(shaped) = &self.body.tns_data {
            tns_decode_frame(&mut lines, shaped, self.info.window_sequence, self.info.max_sfb, KIND, rate)?;
        }
        Ok(channel.next(&lines, self.info.window_sequence, self.info.window_shape))
    }
}

fn noise_of(scale: &AbsoluteScaleFactorEntry) -> i32 {
    if let AbsoluteScaleFactorEntry::NoiseNrg(loud) = scale { *loud } else { 0 }
}

fn side_of(scale: &AbsoluteScaleFactorEntry) -> i32 {
    if let AbsoluteScaleFactorEntry::IsPos(side) = scale { i32::from(*side) } else { 0 }
}

/// The lines of a pair, whose channels may be told by what they have in common.
fn apart(
    pair: &[Coded; 2],
    joint: &CpeJointStereo,
    rate: u8,
    noise: &mut u32,
) -> Result<[Vec<f64>; 2], Error> {
    let [left, right] = pair;
    let info = &left.info;
    let (mut first, mut second) = (left.lines(rate)?, right.lines(rate)?);
    let alike = info.window_sequence == right.info.window_sequence
        && info.window_group_length == right.info.window_group_length
        && info.max_sfb == right.info.max_sfb;
    let one_sided = right.has(Codebook::is_intensity);
    if !alike {
        if one_sided {
            return Err(Error::ElementDecodeInvalid);
        }
        left.fill(&mut first, rate, noise)?;
        right.fill(&mut second, rate, noise)?;
        return Ok([first.0, second.0]);
    }
    let masked = joint.ms_mask_present == MsMaskPresent::Mask;
    if joint.ms_mask_present != MsMaskPresent::AllZeros {
        let mut spectra = ChannelPairSpectra {
            left: &mut first.0,
            right: &mut second.0,
            left_sfb_cb: left.books(),
            right_sfb_cb: right.books(),
        };
        apply_ms_stereo(&mut spectra, joint.ms_mask_present, &joint.ms_used, info, rate)?;
    }
    if one_sided {
        let mut spectra = IntensityPairSpectra {
            left: &first.0,
            right: &mut second.0,
            right_sfb_cb: right.books(),
            is_pos: &right.track(&second.1, side_of),
        };
        apply_intensity_stereo(&mut spectra, masked, &joint.ms_used, info, rate)?;
    }
    if left.has(Codebook::is_noise) || right.has(Codebook::is_noise) {
        let (loud, loud2) = (left.track(&first.1, noise_of), right.track(&second.1, noise_of));
        let mut channel = PnsChannel { spec: &mut first.0, sfb_cb: left.books(), noise_nrg: &loud };
        let mut channel2 = PnsChannel { spec: &mut second.0, sfb_cb: right.books(), noise_nrg: &loud2 };
        let all = joint.ms_mask_present == MsMaskPresent::AllOnes;
        apply_pns_pair_channels(
            &mut channel,
            &mut channel2,
            masked,
            all,
            &joint.ms_used,
            info,
            rate,
            |_, lines| gen_rand_vector(lines, noise),
        )?;
    }
    Ok([first.0, second.0])
}

/// What numbers stand for. They are the same in all frames, and small in nearly all.
static TABLES: LazyLock<Tables> = LazyLock::new(|| Tables {
    powers: (-MANY..=MANY).map(inverse_quantize).collect(),
    scales: (0..=u8::MAX).map(scale_factor_gain).collect(),
});

struct Tables {
    powers: Vec<f64>,
    scales: Vec<f64>,
}

const MANY: i32 = 255;

impl Tables {
    fn power(&self, value: i32) -> f64 {
        match self.powers.get((value + MANY) as usize) {
            Some(power) => *power,
            None => inverse_quantize(value),
        }
    }
}
