//! A set of small numbers, for which blocks of a file are where.

use std::ops::Range;

/// A fixed-size bit set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bits {
    words: Vec<u64>,
    len: u32,
}

impl Bits {
    /// An empty set of numbers below `len`.
    pub fn new(len: u32) -> Self {
        Bits {
            words: vec![0; len.div_ceil(64) as usize],
            len,
        }
    }

    pub fn len(&self) -> u32 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|word| *word == 0)
    }

    pub fn count(&self) -> u32 {
        self.words.iter().map(|word| word.count_ones()).sum()
    }

    pub fn contains(&self, n: u32) -> bool {
        n < self.len && self.words[(n / 64) as usize] >> (n % 64) & 1 == 1
    }

    pub fn insert(&mut self, n: u32) {
        assert!(n < self.len, "{n} of {}", self.len);
        self.words[(n / 64) as usize] |= 1 << (n % 64);
    }

    pub fn remove(&mut self, n: u32) {
        if n < self.len {
            self.words[(n / 64) as usize] &= !(1 << (n % 64));
        }
    }

    pub fn insert_range(&mut self, range: Range<u32>) {
        for n in range.start..range.end.min(self.len) {
            self.insert(n);
        }
    }

    pub fn remove_range(&mut self, range: Range<u32>) {
        for n in range.start..range.end.min(self.len) {
            self.remove(n);
        }
    }

    pub fn contains_range(&self, range: Range<u32>) -> bool {
        range.end <= self.len && self.next_clear(range).is_none()
    }

    /// The first number in `range` that is not in the set.
    pub fn next_clear(&self, range: Range<u32>) -> Option<u32> {
        next(range.start..range.end.min(self.len), |word| {
            !self.words[word]
        })
    }

    /// The first number in `range` that is in the set.
    pub fn next_set(&self, range: Range<u32>) -> Option<u32> {
        next(range.start..range.end.min(self.len), |word| {
            self.words[word]
        })
    }

    /// The first number in `range` that is in neither set.
    pub fn next_clear_in_both(&self, other: &Bits, range: Range<u32>) -> Option<u32> {
        let end = range.end.min(self.len).min(other.len);
        next(range.start..end, |word| {
            !(self.words[word] | other.words[word])
        })
    }

    /// The first number in `range` that is in either set.
    pub fn next_set_in_either(&self, other: &Bits, range: Range<u32>) -> Option<u32> {
        let end = range.end.min(self.len).min(other.len);
        next(range.start..end, |word| {
            self.words[word] | other.words[word]
        })
    }

    /// The runs of consecutive numbers in the set, in order.
    pub fn runs(&self) -> Vec<Range<u32>> {
        let mut runs = Vec::new();
        let mut at = 0;
        while let Some(start) = self.next_set(at..self.len) {
            let end = self.next_clear(start..self.len).unwrap_or(self.len);
            runs.push(start..end);
            at = end;
        }
        runs
    }
}

/// The first number in `range` whose bit is set in the words `word` gives.
fn next(range: Range<u32>, word: impl Fn(usize) -> u64) -> Option<u32> {
    if range.start >= range.end {
        return None;
    }
    let mut index = range.start / 64;
    let mut bits = word(index as usize) & (!0 << (range.start % 64));
    loop {
        if bits != 0 {
            let n = index * 64 + bits.trailing_zeros();
            return (n < range.end).then_some(n);
        }
        index += 1;
        if index * 64 >= range.end {
            return None;
        }
        bits = word(index as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_across_words() {
        let mut bits = Bits::new(200);
        assert!(bits.is_empty());
        assert_eq!(bits.next_set(0..200), None);
        assert_eq!(bits.next_clear(63..200), Some(63));
        bits.insert_range(60..130);
        assert_eq!(bits.count(), 70);
        assert_eq!(bits.next_set(0..200), Some(60));
        assert_eq!(bits.next_clear(60..200), Some(130));
        assert_eq!(bits.next_clear(60..130), None);
        assert!(bits.contains_range(60..130));
        assert!(!bits.contains_range(59..130));
        bits.remove(100);
        assert_eq!(bits.runs(), [60..100, 101..130]);
    }

    #[test]
    fn reaches_the_last_number() {
        for len in [1, 63, 64, 65, 128] {
            let mut bits = Bits::new(len);
            bits.insert(len - 1);
            assert_eq!(bits.next_set(0..len), Some(len - 1));
            assert_eq!(bits.runs(), vec![len - 1..len]);
            bits.insert_range(0..len);
            assert_eq!(bits.next_clear(0..len), None);
            assert!(!bits.contains(len));
        }
    }

    #[test]
    fn looks_at_two_sets_at_once() {
        let (mut a, mut b) = (Bits::new(150), Bits::new(150));
        a.insert_range(0..70);
        b.insert_range(70..100);
        assert_eq!(a.next_clear_in_both(&b, 0..150), Some(100));
        assert_eq!(a.next_set_in_either(&b, 100..150), None);
        b.insert(149);
        assert_eq!(a.next_set_in_either(&b, 100..150), Some(149));
    }
}
