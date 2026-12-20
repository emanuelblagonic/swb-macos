//! The queue with sizes of the stream controllers (Streams §8.1,
//! <https://streams.spec.whatwg.org/#queue-with-sizes>): `[[queue]]` and
//! `[[queueTotalSize]]` of a readable and of a writable default controller.
//!
//! The memory of the queue counts against the heap before it grows
//! ([`SizedQueue::reserve_one`]) and goes back when the queue shrinks
//! ([`SizedQueue::shrink`]).

use std::collections::VecDeque;

use swb_js::{Runtime, VmResult};

/// The entries of a queue with their sizes, and the total of the sizes.
pub(crate) struct SizedQueue<T> {
    /// `[[queue]]`: the entries with their sizes.
    entries: VecDeque<(T, f64)>,
    /// `[[queueTotalSize]]`.
    total: f64,
}

impl<T> SizedQueue<T> {
    /// An empty queue.
    pub(crate) fn new() -> SizedQueue<T> {
        SizedQueue {
            entries: VecDeque::new(),
            total: 0.0,
        }
    }

    /// `[[queueTotalSize]]`.
    pub(crate) fn total(&self) -> f64 {
        self.total
    }

    /// Whether the queue has no entry.
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The first entry.
    pub(crate) fn front(&self) -> Option<&T> {
        self.entries.front().map(|(entry, _)| entry)
    }

    /// The entries, first to last.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &T> {
        self.entries.iter().map(|(entry, _)| entry)
    }

    /// The bytes of the allocation of the entries.
    pub(crate) fn heap_size(&self) -> usize {
        self.entries.capacity() * size_of::<(T, f64)>()
    }

    /// `ResetQueue`: no entry, and the memory is free.
    pub(crate) fn reset(&mut self) {
        self.entries = VecDeque::new();
        self.total = 0.0;
    }

    /// The push of `EnqueueValueWithSize`, after [`SizedQueue::reserve_one`].
    pub(crate) fn push(&mut self, entry: T, size: f64) {
        self.entries.push_back((entry, size));
        self.total += size;
    }

    /// `DequeueValue`: takes the first entry. The caller calls
    /// [`SizedQueue::shrink`] when it is done with the queue.
    pub(crate) fn pop(&mut self) -> Option<T> {
        let (entry, size) = self.entries.pop_front()?;
        self.total = (self.total - size).max(0.0);
        Some(entry)
    }

    /// Gives back the memory of a queue that shrank to a quarter of its
    /// capacity.
    pub(crate) fn shrink(&mut self) {
        super::shrink(&mut self.entries);
    }

    /// Makes room for one more entry (see [`super::reserve_one`]); `queue`
    /// finds this queue again after a collection.
    pub(crate) fn reserve_one(
        rt: &mut Runtime,
        queue: impl Fn(&mut Runtime) -> VmResult<&mut SizedQueue<T>>,
    ) -> VmResult<()> {
        super::reserve_one(rt, |rt| Ok(&mut queue(rt)?.entries))
    }
}
