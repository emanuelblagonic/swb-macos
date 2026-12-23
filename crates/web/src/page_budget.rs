//! The budgets that the runtimes of a page share (ADR 0031 section 11, ADR 0057
//! section 9). The heap limit does not count these bytes, so a budget per runtime would
//! multiply by the number of runtimes: 32 sandboxed frames with 256 MiB of Blob URLs each
//! hold 8 GiB with their heaps almost empty. The top level's runtime has a count of its
//! own, so that frames cannot take its budget, as with the heap; the frames have one
//! count together, and so have the workers.
//!
//! The counters are in [`crate::PageShared`]. Each runtime has a [`ByteShare`] of a
//! counter, and what it holds goes back when the runtime goes.
//!
//! The runtimes of workers run on threads of their own, so the counters are atomic, and a
//! budget is taken in one step ([`take`]): a test and then an addition would let all
//! threads pass the test together. The counters order nothing else in memory, so `Relaxed`
//! is enough. Nothing here takes a lock, so a budget can go back under any lock.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// A number of bytes that several runtimes count in.
pub(crate) type ByteCount = Arc<AtomicU64>;

/// The bytes that a group of runtimes (those of the frames, those of the workers) holds
/// together, per budget.
#[derive(Clone, Debug, Default)]
pub(crate) struct PageBudgets {
    /// [`crate::file_api::MAX_BLOB_URL_BYTES`].
    pub(crate) blob_urls: ByteCount,
    /// [`crate::file_api::MAX_HELD_BYTES`].
    pub(crate) held_blobs: ByteCount,
    /// `MAX_BYTES` in `message_port/hub.rs`.
    pub(crate) messages: ByteCount,
    /// [`crate::mutation_registry::MAX_RECORD_BYTES`].
    pub(crate) mutation_records: ByteCount,
    /// [`crate::timers::MAX_TIMER_UNITS`], of workers.
    pub(crate) timer_units: ByteCount,
    /// [`crate::timers::MAX_CODE_BYTES`], of workers.
    pub(crate) timer_code: ByteCount,
    /// The memories and tables of WebAssembly.
    pub(crate) wasm: WasmBudget,
}

/// The bytes that the memories, tables and instances of WebAssembly of a runtime, or of a
/// group of runtimes, can use (ADR 0170 section 7).
const MAX_WASM_BYTES: usize = 2 << 30;

/// A budget of [`MAX_WASM_BYTES`]; a clone is the same budget.
#[derive(Clone, Debug)]
pub(crate) struct WasmBudget(pub(crate) swb_wasm::Budget);

impl Default for WasmBudget {
    fn default() -> WasmBudget {
        WasmBudget(swb_wasm::Budget::new(MAX_WASM_BYTES))
    }
}

/// Takes `n` from a budget of `limit` whose use `count` is, if it fits.
pub(crate) fn take(count: &AtomicU64, n: u64, limit: u64) -> bool {
    count
        .try_update(Relaxed, Relaxed, |used| {
            used.checked_add(n).filter(|&sum| sum <= limit)
        })
        .is_ok()
}

/// One runtime's part of a byte budget of its page. The count of the page is never below
/// the sum of its shares.
#[derive(Debug, Default)]
pub(crate) struct ByteShare {
    page: ByteCount,
    mine: u64,
}

impl ByteShare {
    /// An empty share of the budget `page`.
    pub(crate) fn new(page: &ByteCount) -> ByteShare {
        ByteShare {
            page: Arc::clone(page),
            mine: 0,
        }
    }

    /// Takes `bytes` if the count that the share is in stays within `limit`.
    pub(crate) fn try_add(&mut self, bytes: u64, limit: u64) -> bool {
        let taken = take(&self.page, bytes, limit);
        if taken {
            self.mine += bytes;
        }
        taken
    }

    /// Gives `bytes` back (at most what the runtime holds).
    pub(crate) fn remove(&mut self, bytes: u64) {
        let bytes = bytes.min(self.mine);
        self.mine -= bytes;
        self.page.fetch_sub(bytes, Relaxed);
    }

    /// Gives everything back.
    pub(crate) fn clear(&mut self) {
        self.remove(self.mine);
    }

    /// The bytes that this runtime holds.
    #[cfg(test)]
    pub(crate) fn mine(&self) -> u64 {
        self.mine
    }
}

impl Drop for ByteShare {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;
    use std::thread;

    #[test]
    fn two_runtimes_share_a_budget_and_a_dropped_one_gives_back() {
        let page = ByteCount::default();
        let mut one = ByteShare::new(&page);
        let mut two = ByteShare::new(&page);
        assert!(one.try_add(60, 100));
        assert!(!two.try_add(41, 100));
        assert!(two.try_add(40, 100));
        assert_eq!((one.mine(), two.mine(), page.load(Relaxed)), (60, 40, 100));
        drop(one);
        assert_eq!(page.load(Relaxed), 40);
        assert!(two.try_add(60, 100));
        two.remove(1000);
        assert_eq!((two.mine(), page.load(Relaxed)), (0, 0));
        assert!(!two.try_add(u64::MAX, u64::MAX - 1));
        assert_eq!(page.load(Relaxed), 0);
    }

    /// 64 threads, each with a share of its own, take from one budget at the same time:
    /// the count never passes the limit (a test and then an addition fails this), all of
    /// it is given out, and it returns to 0.
    #[test]
    fn a_budget_that_64_threads_fill_stays_within_its_limit() {
        const THREADS: u64 = 64;
        const LIMIT: u64 = 1000;
        for _ in 0..20 {
            let page = ByteCount::default();
            let start = Barrier::new(THREADS as usize);
            let full = Barrier::new(THREADS as usize);
            thread::scope(|scope| {
                for _ in 0..THREADS {
                    scope.spawn(|| {
                        let mut share = ByteShare::new(&page);
                        start.wait();
                        while share.try_add(3, LIMIT) {
                            assert!(page.load(Relaxed) <= LIMIT);
                        }
                        full.wait();
                        // Every thread saw the budget full and none gave back.
                        assert_eq!(page.load(Relaxed), LIMIT - LIMIT % 3);
                        full.wait();
                        share.remove(3);
                        while share.try_add(1, LIMIT) {
                            assert!(page.load(Relaxed) <= LIMIT);
                        }
                    });
                }
            });
            assert_eq!(page.load(Relaxed), 0);
        }
    }
}
