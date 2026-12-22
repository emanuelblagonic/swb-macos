//! The memory that a driver call reads from or writes into: a slice of
//! private memory or a checked range of a [`SharedMemory`]. The layer
//! compares [`Bytes::len`] with what the call needs before it passes the
//! pointer.
//!
//! [`SharedMemory`]: crate::SharedMemory

use std::ffi::c_void;

use crate::Error;
use crate::shm::SharedRange;

/// Bytes that the driver reads.
#[derive(Clone, Copy, Debug)]
pub enum Bytes<'a> {
    /// Private memory of this process.
    Slice(&'a [u8]),
    /// A range of shared memory.
    Shared(SharedRange<'a>),
}

impl Bytes<'_> {
    /// The number of bytes.
    pub fn len(&self) -> usize {
        match self {
            Bytes::Slice(bytes) => bytes.len(),
            Bytes::Shared(range) => range.len(),
        }
    }

    /// True for no bytes.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The first byte; the driver may read `len()` bytes from it.
    pub(crate) fn pointer(&self) -> *const c_void {
        match self {
            Bytes::Slice(bytes) => bytes.as_ptr().cast(),
            Bytes::Shared(range) => range.start().cast(),
        }
    }
}

/// Bytes that the driver writes.
#[derive(Debug)]
pub enum BytesMut<'a> {
    /// Private memory of this process.
    Slice(&'a mut [u8]),
    /// A range of shared memory that was mapped for writing.
    Shared(SharedRange<'a>),
}

impl BytesMut<'_> {
    /// The number of bytes.
    pub fn len(&self) -> usize {
        match self {
            BytesMut::Slice(bytes) => bytes.len(),
            BytesMut::Shared(range) => range.len(),
        }
    }

    /// True for no bytes.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The first byte; the driver may write `len()` bytes from it. Refused
    /// for a read-only mapping.
    pub(crate) fn pointer(&mut self) -> Result<*mut c_void, Error> {
        match self {
            BytesMut::Slice(bytes) => Ok(bytes.as_mut_ptr().cast()),
            BytesMut::Shared(range) => range.start_mut().map(<*mut u8>::cast),
        }
    }
}
