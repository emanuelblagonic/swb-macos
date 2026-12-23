//! Keys (Indexed Database API 3.0, "Keys",
//! <https://w3c.github.io/IndexedDB/#key-construct>).
//!
//! A key is a string of bytes whose order as bytes is the order of keys: number, date,
//! string, binary, array. A map of keys then compares with `memcmp`, a file holds the same
//! bytes, and a key that is 2,000 arrays deep needs no recursion to compare or to free.
//!
//! - Number `0x10` and date `0x20`: eight bytes, the bits of the `f64` in an order that
//!   compares as numbers do.
//! - String `0x30`: each UTF-16 unit in one, two or three bytes that are never zero at the
//!   start, then `0x00`.
//! - Binary `0x40`: each byte plus one (`0xFE` and `0xFF` take two bytes), then `0x00`.
//! - Array `0x50`: its keys, then `0x00`.

use std::sync::Arc;

/// The most arrays inside one another (Chrome 159 refuses 2,001; measured).
pub const MAX_DEPTH: usize = 2000;

const NUMBER: u8 = 0x10;
const DATE: u8 = 0x20;
const STRING: u8 = 0x30;
const BINARY: u8 = 0x40;
const ARRAY: u8 = 0x50;
const END: u8 = 0x00;

/// The first unit of a string that takes two bytes, and the first that takes three.
const TWO_BYTES: u16 = 0x7F;
const THREE_BYTES: u16 = TWO_BYTES + 0x4000;

/// A valid key.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(Arc<[u8]>);

impl Key {
    /// A number; `None` for NaN.
    pub fn number(value: f64) -> Option<Key> {
        let mut writer = KeyWriter::default();
        writer.number(value).then(|| writer.finish())?
    }

    /// Less than every key.
    pub(crate) fn min() -> Key {
        Key(Arc::from([]))
    }

    /// Greater than every key.
    pub(crate) fn max() -> Key {
        Key(Arc::from([0xFF]))
    }

    /// The number of bytes that the key has in memory.
    pub fn size(&self) -> usize {
        self.0.len()
    }

    /// The bytes.
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// The key of bytes that came from a file, if they are one.
    pub(crate) fn from_bytes(bytes: &[u8]) -> Option<Key> {
        let mut reader = KeyReader { bytes, depth: 0 };
        loop {
            reader.token()??;
            if reader.depth == 0 {
                return reader.bytes.is_empty().then(|| Key(Arc::from(bytes)));
            }
        }
    }

    /// The parts, in order.
    pub fn parts(&self) -> impl Iterator<Item = KeyPart> + '_ {
        let mut reader = KeyReader {
            bytes: &self.0,
            depth: 0,
        };
        std::iter::from_fn(move || reader.token().flatten())
    }

    /// The value of a key that is a number.
    pub fn as_number(&self) -> Option<f64> {
        match self.parts().next() {
            Some(KeyPart::Number(value)) => Some(value),
            _ => None,
        }
    }
}

/// A part of a key: arrays are a start, their keys and an end.
#[derive(Clone, Debug, PartialEq)]
pub enum KeyPart {
    /// A number.
    Number(f64),
    /// The time of a date in milliseconds.
    Date(f64),
    /// The UTF-16 units of a string.
    String(Vec<u16>),
    /// The bytes of a buffer.
    Binary(Vec<u8>),
    /// An array starts.
    ArrayStart,
    /// The array that started last ends.
    ArrayEnd,
}

/// Writes one key from its parts.
#[derive(Debug, Default)]
pub struct KeyWriter {
    bytes: Vec<u8>,
    depth: usize,
}

impl KeyWriter {
    fn float(&mut self, tag: u8, value: f64) -> bool {
        if value.is_nan() {
            return false;
        }
        // -0 and 0 are the same key.
        let bits = if value == 0.0 { 0 } else { value.to_bits() };
        let ordered = if bits >> 63 == 1 {
            !bits
        } else {
            bits | 1 << 63
        };
        self.bytes.push(tag);
        self.bytes.extend_from_slice(&ordered.to_be_bytes());
        true
    }

    /// Adds a number; false for NaN.
    #[must_use]
    pub fn number(&mut self, value: f64) -> bool {
        self.float(NUMBER, value)
    }

    /// Adds a date; false for NaN.
    #[must_use]
    pub fn date(&mut self, time: f64) -> bool {
        self.float(DATE, time)
    }

    /// Adds a string of UTF-16 units.
    pub fn string(&mut self, units: &[u16]) {
        self.bytes.reserve(units.len() + 2);
        self.bytes.push(STRING);
        for &unit in units {
            if unit < TWO_BYTES {
                self.bytes.push(unit as u8 + 1);
            } else if unit < THREE_BYTES {
                let rest = unit - TWO_BYTES;
                self.bytes
                    .extend_from_slice(&[0x80 | (rest >> 8) as u8, rest as u8]);
            } else {
                self.bytes
                    .extend_from_slice(&[0xC0, (unit >> 8) as u8, unit as u8]);
            }
        }
        self.bytes.push(END);
    }

    /// Adds the bytes of a buffer.
    pub fn binary(&mut self, bytes: &[u8]) {
        self.bytes.reserve(bytes.len() + 2);
        self.bytes.push(BINARY);
        for &byte in bytes {
            match byte {
                0xFE => self.bytes.extend_from_slice(&[0xFF, 0]),
                0xFF => self.bytes.extend_from_slice(&[0xFF, 1]),
                _ => self.bytes.push(byte + 1),
            }
        }
        self.bytes.push(END);
    }

    /// Starts an array; false if it is too deep.
    #[must_use]
    pub fn start_array(&mut self) -> bool {
        self.depth += 1;
        self.bytes.push(ARRAY);
        self.depth <= MAX_DEPTH
    }

    /// Ends the array that started last.
    pub fn end_array(&mut self) {
        self.depth = self.depth.saturating_sub(1);
        self.bytes.push(END);
    }

    /// The bytes that the key has so far.
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Whether nothing was added.
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// The key; `None` if nothing was added or an array did not end.
    pub fn finish(self) -> Option<Key> {
        (self.depth == 0 && !self.bytes.is_empty()).then(|| Key(self.bytes.into()))
    }
}

struct KeyReader<'a> {
    bytes: &'a [u8],
    depth: usize,
}

impl<'a> KeyReader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.bytes.split_at_checked(count)?;
        self.bytes = rest;
        Some(head)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }

    fn float(&mut self) -> Option<f64> {
        let ordered = u64::from_be_bytes(self.take(8)?.try_into().ok()?);
        let bits = if ordered >> 63 == 1 {
            ordered & !(1 << 63)
        } else {
            !ordered
        };
        Some(f64::from_bits(bits)).filter(|value| !value.is_nan())
    }

    /// The next part: `Some(None)` at the end of the key, `None` if the bytes are not a key.
    #[allow(
        clippy::option_option,
        reason = "the end of a key and bytes that are no key are different answers"
    )]
    fn token(&mut self) -> Option<Option<KeyPart>> {
        if self.bytes.is_empty() {
            return (self.depth == 0).then_some(None);
        }
        let part = match self.byte()? {
            NUMBER => KeyPart::Number(self.float()?),
            DATE => KeyPart::Date(self.float()?),
            STRING => KeyPart::String(self.string()?),
            BINARY => KeyPart::Binary(self.binary()?),
            ARRAY if self.depth < MAX_DEPTH => {
                self.depth += 1;
                KeyPart::ArrayStart
            }
            END if self.depth > 0 => {
                self.depth -= 1;
                KeyPart::ArrayEnd
            }
            _ => return None,
        };
        Some(Some(part))
    }

    fn string(&mut self) -> Option<Vec<u16>> {
        let mut units = Vec::new();
        loop {
            let first = self.byte()?;
            units.push(match first {
                END => return Some(units),
                0x01..=0x7F => u16::from(first) - 1,
                0x80..=0xBF => (u16::from(first & 0x3F) << 8 | u16::from(self.byte()?)) + TWO_BYTES,
                0xC0 => u16::from(self.byte()?) << 8 | u16::from(self.byte()?),
                _ => return None,
            });
        }
    }

    fn binary(&mut self) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        loop {
            bytes.push(match self.byte()? {
                END => return Some(bytes),
                0xFF => match self.byte()? {
                    0 => 0xFE,
                    1 => 0xFF,
                    _ => return None,
                },
                byte => byte - 1,
            });
        }
    }
}

/// A range of keys (`IDBKeyRange`): each bound with whether it is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyRange {
    /// The lower bound.
    pub lower: Option<(Key, bool)>,
    /// The upper bound.
    pub upper: Option<(Key, bool)>,
}

impl KeyRange {
    /// The range of one key.
    pub fn only(key: Key) -> KeyRange {
        KeyRange {
            lower: Some((key.clone(), false)),
            upper: Some((key, false)),
        }
    }

    /// Whether `key` is in the range.
    pub fn includes(&self, key: &Key) -> bool {
        let above = |(bound, open): &(Key, bool)| if *open { key > bound } else { key >= bound };
        let below = |(bound, open): &(Key, bool)| if *open { key < bound } else { key <= bound };
        self.lower.as_ref().is_none_or(above) && self.upper.as_ref().is_none_or(below)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn string(units: &[u16]) -> Key {
        let mut writer = KeyWriter::default();
        writer.string(units);
        writer.finish().unwrap()
    }

    fn binary(bytes: &[u8]) -> Key {
        let mut writer = KeyWriter::default();
        writer.binary(bytes);
        writer.finish().unwrap()
    }

    fn array(keys: &[Key]) -> Key {
        let mut bytes = vec![ARRAY];
        for key in keys {
            bytes.extend_from_slice(key.bytes());
        }
        bytes.push(END);
        Key::from_bytes(&bytes).unwrap()
    }

    /// The number `value` (for the tests of other modules).
    pub(crate) fn n(value: f64) -> Key {
        Key::number(value).unwrap()
    }

    /// The string `text` (for the tests of other modules).
    pub(crate) fn s(text: &str) -> Key {
        string(&text.encode_utf16().collect::<Vec<_>>())
    }

    #[test]
    fn the_order_of_the_bytes_is_the_order_of_the_keys() {
        let mut date = KeyWriter::default();
        assert!(date.date(-1e300));
        // In the order of the specification.
        let keys = [
            n(f64::NEG_INFINITY),
            n(-1e300),
            n(-2.5),
            n(-f64::MIN_POSITIVE),
            n(0.0),
            n(5e-324),
            n(1.0),
            n(1.5),
            n(f64::INFINITY),
            date.finish().unwrap(),
            string(&[]),
            string(&[0]),
            string(&[0, 0]),
            string(&[0, 5]),
            string(&[0x7D]),
            string(&[0x7E]),
            string(&[0x7E, 0]),
            string(&[0x7F]),
            string(&[0x80]),
            string(&[0x17E]),
            string(&[0x407E]),
            string(&[0x407F]),
            string(&[0xD83D, 0xDE00]),
            string(&[0xFFFF]),
            string(&[0xFFFF, 0]),
            binary(&[]),
            binary(&[0]),
            binary(&[0, 1]),
            binary(&[1]),
            binary(&[0xFD, 0xFF]),
            binary(&[0xFE]),
            binary(&[0xFE, 0]),
            binary(&[0xFF]),
            array(&[]),
            array(&[n(1.0)]),
            array(&[n(1.0), s("a")]),
            array(&[n(2.0)]),
            array(&[s("a")]),
            array(&[array(&[])]),
            array(&[array(&[]), n(0.0)]),
            array(&[array(&[n(1.0)])]),
        ];
        for (i, a) in keys.iter().enumerate() {
            assert!(Key::min() < *a && *a < Key::max());
            assert_eq!(Key::from_bytes(a.bytes()).as_ref(), Some(a));
            for (j, b) in keys.iter().enumerate() {
                assert_eq!(a.cmp(b), i.cmp(&j), "{i} {j}");
            }
        }
        assert_eq!(n(-0.0), n(0.0));
    }

    #[test]
    fn every_unit_and_byte_comes_back() {
        let units: Vec<u16> = (0..=0xFFFF).collect();
        assert_eq!(
            string(&units).parts().collect::<Vec<_>>(),
            [KeyPart::String(units.clone())]
        );
        let singles: Vec<Key> = units.iter().map(|&unit| string(&[unit])).collect();
        assert!(singles.is_sorted());
        let bytes: Vec<u8> = (0..=0xFF).collect();
        assert_eq!(
            binary(&bytes).parts().collect::<Vec<_>>(),
            [KeyPart::Binary(bytes)]
        );
        for value in [0.0, -1.0, 1e-300, f64::MAX, f64::NEG_INFINITY] {
            assert_eq!(n(value).as_number(), Some(value));
        }
        assert!(Key::number(f64::NAN).is_none());
    }

    #[test]
    fn depth_has_a_limit() {
        let deep = |depth: usize| {
            let mut writer = KeyWriter::default();
            let allowed = (0..depth).fold(true, |allowed, _| writer.start_array() && allowed);
            (0..depth).for_each(|_| writer.end_array());
            (allowed, writer.finish().unwrap())
        };
        let (allowed, key) = deep(MAX_DEPTH);
        assert!(allowed && Key::from_bytes(key.bytes()).is_some());
        let (allowed, key) = deep(MAX_DEPTH + 1);
        assert!(!allowed && Key::from_bytes(key.bytes()).is_none());
    }

    #[test]
    fn bytes_that_are_no_key() {
        for bytes in [
            &[][..],
            &[0x00],
            &[0x10],
            &[0x10, 1, 2, 3],
            &[0x10, 0xFF, 0xF8, 0, 0, 0, 0, 0, 1],
            &[0x11, 0],
            &[0x30],
            &[0x30, 0x41],
            &[0x30, 0x80, 0],
            &[0x30, 0xC1, 0, 0, 0],
            &[0x40, 0xFF, 2, 0],
            &[0x50],
            &[0x50, 0x50, 0],
            &[0x50, 0, 0],
            &[0x30, 0, 0x30, 0],
        ] {
            assert!(Key::from_bytes(bytes).is_none(), "{bytes:?}");
        }
    }

    #[test]
    fn ranges() {
        let open = KeyRange {
            lower: Some((n(1.0), true)),
            upper: Some((s("b"), false)),
        };
        assert!(!open.includes(&n(1.0)) && open.includes(&n(1.5)) && open.includes(&s("b")));
        assert!(!open.includes(&s("ba")));
        assert!(KeyRange::default().includes(&n(0.0)));
        assert!(KeyRange::only(n(2.0)).includes(&n(2.0)));
    }
}
