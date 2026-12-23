//! The validation of the function bodies of a module, on several threads when
//! the module is large.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use crate::error::{ModuleError, Result, fail};
use crate::module::Module;
use crate::walk;

/// The bytes of bodies above which more threads help.
const PARALLEL: usize = 512 * 1024;
/// The bodies that a thread takes at a time.
const BATCH: usize = 64;
/// The most threads.
const THREADS: usize = 6;
/// The values in lists that the checks may visit for each byte of the bodies,
/// and for a module of any size. (A block of two bytes can have a type with a
/// thousand results. Real modules stay far below one value for a byte.)
const WORK_PER_BYTE: u64 = 64;
const WORK_FREE: u64 = 16 << 20;

/// The state that the threads share.
struct Progress<'a> {
    module: &'a Module,
    bytes: &'a [u8],
    next: AtomicUsize,
    /// The index of the first body with an error so far.
    failed: AtomicUsize,
    work: AtomicU64,
    work_limit: u64,
}

/// Validates all bodies of a module with these bytes. The error is that of the
/// first body that has one.
pub(crate) fn bodies(module: &Module, bytes: &[u8]) -> Result<()> {
    let total: usize = module.bodies.iter().map(ExactSizeIterator::len).sum();
    let progress = Progress {
        module,
        bytes,
        next: AtomicUsize::new(0),
        failed: AtomicUsize::new(usize::MAX),
        work: AtomicU64::new(0),
        work_limit: WORK_FREE + WORK_PER_BYTE * total as u64,
    };
    let threads = if total < PARALLEL {
        1
    } else {
        std::thread::available_parallelism().map_or(1, |count| count.get().clamp(1, THREADS))
    };
    let mut found = if threads == 1 {
        progress.run()
    } else {
        std::thread::scope(|scope| {
            let workers: Vec<_> = (1..threads)
                .map_while(|_| {
                    std::thread::Builder::new()
                        .name("wasm-validate".to_owned())
                        .spawn_scoped(scope, || progress.run())
                        .ok()
                })
                .collect();
            let mut found = progress.run();
            for worker in workers {
                found.extend(worker.join().unwrap_or_default());
            }
            found
        })
    };
    found.sort_by_key(|(index, _)| *index);
    match found.into_iter().next() {
        Some((_, error)) => Err(error),
        None => Ok(()),
    }
}

impl Progress<'_> {
    /// Validates bodies until none is left, and returns the errors.
    fn run(&self) -> Vec<(usize, Box<ModuleError>)> {
        let mut found = Vec::new();
        loop {
            let first = self.next.fetch_add(BATCH, Ordering::Relaxed);
            // The bodies after one with an error do not matter.
            let end = (first + BATCH)
                .min(self.module.bodies.len())
                .min(self.failed.load(Ordering::Relaxed));
            if first >= end {
                return found;
            }
            for index in first..end {
                if let Err(error) = self.body(index) {
                    self.failed.fetch_min(index, Ordering::Relaxed);
                    found.push((index, error));
                    break;
                }
            }
        }
    }

    fn body(&self, index: usize) -> Result<()> {
        let left = self
            .work_limit
            .saturating_sub(self.work.load(Ordering::Relaxed));
        match walk::validate(self.module, self.bytes, index, left) {
            Ok(work) => {
                let sum = self.work.fetch_add(work, Ordering::Relaxed) + work;
                if sum > self.work_limit {
                    return fail(
                        self.module.bodies.get(index).map_or(0, |body| body.start),
                        walk::TOO_MUCH_WORK,
                    );
                }
                Ok(())
            }
            Err(error) => {
                let function = index + self.module.imported_functions as usize;
                Err(Box::new(ModuleError {
                    message: format!("Compiling function #{function} failed: {}", error.message),
                    offset: error.offset,
                }))
            }
        }
    }
}
