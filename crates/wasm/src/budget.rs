//! The memory that the instances of a page may use.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A limit of bytes that several stores share (those of the window and the
/// workers of a page).
#[derive(Clone, Debug)]
pub struct Budget(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    used: AtomicUsize,
    limit: usize,
}

impl Budget {
    /// A budget of `limit` bytes.
    pub fn new(limit: usize) -> Budget {
        Budget(Arc::new(Inner {
            used: AtomicUsize::new(0),
            limit,
        }))
    }

    /// The bytes in use.
    pub fn used(&self) -> usize {
        self.0.used.load(Ordering::Relaxed)
    }

    /// Takes `bytes` out of the budget; false when they are not left.
    fn take(&self, bytes: usize) -> bool {
        self.0
            .used
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(bytes).filter(|&sum| sum <= self.0.limit)
            })
            .is_ok()
    }

    /// A part of no bytes, which can grow.
    pub(crate) fn empty(&self) -> Reservation {
        Reservation {
            budget: self.clone(),
            bytes: Cell::new(0),
        }
    }

    /// A part of the budget, or `None` when it is not left.
    pub fn reserve(&self, bytes: usize) -> Option<Reservation> {
        self.take(bytes).then(|| Reservation {
            budget: self.clone(),
            bytes: Cell::new(bytes),
        })
    }
}

/// A part of a [`Budget`], which goes back when this is dropped.
#[derive(Debug)]
pub struct Reservation {
    budget: Budget,
    bytes: Cell<usize>,
}

impl Reservation {
    /// Grows to `bytes`; false when they are not left.
    pub(crate) fn grow(&self, bytes: usize) -> bool {
        let more = bytes.saturating_sub(self.bytes.get());
        if !self.budget.take(more) {
            return false;
        }
        self.bytes.set(self.bytes.get() + more);
        true
    }

    /// Gives back what is more than `bytes`.
    pub(crate) fn shrink(&self, bytes: usize) {
        let less = self.bytes.get().saturating_sub(bytes);
        self.budget.0.used.fetch_sub(less, Ordering::Relaxed);
        self.bytes.set(self.bytes.get() - less);
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.budget
            .0
            .used
            .fetch_sub(self.bytes.get(), Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_budget_ends() {
        let budget = Budget::new(100);
        let part = budget.reserve(60).expect("60 of 100");
        assert!(budget.reserve(50).is_none());
        assert!(part.grow(100) && !part.grow(101));
        part.shrink(70);
        part.shrink(90);
        assert_eq!(budget.used(), 70);
        drop(part);
        assert_eq!(budget.used(), 0);
        assert!(budget.reserve(usize::MAX).is_none());
    }
}
