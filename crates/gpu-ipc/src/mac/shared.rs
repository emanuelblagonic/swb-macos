//! The shared files of the browser's side on macOS (ADR 0179): POSIX
//! shared memory objects, which stand for the sealed memfds of Linux.
//!
//! macOS has no memfd and no seals. The kernel lets the size of a shared
//! memory object be set once, so an object that has its size can never
//! shrink, and a mapping of it can never fault with `SIGBUS` (the
//! measurements are in the notes of ADR 0179; `swb-gl-ffi` makes and
//! checks the objects, `mac/shm.rs`).
//!
//! A shared memory object cannot be read or written by offset (`pread`
//! and `pwrite` fail with `ESPIPE`), so on macOS the browser maps its
//! files too. It does so through the safe API of `swb-gl-ffi`
//! (`SharedMapping`): this crate still has no `unsafe` code, and no Rust
//! reference to the shared bytes exists (the bytes are copied in and out).

use std::fs::File;
use std::os::fd::AsFd;

use swb_gl_ffi::SharedMapping;

use super::SharedFile;
use crate::Error;

/// The type bits of `st_mode` (`S_IFMT`).
const FILE_TYPE_MASK: u32 = 0o170_000;

/// An error of the mapping layer as this crate's error.
fn refused(error: &swb_gl_ffi::Error) -> Error {
    Error::Io(std::io::Error::other(error.to_string()))
}

impl SharedFile {
    /// A new shared memory object of `len` zero bytes (more than 0), whose
    /// size can never change, closed on `exec`, mapped for reading and
    /// writing. The object has no name in the system: `name` is not used.
    pub fn create(_name: &str, len: u64) -> Result<SharedFile, Error> {
        if len == 0 {
            return Err(Error::OutOfRange {
                what: "shared file size",
                value: 0,
            });
        }
        let fd = swb_gl_ffi::shared_memory_file(len).map_err(|e| refused(&e))?;
        let mapped = fd.try_clone()?;
        let memory = SharedMapping::map(mapped, len).map_err(|e| refused(&e))?;
        Ok(SharedFile {
            file: File::from(fd),
            len,
            memory,
        })
    }

    /// Writes `bytes` at `offset`; refused outside the file.
    pub fn write_at(&self, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.check_range(offset, bytes.len())?;
        self.memory.write(offset, bytes).map_err(|e| refused(&e))
    }

    /// Reads `out.len()` bytes at `offset`; refused outside the file.
    pub fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<(), Error> {
        self.check_range(offset, out.len())?;
        self.memory.read(offset, out).map_err(|e| refused(&e))
    }
}

/// Checks a received shared file before the GPU process maps it: a shared
/// memory object (`fstat` gives it no file type; a regular file, which can
/// shrink, has one) whose size is set and covers `expected_len` bytes
/// (the size is a multiple of the page size). `swb-gl-ffi`'s
/// `SharedMemory::map` checks the same again.
pub fn check_received_file(file: impl AsFd, expected_len: u64) -> Result<(), Error> {
    let stat = rustix::fs::fstat(&file).map_err(std::io::Error::from)?;
    if u32::from(stat.st_mode) & FILE_TYPE_MASK != 0 {
        return Err(Error::NotSealed);
    }
    let page = rustix::param::page_size() as u64;
    let covers = u64::try_from(stat.st_size)
        .ok()
        .and_then(|size| size.checked_sub(expected_len))
        .is_some_and(|extra| extra < page);
    if expected_len == 0 || !covers {
        return Err(Error::FileSize {
            expected: expected_len,
            actual: stat.st_size,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{SharedFile, check_received_file};

    #[test]
    fn files_have_a_fixed_size_and_are_checked() {
        let file = SharedFile::create("swb-test", 5000).expect("an object in tests");
        assert_eq!(file.len(), 5000);
        file.write_at(4997, b"swb").expect("in range");
        let mut out = [0u8; 3];
        file.read_at(4997, &mut out).expect("in range");
        assert_eq!(&out, b"swb");
        assert!(file.write_at(4998, b"swb").is_err());
        assert!(file.read_at(u64::MAX, &mut out).is_err());
        assert!(check_received_file(file.fd(), 5000).is_ok());
        assert!(check_received_file(file.fd(), 1 << 20).is_err());
        assert!(check_received_file(file.fd(), 0).is_err());
        // The size cannot change.
        assert!(rustix::fs::ftruncate(file.fd(), 100).is_err());
        assert!(rustix::fs::ftruncate(file.fd(), 1 << 20).is_err());
        assert!(SharedFile::create("swb-test", 0).is_err());
    }

    #[test]
    fn regular_files_are_refused() {
        let plain = std::fs::File::open(env!("CARGO_MANIFEST_DIR").to_owned() + "/Cargo.toml")
            .expect("the manifest is readable in tests");
        let len = plain.metadata().expect("metadata").len();
        assert!(matches!(
            check_received_file(&plain, len),
            Err(crate::Error::NotSealed)
        ));
    }
}
