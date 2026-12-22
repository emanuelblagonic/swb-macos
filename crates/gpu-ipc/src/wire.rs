//! Little-endian fields of messages and command records: a writer that
//! appends them and a reader that checks every length against the bytes
//! it has, so that a short or malformed input gives an [`Error`], never a
//! panic.

use crate::Error;

/// Appends fields to a byte vector.
#[derive(Debug, Default)]
pub(crate) struct Writer {
    pub(crate) bytes: Vec<u8>,
}

impl Writer {
    pub(crate) fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }

    pub(crate) fn bool(&mut self, value: bool) {
        self.u8(u8::from(value));
    }

    pub(crate) fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub(crate) fn i32(&mut self, value: i32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub(crate) fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub(crate) fn i64(&mut self, value: i64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub(crate) fn f64(&mut self, value: f64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    /// A length (`u32`) and the bytes.
    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        self.u32(bytes.len() as u32);
        self.bytes.extend_from_slice(bytes);
    }

    /// A text as [`Writer::bytes`].
    pub(crate) fn str(&mut self, text: &str) {
        self.bytes(text.as_bytes());
    }
}

/// Reads fields from a byte slice.
#[derive(Debug)]
pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, position: 0 }
    }

    /// The bytes not read yet.
    pub(crate) fn remaining(&self) -> usize {
        self.bytes.len() - self.position
    }

    /// The next `len` bytes.
    pub(crate) fn take(&mut self, len: usize) -> Result<&'a [u8], Error> {
        let available = self.remaining();
        if len > available {
            return Err(Error::Truncated {
                needed: len as u64,
                available: available as u64,
            });
        }
        let start = self.position;
        self.position += len;
        Ok(&self.bytes[start..self.position])
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let mut array = [0u8; N];
        array.copy_from_slice(self.take(N)?);
        Ok(array)
    }

    pub(crate) fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.array::<1>()?[0])
    }

    /// A byte that must be 0 or 1.
    pub(crate) fn bool(&mut self) -> Result<bool, Error> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(Error::OutOfRange {
                what: "boolean",
                value: u64::from(other),
            }),
        }
    }

    pub(crate) fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    pub(crate) fn i32(&mut self) -> Result<i32, Error> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    pub(crate) fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    pub(crate) fn i64(&mut self) -> Result<i64, Error> {
        Ok(i64::from_le_bytes(self.array()?))
    }

    pub(crate) fn f32(&mut self) -> Result<f32, Error> {
        Ok(f32::from_le_bytes(self.array()?))
    }

    pub(crate) fn f64(&mut self) -> Result<f64, Error> {
        Ok(f64::from_le_bytes(self.array()?))
    }

    /// A `u32` that must be at most `max`.
    pub(crate) fn u32_max(&mut self, what: &'static str, max: u32) -> Result<u32, Error> {
        let value = self.u32()?;
        if value > max {
            return Err(Error::OutOfRange {
                what,
                value: u64::from(value),
            });
        }
        Ok(value)
    }

    /// A length (`u32`, at most `max`) and that many bytes.
    pub(crate) fn bytes(&mut self, what: &'static str, max: usize) -> Result<&'a [u8], Error> {
        let len = self.u32()? as usize;
        if len > max {
            return Err(Error::TooLong {
                what,
                len: len as u64,
                max: max as u64,
            });
        }
        self.take(len)
    }

    /// A UTF-8 text as [`Reader::bytes`].
    pub(crate) fn str(&mut self, what: &'static str, max: usize) -> Result<&'a str, Error> {
        std::str::from_utf8(self.bytes(what, max)?).map_err(|_| Error::BadText(what))
    }

    /// Fails if bytes are left.
    pub(crate) fn finish(&self) -> Result<(), Error> {
        match self.remaining() {
            0 => Ok(()),
            left => Err(Error::TrailingBytes(left as u64)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Reader, Writer};
    use crate::Error;

    #[test]
    fn fields_round_trip() {
        let mut w = Writer::default();
        w.u8(7);
        w.bool(true);
        w.u32(0xdead_beef);
        w.i32(-5);
        w.u64(u64::MAX);
        w.i64(i64::MIN);
        w.f64(1.5);
        w.str("swb");
        let mut r = Reader::new(&w.bytes);
        assert_eq!(r.u8().ok(), Some(7));
        assert_eq!(r.bool().ok(), Some(true));
        assert_eq!(r.u32().ok(), Some(0xdead_beef));
        assert_eq!(r.i32().ok(), Some(-5));
        assert_eq!(r.u64().ok(), Some(u64::MAX));
        assert_eq!(r.i64().ok(), Some(i64::MIN));
        assert_eq!(r.f64().ok(), Some(1.5));
        assert_eq!(r.str("text", 3).ok(), Some("swb"));
        assert!(r.finish().is_ok());
    }

    #[test]
    fn short_and_bad_input_gives_errors() {
        assert!(matches!(
            Reader::new(&[1, 2, 3]).u32(),
            Err(Error::Truncated {
                needed: 4,
                available: 3
            })
        ));
        assert!(Reader::new(&[2]).bool().is_err());
        // A length past the end, a length over the maximum, bad UTF-8.
        assert!(Reader::new(&[9, 0, 0, 0, 1]).bytes("x", 100).is_err());
        assert!(matches!(
            Reader::new(&[9, 0, 0, 0]).bytes("x", 8),
            Err(Error::TooLong { .. })
        ));
        assert!(matches!(
            Reader::new(&[1, 0, 0, 0, 0xff]).str("x", 8),
            Err(Error::BadText("x"))
        ));
        assert!(matches!(
            Reader::new(&[1]).finish(),
            Err(Error::TrailingBytes(1))
        ));
        assert!(
            Reader::new(&[0xff, 0xff, 0xff, 0xff])
                .bytes("x", usize::MAX)
                .is_err()
        );
        assert!(Reader::new(&[5, 0, 0, 0]).u32_max("x", 4).is_err());
    }
}
