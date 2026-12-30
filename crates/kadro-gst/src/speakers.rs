//! Sounds that do not say which speakers they are for.
//!
//! GStreamer mixes the channels of a film for the speakers there are, if it knows
//! which one each is for. FFmpeg's AAC has a way to list them that its own decoder
//! cannot make sense of afterwards: all it has to say of 5.1 with speakers at the
//! sides is that there are six channels. Then nothing plays, not even the picture.
//!
//! Where such a sound comes in packets of its own, as in transport streams, those have
//! no number for their speakers, and GStreamer's parser throws away one after the
//! other. A film with them never begins.

use std::sync::{Mutex, PoisonError};

use gst::prelude::*;
use gst_audio::AudioChannelPosition;
use kadro_aac::{Head, Speakers};

/// Sees to the sounds that `playbin` is going to play.
pub(crate) fn find(playbin: &gst::Element) {
    playbin.connect("deep-element-added", false, |args| {
        let element = args.get(2)?.get::<gst::Element>().ok()?;
        let factory = element.factory()?;
        if factory.name() == "aacparse" {
            number(&element);
        } else if factory.has_type(gst::ElementFactoryType::DECODER | gst::ElementFactoryType::MEDIA_AUDIO) {
            place(&element);
        }
        None
    });
}

/// Gives the channels that come out of `decoder` the places that so many have as a
/// rule, if it knows of none.
fn place(decoder: &gst::Element) {
    let Some(after) = decoder.static_pad("src") else {
        return;
    };
    after.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, |_, info| {
        if let Some(gst::PadProbeData::Event(event)) = &info.data
            && let gst::EventView::Caps(told) = event.view()
            && let Some(caps) = with_places(told.caps())
        {
            let event = gst::event::Caps::builder(&caps).seqnum(event.seqnum()).build();
            info.data = Some(gst::PadProbeData::Event(event));
        }
        gst::PadProbeReturn::Ok
    });
}

fn with_places(caps: &gst::CapsRef) -> Option<gst::Caps> {
    let sound = caps.structure(0).filter(|sound| sound.name() == "audio/x-raw")?;
    let channels = sound.get::<i32>("channels").ok()?;
    let known = sound.get::<gst::Bitmask>("channel-mask").is_ok_and(|places| places.0 != 0);
    if known || channels < 3 {
        return None;
    }
    let places = AudioChannelPosition::fallback_mask(channels as u32);
    let mut caps = caps.to_owned();
    caps.make_mut().set("channel-mask", gst::Bitmask::new(places));
    (places != 0).then_some(caps)
}

/// Has `parser` take packets of AAC without a number for their speakers. On the way in
/// they get one, for as many as there are; on the way out it goes again, and they get a
/// list, which decoders understand.
fn number(parser: &gst::Element) {
    let (Some(before), Some(after)) = (parser.static_pad("sink"), parser.static_pad("src")) else {
        return;
    };
    let numbers = Mutex::new(Numbers::default());
    before.add_probe(gst::PadProbeType::BUFFER | gst::PadProbeType::EVENT_FLUSH, move |_, info| {
        let mut numbers = numbers.lock().unwrap_or_else(PoisonError::into_inner);
        match &mut info.data {
            Some(gst::PadProbeData::Buffer(buffer)) => replace(buffer, |data| numbers.give(data)),
            Some(gst::PadProbeData::Event(_)) => *numbers = Numbers::default(),
            _ => {}
        }
        gst::PadProbeReturn::Ok
    });
    let speakers = Mutex::new(Speakers::default());
    after.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
        if let Some(gst::PadProbeData::Buffer(buffer)) = &mut info.data {
            let mut speakers = speakers.lock().unwrap_or_else(PoisonError::into_inner);
            replace(buffer, |packet| {
                let packet = without_number(packet)?;
                Some(speakers.complete(&packet).unwrap_or(packet))
            });
        }
        gst::PadProbeReturn::Ok
    });
}

/// Puts what `made` makes of the bytes of a buffer in their place, if it does.
fn replace(buffer: &mut gst::Buffer, made: impl FnOnce(&[u8]) -> Option<Vec<u8>>) {
    let other = buffer.map_readable().ok().and_then(|data| made(&data));
    if let Some(other) = other {
        let mut other = gst::Buffer::from_mut_slice(other);
        let all = gst::BufferCopyFlags::FLAGS | gst::BufferCopyFlags::TIMESTAMPS | gst::BufferCopyFlags::META;
        let copied = buffer.copy_into(other.get_mut().expect("nobody else has it yet"), all, ..);
        if copied.is_ok() {
            *buffer = other;
        }
    }
}

/// Five bits in the head of a packet are about who may copy it. Nobody sets all of
/// them, so they tell the packets that had no number.
const OURS: [u8; 2] = [0x02, 0x3c];

/// Where the packets begin that have no number, in the pieces that come of a stream.
#[derive(Default)]
struct Numbers {
    speakers: Speakers,
    /// So many bytes are left of a packet that began before.
    left: usize,
    /// The first bytes of a head whose others are still to come.
    begun: Vec<u8>,
}

impl Numbers {
    /// A piece of the stream with numbers in it. `None` if it can stay as it is.
    ///
    /// A packet is one only at the beginning of a piece or behind another: elsewhere
    /// something that looks like a head may be a part of the sound.
    fn give(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        let mut changed = !self.begun.is_empty();
        let mut piece = std::mem::take(&mut self.begun);
        piece.extend(data);
        let mut at = std::mem::take(&mut self.left);
        let mut numbered = false;
        while let Some(head) = piece.get(at..).and_then(Head::read) {
            numbered = head.setting == 0;
            if numbered {
                let packet = &piece[at..piece.len().min(at + head.len)];
                let number = match self.speakers.channels(&head, packet) {
                    // The parser wants some number.
                    0 => 2,
                    channels => channels.min(7) as u8,
                };
                piece[at + 2] |= OURS[0] | number >> 2;
                piece[at + 3] |= OURS[1] | number << 6;
                changed = true;
            }
            at += head.len;
        }
        let rest = piece.len().saturating_sub(at);
        if rest == 0 {
            self.left = at - piece.len();
        } else if numbered && rest < Head::ENOUGH {
            self.begun = piece.split_off(at);
            changed = true;
        }
        changed.then_some(piece)
    }
}

/// A packet as it was before it got its number. `None` if it had one.
fn without_number(packet: &[u8]) -> Option<Vec<u8>> {
    Head::read(packet)?;
    if packet[2] & OURS[0] != OURS[0] || packet[3] & OURS[1] != OURS[1] {
        return None;
    }
    let mut packet = packet.to_vec();
    packet[2] &= !(OURS[0] | 1);
    packet[3] &= !(OURS[1] | 0xc0);
    Some(packet)
}
