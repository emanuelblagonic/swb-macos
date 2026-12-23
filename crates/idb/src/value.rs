//! The values of records, and what the databases need to know of them.
//!
//! A value is bytes that the caller wrote (swb-web: a record of the structured clone). The
//! databases do not read them: [`ValueOps`] finds the keys of an index in a value and puts
//! a generated key into one.

use std::fmt;
use std::sync::Arc;

use crate::key::Key;

/// A name of a database, a store or an index: UTF-16 units.
pub type Name = Arc<[u16]>;

/// A name of a text (tests, messages).
pub fn name(text: &str) -> Name {
    text.encode_utf16().collect()
}

/// A value that a store holds.
#[derive(Clone, Default, PartialEq)]
pub struct StoredValue {
    /// The bytes of the clone.
    pub bytes: Vec<u8>,
    /// The bytes of its blobs, which `bytes` refers to by their place. They are shared
    /// with the `Blob`s of the pages.
    pub parts: Vec<Arc<Vec<u8>>>,
}

impl StoredValue {
    /// The bytes that the value holds.
    pub fn size(&self) -> usize {
        let parts: usize = self.parts.iter().map(|part| part.len() + 32).sum();
        self.bytes.len() + parts
    }
}

impl fmt::Debug for StoredValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "StoredValue({} bytes)", self.size())
    }
}

/// A key path (<https://w3c.github.io/IndexedDB/#key-path-construct>).
#[derive(Clone, Debug, PartialEq)]
pub enum KeyPath {
    /// One path: identifiers with periods between them, or nothing for the value itself.
    One(Name),
    /// A list of paths, which gives an array key.
    Many(Vec<Name>),
}

impl KeyPath {
    pub(crate) fn size(&self) -> usize {
        match self {
            KeyPath::One(path) => path.len() * 2,
            KeyPath::Many(paths) => paths.iter().map(|path| path.len() * 2 + 16).sum(),
        }
    }
}

/// What the writer of the values does for the databases. It runs on any thread, without a
/// JavaScript heap.
pub trait ValueOps: Send + Sync {
    /// The keys of `value` for each index: its key path and whether it takes each member
    /// of an array ("multiEntry"). An index for which the value has no valid key gets none.
    fn index_keys(&self, value: &StoredValue, indexes: &[(&KeyPath, bool)]) -> Vec<Vec<Key>>;

    /// `value` with the number `key` at the path `path` ("inject a key into a value using a
    /// key path"). `None` if the value has no place for it.
    fn with_key(&self, value: &StoredValue, path: &KeyPath, key: f64) -> Option<StoredValue>;
}
