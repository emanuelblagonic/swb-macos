//! Shared memory on macOS (ADR 0179): a POSIX shared memory object
//! (`shm_open`), which stands for the sealed memfd of Linux. macOS has no
//! memfd and no seals.
//!
//! What protects against `SIGBUS`: the kernel lets the size of a POSIX
//! shared memory object be set once (`ftruncate`); every later `ftruncate`
//! of it fails with `EINVAL`, from any process and through any descriptor
//! (measured on macOS 26; the notes of ADR 0179). So an object that has
//! its size can never shrink, which is what `F_SEAL_SHRINK` gives on
//! Linux. [`check`] takes a descriptor only if it is such an object and
//! already has a size that covers the announced length:
//!
//! - `fstat` gives no file type for a shared memory object (the type bits
//!   of `st_mode` are 0); every file of a file system has one. A regular
//!   file, which its owner can truncate at any time, is refused.
//! - `st_size` is the size rounded up to the page size, so it must be at
//!   least the announced length and less than a page above it.
//!
//! The maker ([`shared_memory_file`]) removes the object's name at once
//! (`shm_unlink`), so no other process can open it; it lives while a
//! descriptor or a mapping of it does. The descriptor cannot be read or
//! written with `pread` and `pwrite` (`ESPIPE`): each side maps it.

use std::os::fd::OwnedFd;
use std::sync::atomic::{AtomicU64, Ordering};

use rustix::fs::Mode;
use rustix::shm::OFlags;

use super::{Access, SharedMemory};
use crate::Error;

/// The type bits of `st_mode` (`S_IFMT`).
const FILE_TYPE_MASK: u32 = 0o170_000;

/// Refuses `file` unless it is a POSIX shared memory object whose size is
/// set and covers exactly `expected_len` bytes (module docs).
pub(super) fn check(file: &OwnedFd, expected_len: u64) -> Result<(), Error> {
    let stat =
        rustix::fs::fstat(file).map_err(|_| Error::Refused("fstat of the shared file failed"))?;
    if u32::from(stat.st_mode) & FILE_TYPE_MASK != 0 {
        return Err(Error::Refused(
            "the shared file is not a shared memory object",
        ));
    }
    let page = rustix::param::page_size() as u64;
    let covers = u64::try_from(stat.st_size)
        .ok()
        .and_then(|size| size.checked_sub(expected_len))
        .is_some_and(|extra| extra < page);
    if !covers {
        return Err(Error::Refused(
            "the shared file does not have the announced size",
        ));
    }
    Ok(())
}

/// The number of the next object's name in this process.
static NEXT_NAME: AtomicU64 = AtomicU64::new(0);

/// A new shared memory object of `len` bytes (more than 0), without a
/// name, zero-filled; its size can never change (module docs). The
/// descriptor is closed on `exec`.
pub fn shared_memory_file(len: u64) -> Result<OwnedFd, Error> {
    if len == 0 {
        return Err(Error::Refused("the size of the shared file"));
    }
    // At most 31 bytes (`PSHMNAMLEN`): "/swb-", a process id of at most 10
    // digits, "-" and 12 digits.
    let name = format!(
        "/swb-{}-{:012}",
        std::process::id(),
        NEXT_NAME.fetch_add(1, Ordering::Relaxed) % 1_000_000_000_000
    );
    let file = rustix::shm::open(
        name.as_str(),
        OFlags::CREATE | OFlags::EXCL | OFlags::RDWR,
        Mode::RUSR | Mode::WUSR,
    )
    .map_err(|_| Error::Refused("shm_open failed"))?;
    // The name is only needed to make the object.
    let _ = rustix::shm::unlink(name.as_str());
    rustix::fs::ftruncate(&file, len).map_err(|_| Error::Refused("the size of the shared file"))?;
    Ok(file)
}

/// A mapping of a shared memory object for the browser's side, which
/// cannot read or write the object by offset (module docs): a
/// [`SharedMemory`] for reading and writing that may move to another
/// thread. Bytes are copied in and out; no reference to them exists.
#[derive(Debug)]
pub struct SharedMapping(SharedMemory);

// SAFETY: the mapping is memory of the process that stays mapped until the
// value is dropped; nothing of it belongs to a thread (no thread-local
// state, no context). The only accesses are the byte copies of `read` and
// `write` through `&self`, and the type is not `Sync`, so one thread at a
// time uses it. (`SharedMemory` itself stays `!Send`: the GPU process keeps
// its mappings on the GL thread.)
unsafe impl Send for SharedMapping {}

impl SharedMapping {
    /// Maps `file` (a shared memory object of `len` bytes, as
    /// [`SharedMemory::map`] checks it) for reading and writing.
    pub fn map(file: OwnedFd, len: u64) -> Result<SharedMapping, Error> {
        SharedMemory::map(file, len, Access::ReadWrite).map(SharedMapping)
    }

    /// Copies `out.len()` bytes at `offset` out of the mapping.
    pub fn read(&self, offset: u64, out: &mut [u8]) -> Result<(), Error> {
        self.0.read(offset, out)
    }

    /// Copies `bytes` into the mapping at `offset`.
    pub fn write(&self, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.0.write(offset, bytes)
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::OwnedFd;

    use super::{SharedMapping, shared_memory_file};
    use crate::shm::{Access, SharedMemory};

    #[test]
    fn a_mapping_of_the_browser_moves_to_another_thread() {
        let file = shared_memory_file(100).expect("an object");
        let other = file.try_clone().expect("dup in tests");
        let mapping = SharedMapping::map(file, 100).expect("map");
        std::thread::spawn(move || mapping.write(97, b"swb").expect("in range"))
            .join()
            .expect("the thread ends");
        let reader = SharedMemory::map(other, 100, Access::ReadOnly).expect("map");
        let mut out = [0u8; 3];
        reader.read(97, &mut out).expect("in range");
        assert_eq!(&out, b"swb");
    }

    #[test]
    fn two_mappings_share_the_bytes() {
        let a = shared_memory_file(5000).expect("an object");
        let b = a.try_clone().expect("dup in tests");
        let writer = SharedMemory::map(a, 5000, Access::ReadWrite).expect("map");
        let reader = SharedMemory::map(b, 5000, Access::ReadOnly).expect("map");
        let mut out = [1u8; 3];
        reader.read(4997, &mut out).expect("in range");
        assert_eq!(out, [0; 3], "a new object is zero-filled");
        writer.write(4997, b"swb").expect("in range");
        reader.read(4997, &mut out).expect("in range");
        assert_eq!(&out, b"swb");
        assert_eq!(reader.len(), 5000);
        assert!(reader.write(0, b"x").is_err(), "read-only");
        assert!(reader.range(0, 5001).is_err());
    }

    #[test]
    fn the_size_of_an_object_cannot_change() {
        let file = shared_memory_file(5000).expect("an object");
        for len in [0, 100, 5000, 1 << 20] {
            assert!(rustix::fs::ftruncate(&file, len).is_err(), "{len}");
        }
        let second = file.try_clone().expect("dup in tests");
        assert!(rustix::fs::ftruncate(&second, 0).is_err());
        assert!(SharedMemory::map(file, 5000, Access::ReadOnly).is_ok());
    }

    #[test]
    fn other_files_and_other_sizes_are_refused() {
        let page = rustix::param::page_size() as u64;
        let object = || shared_memory_file(5000).expect("an object");
        assert!(SharedMemory::map(object(), 5001, Access::ReadOnly).is_ok());
        assert!(SharedMemory::map(object(), page, Access::ReadOnly).is_ok());
        assert!(SharedMemory::map(object(), page + 1, Access::ReadOnly).is_err());
        assert!(SharedMemory::map(object(), 0, Access::ReadOnly).is_err());
        assert!(shared_memory_file(0).is_err());
        let two = shared_memory_file(page + 1).expect("an object");
        assert!(SharedMemory::map(two, page, Access::ReadOnly).is_err());
        // A regular file can be truncated by its owner at any time.
        let file = std::fs::File::open(env!("CARGO_MANIFEST_DIR").to_owned() + "/Cargo.toml")
            .expect("the manifest is readable in tests");
        let len = file.metadata().expect("metadata").len();
        assert!(SharedMemory::map(OwnedFd::from(file), len, Access::ReadOnly).is_err());
        // An object without a size cannot be mapped.
        let name = format!("/swb-test-{}", std::process::id());
        let unsized_object = rustix::shm::open(
            name.as_str(),
            rustix::shm::OFlags::CREATE | rustix::shm::OFlags::EXCL | rustix::shm::OFlags::RDWR,
            rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
        )
        .expect("shm_open in tests");
        let _ = rustix::shm::unlink(name.as_str());
        assert!(SharedMemory::map(unsized_object, 1, Access::ReadOnly).is_err());
    }
}
