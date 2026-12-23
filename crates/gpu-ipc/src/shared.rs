//! The shared files of the browser's side (ADR 0060 section 2): memfd
//! files that the browser makes, sizes and seals before it sends them, and
//! reads and writes with one system call and one copy (`FileExt::read_at`
//! and `write_at`). The browser never maps a file: it has no `unsafe` code.
//! The GPU process maps them through `swb-gl-ffi` after it checked them
//! ([`check_received_file`]).
//!
//! The sizes of the areas and their growth are functions here, so that
//! both sides and the tests use the same rules.

use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd};
#[cfg(not(target_os = "macos"))]
use std::os::unix::fs::FileExt;
use std::time::Duration;

#[cfg(not(target_os = "macos"))]
use rustix::fs::{MemfdFlags, SealFlags};

use crate::Error;

// macOS: shared memory objects instead of sealed memfds (ADR 0179).
#[cfg(target_os = "macos")]
#[path = "mac/shared.rs"]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::check_received_file;

/// The size of each of the two command buffers of a channel.
pub const COMMAND_BUFFER_SIZE: u64 = 1 << 20;
/// The smallest transfer or read area.
pub const AREA_MIN: u64 = 1 << 20;
/// The largest transfer or read area; an upload over it goes in parts.
pub const AREA_MAX: u64 = 64 << 20;
/// An area that was not used for this long is released.
pub const AREA_IDLE: Duration = Duration::from_secs(10);

/// The seals of a shared file: its size can never change, so the GPU
/// process's mapping can never fault with `SIGBUS`; `SEAL` stops further
/// seals.
#[cfg(not(target_os = "macos"))]
const SEALS: SealFlags = SealFlags::SHRINK
    .union(SealFlags::GROW)
    .union(SealFlags::SEAL);

/// A sealed memfd of a fixed size, readable and writable by offset.
#[derive(Debug)]
pub struct SharedFile {
    file: File,
    len: u64,
    /// macOS: the file's mapping (it cannot be read by offset; ADR 0179).
    #[cfg(target_os = "macos")]
    memory: swb_gl_ffi::SharedMapping,
}

impl SharedFile {
    /// A new file of `len` zero bytes (more than 0), sealed against
    /// shrinking and growing, closed on `exec`. `name` shows in
    /// `/proc/PID/fd` (for debugging).
    #[cfg(not(target_os = "macos"))]
    pub fn create(name: &str, len: u64) -> Result<SharedFile, Error> {
        if len == 0 {
            return Err(Error::OutOfRange {
                what: "shared file size",
                value: 0,
            });
        }
        let fd = rustix::fs::memfd_create(name, MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING)
            .map_err(std::io::Error::from)?;
        let file = File::from(fd);
        file.set_len(len)?;
        rustix::fs::fcntl_add_seals(&file, SEALS).map_err(std::io::Error::from)?;
        Ok(SharedFile { file, len })
    }

    /// The size in bytes.
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Never true: a file has at least one byte.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The descriptor, to send it with a message.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }

    fn check_range(&self, offset: u64, len: usize) -> Result<(), Error> {
        let len = len as u64;
        match offset.checked_add(len) {
            Some(end) if end <= self.len => Ok(()),
            _ => Err(Error::OutsideArea {
                offset,
                len,
                area: self.len,
            }),
        }
    }

    /// Writes `bytes` at `offset`; refused outside the file.
    #[cfg(not(target_os = "macos"))]
    pub fn write_at(&self, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.check_range(offset, bytes.len())?;
        self.file.write_all_at(bytes, offset)?;
        Ok(())
    }

    /// Reads `out.len()` bytes at `offset`; refused outside the file.
    #[cfg(not(target_os = "macos"))]
    pub fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<(), Error> {
        self.check_range(offset, out.len())?;
        self.file.read_exact_at(out, offset)?;
        Ok(())
    }
}

/// Checks a received shared file before the GPU process maps it: a memfd
/// with the seals `F_SEAL_SHRINK` and `F_SEAL_GROW` and exactly
/// `expected_len` bytes (`swb-gl-ffi`'s `SharedMemory::map` checks the
/// same again).
#[cfg(not(target_os = "macos"))]
pub fn check_received_file(file: impl AsFd, expected_len: u64) -> Result<(), Error> {
    let seals = rustix::fs::fcntl_get_seals(&file).map_err(|_| Error::NotSealed)?;
    if !seals.contains(SealFlags::SHRINK | SealFlags::GROW) {
        return Err(Error::NotSealed);
    }
    let size = rustix::fs::fstat(&file)
        .map_err(std::io::Error::from)?
        .st_size;
    if u64::try_from(size).ok() != Some(expected_len) {
        return Err(Error::FileSize {
            expected: expected_len,
            actual: size,
        });
    }
    Ok(())
}

/// The size of a new transfer or read area for a need of `need` bytes: the
/// next power of two, at least [`AREA_MIN`], at most [`AREA_MAX`] (a
/// larger need goes in parts, [`upload_parts`]).
pub fn area_size(need: u64) -> u64 {
    need.clamp(AREA_MIN, AREA_MAX)
        .checked_next_power_of_two()
        .unwrap_or(AREA_MAX)
        .min(AREA_MAX)
}

/// The new size of an area of `current` bytes (`None`: no area) for a need
/// of `need` bytes; `None` if the current area is large enough.
pub fn area_for(current: Option<u64>, need: u64) -> Option<u64> {
    let wanted = area_size(need);
    match current {
        Some(size) if size >= need.min(AREA_MAX) => None,
        _ => Some(wanted),
    }
}

/// The parts (offset in the data, length) of an upload of `len` bytes
/// through an area: one part up to [`AREA_MAX`], else parts of
/// [`AREA_MAX`] and a last smaller one. No part for 0 bytes.
pub fn upload_parts(len: u64) -> impl Iterator<Item = (u64, u64)> {
    (0..len.div_ceil(AREA_MAX)).map(move |i| {
        let offset = i * AREA_MAX;
        (offset, (len - offset).min(AREA_MAX))
    })
}

/// The bytes of a frame image of `width` x `height` RGBA pixels. Saturates:
/// a size that does not fit in `u64` is `u64::MAX`, which no file can have.
pub fn frame_image_size(width: u32, height: u32) -> u64 {
    u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(4)
}

#[cfg(test)]
mod tests {
    use super::{AREA_MAX, AREA_MIN, area_for, area_size, frame_image_size, upload_parts};
    #[cfg(not(target_os = "macos"))]
    use super::{SharedFile, check_received_file};
    #[cfg(not(target_os = "macos"))]
    use crate::Error;

    #[test]
    fn areas_grow_in_powers_of_two_between_the_limits() {
        assert_eq!(area_size(0), AREA_MIN);
        assert_eq!(area_size(1), AREA_MIN);
        assert_eq!(area_size(AREA_MIN + 1), 2 * AREA_MIN);
        assert_eq!(area_size(3 << 20), 4 << 20);
        assert_eq!(area_size(AREA_MAX), AREA_MAX);
        assert_eq!(area_size(AREA_MAX + 1), AREA_MAX);
        assert_eq!(area_size(u64::MAX), AREA_MAX);
        assert_eq!(area_for(None, 10), Some(AREA_MIN));
        assert_eq!(area_for(Some(AREA_MIN), 10), None);
        assert_eq!(area_for(Some(AREA_MIN), AREA_MIN + 1), Some(2 * AREA_MIN));
        assert_eq!(area_for(Some(AREA_MAX), u64::MAX), None, "parts");
        assert_eq!(area_for(Some(AREA_MIN), u64::MAX), Some(AREA_MAX));
    }

    #[test]
    fn large_uploads_go_in_parts() {
        assert_eq!(upload_parts(0).count(), 0);
        assert_eq!(upload_parts(5).collect::<Vec<_>>(), [(0, 5)]);
        assert_eq!(upload_parts(AREA_MAX).collect::<Vec<_>>(), [(0, AREA_MAX)]);
        assert_eq!(
            upload_parts(2 * AREA_MAX + 3).collect::<Vec<_>>(),
            [(0, AREA_MAX), (AREA_MAX, AREA_MAX), (2 * AREA_MAX, 3)]
        );
        assert_eq!(frame_image_size(16384, 16384), 1 << 30);
        assert_eq!(frame_image_size(u32::MAX, u32::MAX), u64::MAX);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn files_are_sealed_and_checked() {
        let file = SharedFile::create("swb-test", 4096).expect("memfd in tests");
        assert_eq!(file.len(), 4096);
        file.write_at(4090, b"swb").expect("in range");
        let mut out = [0u8; 3];
        file.read_at(4090, &mut out).expect("in range");
        assert_eq!(&out, b"swb");
        assert!(matches!(
            file.write_at(4094, b"swb"),
            Err(Error::OutsideArea { .. })
        ));
        assert!(file.read_at(u64::MAX, &mut out).is_err());
        assert!(check_received_file(file.fd(), 4096).is_ok());
        assert!(matches!(
            check_received_file(file.fd(), 8192),
            Err(Error::FileSize { actual: 4096, .. })
        ));
        // The seals hold: the size cannot change.
        assert!(rustix::fs::ftruncate(file.fd(), 1).is_err());
        assert!(rustix::fs::ftruncate(file.fd(), 1 << 20).is_err());
        assert!(SharedFile::create("swb-test", 0).is_err());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn files_without_seals_are_refused() {
        let plain = rustix::fs::memfd_create("swb-test", rustix::fs::MemfdFlags::CLOEXEC)
            .expect("memfd in tests");
        rustix::fs::ftruncate(&plain, 4096).expect("size");
        assert!(matches!(
            check_received_file(&plain, 4096),
            Err(Error::NotSealed)
        ));
        let manifest = std::fs::File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
            .expect("the manifest is readable in tests");
        assert!(matches!(
            check_received_file(&manifest, 1),
            Err(Error::NotSealed)
        ));
    }
}
