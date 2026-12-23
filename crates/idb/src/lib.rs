//! The databases of `IndexedDB` (Indexed Database API 3.0,
//! <https://w3c.github.io/IndexedDB/>) without JavaScript (ADR 0169).
//!
//! [`Databases`] holds the databases of all storage keys, in memory or with files in a
//! folder. Pages and workers are its [`Client`]s: they open connections, begin
//! transactions and give requests, and each result comes back as an [`Event`]. All
//! clients share one state behind a lock, so a page, its workers and other tabs see the
//! same databases. Requests run at once, in the order of the specification; only the
//! disk makes a client wait, and its work is on a thread of its own.
//!
//! Values are bytes to this crate; the caller says how to find keys in them
//! ([`ValueOps`]).

mod core;
mod disk;
mod key;
mod schema;
mod store;
mod value;

#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use crate::core::Core;
pub use crate::core::Limits;
pub use crate::key::{Key, KeyPart, KeyRange, KeyWriter, MAX_DEPTH};
pub use crate::schema::{IndexId, IndexInfo, Schema, StoreId, StoreInfo};
pub use crate::value::{KeyPath, Name, StoredValue, ValueOps, name};

/// The number of an open connection to a database.
pub type ConnectionId = u64;
/// The number of a transaction. A later transaction has a greater number.
pub type TransactionId = u64;

/// Why a request or a transaction failed.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// `ConstraintError`, with its message.
    Constraint(String),
    /// `DataError`, with its message.
    Data(String),
    /// `VersionError`: the version that was asked for is less than the one that exists.
    Version {
        /// The version of the request.
        requested: u64,
        /// The version of the database.
        existing: u64,
    },
    /// `QuotaExceededError`.
    Quota,
    /// `AbortError`: the version change was aborted.
    Aborted,
    /// `AbortError`: the connection was closed during the version change.
    Closed,
    /// `UnknownError`: the disk failed.
    Unknown,
}

/// `IDBCursorDirection`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    /// `"next"`.
    #[default]
    Next,
    /// `"nextunique"`.
    NextUnique,
    /// `"prev"`.
    Prev,
    /// `"prevunique"`.
    PrevUnique,
}

impl Direction {
    /// Whether the keys grow.
    pub fn is_forward(self) -> bool {
        matches!(self, Direction::Next | Direction::NextUnique)
    }

    /// Whether the cursor skips records with the key of the one before.
    pub fn is_unique(self) -> bool {
        matches!(self, Direction::NextUnique | Direction::PrevUnique)
    }
}

/// What a request reads: a store, or an index of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    /// The store.
    pub store: StoreId,
    /// The index.
    pub index: Option<IndexId>,
}

/// A request of a transaction.
#[derive(Clone, Debug)]
pub enum Operation {
    /// `put()` and `add()`. Without a key the store generates one.
    Put {
        /// The store.
        store: StoreId,
        /// The key.
        key: Option<Key>,
        /// The value.
        value: Arc<StoredValue>,
        /// Whether a record with this key may exist (`put()`).
        overwrite: bool,
    },
    /// `get()` and `getKey()`: the first record of a range.
    Get {
        /// Where.
        source: Source,
        /// The keys.
        range: KeyRange,
    },
    /// `getAll()`, `getAllKeys()` and `getAllRecords()`.
    GetAll {
        /// Where.
        source: Source,
        /// The keys.
        range: KeyRange,
        /// The order.
        direction: Direction,
        /// The most records.
        count: Option<u32>,
    },
    /// `count()`.
    Count {
        /// Where.
        source: Source,
        /// The keys.
        range: KeyRange,
    },
    /// `delete()`.
    Delete {
        /// The store.
        store: StoreId,
        /// The keys.
        range: KeyRange,
    },
    /// `clear()`.
    Clear {
        /// The store.
        store: StoreId,
    },
    /// A step of a cursor, also the first one.
    Iterate {
        /// Where.
        source: Source,
        /// The keys.
        range: KeyRange,
        /// The order.
        direction: Direction,
        /// The key and the key in the store of the record where the cursor is.
        position: Option<(Key, Key)>,
        /// The key, and the key in the store, to go to at least.
        target: Option<(Key, Option<Key>)>,
        /// The number of steps.
        count: u32,
        /// Whether the result has the value.
        with_value: bool,
    },
}

/// The record that a cursor reached.
#[derive(Clone, Debug, PartialEq)]
pub struct CursorRecord {
    /// The key in the source.
    pub key: Key,
    /// The key in the store.
    pub primary: Key,
    /// The value, if the cursor reads it.
    pub value: Option<Arc<StoredValue>>,
}

/// A record: its key in the source, its key in the store and its value.
pub type FullRecord = (Key, Key, Arc<StoredValue>);

/// The result of a request that succeeded.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Nothing: `delete()` and `clear()`.
    Nothing,
    /// The key of the record that was written.
    Key(Key),
    /// The record that was found.
    Record(Option<FullRecord>),
    /// The records that were found.
    Records(Vec<FullRecord>),
    /// The number of records.
    Count(u64),
    /// Where the cursor is, `None` past its end.
    Cursor(Option<CursorRecord>),
}

/// What happened to a request, a connection or a transaction of a client. `request` is the
/// number that the client gave.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A database is open.
    Opened {
        /// The request.
        request: u64,
        /// The new connection.
        connection: ConnectionId,
        /// The version.
        version: u64,
        /// The stores.
        schema: Arc<Schema>,
    },
    /// A database must be made or changed: the transaction of the version change runs.
    UpgradeNeeded {
        /// The request.
        request: u64,
        /// The new connection.
        connection: ConnectionId,
        /// The transaction.
        transaction: TransactionId,
        /// The version so far, 0 for a new database.
        old_version: u64,
        /// The new version.
        new_version: u64,
        /// The stores so far.
        schema: Arc<Schema>,
    },
    /// Other connections do not close.
    Blocked {
        /// The request.
        request: u64,
        /// The version so far.
        old_version: u64,
        /// The new version, `None` for a deletion.
        new_version: Option<u64>,
    },
    /// A database could not be opened.
    OpenFailed {
        /// The request.
        request: u64,
        /// Why.
        error: Error,
    },
    /// A database was deleted.
    Deleted {
        /// The request.
        request: u64,
        /// Its version, 0 if there was none.
        old_version: u64,
    },
    /// The databases of a storage key: names and versions.
    List {
        /// The request.
        request: u64,
        /// The databases, by name.
        databases: Vec<(Name, u64)>,
    },
    /// What the databases of a storage key use.
    Usage {
        /// The request.
        request: u64,
        /// The bytes.
        used: u64,
        /// The most bytes that they can use.
        quota: u64,
    },
    /// Another connection wants to change or delete the database. The client answers with
    /// [`Client::version_change_handled`].
    VersionChange {
        /// The connection that should close.
        connection: ConnectionId,
        /// The version so far.
        old_version: u64,
        /// The new version, `None` for a deletion.
        new_version: Option<u64>,
    },
    /// The user removed the data of the sites.
    ForceClosed {
        /// The connection, which is gone.
        connection: ConnectionId,
    },
    /// A request of a transaction ended.
    Done {
        /// The transaction.
        transaction: TransactionId,
        /// The request.
        request: u64,
        /// Its result.
        result: Result<Outcome, Error>,
    },
    /// A transaction is committed.
    Completed {
        /// The transaction.
        transaction: TransactionId,
    },
    /// A transaction was aborted: by the client (no error) or by the databases.
    Aborted {
        /// The transaction.
        transaction: TransactionId,
        /// Why.
        error: Option<Error>,
    },
}

/// Runs when a client has events.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// The state that the clients share.
struct Shared {
    core: Mutex<Core>,
}

impl Shared {
    /// Runs `work` under the lock, then wakes the other clients that got events.
    fn with<T>(&self, work: impl FnOnce(&mut Core) -> T) -> T {
        let (result, wakes) = {
            let mut core = self.lock();
            let result = work(&mut core);
            (result, core.take_wakes())
        };
        for wake in wakes {
            wake();
        }
        result
    }

    fn lock(&self) -> MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The databases of all storage keys. A clone is the same databases.
#[derive(Clone)]
pub struct Databases(Arc<Shared>);

impl fmt::Debug for Databases {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Databases")
    }
}

impl Databases {
    /// Databases that live as long as the value.
    pub fn in_memory(ops: &'static dyn ValueOps, limits: Limits) -> Databases {
        Databases::new(ops, limits, None)
    }

    /// Databases with their files in `dir`, which the first use makes.
    pub fn in_folder(ops: &'static dyn ValueOps, limits: Limits, dir: PathBuf) -> Databases {
        Databases::new(ops, limits, Some(dir))
    }

    fn new(ops: &'static dyn ValueOps, limits: Limits, dir: Option<PathBuf>) -> Databases {
        Databases(Arc::new_cyclic(|shared: &Weak<Shared>| {
            let shared = shared.clone();
            let report = move |report| {
                if let Some(shared) = shared.upgrade() {
                    shared.with(|core| core.receive(report));
                }
            };
            Shared {
                core: Mutex::new(Core::new(ops, limits, dir, Arc::new(report))),
            }
        }))
    }

    /// A new client. `wake` runs on another thread or in a call of another client when the
    /// client has events ([`Client::next_event`]); it must not use the databases. Events
    /// that a client causes itself do not wake it.
    pub fn client(&self, wake: Wake) -> Client {
        let id = self.0.with(|core| core.add_client(wake));
        Client {
            shared: self.0.clone(),
            id,
        }
    }

    /// Removes all databases, also from the disk; open connections close.
    pub fn clear(&self) {
        self.0.with(Core::clear);
    }

    /// Waits until everything that was committed is in the files.
    pub fn flush(&self) {
        let wait = self.0.lock().flush();
        if let Some(wait) = wait
            && wait.recv_timeout(disk::FLUSH_TIME).is_err()
        {
            log::warn!("IndexedDB: the disk did not finish in time");
        }
    }

    /// The bytes that a storage key uses, and the most that it can.
    #[cfg(test)]
    fn usage(&self, storage_key: &str) -> (u64, u64) {
        self.0.lock().usage(storage_key)
    }
}

/// A page or a worker that uses the databases. Its connections close when it goes.
pub struct Client {
    shared: Arc<Shared>,
    id: u64,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Client({})", self.id)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.shared.with(|core| core.remove_client(self.id));
    }
}

/// The changes of the stores and indexes. They count for the version change that runs, and
/// happen at once.
#[derive(Clone, Debug)]
pub enum Change {
    /// `createObjectStore()`: the store gets the number `Schema::create_store` gives.
    CreateStore {
        /// The name.
        name: Name,
        /// The path of the key.
        key_path: Option<KeyPath>,
        /// Whether the store generates keys.
        auto_increment: bool,
    },
    /// `deleteObjectStore()`.
    DeleteStore(StoreId),
    /// A new name of a store.
    RenameStore(StoreId, Name),
    /// `createIndex()`: the index gets the number `Schema::create_index` gives.
    CreateIndex {
        /// The store.
        store: StoreId,
        /// The name.
        name: Name,
        /// The path of the key.
        key_path: KeyPath,
        /// `multiEntry`.
        multi_entry: bool,
        /// `unique`.
        unique: bool,
    },
    /// `deleteIndex()`.
    DeleteIndex(StoreId, Name),
    /// A new name of an index.
    RenameIndex(StoreId, Name, Name),
}

impl Client {
    fn with<T>(&self, work: impl FnOnce(&mut Core) -> T) -> T {
        self.shared.with(|core| {
            core.set_caller(self.id);
            work(core)
        })
    }

    /// The next event, in order.
    pub fn next_event(&self) -> Option<Event> {
        self.with(|core| core.next_event(self.id))
    }

    /// Whether there are events.
    pub fn has_events(&self) -> bool {
        self.shared.lock().has_events(self.id)
    }

    /// Whether the client waits for the disk.
    pub fn waits_for_disk(&self) -> bool {
        self.shared.lock().waits_for_disk(self.id)
    }

    /// Opens a database, with the version it has or `version`.
    pub fn open(&self, storage_key: &Arc<str>, name: &Name, version: Option<u64>, request: u64) {
        self.with(|core| core.open(self.id, storage_key, name, version, request));
    }

    /// Deletes a database.
    pub fn delete(&self, storage_key: &Arc<str>, name: &Name, request: u64) {
        self.with(|core| core.delete(self.id, storage_key, name, request));
    }

    /// Asks for the databases of a storage key.
    pub fn list(&self, storage_key: &Arc<str>, request: u64) {
        self.with(|core| core.list(self.id, storage_key, request));
    }

    /// Asks for the bytes that a storage key uses.
    pub fn usage(&self, storage_key: &Arc<str>, request: u64) {
        self.with(|core| core.ask_usage(self.id, storage_key, request));
    }

    /// Closes a connection, when its transactions ended.
    pub fn close(&self, connection: ConnectionId) {
        self.with(|core| core.close(connection));
    }

    /// The client told its page about [`Event::VersionChange`].
    pub fn version_change_handled(&self, connection: ConnectionId) {
        self.with(|core| core.version_change_handled(connection));
    }

    /// Begins a transaction over `stores`. `strict`: it is on the disk before it counts as
    /// committed. An error if there are too many transactions.
    pub fn begin(
        &self,
        connection: ConnectionId,
        stores: Vec<StoreId>,
        write: bool,
        strict: bool,
    ) -> Result<TransactionId, Error> {
        self.with(|core| core.begin(connection, stores, write, strict))
    }

    /// Gives a request to a transaction. Nothing happens if the transaction ended.
    pub fn request(&self, transaction: TransactionId, request: u64, operation: Operation) {
        self.with(|core| core.request(transaction, request, operation));
    }

    /// Changes the stores in a version change.
    pub fn change(&self, transaction: TransactionId, change: Change) {
        self.with(|core| core.change(transaction, change));
    }

    /// Commits a transaction: no request follows.
    pub fn commit(&self, transaction: TransactionId) {
        self.with(|core| core.commit(transaction));
    }

    /// Aborts a transaction.
    pub fn abort(&self, transaction: TransactionId) {
        self.with(|core| core.abort(transaction, None));
    }
}

/// The events of a client with the bytes that they hold.
type EventQueue = VecDeque<(Event, usize)>;
