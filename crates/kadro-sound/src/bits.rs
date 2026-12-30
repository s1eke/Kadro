//! Reads what is written bit by bit.

/// The bits of a packet, the first one in the highest place of the first byte. Behind the
/// end there are zeros.
#[derive(Clone)]
pub struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub fn new(bytes: &'a [u8], at: usize) -> Self {
        Bits { bytes, at }
    }

    /// The place of the next bit; nothing when it is behind the end.
    pub fn place(&self) -> Option<usize> {
        (self.at <= self.bytes.len() * 8).then_some(self.at)
    }

    /// The next 32 bits, which stay where they are.
    pub fn next(&self) -> u32 {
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
        self.skip(count as usize);
        next
    }

    pub fn skip(&mut self, count: usize) {
        self.at += count;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packet_that_ends_too_early_is_noticed() {
        let mut bits = Bits::new(&[0b1010_0101, 0xff], 3);
        assert_eq!((bits.take(5), bits.take(8), bits.place()), (0b00101, 0xff, Some(16)));
        assert_eq!((bits.take(32), bits.place()), (0, None));
    }
}
