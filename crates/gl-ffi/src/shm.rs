//! Shared memory of the GPU process (ADR 0060 section 2): a memfd that the
//! browser made, sized and sealed, mapped with `mmap` (`rustix`, MIT or
//! Apache-2.0).
//!
//! [`SharedMemory::map`] maps a file only after it checked the seals
//! `F_SEAL_SHRINK` and `F_SEAL_GROW` and the size (`fstat`): the file can
//! then never be smaller than the mapping, so no access can fault with
//! `SIGBUS`. The other process can change the bytes at any time, so this
//! module never makes a Rust reference (`&[u8]`) to the mapping: bytes are
//! copied in and out with raw pointers ([`SharedMemory::read`],
//! [`SharedMemory::write`]), and the driver gets pointers into it through
//! a [`SharedRange`], whose range is checked against the mapping. A
//! concurrent write of the other process gives wrong bytes, never undefined
//! behaviour in this process: `u8` has no invalid values and the mapping
//! stays valid and of fixed size until [`Drop`].

use std::ffi::c_void;
use std::os::fd::OwnedFd;
use std::ptr::NonNull;

#[cfg(not(target_os = "macos"))]
use rustix::fs::SealFlags;
use rustix::mm::{MapFlags, ProtFlags};

use crate::Error;

// macOS: a POSIX shared memory object instead of a sealed memfd (ADR 0179).
#[cfg(target_os = "macos")]
#[path = "mac/shm.rs"]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::{SharedMapping, shared_memory_file};

/// How a mapping may be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Only reads (the command buffers, the transfer area).
    ReadOnly,
    /// Reads and writes (the frame image, the read area).
    ReadWrite,
}

/// A shared mapping of a sealed memfd, unmapped on drop. Not `Send` and not
/// `Sync`: the GL thread of the GPU process owns its mappings.
#[derive(Debug)]
pub struct SharedMemory {
    pointer: NonNull<u8>,
    len: usize,
    access: Access,
    /// Keeps the file open while it is mapped (not needed by `mmap`, but
    /// it ties the file's life to the mapping's).
    _file: OwnedFd,
}

/// A checked range of a [`SharedMemory`], for a driver call that reads or
/// writes it.
#[derive(Clone, Copy, Debug)]
pub struct SharedRange<'a> {
    memory: &'a SharedMemory,
    offset: usize,
    len: usize,
}

impl SharedMemory {
    /// Maps `file`, which must be a memfd of exactly `expected_len` bytes
    /// (more than 0) with the seals `F_SEAL_SHRINK` and `F_SEAL_GROW`.
    pub fn map(file: OwnedFd, expected_len: u64, access: Access) -> Result<SharedMemory, Error> {
        #[cfg(target_os = "macos")]
        mac::check(&file, expected_len)?;
        #[cfg(not(target_os = "macos"))]
        let seals = rustix::fs::fcntl_get_seals(&file)
            .map_err(|_| Error::Refused("the shared file has no seals (not a memfd)"))?;
        #[cfg(not(target_os = "macos"))]
        if !seals.contains(SealFlags::SHRINK | SealFlags::GROW) {
            return Err(Error::Refused(
                "the shared file is not sealed against shrinking and growing",
            ));
        }
        #[cfg(not(target_os = "macos"))]
        let size = rustix::fs::fstat(&file)
            .map_err(|_| Error::Refused("fstat of the shared file failed"))?
            .st_size;
        #[cfg(not(target_os = "macos"))]
        if u64::try_from(size).ok() != Some(expected_len) {
            return Err(Error::Refused(
                "the shared file does not have the announced size",
            ));
        }
        let len = usize::try_from(expected_len)
            .ok()
            .filter(|&len| len > 0 && isize::try_from(len).is_ok())
            .ok_or(Error::Refused("the size of the shared file"))?;
        let protection = match access {
            Access::ReadOnly => ProtFlags::READ,
            Access::ReadWrite => ProtFlags::READ | ProtFlags::WRITE,
        };
        // SAFETY: a new shared mapping chosen by the kernel (null hint) of
        // `len` bytes of `file`, which has exactly `len` bytes and cannot
        // shrink (checked above); no existing memory is affected. It stays
        // mapped until `Drop`.
        let address = unsafe {
            rustix::mm::mmap(
                std::ptr::null_mut(),
                len,
                protection,
                MapFlags::SHARED,
                &file,
                0,
            )
        }
        .map_err(|_| Error::Refused("mmap of the shared file failed"))?;
        let pointer = NonNull::new(address.cast::<u8>()).ok_or(Error::Refused("mmap gave null"))?;
        Ok(SharedMemory {
            pointer,
            len,
            access,
            _file: file,
        })
    }

    /// The size in bytes (more than 0).
    pub fn len(&self) -> usize {
        self.len
    }

    /// Never true: a mapping has at least one byte.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The range `offset..offset + len`, if it is inside the mapping.
    pub fn range(&self, offset: u64, len: u64) -> Result<SharedRange<'_>, Error> {
        let (Ok(offset), Ok(len)) = (usize::try_from(offset), usize::try_from(len)) else {
            return Err(Error::Refused("a range outside the shared memory"));
        };
        match offset.checked_add(len) {
            Some(end) if end <= self.len => Ok(SharedRange {
                memory: self,
                offset,
                len,
            }),
            _ => Err(Error::Refused("a range outside the shared memory")),
        }
    }

    /// Copies `out.len()` bytes at `offset` out of the mapping.
    pub fn read(&self, offset: u64, out: &mut [u8]) -> Result<(), Error> {
        let range = self.range(offset, out.len() as u64)?;
        // SAFETY: `range` lies inside the mapping (checked by `range`),
        // which is readable and mapped while `self` lives; `out` is private
        // memory of this process, so the two do not overlap. No reference
        // to the shared bytes is made.
        unsafe {
            std::ptr::copy_nonoverlapping(range.start(), out.as_mut_ptr(), out.len());
        };
        Ok(())
    }

    /// Copies `bytes` into the mapping at `offset`; refused for a read-only
    /// mapping.
    pub fn write(&self, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        let range = self.range(offset, bytes.len() as u64)?;
        let destination = range.start_mut()?;
        // SAFETY: as in `read`; the mapping is writable (checked by
        // `start_mut`).
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), destination, bytes.len());
        };
        Ok(())
    }
}

impl SharedRange<'_> {
    /// The length in bytes.
    pub fn len(&self) -> usize {
        self.len
    }

    /// True for an empty range.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The first byte, for a driver call that reads `len()` bytes.
    pub(crate) fn start(&self) -> *const u8 {
        // `wrapping_add` stays inside the mapping: `offset + len` is at
        // most its length (checked by `SharedMemory::range`).
        self.memory.pointer.as_ptr().wrapping_add(self.offset)
    }

    /// The first byte, for a driver call that writes `len()` bytes;
    /// refused for a read-only mapping.
    pub(crate) fn start_mut(&self) -> Result<*mut u8, Error> {
        if self.memory.access != Access::ReadWrite {
            return Err(Error::Refused("a write into read-only shared memory"));
        }
        Ok(self.memory.pointer.as_ptr().wrapping_add(self.offset))
    }
}

impl Drop for SharedMemory {
    fn drop(&mut self) {
        // SAFETY: unmaps the mapping made in `map`; no pointer into it
        // outlives `self` (a `SharedRange` borrows `self`).
        let _ = unsafe { rustix::mm::munmap(self.pointer.as_ptr().cast::<c_void>(), self.len) };
    }
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use std::os::fd::OwnedFd;

    use rustix::fs::{MemfdFlags, SealFlags};

    use super::{Access, SharedMemory};

    /// A memfd of `len` bytes with `seals`, and a second descriptor of it.
    fn memfd(len: u64, seals: SealFlags) -> (OwnedFd, OwnedFd) {
        let fd =
            rustix::fs::memfd_create("swb-test", MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING)
                .expect("memfd in tests");
        rustix::fs::ftruncate(&fd, len).expect("size in tests");
        if !seals.is_empty() {
            rustix::fs::fcntl_add_seals(&fd, seals).expect("seals in tests");
        }
        let second = fd.try_clone().expect("dup in tests");
        (fd, second)
    }

    const SEALS: SealFlags = SealFlags::SHRINK.union(SealFlags::GROW);

    #[test]
    fn two_mappings_share_the_bytes() {
        let (a, b) = memfd(4096, SEALS);
        let writer = SharedMemory::map(a, 4096, Access::ReadWrite).expect("map");
        let reader = SharedMemory::map(b, 4096, Access::ReadOnly).expect("map");
        writer.write(4093, b"swb").expect("in range");
        let mut out = [0u8; 3];
        reader.read(4093, &mut out).expect("in range");
        assert_eq!(&out, b"swb");
        assert_eq!(reader.len(), 4096);
        assert!(reader.write(0, b"x").is_err(), "read-only");
    }

    #[test]
    fn ranges_outside_the_mapping_are_refused() {
        let (a, _b) = memfd(100, SEALS);
        let memory = SharedMemory::map(a, 100, Access::ReadWrite).expect("map");
        let mut out = [0u8; 8];
        assert!(memory.read(93, &mut out).is_err());
        assert!(memory.read(u64::MAX - 2, &mut out).is_err());
        assert!(memory.write(100, b"x").is_err());
        assert!(memory.range(0, 101).is_err());
        assert!(memory.range(u64::MAX, 2).is_err());
        assert!(memory.range(100, 0).is_ok());
        assert_eq!(memory.range(10, 90).map(|r| r.len()).ok(), Some(90));
    }

    #[test]
    fn files_without_seals_or_of_another_size_are_refused() {
        let (a, _b) = memfd(4096, SealFlags::empty());
        assert!(SharedMemory::map(a, 4096, Access::ReadOnly).is_err());
        let (a, _b) = memfd(4096, SealFlags::SHRINK);
        assert!(SharedMemory::map(a, 4096, Access::ReadOnly).is_err());
        let (a, _b) = memfd(4096, SEALS);
        assert!(SharedMemory::map(a, 8192, Access::ReadOnly).is_err());
        let (a, _b) = memfd(4096, SEALS);
        assert!(SharedMemory::map(a, 4095, Access::ReadOnly).is_err());
        let (a, _b) = memfd(0, SEALS);
        assert!(SharedMemory::map(a, 0, Access::ReadOnly).is_err());
        // A regular file has no seals.
        let file = std::fs::File::open(env!("CARGO_MANIFEST_DIR").to_owned() + "/Cargo.toml")
            .expect("the manifest is readable in tests");
        let len = file.metadata().expect("metadata").len();
        assert!(SharedMemory::map(OwnedFd::from(file), len, Access::ReadOnly).is_err());
    }
}
