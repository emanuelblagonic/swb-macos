//! The records of one object store with its indexes, and the way back when a transaction
//! aborts (<https://w3c.github.io/IndexedDB/#object-store-construct>,
//! <https://w3c.github.io/IndexedDB/#index-construct>).
//!
//! A write changes the store at once and notes in a [`StoreUndo`] what the record was
//! before the transaction, once for each key. An abort writes the noted records back; a
//! commit writes the records of the noted keys to the disk.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;
use std::sync::Arc;

use crate::key::{Key, KeyRange};
use crate::schema::{IndexId, StoreInfo};
use crate::value::{StoredValue, ValueOps};
use crate::{CursorRecord, Direction, Error, FullRecord};

/// The last number that a key generator gives (2^53).
const LAST_GENERATED: u64 = 1 << 53;

/// What a record costs beside its bytes, for the budget.
const RECORD_COST: usize = 160;

/// The records of an index: its key and the key of the record in the store.
type Entries = BTreeSet<(Key, Key)>;
type EntryBounds = (Bound<(Key, Key)>, Bound<(Key, Key)>);

/// A record.
#[derive(Clone, Debug)]
pub(crate) struct Record {
    pub(crate) value: Arc<StoredValue>,
    /// The keys that it has in the indexes, so that its removal need not read the value.
    index_keys: Vec<(IndexId, Vec<Key>)>,
}

impl Record {
    fn size(&self, key: &Key) -> usize {
        let index: usize = (self.index_keys.iter())
            .map(|(_, keys)| 32 + keys.iter().map(|k| 96 + k.bytes().len()).sum::<usize>())
            .sum();
        RECORD_COST + key.bytes().len() + self.value.size() + index
    }
}

/// The records of a store.
#[derive(Debug)]
pub(crate) struct StoreData {
    records: BTreeMap<Key, Record>,
    indexes: BTreeMap<IndexId, Entries>,
    /// The number that the key generator gives next.
    generator: u64,
    /// The bytes of the records, for the budget.
    pub(crate) size: usize,
}

impl Default for StoreData {
    fn default() -> StoreData {
        StoreData {
            records: BTreeMap::new(),
            indexes: BTreeMap::new(),
            generator: 1,
            size: 0,
        }
    }
}

/// What a transaction changed in a store: the records before it.
#[derive(Debug, Default)]
pub(crate) struct StoreUndo {
    pub(crate) records: BTreeMap<Key, Option<Record>>,
    pub(crate) generator: Option<u64>,
    /// The bytes that `records` holds.
    pub(crate) size: usize,
}

impl StoreUndo {
    /// Whether the transaction wrote nothing.
    pub(crate) fn is_empty(&self) -> bool {
        self.records.is_empty() && self.generator.is_none()
    }

    fn note(&mut self, key: Key, before: Option<Record>) {
        if let Entry::Vacant(entry) = self.records.entry(key) {
            let key = entry.key();
            self.size +=
                (before.as_ref()).map_or(RECORD_COST + key.size(), |record| record.size(key));
            entry.insert(before);
        }
    }
}

/// The value and the key of a `put()` or an `add()`.
pub(crate) struct Put {
    pub(crate) key: Option<Key>,
    pub(crate) value: Arc<StoredValue>,
    pub(crate) overwrite: bool,
}

/// Where a cursor is and where it goes ("iterate a cursor").
#[derive(Clone, Debug, Default)]
pub(crate) struct Step {
    pub(crate) position: Option<(Key, Key)>,
    pub(crate) target: Option<(Key, Option<Key>)>,
}

/// Whether a range of a map can have members (the maps panic otherwise).
fn possible<T: Ord>(lower: &Bound<T>, upper: &Bound<T>) -> bool {
    match (lower, upper) {
        (Bound::Unbounded, _) | (_, Bound::Unbounded) => true,
        (Bound::Included(a), Bound::Included(b)) => a <= b,
        (Bound::Included(a) | Bound::Excluded(a), Bound::Included(b) | Bound::Excluded(b)) => a < b,
    }
}

fn key_bounds(range: &KeyRange) -> (Bound<Key>, Bound<Key>) {
    let bound = |bound: &Option<(Key, bool)>| match bound {
        None => Bound::Unbounded,
        Some((key, true)) => Bound::Excluded(key.clone()),
        Some((key, false)) => Bound::Included(key.clone()),
    };
    (bound(&range.lower), bound(&range.upper))
}

fn entry_bounds(range: &KeyRange) -> EntryBounds {
    let lower = match &range.lower {
        None => Bound::Unbounded,
        Some((key, true)) => Bound::Excluded((key.clone(), Key::max())),
        Some((key, false)) => Bound::Included((key.clone(), Key::min())),
    };
    let upper = match &range.upper {
        None => Bound::Unbounded,
        Some((key, true)) => Bound::Excluded((key.clone(), Key::min())),
        Some((key, false)) => Bound::Included((key.clone(), Key::max())),
    };
    (lower, upper)
}

/// The nearer of two lower bounds (`Greater`) or upper bounds (`Less`).
fn tighter<T: Ord>(a: Bound<T>, b: Bound<T>, take_larger: bool) -> Bound<T> {
    let a_wins = match (&a, &b) {
        (_, Bound::Unbounded) => true,
        (Bound::Unbounded, _) => false,
        (Bound::Included(x) | Bound::Excluded(x), Bound::Included(y) | Bound::Excluded(y)) => {
            match x.cmp(y) {
                std::cmp::Ordering::Equal => matches!(a, Bound::Excluded(_)),
                order => (order == std::cmp::Ordering::Greater) == take_larger,
            }
        }
    };
    if a_wins { a } else { b }
}

impl StoreData {
    fn size_change(&mut self, removed: usize, added: usize) {
        self.size = (self.size + added).saturating_sub(removed);
    }

    /// Takes a record out of the store and the indexes.
    fn take(&mut self, key: &Key) -> Option<Record> {
        let record = self.records.remove(key)?;
        self.size_change(record.size(key), 0);
        for (index, keys) in &record.index_keys {
            if let Some(entries) = self.indexes.get_mut(index) {
                for index_key in keys {
                    entries.remove(&(index_key.clone(), key.clone()));
                }
            }
        }
        Some(record)
    }

    /// Puts a record in the place of the one with its key, which it returns.
    fn set(&mut self, key: Key, record: Record) -> Option<Record> {
        let before = self.take(&key);
        for (index, keys) in &record.index_keys {
            if let Some(entries) = self.indexes.get_mut(index) {
                for index_key in keys {
                    entries.insert((index_key.clone(), key.clone()));
                }
            }
        }
        self.size_change(0, record.size(&key));
        self.records.insert(key, record);
        before
    }

    /// Puts a record of a file into the store, whose indexes come later.
    pub(crate) fn load(&mut self, key: Key, value: StoredValue) {
        let value = Arc::new(value);
        self.set(
            key,
            Record {
                value,
                index_keys: Vec::new(),
            },
        );
    }

    /// Removes a record while a file is read.
    pub(crate) fn unload(&mut self, key: &Key) {
        self.take(key);
    }

    pub(crate) fn set_generator(&mut self, next: u64) {
        self.generator = next.clamp(1, LAST_GENERATED + 1);
    }

    pub(crate) fn generator(&self) -> u64 {
        self.generator
    }

    pub(crate) fn records(&self) -> impl Iterator<Item = (&Key, &Record)> {
        self.records.iter()
    }

    pub(crate) fn record(&self, key: &Key) -> Option<&Record> {
        self.records.get(key)
    }

    /// "Store a record into an object store". `budget` is what the storage key may still
    /// add.
    pub(crate) fn put(
        &mut self,
        info: &StoreInfo,
        ops: &dyn ValueOps,
        undo: &mut StoreUndo,
        put: Put,
        budget: usize,
    ) -> Result<Key, Error> {
        let Put {
            key,
            mut value,
            overwrite,
        } = put;
        let key = if let Some(key) = key {
            if info.auto_increment {
                self.advance_generator(&key, undo);
            }
            key
        } else {
            let number = self.generate(undo)?;
            if let Some(path) = &info.key_path {
                let with_key = ops.with_key(&value, path, number);
                value = Arc::new(with_key.ok_or_else(|| {
                    Error::Data("A generated key could not be inserted into the value.".into())
                })?);
            }
            Key::number(number).ok_or(Error::Unknown)?
        };
        let before = self.records.get(&key);
        if !overwrite && before.is_some() {
            return Err(Error::Constraint(
                "Key already exists in the object store.".into(),
            ));
        }
        let index_keys = index_keys_of(info, ops, &value);
        for ((id, keys), (name, index)) in index_keys.iter().zip(&info.indexes) {
            if index.unique
                && let Some(entries) = self.indexes.get(id)
                && keys.iter().any(|k| has_other(entries, k, &key))
            {
                return Err(not_unique(name));
            }
        }
        let record = Record { value, index_keys };
        let size = record.size(&key);
        let freed = before.map_or(0, |before| before.size(&key));
        if size > freed && size - freed > budget {
            return Err(Error::Quota);
        }
        let before = self.set(key.clone(), record);
        undo.note(key.clone(), before);
        Ok(key)
    }

    /// "Generate a key".
    fn generate(&mut self, undo: &mut StoreUndo) -> Result<f64, Error> {
        if self.generator > LAST_GENERATED {
            return Err(Error::Constraint(
                "Maximum key generator value reached.".into(),
            ));
        }
        undo.generator.get_or_insert(self.generator);
        self.generator += 1;
        Ok((self.generator - 1) as f64)
    }

    /// "Possibly update the key generator".
    fn advance_generator(&mut self, key: &Key, undo: &mut StoreUndo) {
        let Some(number) = key.as_number() else {
            return;
        };
        let number = number.min(LAST_GENERATED as f64).floor();
        if number >= self.generator as f64 {
            undo.generator.get_or_insert(self.generator);
            self.generator = number as u64 + 1;
        }
    }

    /// "Delete records from an object store".
    pub(crate) fn delete(&mut self, range: &KeyRange, undo: &mut StoreUndo) {
        let keys: Vec<Key> = self.keys_in(range).cloned().collect();
        for key in keys {
            let before = self.take(&key);
            undo.note(key, before);
        }
    }

    /// "Clear an object store".
    pub(crate) fn clear(&mut self, undo: &mut StoreUndo) {
        self.size = 0;
        self.indexes.values_mut().for_each(BTreeSet::clear);
        for (key, record) in std::mem::take(&mut self.records) {
            undo.note(key, Some(record));
        }
    }

    fn keys_in(&self, range: &KeyRange) -> impl DoubleEndedIterator<Item = &Key> {
        let bounds = key_bounds(range);
        possible(&bounds.0, &bounds.1)
            .then(|| self.records.range(bounds))
            .into_iter()
            .flatten()
            .map(|(key, _)| key)
    }

    /// The number of records in a range of the store or of an index.
    pub(crate) fn count(&self, index: Option<IndexId>, range: &KeyRange) -> u64 {
        let whole = range.lower.is_none() && range.upper.is_none();
        match index {
            None if whole => self.records.len() as u64,
            None => self.keys_in(range).count() as u64,
            Some(index) => {
                let Some(entries) = self.indexes.get(&index) else {
                    return 0;
                };
                let bounds = entry_bounds(range);
                if whole {
                    entries.len() as u64
                } else if possible(&bounds.0, &bounds.1) {
                    entries.range(bounds).count() as u64
                } else {
                    0
                }
            }
        }
    }

    /// The first record at `step` in `direction` in a range of the store or of an index:
    /// its key and the key in the store.
    fn next(
        &self,
        index: Option<IndexId>,
        range: &KeyRange,
        direction: Direction,
        step: &Step,
    ) -> Option<(Key, Key)> {
        let Some(index) = index else {
            let (mut lower, mut upper) = key_bounds(range);
            let (past, target) = (
                step.position.as_ref().map(|(key, _)| key.clone()),
                step.target.as_ref().map(|(key, _)| key.clone()),
            );
            let bounds = [
                past.map_or(Bound::Unbounded, Bound::Excluded),
                target.map_or(Bound::Unbounded, Bound::Included),
            ];
            for bound in bounds {
                if direction.is_forward() {
                    lower = tighter(lower, bound, true);
                } else {
                    upper = tighter(upper, bound, false);
                }
            }
            if !possible(&lower, &upper) {
                return None;
            }
            let mut found = self.records.range((lower, upper));
            let (key, _) = if direction.is_forward() {
                found.next()?
            } else {
                found.next_back()?
            };
            return Some((key.clone(), key.clone()));
        };
        let entries = self.indexes.get(&index)?;
        let (mut lower, mut upper) = entry_bounds(range);
        let forward = direction.is_forward();
        let end = if forward { Key::max } else { Key::min };
        let start = if forward { Key::min } else { Key::max };
        let past = step.position.clone().map(|(key, primary)| {
            let primary = if direction.is_unique() {
                end()
            } else {
                primary
            };
            Bound::Excluded((key, primary))
        });
        let target = step.target.clone().map(|(key, primary)| {
            let primary = primary.unwrap_or_else(start);
            Bound::Included((key, primary))
        });
        for bound in [past, target].into_iter().flatten() {
            if forward {
                lower = tighter(lower, bound, true);
            } else {
                upper = tighter(upper, bound, false);
            }
        }
        if !possible(&lower, &upper) {
            return None;
        }
        let mut found = entries.range((lower, upper));
        if forward {
            return found.next().cloned();
        }
        let last = found.next_back()?;
        if direction == Direction::PrevUnique {
            // The first of the records with this key.
            let first = (last.0.clone(), Key::min());
            return entries.range(first..).next().cloned();
        }
        Some(last.clone())
    }

    /// The value of the record `key`.
    fn value(&self, key: &Key) -> Arc<StoredValue> {
        self.records
            .get(key)
            .map(|record| record.value.clone())
            .unwrap_or_default()
    }

    /// The first record of a range of the store or of an index, with its value.
    pub(crate) fn get(&self, index: Option<IndexId>, range: &KeyRange) -> Option<FullRecord> {
        let (key, primary) = self.next(index, range, Direction::Next, &Step::default())?;
        let value = self.value(&primary);
        Some((key, primary, value))
    }

    /// The first `count` records of a range in a direction.
    pub(crate) fn get_all(
        &self,
        index: Option<IndexId>,
        range: &KeyRange,
        direction: Direction,
        count: usize,
    ) -> Vec<FullRecord> {
        fn collect(
            found: impl DoubleEndedIterator<Item = FullRecord>,
            forward: bool,
            count: usize,
        ) -> Vec<FullRecord> {
            if forward {
                found.take(count).collect()
            } else {
                found.rev().take(count).collect()
            }
        }
        let forward = direction.is_forward();
        let Some(id) = index else {
            let found = self.keys_in(range);
            return collect(
                found.map(|key| (key.clone(), key.clone(), self.value(key))),
                forward,
                count,
            );
        };
        if !direction.is_unique() {
            let bounds = entry_bounds(range);
            let Some(entries) = self.indexes.get(&id) else {
                return Vec::new();
            };
            if !possible(&bounds.0, &bounds.1) {
                return Vec::new();
            }
            let found = entries.range(bounds);
            return collect(
                found.map(|(key, primary)| (key.clone(), primary.clone(), self.value(primary))),
                forward,
                count,
            );
        }
        let mut found = Vec::new();
        let mut step = Step::default();
        while found.len() < count
            && let Some((key, primary)) = self.next(index, range, direction, &step)
        {
            step.position = Some((key.clone(), primary.clone()));
            let value = self.value(&primary);
            found.push((key, primary, value));
        }
        found
    }

    /// "Iterate a cursor": the record that is `count` steps away.
    pub(crate) fn iterate(
        &self,
        index: Option<IndexId>,
        range: &KeyRange,
        direction: Direction,
        mut step: Step,
        count: u32,
        with_value: bool,
    ) -> Option<CursorRecord> {
        let mut found = None;
        for _ in 0..count.max(1) {
            let (key, primary) = self.next(index, range, direction, &step)?;
            step.position = Some((key.clone(), primary.clone()));
            step.target = None;
            found = Some((key, primary));
        }
        let (key, primary) = found?;
        Some(CursorRecord {
            value: with_value.then(|| self.value(&primary)),
            key,
            primary,
        })
    }

    /// Fills the new index `id` of `info` from the records ("create an index"). The records
    /// of a store whose index must be unique can prevent it.
    pub(crate) fn add_index(
        &mut self,
        info: &StoreInfo,
        id: IndexId,
        ops: &dyn ValueOps,
    ) -> Result<(), Error> {
        let Some((name, index)) = info.indexes.iter().find(|(_, index)| index.id == id) else {
            return Ok(());
        };
        let mut entries = Entries::new();
        let mut added = 0;
        for (key, record) in &mut self.records {
            let paths = [(&index.key_path, index.multi_entry)];
            let keys = ops
                .index_keys(&record.value, &paths)
                .pop()
                .unwrap_or_default();
            if index.unique && keys.iter().any(|k| has_other(&entries, k, key)) {
                return Err(not_unique(name));
            }
            let before = record.size(key);
            entries.extend(keys.iter().map(|k| (k.clone(), key.clone())));
            record.index_keys.push((id, keys));
            added += record.size(key) - before;
        }
        self.size += added;
        self.indexes.insert(id, entries);
        Ok(())
    }

    /// Makes every index of `info` from the records, as they came from a file.
    pub(crate) fn add_all_indexes(&mut self, info: &StoreInfo, ops: &dyn ValueOps) {
        for (key, record) in &mut self.records {
            let before = record.size(key);
            record.index_keys = index_keys_of(info, ops, &record.value);
            for (id, keys) in &record.index_keys {
                let entries = self.indexes.entry(*id).or_default();
                entries.extend(keys.iter().map(|k| (k.clone(), key.clone())));
            }
            self.size += record.size(key) - before;
        }
        for index in info.indexes.values() {
            self.indexes.entry(index.id).or_default();
        }
    }

    /// Removes the records of an index. The records of the store keep their keys for it
    /// until the transaction ends ([`StoreData::forget_indexes`]).
    pub(crate) fn delete_index(&mut self, id: IndexId) {
        self.indexes.remove(&id);
    }

    /// Writes back what a transaction changed.
    pub(crate) fn undo(&mut self, undo: StoreUndo) {
        for (key, before) in undo.records {
            match before {
                Some(record) => {
                    self.set(key, record);
                }
                None => {
                    self.take(&key);
                }
            }
        }
        if let Some(generator) = undo.generator {
            self.generator = generator;
        }
    }

    /// Makes the indexes exactly those of `info`: the ones that a version change that
    /// aborted deleted come back from the keys in the records, others go.
    pub(crate) fn restore_indexes(&mut self, info: &StoreInfo) {
        let missing: BTreeSet<IndexId> = (info.indexes.values())
            .map(|index| index.id)
            .filter(|id| !self.indexes.contains_key(id))
            .collect();
        for &id in &missing {
            self.indexes.insert(id, Entries::new());
        }
        for (key, record) in &self.records {
            for (id, keys) in &record.index_keys {
                if missing.contains(id)
                    && let Some(entries) = self.indexes.get_mut(id)
                {
                    entries.extend(keys.iter().map(|k| (k.clone(), key.clone())));
                }
            }
        }
        self.forget_indexes(info);
    }

    /// Forgets the indexes that `info` does not have, also in the records.
    pub(crate) fn forget_indexes(&mut self, info: &StoreInfo) {
        let kept: BTreeSet<IndexId> = info.indexes.values().map(|index| index.id).collect();
        self.indexes.retain(|id, _| kept.contains(id));
        let mut size = 0;
        for (key, record) in &mut self.records {
            record.index_keys.retain(|(id, _)| kept.contains(id));
            size += record.size(key);
        }
        self.size = size;
    }
}

fn index_keys_of(
    info: &StoreInfo,
    ops: &dyn ValueOps,
    value: &StoredValue,
) -> Vec<(IndexId, Vec<Key>)> {
    if info.indexes.is_empty() {
        return Vec::new();
    }
    let paths: Vec<_> = (info.indexes.values())
        .map(|index| (&index.key_path, index.multi_entry))
        .collect();
    let keys = ops.index_keys(value, &paths);
    (info.indexes.values())
        .map(|index| index.id)
        .zip(keys)
        .collect()
}

/// Whether an index has `key` for another record than `primary`.
fn has_other(entries: &Entries, key: &Key, primary: &Key) -> bool {
    let range = (key.clone(), Key::min())..=(key.clone(), Key::max());
    entries.range(range).any(|(_, other)| other != primary)
}

/// The error of a key that a unique index already has, as Chrome 159 words it (measured).
fn not_unique(index: &[u16]) -> Error {
    Error::Constraint(format!(
        "Unable to add key to index '{}': at least one key does not satisfy the uniqueness \
         requirements.",
        String::from_utf16_lossy(index)
    ))
}
