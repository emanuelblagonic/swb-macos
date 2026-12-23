//! Reads of the binary format (core specification section 5.2,
//! <https://webassembly.github.io/spec/core/binary/values.html>).

use crate::error::{Result, fail};

/// A position in the bytes of a module. The offsets are those of the whole
/// module; `end` is the end of the section or function that is read.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
    end: usize,
}

impl<'a> Reader<'a> {
    /// A reader of `start..end` of `bytes` (`end` is cut to the bytes).
    pub(crate) fn new(bytes: &'a [u8], start: usize, end: usize) -> Reader<'a> {
        let end = end.min(bytes.len());
        Reader {
            bytes,
            pos: start.min(end),
            end,
        }
    }

    pub(crate) fn pos(&self) -> usize {
        self.pos
    }

    pub(crate) fn end(&self) -> usize {
        self.end
    }

    pub(crate) fn remaining(&self) -> usize {
        self.end - self.pos
    }

    pub(crate) fn at_end(&self) -> bool {
        self.pos >= self.end
    }

    /// Moves to `pos`, inside the range of the reader.
    pub(crate) fn seek(&mut self, pos: usize) {
        self.pos = pos.min(self.end);
    }

    /// A byte; `what` is the message when there is none.
    #[inline]
    pub(crate) fn u8(&mut self, what: &str) -> Result<u8> {
        if self.pos < self.end
            && let Some(&byte) = self.bytes.get(self.pos)
        {
            self.pos += 1;
            return Ok(byte);
        }
        fail(self.pos, what)
    }

    pub(crate) fn peek(&self) -> Option<u8> {
        if self.pos < self.end {
            self.bytes.get(self.pos).copied()
        } else {
            None
        }
    }

    pub(crate) fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let part = self
            .pos
            .checked_add(count)
            .filter(|&end| end <= self.end)
            .and_then(|end| self.bytes.get(self.pos..end));
        match part {
            Some(part) => {
                self.pos += count;
                Ok(part)
            }
            None => fail(self.pos, format!("expected {count} bytes, fell off end")),
        }
    }

    pub(crate) fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut array = [0; N];
        array.copy_from_slice(self.take(N)?);
        Ok(array)
    }

    /// An unsigned LEB128 integer of 32 bits.
    #[inline]
    pub(crate) fn u32(&mut self, what: &str) -> Result<u32> {
        if self.pos < self.end
            && let Some(&byte) = self.bytes.get(self.pos)
            && byte < 0x80
        {
            self.pos += 1;
            return Ok(u32::from(byte));
        }
        self.leb(32, false, what).map(|value| value as u32)
    }

    /// A signed LEB128 integer of 32 bits.
    #[inline]
    pub(crate) fn i32(&mut self, what: &str) -> Result<i32> {
        self.leb(32, true, what).map(|value| value as i32)
    }

    /// A signed LEB128 integer of 33 bits (a block type).
    pub(crate) fn i33(&mut self, what: &str) -> Result<i64> {
        self.leb(33, true, what)
    }

    /// A signed LEB128 integer of 64 bits.
    #[inline]
    pub(crate) fn i64(&mut self, what: &str) -> Result<i64> {
        self.leb(64, true, what)
    }

    /// An LEB128 integer of `bits` bits, sign-extended to 64 bits when it is
    /// signed. The unused bits of the last byte must be zero or the sign.
    fn leb(&mut self, bits: u32, signed: bool, what: &str) -> Result<i64> {
        let start = self.pos;
        let mut value = 0u64;
        let mut shift = 0;
        loop {
            let Some(byte) = self.peek() else {
                return fail(self.pos, format!("reached end while decoding {what}"));
            };
            self.pos += 1;
            value |= u64::from(byte & 0x7F) << shift;
            let left = bits - shift;
            if left <= 7 {
                // The last byte that the type allows.
                if byte & 0x80 != 0 {
                    return fail(
                        start + bits.div_ceil(7) as usize - 1,
                        format!("length overflow while decoding {what}"),
                    );
                }
                let used = if signed { left - 1 } else { left };
                let rest = (byte & 0x7F) >> used;
                let ones = 0x7F >> used;
                if rest != 0 && !(signed && rest == ones) {
                    return fail(self.pos - 1, "extra bits in varint");
                }
            }
            shift += 7;
            if byte & 0x80 == 0 {
                if signed && shift < 64 && byte & 0x40 != 0 {
                    value |= u64::MAX << shift;
                }
                return Ok(value as i64);
            }
        }
    }

    /// A name: a length and UTF-8 text.
    pub(crate) fn name(&mut self, what: &str) -> Result<String> {
        let length = self.u32("string length")?;
        let start = self.pos;
        let bytes = self.take(length as usize)?;
        match std::str::from_utf8(bytes) {
            Ok(text) => Ok(text.to_owned()),
            Err(_) => fail(start, format!("{what}: no valid UTF-8 string")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unsigned(bytes: &[u8]) -> Option<u32> {
        let mut reader = Reader::new(bytes, 0, bytes.len());
        reader.u32("n").ok()
    }

    fn signed(bytes: &[u8]) -> Option<i64> {
        Reader::new(bytes, 0, bytes.len()).i64("n").ok()
    }

    #[test]
    fn integers() {
        assert_eq!(unsigned(&[0xE5, 0x8E, 0x26]), Some(624_485));
        assert_eq!(unsigned(&[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]), Some(u32::MAX));
        assert_eq!(unsigned(&[0xFF, 0xFF, 0xFF, 0xFF, 0x1F]), None);
        assert_eq!(unsigned(&[0x80, 0x80, 0x80, 0x80, 0x80, 0]), None);
        assert_eq!(unsigned(&[0x80]), None);
        assert_eq!(unsigned(&[0x80, 0x00]), Some(0));
        assert_eq!(signed(&[0x7F]), Some(-1));
        assert_eq!(signed(&[0xC0, 0xBB, 0x78]), Some(-123_456));
        let min = [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x7F];
        assert_eq!(signed(&min), Some(i64::MIN));
        let bad = [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x7E];
        assert_eq!(signed(&bad), None);
        let i32_min = [0x80, 0x80, 0x80, 0x80, 0x78];
        assert_eq!(Reader::new(&i32_min, 0, 5).i32("n").ok(), Some(i32::MIN));
        let i32_bad = [0x80, 0x80, 0x80, 0x80, 0x70];
        assert_eq!(Reader::new(&i32_bad, 0, 5).i32("n").ok(), None);
    }

    #[test]
    fn the_end_is_an_error() {
        let mut reader = Reader::new(&[1, 2, 3], 0, 2);
        assert!(reader.take(3).is_err());
        assert_eq!(reader.take(2).ok(), Some(&[1u8, 2][..]));
        assert!(reader.at_end() && reader.u8("x").is_err());
        assert!(reader.take(usize::MAX).is_err());
        assert!(Reader::new(&[1], 9, 20).at_end());
    }
}
