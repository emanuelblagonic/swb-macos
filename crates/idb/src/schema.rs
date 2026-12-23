//! The stores and indexes of a database, without records: what a connection knows
//! ("object store set", <https://w3c.github.io/IndexedDB/#database-connection>).

use std::collections::BTreeMap;

use crate::value::{KeyPath, Name};

/// The number of a store, which no other store of the database ever has.
pub type StoreId = u64;
/// The number of an index, which no other index of the database ever has.
pub type IndexId = u64;

/// An index.
#[derive(Clone, Debug, PartialEq)]
pub struct IndexInfo {
    /// Its number.
    pub id: IndexId,
    /// Where its keys are in the values.
    pub key_path: KeyPath,
    /// Whether each member of an array gets a record.
    pub multi_entry: bool,
    /// Whether two records may not have the same key.
    pub unique: bool,
}

/// An object store.
#[derive(Clone, Debug, PartialEq)]
pub struct StoreInfo {
    /// Its number.
    pub id: StoreId,
    /// Where the key is in the values ("in-line keys"), or `None`.
    pub key_path: Option<KeyPath>,
    /// Whether the store has a key generator.
    pub auto_increment: bool,
    /// The indexes by name.
    pub indexes: BTreeMap<Name, IndexInfo>,
}

/// The stores of a database, by name and by number.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Schema {
    stores: BTreeMap<Name, StoreInfo>,
    names: BTreeMap<StoreId, Name>,
    /// The number that the next store or index gets.
    pub(crate) next: u64,
}

impl Schema {
    /// The stores, in the order of their names.
    pub fn stores(&self) -> impl Iterator<Item = (&Name, &StoreInfo)> {
        self.stores.iter()
    }

    /// The number of stores.
    pub fn len(&self) -> usize {
        self.stores.len()
    }

    /// Whether there is no store.
    pub fn is_empty(&self) -> bool {
        self.stores.is_empty()
    }

    /// The store `name`.
    pub fn store(&self, name: &[u16]) -> Option<&StoreInfo> {
        self.stores.get(name)
    }

    /// The store with the number `id`.
    pub fn store_by_id(&self, id: StoreId) -> Option<&StoreInfo> {
        self.stores.get(self.names.get(&id)?)
    }

    pub(crate) fn store_by_id_mut(&mut self, id: StoreId) -> Option<&mut StoreInfo> {
        self.stores.get_mut(self.names.get(&id)?)
    }

    /// The name of the store with the number `id`.
    pub fn store_name(&self, id: StoreId) -> Option<&Name> {
        self.names.get(&id)
    }

    /// Adds a store; `None` if the name is taken.
    pub fn create_store(
        &mut self,
        name: Name,
        key_path: Option<KeyPath>,
        auto_increment: bool,
    ) -> Option<StoreId> {
        if self.stores.contains_key(&name) {
            return None;
        }
        let id = self.next;
        self.next += 1;
        self.insert(
            name,
            StoreInfo {
                id,
                key_path,
                auto_increment,
                indexes: BTreeMap::new(),
            },
        );
        Some(id)
    }

    pub(crate) fn insert(&mut self, name: Name, store: StoreInfo) {
        self.names.insert(store.id, name.clone());
        self.stores.insert(name, store);
    }

    /// Removes a store.
    pub fn delete_store(&mut self, id: StoreId) -> Option<StoreInfo> {
        self.stores.remove(&self.names.remove(&id)?)
    }

    /// Gives a store another name; false if it is taken or there is no such store.
    pub fn rename_store(&mut self, id: StoreId, name: Name) -> bool {
        if self.stores.contains_key(&name) {
            return false;
        }
        match self.delete_store(id) {
            Some(store) => {
                self.insert(name, store);
                true
            }
            None => false,
        }
    }

    /// Adds an index; `None` if the name is taken or there is no such store.
    pub fn create_index(
        &mut self,
        store: StoreId,
        name: Name,
        key_path: KeyPath,
        multi_entry: bool,
        unique: bool,
    ) -> Option<IndexId> {
        let id = self.next;
        let store = self.store_by_id_mut(store)?;
        if store.indexes.contains_key(&name) {
            return None;
        }
        store.indexes.insert(
            name,
            IndexInfo {
                id,
                key_path,
                multi_entry,
                unique,
            },
        );
        self.next += 1;
        Some(id)
    }

    /// Removes the index `name` of a store.
    pub fn delete_index(&mut self, store: StoreId, name: &[u16]) -> Option<IndexInfo> {
        self.store_by_id_mut(store)?.indexes.remove(name)
    }

    /// Gives an index another name; false if it is taken or there is no such index.
    pub fn rename_index(&mut self, store: StoreId, old: &[u16], new: Name) -> bool {
        let Some(store) = self.store_by_id_mut(store) else {
            return false;
        };
        if store.indexes.contains_key(&new) {
            return false;
        }
        match store.indexes.remove(old) {
            Some(index) => {
                store.indexes.insert(new, index);
                true
            }
            None => false,
        }
    }

    /// The bytes that the names and paths hold, for the budget.
    pub(crate) fn size(&self) -> usize {
        self.stores
            .iter()
            .map(|(name, store)| {
                let indexes: usize = store
                    .indexes
                    .iter()
                    .map(|(name, index)| index_size(name, &index.key_path))
                    .sum();
                store_size(name, store.key_path.as_ref()) + indexes
            })
            .sum()
    }
}

/// The bytes that a store takes in the budget, without indexes and records.
pub(crate) fn store_size(name: &Name, path: Option<&KeyPath>) -> usize {
    256 + name.len() * 2 + path.map_or(0, KeyPath::size)
}

/// The bytes that an index takes in the budget, without records.
pub(crate) fn index_size(name: &Name, path: &KeyPath) -> usize {
    160 + name.len() * 2 + path.size()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::name;

    #[test]
    fn stores_and_indexes_by_name_and_number() {
        let mut schema = Schema::default();
        let b = schema.create_store(name("b"), None, false).unwrap();
        let a = schema.create_store(name("a"), None, true).unwrap();
        assert!(schema.create_store(name("a"), None, false).is_none());
        assert!(!schema.rename_store(a, name("b")));
        assert!(schema.rename_store(a, name("c")));
        assert_eq!(schema.store_name(a), Some(&name("c")));
        assert_eq!(
            schema.stores().map(|(name, _)| &**name).collect::<Vec<_>>(),
            [&*name("b"), &*name("c")]
        );
        let path = || KeyPath::One(name("x"));
        let i = schema.create_index(b, name("i"), path(), false, false);
        assert!(i.is_some());
        assert!(
            schema
                .create_index(b, name("i"), path(), false, false)
                .is_none()
        );
        assert!(schema.rename_index(b, &name("i"), name("j")));
        assert_eq!(schema.delete_index(b, &name("j")).map(|i| i.id), i);
        assert!(schema.delete_store(b).is_some() && schema.delete_store(b).is_none());
    }
}
