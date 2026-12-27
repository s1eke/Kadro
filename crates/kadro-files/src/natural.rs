//! The order people expect in a folder: episode 2 before episode 10, and
//! 第二集 before 第十集.

use std::cmp::Ordering;

/// Compares two names.
pub fn compare(a: &str, b: &str) -> Ordering {
    let (mut left, mut right) = (Parts::new(a), Parts::new(b));
    loop {
        let order = match (left.next(), right.next()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(Part::Number(a)), Some(Part::Number(b))) => a.cmp(&b),
            (Some(Part::Letter(a)), Some(Part::Letter(b))) => a.cmp(&b),
            (Some(Part::Number(_)), Some(Part::Letter(_))) => Ordering::Less,
            (Some(Part::Letter(_)), Some(Part::Number(_))) => Ordering::Greater,
        };
        if order.is_ne() {
            return order;
        }
    }
}

#[derive(Debug, PartialEq)]
enum Part {
    Number(u64),
    Letter(char),
}

struct Parts<'a> {
    rest: &'a str,
    /// The letter before `rest`.
    last: Option<char>,
}

impl<'a> Parts<'a> {
    fn new(rest: &'a str) -> Self {
        Parts { rest, last: None }
    }
}

impl Iterator for Parts<'_> {
    type Item = Part;

    fn next(&mut self) -> Option<Part> {
        let first = self.rest.chars().next()?;
        if first.is_ascii_digit() {
            let end = self.rest.find(|c: char| !c.is_ascii_digit());
            let (digits, rest) = self.rest.split_at(end.unwrap_or(self.rest.len()));
            self.rest = rest;
            self.last = None;
            // Longer than any number there is: a hash, or a serial number.
            return Some(Part::Number(digits.parse().unwrap_or(u64::MAX)));
        }
        if self.last == Some('第')
            && let Some((number, len)) = chinese_number(self.rest)
        {
            self.rest = &self.rest[len..];
            self.last = None;
            return Some(Part::Number(number));
        }
        self.rest = &self.rest[first.len_utf8()..];
        self.last = Some(first);
        let letter = match first {
            // What stands for a space in file names.
            '.' | '_' => ' ',
            _ => first.to_lowercase().next().unwrap_or(first),
        };
        Some(Part::Letter(letter))
    }
}

/// The number written in Chinese that `text` begins with, below 10,000, and
/// its length in bytes.
fn chinese_number(text: &str) -> Option<(u64, usize)> {
    let (mut total, mut digit, mut len) = (0, None, 0);
    for c in text.chars() {
        match c {
            '十' => total += digit.take().unwrap_or(1) * 10,
            '百' => total += digit.take().unwrap_or(1) * 100,
            '千' => total += digit.take().unwrap_or(1) * 1000,
            _ => {
                let value = match c {
                    '〇' => 0,
                    '两' | '兩' => 2,
                    _ => match "零一二三四五六七八九".chars().position(|d| d == c) {
                        Some(value) => value as u64,
                        None => break,
                    },
                };
                // 二〇一 is read digit by digit.
                digit = Some(digit.unwrap_or(0) * 10 + value);
            }
        }
        len += c.len_utf8();
    }
    (len > 0).then(|| (total + digit.unwrap_or(0), len))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn in_order(names: &[&str]) {
        let mut sorted = names.to_vec();
        sorted.reverse();
        sorted.sort_by(|a, b| compare(a, b));
        assert_eq!(sorted, names);
    }

    #[test]
    fn counts_as_people_do() {
        in_order(&["ep 1.mkv", "ep 2.mkv", "ep 10.mkv"]);
        in_order(&["S01E02", "S01E10", "S02E01"]);
        in_order(&["Film.2.mkv", "film 3.mkv", "Film_10.mkv"]);
        in_order(&["007", "7a", "8"]);
        in_order(&["a", "a1", "ab"]);
    }

    #[test]
    fn counts_in_chinese() {
        in_order(&["第一集", "第二集", "第九集", "第十集", "第十一集", "第二十集", "第二十三集"]);
        in_order(&["第九十九回", "第一百回", "第一百零八回"]);
        in_order(&["第1集", "第二集", "第3集"]);
        assert_eq!(chinese_number("两千零一夜"), Some((2001, 12)));
        assert_eq!(chinese_number("二〇一九年"), Some((2019, 12)));
        // Elsewhere the characters are words.
        in_order(&["一", "七", "三"]);
    }

    #[test]
    fn tells_every_two_names_apart() {
        assert_eq!(compare("a", "a"), Ordering::Equal);
        assert_ne!(compare("A", "a"), Ordering::Equal);
        assert_ne!(compare("01", "1"), Ordering::Equal);
    }
}
