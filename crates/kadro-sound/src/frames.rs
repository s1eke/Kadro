//! What the decoders of the `oxideav` family have in common.

use oxideav_core::{Decoder, Error, Frame, Packet, TimeBase};

use crate::SECOND;

/// More frames than this no packet has.
const MANY: usize = 64;

/// Decodes a packet into frames of floats. Each goes to `frame` with its time, how
/// many samples it has in a channel, and all of them: one for each channel, then the
/// next ones.
pub fn decode(
    decoder: &mut dyn Decoder,
    packet: &[u8],
    time: Option<i64>,
    mut frame: impl FnMut(&dyn Decoder, Option<i64>, usize, Vec<f32>),
) {
    let mut sent = Packet::new(0, TimeBase::new(1, SECOND), packet.to_vec());
    sent.pts = time;
    if let Err(error) = decoder.send_packet(&sent) {
        log::debug!("{} at {time:?}: {error}", decoder.codec_id());
        // It refuses only while frames wait in it, and none is to be left there.
        let _ = decoder.reset();
        return;
    }
    for _ in 0..MANY {
        match decoder.receive_frame() {
            Ok(Frame::Audio(audio)) => {
                let samples = audio.data.first().map_or(Vec::new(), |bytes| {
                    bytes.as_chunks().0.iter().map(|bytes| f32::from_le_bytes(*bytes)).collect()
                });
                frame(decoder, audio.pts, audio.samples as usize, samples);
            }
            Ok(_) => {}
            Err(Error::NeedMore | Error::Eof) => return,
            Err(error) => log::debug!("{} at {time:?}: {error}", decoder.codec_id()),
        }
    }
}
