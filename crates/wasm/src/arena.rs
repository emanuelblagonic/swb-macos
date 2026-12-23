//! The lists of the things of a [`Store`](crate::Store), with marks for the
//! collector of the host (ADR 0070 section 5).

use std::cell::Cell;

/// A list of things with stable numbers. A freed number is used again.
#[derive(Debug)]
pub(crate) struct Arena<T> {
    items: Vec<Option<T>>,
    /// The epoch in which each thing was reached or made.
    marks: Vec<Cell<u32>>,
    free: Vec<u32>,
}

impl<T> Default for Arena<T> {
    fn default() -> Self {
        Arena {
            items: Vec::new(),
            marks: Vec::new(),
            free: Vec::new(),
        }
    }
}

impl<T> Arena<T> {
    pub(crate) fn insert(&mut self, item: T, epoch: u32) -> u32 {
        if let Some(index) = self.free.pop()
            && let Some(slot) = self.items.get_mut(index as usize)
            && let Some(mark) = self.marks.get(index as usize)
        {
            *slot = Some(item);
            mark.set(epoch);
            return index;
        }
        self.items.push(Some(item));
        self.marks.push(Cell::new(epoch));
        self.items.len() as u32 - 1
    }

    #[inline]
    pub(crate) fn get(&self, index: u32) -> Option<&T> {
        self.items.get(index as usize)?.as_ref()
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, index: u32) -> Option<&mut T> {
        self.items.get_mut(index as usize)?.as_mut()
    }

    /// Two different things.
    pub(crate) fn get_two(&mut self, a: u32, b: u32) -> Option<[&mut T; 2]> {
        let [a, b] = self.items.get_disjoint_mut([a as usize, b as usize]).ok()?;
        Some([a.as_mut()?, b.as_mut()?])
    }

    /// All things.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.iter().flatten()
    }

    /// Marks a thing; whether it exists and was not marked in this epoch.
    pub(crate) fn mark(&self, index: u32, epoch: u32) -> bool {
        self.get(index).is_some()
            && self
                .marks
                .get(index as usize)
                .is_some_and(|mark| mark.replace(epoch) != epoch)
    }

    /// Frees the things that are not marked in `epoch`, and calls `freed` for
    /// each.
    pub(crate) fn sweep(&mut self, epoch: u32, mut freed: impl FnMut(u32)) {
        for (index, (item, mark)) in self.items.iter_mut().zip(&self.marks).enumerate() {
            if item.is_some() && mark.get() != epoch {
                *item = None;
                self.free.push(index as u32);
                freed(index as u32);
            }
        }
    }

    /// The number of things.
    pub(crate) fn len(&self) -> usize {
        self.items.len() - self.free.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_keep_things() {
        let mut arena = Arena::default();
        let (a, b) = (arena.insert("a", 1), arena.insert("b", 1));
        assert!(arena.mark(a, 2) && !arena.mark(a, 2));
        let mut freed = Vec::new();
        arena.sweep(2, |index| freed.push(index));
        assert_eq!(
            (freed, arena.get(a), arena.get(b)),
            (vec![b], Some(&"a"), None)
        );
        assert_eq!((arena.insert("c", 2), arena.len()), (b, 2));
        assert!(!arena.mark(9, 3));
    }
}
