//! The codes a frame's samples are written in.

use std::sync::LazyLock;

use oxideav_dts::{
    ABITS_MAX_BLOCK_CODE, ABITS_MAX_SEL, AudioHuffCodebook, AudioQuantType, QUANT_LEVELS, audio_quant_type,
    decode_audio_huff_at, decode_block_code,
};

/// Reads a frame bit by bit. Behind its end there are zeros.
pub struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub fn new(bytes: &'a [u8], at: usize) -> Self {
        Bits { bytes, at }
    }

    /// The place of the next bit; nothing when it is behind the frame's end.
    pub fn place(&self) -> Option<usize> {
        (self.at <= self.bytes.len() * 8).then_some(self.at)
    }

    fn next(&self) -> u32 {
        let rest = self.bytes.get(self.at / 8..).unwrap_or_default();
        let next = match rest.first_chunk::<8>() {
            Some(next) => *next,
            None => std::array::from_fn(|at| rest.get(at).copied().unwrap_or(0)),
        };
        (u64::from_be_bytes(next) << (self.at % 8) >> 32) as u32
    }

    /// The next bits, 1 to 32 of them.
    pub fn take(&mut self, count: u32) -> u32 {
        let next = self.next() >> (32 - count);
        self.at += count as usize;
        next
    }
}

/// Reads `levels` of a subband whose samples were given so many steps (`ABITS`), with
/// the code the frame chose for that (`SEL`). Nothing for what is no code.
pub fn read(bits: &mut Bits, steps: u8, chosen: u8, levels: &mut [i32]) -> Option<()> {
    match audio_quant_type(steps, chosen) {
        AudioQuantType::NoBits => levels.fill(0),
        AudioQuantType::Huffman => {
            let book = BOOKS.get(place(steps, chosen))?.as_ref()?;
            for level in levels {
                *level = book.read(bits)?;
            }
        }
        AudioQuantType::NoEncoding => {
            let count = u32::from(steps) - 3;
            if count > 32 {
                return None;
            }
            for level in levels {
                *level = (bits.take(count) << (32 - count)) as i32 >> (32 - count);
            }
        }
        // Four in one number.
        AudioQuantType::BlockCode => {
            let count = [7, 10, 12, 13, 15, 17, 19][usize::from(steps.clamp(1, ABITS_MAX_BLOCK_CODE)) - 1];
            for levels in levels.chunks_mut(4) {
                let mut all = [0; 4];
                decode_block_code(bits.take(count), QUANT_LEVELS[usize::from(steps)].into(), &mut all)
                    .ok()?;
                levels.copy_from_slice(&all[..levels.len()]);
            }
        }
    }
    Some(())
}

/// A book of codes. The longest have 16 bits.
struct Book {
    /// By the next [`SHORT`] bits: what a code stands for, and how long it is. That is
    /// 0 where a longer one begins, and where none does.
    short: Vec<(i16, u8)>,
    /// The longer ones with the 16 bits they begin with, the smallest first.
    long: Vec<(u16, i16, u8)>,
}

const SHORT: usize = 9;

/// How many codes there are for one number of steps.
const CHOICES: usize = 8;

static BOOKS: LazyLock<Vec<Option<Book>>> = LazyLock::new(|| {
    let all = 0..=ABITS_MAX_SEL;
    all.flat_map(|steps| {
        (0..CHOICES as u8).map(move |chosen| AudioHuffCodebook::from_abits_sel(steps, chosen))
    })
    .map(|codes| codes.map(Book::new))
    .collect()
});

fn place(steps: u8, chosen: u8) -> usize {
    usize::from(steps) * CHOICES + usize::from(chosen)
}

impl Book {
    /// The crate has the books, but goes through all of one after every bit. It is asked
    /// once for each code here.
    fn new(codes: AudioHuffCodebook) -> Book {
        let mut book = Book { short: vec![(0, 0); 1 << SHORT], long: Vec::new() };
        let longest = usize::from(codes.max_code_len().clamp(1, 16));
        let mut code = 0;
        while code < 1 << 16 {
            let (level, len) = match decode_audio_huff_at(&(code as u16).to_be_bytes(), 0, codes) {
                Ok((level, len)) if (1..=16).contains(&len) => (level, len),
                // No code begins like this.
                _ => {
                    code += 1 << (16 - longest);
                    continue;
                }
            };
            if len <= SHORT {
                let first = code >> (16 - SHORT);
                book.short[first..first + (1 << (SHORT - len))].fill((level, len as u8));
            } else {
                book.long.push((code as u16, level, len as u8));
            }
            code += 1 << (16 - len);
        }
        book
    }

    fn read(&self, bits: &mut Bits) -> Option<i32> {
        let next = (bits.next() >> 16) as u16;
        let (mut level, mut len) = self.short[usize::from(next) >> (16 - SHORT)];
        if len == 0 {
            let before = self.long.partition_point(|code| code.0 <= next).checked_sub(1)?;
            let code;
            (code, level, len) = self.long[before];
            if (next - code) >> (16 - len) != 0 {
                return None;
            }
        }
        bits.at += usize::from(len);
        Some(level.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_is_what_its_book_says() {
        let mut books = 0;
        for steps in 0..=ABITS_MAX_SEL {
            for chosen in 0..CHOICES as u8 {
                let Some(codes) = AudioHuffCodebook::from_abits_sel(steps, chosen) else { continue };
                books += 1;
                // Every beginning there can be, but for the bits behind the longest code.
                for next in (0..=u16::MAX).step_by(1 << (16 - codes.max_code_len())) {
                    let bytes = [0xff, (next >> 8) as u8, next as u8, 0];
                    let mut bits = Bits::new(&bytes, 8);
                    let mut level = [0];
                    let read = read(&mut bits, steps, chosen, &mut level).map(|()| (level[0], bits.at - 8));
                    let told = decode_audio_huff_at(&bytes, 8, codes).ok();
                    assert_eq!(read, told.map(|(level, len)| (level.into(), len)), "{codes:?} {next:016b}");
                }
            }
        }
        assert_eq!(books, 48);
    }

    #[test]
    fn a_frame_that_ends_too_early_is_noticed() {
        let mut bits = Bits::new(&[0b1010_0101, 0xff], 3);
        assert_eq!((bits.take(5), bits.take(8), bits.place()), (0b00101, 0xff, Some(16)));
        assert_eq!((bits.take(32), bits.place()), (0, None));
    }
}
