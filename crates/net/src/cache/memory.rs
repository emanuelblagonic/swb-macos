//! The part of the HTTP cache that is in memory: responses by key, the least
//! recently used ones go first.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use super::Stored;

struct Slot {
    stored: Arc<Stored>,
    cost: usize,
    /// Its place in [`Memory::order`].
    used: u64,
}

/// See the module comment.
pub(super) struct Memory {
    limit: usize,
    total: usize,
    slots: HashMap<Arc<str>, Slot>,
    /// The keys by the time of their last use.
    order: BTreeMap<u64, Arc<str>>,
    clock: u64,
    /// See [`Memory::changes`].
    changes: u64,
    /// The number of times that the user cleared the cache.
    pub(super) clears: u64,
}

impl Memory {
    pub(super) fn new(limit: usize) -> Memory {
        Memory {
            limit,
            total: 0,
            slots: HashMap::new(),
            order: BTreeMap::new(),
            clock: 0,
            changes: 0,
            clears: 0,
        }
    }

    pub(super) fn get(&mut self, key: &str) -> Option<Arc<Stored>> {
        let slot = self.slots.get_mut(key)?;
        self.clock += 1;
        if let Some(key) = self.order.remove(&slot.used) {
            self.order.insert(self.clock, key);
        }
        slot.used = self.clock;
        Some(Arc::clone(&slot.stored))
    }

    pub(super) fn insert(&mut self, key: String, stored: Arc<Stored>, cost: usize) {
        self.remove(&key);
        if cost > self.limit {
            return;
        }
        self.clock += 1;
        let key: Arc<str> = key.into();
        self.order.insert(self.clock, Arc::clone(&key));
        let used = self.clock;
        self.slots.insert(key, Slot { stored, cost, used });
        self.total += cost;
        while self.total > self.limit
            && let Some((_, oldest)) = self.order.pop_first()
        {
            if let Some(slot) = self.slots.remove(&oldest) {
                self.total -= slot.cost;
            }
        }
    }

    pub(super) fn remove(&mut self, key: &str) {
        if let Some(slot) = self.slots.remove(key) {
            self.order.remove(&slot.used);
            self.total -= slot.cost;
        }
    }

    pub(super) fn clear(&mut self) {
        *self = Memory {
            changes: self.changes + 1,
            clears: self.clears + 1,
            ..Memory::new(self.limit)
        };
    }

    /// The number of changes of the cache so far (not what a lookup brings from
    /// the disk): a lookup that read the disk meanwhile compares it.
    pub(super) fn changes(&self) -> u64 {
        self.changes
    }

    pub(super) fn note_change(&mut self) {
        self.changes += 1;
    }

    /// The number of responses and their cost.
    pub(super) fn size(&self) -> (usize, usize) {
        (self.slots.len(), self.total)
    }
}
