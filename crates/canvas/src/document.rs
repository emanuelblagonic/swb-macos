//! What the canvases of one document share (ADR 0051 sections 6 and 7): the
//! budget of their bitmaps' memory, the budget of their work in one task, and
//! the flag that a bitmap changed since the last frame.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak as SyncWeak};

use tiny_skia::Pixmap;

/// The memory of the bitmaps of all canvases of a document: 512 MiB (the
/// racing game of M18 holds about 954 canvases, most of them sprites).
pub const DOCUMENT_BYTES: u64 = 512 << 20;

/// A cap on canvas memory that several documents' states (on several threads)
/// share: the dedicated workers of one page (ADR 0071 section 8). Clones share it.
#[derive(Clone, Debug)]
pub struct SharedCanvasBytes(Arc<SharedInner>);

#[derive(Debug)]
struct SharedInner {
    used: AtomicU64,
    limit: u64,
}

impl SharedCanvasBytes {
    /// A cap of `limit` bytes.
    pub fn new(limit: u64) -> SharedCanvasBytes {
        SharedCanvasBytes(Arc::new(SharedInner {
            used: AtomicU64::new(0),
            limit,
        }))
    }

    /// The bytes that all states hold now.
    pub fn used(&self) -> u64 {
        self.0.used.load(Ordering::Relaxed)
    }

    fn reserve(&self, bytes: u64) -> bool {
        self.0
            .used
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(bytes)
                    .filter(|total| *total <= self.0.limit)
            })
            .is_ok()
    }

    fn release(&self, bytes: u64) {
        let _ = self
            .0
            .used
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                Some(used.saturating_sub(bytes))
            });
    }
}

/// The work that the draws of a document may do in one task, in pixels
/// touched: 2^28 (the racing game does about 2.4 million per frame and 3.4
/// million in its load task; a loop that exceeds the budget runs for about
/// three seconds at most). Past it the draws of the task do nothing.
pub const TASK_PIXELS: u64 = 1 << 28;

/// Bytes of a document's canvas budget that an object holds.
#[derive(Debug)]
pub struct ByteCharge {
    budget: DocumentCanvasState,
    bytes: u64,
}

impl Drop for ByteCharge {
    fn drop(&mut self) {
        self.budget.release_bytes(self.bytes);
    }
}

/// The state that the canvases of a document share. Clones share it.
#[derive(Clone, Debug)]
pub struct DocumentCanvasState(Rc<Inner>);

#[derive(Debug)]
struct Inner {
    used: Cell<u64>,
    /// The bytes taken since the last collection of the host
    /// ([`DocumentCanvasState::collected`]).
    taken: Cell<u64>,
    limit: u64,
    /// The cap that other states share with this one, if any.
    shared_cap: Option<SharedCanvasBytes>,
    changed: Cell<bool>,
    /// The pixels touched since the last [`DocumentCanvasState::begin_task`].
    work: Cell<u64>,
    work_limit: u64,
    warned: Cell<bool>,
    /// True once a `drawImage` that the budget degraded was logged.
    degraded_warned: Cell<bool>,
    /// True once a path fill or clip that the budget skipped was logged.
    skipped_warned: Cell<bool>,
    /// True once a `setLineDash` list that was ignored was logged.
    dash_warned: Cell<bool>,
    /// The charges of [`DocumentCanvasState::charge_shared`], by the address
    /// of the pixels.
    shared: RefCell<HashMap<usize, SharedCharge>>,
    /// The size at which the dead entries of `shared` are dropped next.
    shared_limit: Cell<usize>,
}

/// Some pixels and their one charge.
type SharedCharge = (SyncWeak<Pixmap>, Weak<ByteCharge>);

impl Default for DocumentCanvasState {
    fn default() -> DocumentCanvasState {
        DocumentCanvasState::new(DOCUMENT_BYTES)
    }
}

impl DocumentCanvasState {
    /// A memory budget of `limit` bytes and the work budget [`TASK_PIXELS`].
    pub fn new(limit: u64) -> DocumentCanvasState {
        DocumentCanvasState::with_limits(limit, TASK_PIXELS)
    }

    /// A memory budget of `limit` bytes and a work budget of `work_limit`
    /// pixels per task.
    pub fn with_limits(limit: u64, work_limit: u64) -> DocumentCanvasState {
        DocumentCanvasState::with_cap(limit, work_limit, None)
    }

    /// A state of a dedicated worker: the memory budget [`DOCUMENT_BYTES`] and the work
    /// budget [`TASK_PIXELS`], and bytes that also count against `cap`, which all workers
    /// of a page share.
    pub fn for_worker(cap: &SharedCanvasBytes) -> DocumentCanvasState {
        DocumentCanvasState::with_cap(DOCUMENT_BYTES, TASK_PIXELS, Some(cap.clone()))
    }

    fn with_cap(
        limit: u64,
        work_limit: u64,
        shared_cap: Option<SharedCanvasBytes>,
    ) -> DocumentCanvasState {
        DocumentCanvasState(Rc::new(Inner {
            used: Cell::new(0),
            taken: Cell::new(0),
            limit,
            shared_cap,
            changed: Cell::new(false),
            work: Cell::new(0),
            work_limit,
            warned: Cell::new(false),
            degraded_warned: Cell::new(false),
            skipped_warned: Cell::new(false),
            dash_warned: Cell::new(false),
            shared: RefCell::default(),
            shared_limit: Cell::new(16),
        }))
    }

    /// Logs a warning the first time for the document that a dash list of
    /// `entries` entries was ignored (later ones are logged at debug level).
    pub(crate) fn note_dash_ignored(&self, entries: usize) {
        if self.0.dash_warned.replace(true) {
            log::debug!("a canvas dash list of {entries} entries is ignored");
        } else {
            log::warn!(
                "a canvas dash list of {entries} entries is ignored: it is too long or the \
                 canvases of the document hold too much memory"
            );
        }
    }

    /// Takes `bytes` from the budget for an object that holds pixels outside
    /// a canvas (a pattern); `None` if they do not fit. The bytes come back
    /// when the charge is dropped.
    pub fn charge(&self, bytes: u64) -> Option<ByteCharge> {
        self.reserve_bytes(bytes).then(|| ByteCharge {
            budget: self.clone(),
            bytes,
        })
    }

    /// The one charge of `pixels` for all objects that hold them unchanged
    /// (the patterns of one image): the first call takes the bytes, the last
    /// charge dropped gives them back. `None` if they do not fit.
    pub fn charge_shared(&self, pixels: &Arc<Pixmap>) -> Option<Rc<ByteCharge>> {
        let key = Arc::as_ptr(pixels) as usize;
        let mut shared = self.0.shared.borrow_mut();
        if let Some((held, charge)) = shared.get(&key)
            && held
                .upgrade()
                .is_some_and(|held| Arc::ptr_eq(&held, pixels))
            && let Some(charge) = charge.upgrade()
        {
            return Some(charge);
        }
        let charge = Rc::new(self.charge(pixels.data().len() as u64)?);
        if shared.len() >= self.0.shared_limit.get() {
            shared.retain(|_, (_, charge)| charge.strong_count() > 0);
            self.0.shared_limit.set((shared.len() * 2).max(16));
        }
        shared.insert(key, (Arc::downgrade(pixels), Rc::downgrade(&charge)));
        Some(charge)
    }

    /// Transparent pixels of `width` by `height` for a source that has no
    /// bitmap; `None` for a size that no bitmap has (checked before anything
    /// is allocated) or that the budget does not hold now. The caller charges
    /// what it keeps.
    pub fn blank(&self, width: u32, height: u32) -> Option<Arc<Pixmap>> {
        if !crate::size_allowed(width, height) {
            return None;
        }
        let _charge = self.charge(u64::from(width) * u64::from(height) * 4)?;
        Pixmap::new(width, height).map(Arc::new)
    }

    /// The bytes that the bitmaps hold now.
    pub fn used(&self) -> u64 {
        self.0.used.get()
    }

    /// True if a garbage collection of the host can free much of the budget:
    /// an eighth of it was taken since the last one
    /// ([`DocumentCanvasState::collected`]). So a page over its budget does
    /// not collect at each call.
    pub fn collection_pays(&self) -> bool {
        self.0.taken.get() >= self.0.limit / 8
    }

    /// True if a collection should run before the budget is full: half of it
    /// is in use, and it pays ([`DocumentCanvasState::collection_pays`]).
    pub fn collection_due(&self) -> bool {
        self.used() >= self.0.limit / 2 && self.collection_pays()
    }

    /// The host ran a garbage collection.
    pub fn collected(&self) {
        self.0.taken.set(0);
    }

    /// Takes `bytes` from the budget; false (and nothing taken) if they do
    /// not fit.
    pub(crate) fn reserve_bytes(&self, bytes: u64) -> bool {
        let used = self.0.used.get();
        match used.checked_add(bytes) {
            Some(total) if total <= self.0.limit => {
                if let Some(cap) = &self.0.shared_cap
                    && !cap.reserve(bytes)
                {
                    return false;
                }
                self.0.used.set(total);
                self.0.taken.set(self.0.taken.get().saturating_add(bytes));
                true
            }
            _ => false,
        }
    }

    /// Gives `bytes` back.
    pub(crate) fn release_bytes(&self, bytes: u64) {
        if let Some(cap) = &self.0.shared_cap {
            cap.release(bytes);
        }
        self.0.used.set(self.0.used.get().saturating_sub(bytes));
    }

    /// A new task (or frame) starts: the work budget is full again.
    pub fn begin_task(&self) {
        self.0.work.set(0);
    }

    /// True if the work of this task is used up: the draws do nothing until
    /// the next [`DocumentCanvasState::begin_task`]. Logs a warning the
    /// first time for the document.
    pub(crate) fn exhausted(&self) -> bool {
        if self.0.work.get() < self.0.work_limit {
            return false;
        }
        if !self.0.warned.replace(true) {
            log::warn!(
                "the canvases of the document did more than {} pixels of work in one task: \
                 their draws do nothing until the next task",
                self.0.work_limit
            );
        }
        true
    }

    /// Logs a warning the first time for the document that a `drawImage`
    /// took a cheaper filter (`skipped` false) or did nothing (`skipped`
    /// true) because its cost did not fit in the rest of the task's budget.
    pub(crate) fn note_degraded(&self, skipped: bool) {
        if !self.0.degraded_warned.replace(true) {
            log::warn!(
                "a drawImage of the document costs more than the {} units of work that are left \
                 in this task: it {}",
                self.work_left(),
                if skipped {
                    "does nothing"
                } else {
                    "takes a cheaper filter"
                }
            );
        }
    }

    /// Logs a warning the first time for the document that a path fill or
    /// clip (`what`) did not run because its cost did not fit.
    pub(crate) fn note_skipped(&self, what: &str) {
        if !self.0.skipped_warned.replace(true) {
            log::warn!(
                "{what} of the document costs more than the {} units of work that are left \
                 in this task: it is not made",
                self.work_left()
            );
        }
    }

    /// The work that this task can still do before the limit.
    pub(crate) fn work_left(&self) -> u64 {
        self.0.work_limit.saturating_sub(self.0.work.get())
    }

    /// Counts `pixels` of work; false (and nothing counted) if the budget is
    /// used up already. The call that crosses the limit still runs, so one
    /// draw (at most one bitmap) can go past it; `drawImage` checks its cost
    /// against [`DocumentCanvasState::work_left`] first.
    pub(crate) fn spend_work(&self, pixels: u64) -> bool {
        if self.exhausted() {
            return false;
        }
        self.0.work.set(self.0.work.get().saturating_add(pixels));
        true
    }

    /// True if a bitmap changed since [`DocumentCanvasState::take_changed`]
    /// last ran.
    pub fn changed(&self) -> bool {
        self.0.changed.get()
    }

    /// Clears the flag and returns its value.
    pub fn take_changed(&self) -> bool {
        self.0.changed.replace(false)
    }

    /// Sets the flag.
    pub(crate) fn note_change(&self) {
        self.0.changed.set(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Canvas;

    #[test]
    fn states_of_workers_share_one_cap() {
        // 1000 x 1000 pixels are 4 MB; the cap holds two of them.
        let cap = SharedCanvasBytes::new(9_000_000);
        let barrier = Arc::new(std::sync::Barrier::new(4));
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let (cap, barrier) = (cap.clone(), Arc::clone(&barrier));
                std::thread::spawn(move || {
                    let state = DocumentCanvasState::for_worker(&cap);
                    let canvas = Canvas::new(1000, 1000, false, &state);
                    let made = canvas.snapshot().is_some();
                    // Every thread holds its canvas until all have asked.
                    barrier.wait();
                    made
                })
            })
            .collect();
        let made = threads
            .into_iter()
            .map(|thread| thread.join().unwrap_or(false))
            .filter(|made| *made)
            .count();
        assert_eq!(made, 2);
        assert_eq!(cap.used(), 0, "the dropped canvases give their bytes back");
    }

    #[test]
    fn a_refused_reserve_takes_nothing_from_either_budget() {
        let cap = SharedCanvasBytes::new(10);
        let a = DocumentCanvasState::for_worker(&cap);
        let b = DocumentCanvasState::for_worker(&cap);
        assert!(a.reserve_bytes(6));
        assert!(!b.reserve_bytes(6));
        assert_eq!((a.used(), b.used(), cap.used()), (6, 0, 6));
        assert!(b.reserve_bytes(4));
        assert!(!a.reserve_bytes(1));
        a.release_bytes(6);
        assert!(b.reserve_bytes(6));
        assert_eq!(cap.used(), 10);
    }

    #[test]
    fn the_local_limit_holds_before_the_cap_is_touched() {
        let cap = SharedCanvasBytes::new(u64::MAX);
        let state = DocumentCanvasState::for_worker(&cap);
        assert!(!state.reserve_bytes(DOCUMENT_BYTES + 1));
        assert_eq!(cap.used(), 0);
    }
}
