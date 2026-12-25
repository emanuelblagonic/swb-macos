//! Tests of the databases through [`Client`]s. A value is a text of `path=number,number`
//! parts.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::Direction::{Next, NextUnique, Prev, PrevUnique};
use super::*;
use crate::disk::{Writer, faults};
use crate::key::tests::{n, s};

struct Text;

fn numbers<'a>(value: &'a StoredValue, path: &KeyPath) -> impl Iterator<Item = f64> + 'a {
    let KeyPath::One(path) = path else {
        unreachable!("the tests have no lists of paths")
    };
    let start = String::from_utf16(path).unwrap() + "=";
    let text = std::str::from_utf8(&value.bytes).unwrap();
    text.split(' ')
        .filter_map(move |part| part.strip_prefix(&*start))
        .flat_map(|numbers| numbers.split(',').map(|n| n.parse().unwrap()))
}

impl ValueOps for Text {
    fn index_keys(&self, value: &StoredValue, indexes: &[(&KeyPath, bool)]) -> Vec<Vec<Key>> {
        (indexes.iter())
            .map(|(path, multi)| {
                let mut keys: Vec<Key> = numbers(value, path).map(n).collect();
                keys.truncate(if *multi { usize::MAX } else { 1 });
                keys.sort();
                keys.dedup();
                keys
            })
            .collect()
    }

    fn with_key(&self, value: &StoredValue, path: &KeyPath, key: f64) -> Option<StoredValue> {
        let KeyPath::One(path) = path else {
            return None;
        };
        let mut value = value.clone();
        let text = format!(" {}={key}", String::from_utf16(path).unwrap());
        value.bytes.extend_from_slice(text.as_bytes());
        Some(value)
    }
}

const LIMITS: Limits = Limits {
    storage_key: 64 << 20,
    total: 96 << 20,
    loaded: 64 << 20,
};

/// A folder that goes at the end.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("swb-idb-{}-{number}", std::process::id());
        Folder(std::env::temp_dir().join(name))
    }

    fn databases(&self) -> Databases {
        Databases::in_folder(&Text, LIMITS, self.0.clone())
    }

    fn files(&self) -> Vec<PathBuf> {
        let mut files: Vec<_> = fs::read_dir(&self.0)
            .map(|dir| dir.map(|entry| entry.unwrap().path()).collect())
            .unwrap_or_default();
        files.sort();
        files
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A client that waits for its events.
struct User {
    client: Client,
    signal: Arc<(Mutex<bool>, Condvar)>,
    key: Arc<str>,
}

impl User {
    fn new(databases: &Databases) -> User {
        User::with_key(databases, "https://a.test")
    }

    fn with_key(databases: &Databases, key: &str) -> User {
        let signal = Arc::new((Mutex::new(false), Condvar::new()));
        let wake = signal.clone();
        let client = databases.client(Arc::new(move || {
            *wake.0.lock().unwrap() = true;
            wake.1.notify_all();
        }));
        User {
            client,
            signal,
            key: key.into(),
        }
    }

    fn event(&self) -> Event {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(event) = self.client.next_event() {
                return event;
            }
            let mut woken = self.signal.0.lock().unwrap();
            while !*woken {
                let left = end.saturating_duration_since(Instant::now());
                assert!(!left.is_zero(), "no event came");
                woken = self.signal.1.wait_timeout(woken, left).unwrap().0;
            }
            *woken = false;
        }
    }

    fn none(&self) {
        assert_eq!(self.client.next_event(), None);
    }

    fn open(&self, text: &str, version: Option<u64>) {
        self.client.open(&self.key, &name(text), version, 0);
    }

    /// Opens a database that exists: the connection and the stores.
    fn opened(&self, text: &str) -> (u64, Arc<Schema>) {
        self.open(text, None);
        match self.event() {
            Event::Opened {
                connection, schema, ..
            } => (connection, schema),
            event => panic!("{event:?}"),
        }
    }

    /// Starts a version change: the connection, the transaction and the old version.
    fn upgrade(&self, text: &str, version: u64) -> (u64, u64, u64) {
        self.open(text, Some(version));
        self.upgrade_starts()
    }

    fn upgrade_starts(&self) -> (u64, u64, u64) {
        match self.event() {
            Event::UpgradeNeeded {
                connection,
                transaction,
                old_version,
                ..
            } => (connection, transaction, old_version),
            event => panic!("{event:?}"),
        }
    }

    /// Commits a version change: the connection stays open.
    fn commit_upgrade(&self, transaction: u64) {
        self.client.commit(transaction);
        assert_eq!(self.event(), Event::Completed { transaction });
        let event = self.event();
        assert!(matches!(event, Event::Opened { .. }), "{event:?}");
    }

    fn done(&self, transaction: u64, operation: Operation) -> Result<Outcome, Error> {
        self.client.request(transaction, 7, operation);
        match self.event() {
            Event::Done {
                transaction: other,
                request: 7,
                result,
            } if other == transaction => result,
            event => panic!("{event:?}"),
        }
    }

    fn put(&self, transaction: u64, store: u64, key: f64, value: &str) -> Result<Outcome, Error> {
        self.done(transaction, put(store, Some(n(key)), value))
    }

    /// The keys and values of a store or an index.
    fn all(&self, transaction: u64, store: u64, index: Option<u64>) -> Vec<(f64, String)> {
        let operation = Operation::GetAll {
            source: Source { store, index },
            range: KeyRange::default(),
            direction: Next,
            count: None,
        };
        let Ok(Outcome::Records(records)) = self.done(transaction, operation) else {
            panic!("getAll failed")
        };
        let text = |value: &StoredValue| String::from_utf8(value.bytes.clone()).unwrap();
        (records.iter())
            .map(|(key, _, value)| (key.as_number().unwrap(), text(value)))
            .collect()
    }

    fn begin(&self, connection: u64, stores: &[u64], write: bool) -> u64 {
        (self.client.begin(connection, stores.to_vec(), write, false)).unwrap()
    }

    fn commit(&self, transaction: u64) {
        self.client.commit(transaction);
        assert_eq!(self.event(), Event::Completed { transaction });
    }
}

fn value(text: &str) -> Arc<StoredValue> {
    Arc::new(StoredValue {
        bytes: text.as_bytes().to_vec(),
        parts: Vec::new(),
    })
}

fn put(store: u64, key: Option<Key>, text: &str) -> Operation {
    Operation::Put {
        store,
        key,
        value: value(text),
        overwrite: true,
    }
}

fn create(text: &str, path: Option<&str>, auto_increment: bool) -> Change {
    Change::CreateStore {
        name: name(text),
        key_path: path.map(|path| KeyPath::One(name(path))),
        auto_increment,
    }
}

fn index(store: u64, path: &str, multi_entry: bool, unique: bool) -> Change {
    Change::CreateIndex {
        store,
        name: name(path),
        key_path: KeyPath::One(name(path)),
        multi_entry,
        unique,
    }
}

fn constraint(result: &Result<Outcome, Error>) -> bool {
    matches!(result, Err(Error::Constraint(_)))
}

/// A database with the store 0, `x`, and the index 1 on `i`; the connection.
fn simple(user: &User, text: &str) -> u64 {
    let (connection, transaction, _) = user.upgrade(text, 1);
    user.client.change(transaction, create("x", None, false));
    user.client.change(transaction, index(0, "i", true, false));
    user.put(transaction, 0, 1.0, "i=5,6").unwrap();
    user.put(transaction, 0, 2.0, "i=5").unwrap();
    user.commit_upgrade(transaction);
    connection
}

fn texts(expected: &[(f64, &str)]) -> Vec<(f64, String)> {
    (expected.iter())
        .map(|(key, text)| (*key, (*text).to_owned()))
        .collect()
}

#[test]
fn records_and_indexes() {
    let user = User::new(&Databases::in_memory(&Text, LIMITS));
    let connection = simple(&user, "d");
    let transaction = user.begin(connection, &[0], true);
    let entries = [(5.0, "i=5,6"), (5.0, "i=5"), (6.0, "i=5,6")];
    assert_eq!(user.all(transaction, 0, Some(1)), texts(&entries));
    user.put(transaction, 0, 1.0, "i=7").unwrap();
    assert_eq!(
        user.all(transaction, 0, Some(1)),
        texts(&[(5.0, "i=5"), (7.0, "i=7")])
    );
    let add = Operation::Put {
        store: 0,
        key: Some(n(1.0)),
        value: value(""),
        overwrite: false,
    };
    assert!(constraint(&user.done(transaction, add)));
    let count = |index, range| Operation::Count {
        source: Source { store: 0, index },
        range,
    };
    let range = KeyRange {
        lower: Some((n(5.0), true)),
        upper: Some((n(7.0), false)),
    };
    let counted = user.done(transaction, count(Some(1), range));
    assert_eq!(counted, Ok(Outcome::Count(1)));
    // A range that cannot have members.
    for (low, high) in [(true, false), (false, true), (true, true)] {
        let empty = KeyRange {
            lower: Some((n(5.0), low)),
            upper: Some((n(5.0), high)),
        };
        for index in [None, Some(1)] {
            let counted = user.done(transaction, count(index, empty.clone()));
            assert_eq!(counted, Ok(Outcome::Count(0)));
        }
    }
    let range = KeyRange::only(n(2.0));
    let delete = Operation::Delete { store: 0, range };
    assert_eq!(user.done(transaction, delete), Ok(Outcome::Nothing));
    user.client.abort(transaction);
    let aborted = Event::Aborted {
        transaction,
        error: None,
    };
    assert_eq!(user.event(), aborted);
    let transaction = user.begin(connection, &[0], true);
    assert_eq!(user.all(transaction, 0, Some(1)), texts(&entries));
    let clear = Operation::Clear { store: 0 };
    assert_eq!(user.done(transaction, clear), Ok(Outcome::Nothing));
    assert_eq!(user.all(transaction, 0, Some(1)).len(), 0);
    user.commit(transaction);
    // Requests of a transaction that ended do nothing.
    user.client.request(transaction, 1, put(0, None, ""));
    user.none();
}

#[test]
fn cursors_go_every_way() {
    let user = User::new(&Databases::in_memory(&Text, LIMITS));
    let connection = simple(&user, "d");
    let transaction = user.begin(connection, &[0], true);
    user.put(transaction, 0, 3.0, "i=6,9").unwrap();
    let walk = |index, direction, range: KeyRange, count| {
        let mut position = None;
        let mut found = Vec::new();
        loop {
            let step = Operation::Iterate {
                source: Source { store: 0, index },
                range: range.clone(),
                direction,
                position: position.take(),
                target: None,
                count,
                with_value: false,
            };
            let Ok(Outcome::Cursor(record)) = user.done(transaction, step) else {
                panic!()
            };
            let Some(record) = record else {
                return found;
            };
            let number = |key: &Key| key.as_number().unwrap() as u32;
            found.push((number(&record.key), number(&record.primary)));
            position = Some((record.key, record.primary));
        }
    };
    let all = KeyRange::default;
    let entries = [(5, 1), (5, 2), (6, 1), (6, 3), (9, 3)];
    assert_eq!(walk(Some(1), Next, all(), 1), entries);
    assert_eq!(walk(Some(1), Next, all(), 2), [(5, 2), (6, 3)]);
    let unique = [(5, 1), (6, 1), (9, 3)];
    assert_eq!(walk(Some(1), NextUnique, all(), 1), unique);
    let back: Vec<_> = entries.iter().rev().copied().collect();
    assert_eq!(walk(Some(1), Prev, all(), 1), back);
    assert_eq!(
        walk(Some(1), PrevUnique, all(), 1),
        [(9, 3), (6, 1), (5, 1)]
    );
    assert_eq!(walk(None, Prev, all(), 1), [(3, 3), (2, 2), (1, 1)]);
    let range = KeyRange {
        lower: Some((n(5.0), true)),
        upper: Some((n(9.0), true)),
    };
    assert_eq!(walk(Some(1), Prev, range.clone(), 1), [(6, 3), (6, 1)]);
    assert_eq!(walk(Some(1), NextUnique, range, 1), [(6, 1)]);
    let to = |direction, position: (f64, f64), target, primary: Option<f64>| {
        let step = Operation::Iterate {
            source: Source {
                store: 0,
                index: Some(1),
            },
            range: all(),
            direction,
            position: Some((n(position.0), n(position.1))),
            target: Some((n(target), primary.map(n))),
            count: 1,
            with_value: true,
        };
        match user.done(transaction, step) {
            Ok(Outcome::Cursor(record)) => record.map(|record| {
                assert!(record.value.is_some());
                (record.key.as_number(), record.primary.as_number())
            }),
            other => panic!("{other:?}"),
        }
    };
    let found = |key, primary| Some((Some(key), Some(primary)));
    assert_eq!(to(Next, (5.0, 1.0), 5.5, None), found(6.0, 1.0));
    assert_eq!(to(Next, (5.0, 1.0), 6.0, Some(2.0)), found(6.0, 3.0));
    assert_eq!(to(Prev, (9.0, 3.0), 6.0, Some(2.0)), found(6.0, 1.0));
    assert_eq!(to(Prev, (9.0, 3.0), 4.0, None), None);
    assert_eq!(to(PrevUnique, (9.0, 3.0), 6.0, None), found(6.0, 1.0));
}

#[test]
fn key_generators() {
    let user = User::new(&Databases::in_memory(&Text, LIMITS));
    let (connection, upgrade, _) = user.upgrade("d", 1);
    user.client.change(upgrade, create("g", Some("id"), true));
    let key = |number| Ok(Outcome::Key(n(number)));
    assert_eq!(user.done(upgrade, put(0, None, "a=1")), key(1.0));
    assert_eq!(user.put(upgrade, 0, 10.5, "id=10.5"), key(10.5));
    assert_eq!(user.done(upgrade, put(0, None, "")), key(11.0));
    assert_eq!(
        user.done(upgrade, put(0, Some(s("k")), "")),
        Ok(Outcome::Key(s("k")))
    );
    user.commit_upgrade(upgrade);
    let transaction = user.begin(connection, &[0], true);
    assert_eq!(user.done(transaction, put(0, None, "")), key(12.0));
    let last = 2_f64.powi(53);
    assert_eq!(user.put(transaction, 0, last * 8.0, ""), key(last * 8.0));
    assert!(constraint(&user.done(transaction, put(0, None, ""))));
    user.client.abort(transaction);
    user.event();
    let transaction = user.begin(connection, &[0], true);
    assert_eq!(user.done(transaction, put(0, None, "")), key(12.0));
    assert_eq!(user.put(transaction, 0, last - 1.0, ""), key(last - 1.0));
    assert_eq!(user.done(transaction, put(0, None, "")), key(last));
    assert!(constraint(&user.done(transaction, put(0, None, ""))));
}

#[test]
fn a_version_change_that_aborts_leaves_nothing() {
    let user = User::new(&Databases::in_memory(&Text, LIMITS));
    let connection = simple(&user, "d");
    user.client.close(connection);
    let (_, transaction, old) = user.upgrade("d", 9);
    assert_eq!(old, 1);
    let change = |change| user.client.change(transaction, change);
    user.put(transaction, 0, 1.0, "i=1").unwrap();
    change(Change::DeleteIndex(0, name("i")));
    user.put(transaction, 0, 2.0, "i=2").unwrap();
    user.put(transaction, 0, 3.0, "i=3").unwrap();
    change(index(0, "i", false, false));
    change(create("new", None, false));
    user.put(transaction, 3, 1.0, "").unwrap();
    change(Change::RenameStore(0, name("y")));
    change(Change::DeleteStore(0));
    change(create("x", None, false));
    user.client.abort(transaction);
    let aborted = Event::Aborted {
        transaction,
        error: None,
    };
    assert_eq!(user.event(), aborted);
    let failed = Event::OpenFailed {
        request: 0,
        error: Error::Aborted,
    };
    assert_eq!(user.event(), failed);
    let (connection, schema) = user.opened("d");
    assert_eq!(schema.len(), 1);
    let transaction = user.begin(connection, &[0], true);
    let entries = [(5.0, "i=5,6"), (5.0, "i=5"), (6.0, "i=5,6")];
    assert_eq!(user.all(transaction, 0, Some(1)), texts(&entries));
    user.commit(transaction);
    // The sizes are those of the records.
    let used = user.client.shared.lock().usage(&user.key).0;
    user.client.close(connection);
    let (_, transaction, _) = user.upgrade("d", 2);
    user.client.abort(transaction);
    (0..2).for_each(|_| drop(user.event()));
    assert_eq!(user.client.shared.lock().usage(&user.key).0, used);
    // A new database that aborts never was.
    let (_, transaction, _) = user.upgrade("new", 1);
    user.client.abort(transaction);
    (0..2).for_each(|_| drop(user.event()));
    user.client.list(&user.key, 3);
    let list = Event::List {
        request: 3,
        databases: vec![(name("d"), 1)],
    };
    assert_eq!(user.event(), list);
}

#[test]
fn a_unique_index() {
    let user = User::new(&Databases::in_memory(&Text, LIMITS));
    let (_, transaction, _) = user.upgrade("d", 1);
    user.client.change(transaction, create("x", None, false));
    user.client.change(transaction, index(0, "u", true, true));
    user.put(transaction, 0, 1.0, "u=1,2").unwrap();
    assert!(constraint(&user.put(transaction, 0, 2.0, "u=3,2")));
    user.put(transaction, 0, 1.0, "u=2,3").unwrap();
    user.put(transaction, 0, 2.0, "u=1").unwrap();
    user.client.change(transaction, index(0, "v", false, true));
    user.put(transaction, 0, 3.0, "w=1").unwrap();
    user.put(transaction, 0, 4.0, "w=1").unwrap();
    // The records do not allow this index: the version change aborts.
    user.client.change(transaction, index(0, "w", false, true));
    let event = user.event();
    let error = match event {
        Event::Aborted { error, .. } => error,
        event => panic!("{event:?}"),
    };
    assert!(matches!(error, Some(Error::Constraint(_))));
}

#[test]
fn transactions_wait_for_their_stores() {
    let user = User::new(&Databases::in_memory(&Text, LIMITS));
    let (connection, upgrade, _) = user.upgrade("d", 1);
    for store in ["a", "b"] {
        user.client.change(upgrade, create(store, None, false));
    }
    user.commit_upgrade(upgrade);
    let count = |store| Operation::Count {
        source: Source { store, index: None },
        range: KeyRange::default(),
    };
    let begin = |stores: &[u64], write| {
        let transaction = user.begin(connection, stores, write);
        user.client.request(transaction, 1, count(stores[0]));
        transaction
    };
    let started = |transaction| match user.client.next_event() {
        Some(Event::Done { transaction: t, .. }) => assert_eq!(t, transaction),
        event => panic!("{event:?}"),
    };
    let r1 = begin(&[0], false);
    let r2 = begin(&[0], false);
    started(r1);
    started(r2);
    let w1 = begin(&[1, 0], true);
    let r3 = begin(&[0], false);
    let w2 = begin(&[1], true);
    user.none();
    user.commit(r2);
    user.none();
    user.client.commit(r1);
    assert_eq!(user.event(), Event::Completed { transaction: r1 });
    started(w1);
    user.none();
    user.client.commit(w1);
    user.event();
    started(r3);
    started(w2);
    // One that waits can abort, and one that has no requests waits as others do.
    let w3 = begin(&[0], true);
    let w4 = user.begin(connection, &[0], true);
    let w5 = begin(&[0], true);
    user.client.commit(w4);
    user.none();
    user.client.abort(w3);
    assert!(matches!(user.event(), Event::Aborted { .. }));
    user.none();
    user.client.commit(r3);
    user.event();
    assert_eq!(user.event(), Event::Completed { transaction: w4 });
    started(w5);
}

#[test]
fn a_version_change_waits_for_other_connections() {
    let databases = Databases::in_memory(&Text, LIMITS);
    let (one, two) = (User::new(&databases), User::new(&databases));
    let first = simple(&one, "d");
    let (second, _) = two.opened("d");
    one.open("d", Some(2));
    let asked = |connection| Event::VersionChange {
        connection,
        old_version: 1,
        new_version: Some(2),
    };
    assert_eq!(one.event(), asked(first));
    assert_eq!(two.event(), asked(second));
    one.client.version_change_handled(first);
    one.none();
    two.client.close(second);
    let blocked = Event::Blocked {
        request: 0,
        old_version: 1,
        new_version: Some(2),
    };
    assert_eq!(one.event(), blocked);
    // Requests after it wait too; a transaction keeps a closed connection.
    two.client.delete(&two.key, &name("d"), 5);
    let transaction = one.begin(first, &[0], true);
    one.client.close(first);
    one.none();
    one.client.commit(transaction);
    assert_eq!(one.event(), Event::Completed { transaction });
    let (connection, transaction, old) = one.upgrade_starts();
    assert_eq!(old, 1);
    // The connection closes during the version change, which still counts.
    one.client.close(connection);
    one.client.commit(transaction);
    one.event();
    let failed = Event::OpenFailed {
        request: 0,
        error: Error::Closed,
    };
    assert_eq!(one.event(), failed);
    let deleted = Event::Deleted {
        request: 5,
        old_version: 2,
    };
    assert_eq!(two.event(), deleted);
    // Another storage key has its own databases.
    simple(&one, "d");
    let other = User::with_key(&databases, "https://b.test");
    assert_eq!(other.upgrade("d", 1).2, 0);
    one.open("d", Some(0));
    let error = Error::Version {
        requested: 0,
        existing: 1,
    };
    assert_eq!(one.event(), Event::OpenFailed { request: 0, error });
}

#[test]
fn a_client_that_goes_leaves_nothing_behind() {
    let databases = Databases::in_memory(&Text, LIMITS);
    let one = User::new(&databases);
    let connection = simple(&one, "d");
    let writer = one.begin(connection, &[0], true);
    one.put(writer, 0, 1.0, "gone").unwrap();
    let two = User::new(&databases);
    two.open("d", Some(2));
    two.none();
    let three = User::new(&databases);
    three.open("d", Some(3));
    three.open("d", Some(3));
    drop(two);
    drop(one);
    let (_, transaction, old) = three.upgrade_starts();
    assert_eq!(old, 1);
    assert_eq!(three.all(transaction, 0, None).len(), 2);
    drop(three);
    let four = User::new(&databases);
    let (connection, _) = four.opened("d");
    let transaction = four.begin(connection, &[0], false);
    let records = [(1.0, "i=5,6"), (2.0, "i=5")];
    assert_eq!(four.all(transaction, 0, None), texts(&records));
    let write = four.put(transaction, 0, 1.0, "");
    assert_eq!(write, Err(Error::Unknown));
    let core = four.client.shared.lock();
    assert_eq!(core.sizes(), (1, 1, 1));
}

#[test]
fn budgets() {
    let limits = Limits {
        storage_key: 100_000,
        total: 150_000,
        loaded: 100_000,
    };
    let databases = Databases::in_memory(&Text, limits);
    let user = User::new(&databases);
    let connection = simple(&user, "d");
    let transaction = user.begin(connection, &[0], true);
    let large = "x".repeat(60_000);
    user.put(transaction, 0, 5.0, &large).unwrap();
    assert_eq!(user.put(transaction, 0, 6.0, &large), Err(Error::Quota));
    // The record that goes makes place.
    user.put(transaction, 0, 5.0, &large).unwrap();
    user.commit(transaction);
    let other = User::with_key(&databases, "https://b.test");
    let connection = simple(&other, "d");
    let transaction = other.begin(connection, &[0], true);
    other.put(transaction, 0, 5.0, &large).unwrap();
    let small = "x".repeat(30_000);
    let failed = other.put(transaction, 0, 6.0, &small);
    assert_eq!(failed, Err(Error::Quota));
    other.client.abort(transaction);
    other.event();
    let (used, quota) = databases.usage("https://b.test");
    assert!(used < 5_000 && quota == 100_000, "{used}");
    assert!(databases.usage("https://a.test").0 > 60_000);
    user.client.close(connection);
    let _ = user.client.next_event();
    // Stores count too: a page cannot make them without end.
    let (_, transaction, _) = other.upgrade("many", 1);
    for number in 0..1000 {
        let store = format!("store {number}");
        other
            .client
            .change(transaction, create(&store, None, false));
    }
    let quota = Event::Aborted {
        transaction,
        error: Some(Error::Quota),
    };
    let mut events = std::iter::from_fn(|| other.client.next_event());
    assert!(events.any(|event| event == quota));
}

#[test]
fn many_of_everything() {
    let user = User::new(&Databases::in_memory(&Text, LIMITS));
    let start = Instant::now();
    let (connection, upgrade, _) = user.upgrade("d", 1);
    for number in 0..20_000 {
        let store = number.to_string();
        user.client.change(upgrade, create(&store, None, false));
    }
    for number in 0..20_000 {
        user.client
            .request(upgrade, 1, put(0, Some(n(number.into())), "i=1"));
    }
    user.client.commit(upgrade);
    while !matches!(user.event(), Event::Opened { .. }) {}
    // Transactions that all wait for the first, each with a commit already: their end does
    // not use the stack.
    let first = user.begin(connection, &[0], true);
    let others: Vec<u64> = (0..100_000)
        .map(|_| user.begin(connection, &[0], true))
        .collect();
    for &id in &others {
        user.client.commit(id);
    }
    user.none();
    user.commit(first);
    for id in others {
        assert_eq!(user.event(), Event::Completed { transaction: id });
    }
    // Requests for one database, one after the other.
    for request in 0..50_000 {
        user.client.open(&user.key, &name("e"), Some(1), request);
        user.client.delete(&user.key, &name("e"), request);
    }
    let mut deleted = 0;
    while deleted < 50_000 {
        match user.event() {
            Event::UpgradeNeeded { transaction, .. } => user.client.commit(transaction),
            Event::Opened { connection, .. } => user.client.close(connection),
            Event::Deleted { .. } => deleted += 1,
            _ => {}
        }
    }
    let seconds = start.elapsed().as_secs();
    assert!(seconds < 60, "{seconds} s");
}

#[test]
fn results_wait_for_the_client() {
    let user = User::new(&Databases::in_memory(&Text, LIMITS));
    let connection = simple(&user, "d");
    let transaction = user.begin(connection, &[0], true);
    let large = "x".repeat(10 << 20);
    user.put(transaction, 0, 1.0, &large).unwrap();
    let get = || Operation::Get {
        source: Source {
            store: 0,
            index: None,
        },
        range: KeyRange::only(n(1.0)),
    };
    for request in 0..50 {
        user.client.request(transaction, request, get());
    }
    user.client.commit(transaction);
    assert!(user.client.shared.lock().held(user.client.id) < 50 << 20);
    for request in 0..50 {
        let event = user.event();
        assert!(matches!(event, Event::Done { request: r, result: Ok(_), .. } if r == request));
    }
    assert_eq!(user.event(), Event::Completed { transaction });
    // Requests that wait for a transaction have a limit.
    let first = user.begin(connection, &[0], true);
    let second = user.begin(connection, &[0], true);
    for request in 0..30 {
        user.client
            .request(second, request, put(0, Some(n(1.0)), &large));
    }
    let event = Event::Aborted {
        transaction: second,
        error: Some(Error::Quota),
    };
    assert_eq!(user.event(), event);
    user.commit(first);
}

// ----- Files -----

#[test]
fn files_keep_what_was_committed() {
    let folder = Folder::new();
    {
        let databases = folder.databases();
        let user = User::new(&databases);
        let connection = simple(&user, "d");
        let transaction = user.begin(connection, &[0], true);
        user.put(transaction, 0, 3.0, "i=8").unwrap();
        let range = KeyRange::only(n(1.0));
        user.done(transaction, Operation::Delete { store: 0, range })
            .unwrap();
        user.commit(transaction);
        let transaction = user.begin(connection, &[0], true);
        let blob = Operation::Put {
            store: 0,
            key: Some(s("blob")),
            value: Arc::new(StoredValue {
                bytes: b"b=1".to_vec(),
                parts: vec![Arc::new(vec![7; 1000]), Arc::default()],
            }),
            overwrite: true,
        };
        user.done(transaction, blob).unwrap();
        user.client.commit(transaction);
        // Not committed.
        let transaction = user.begin(connection, &[0], true);
        user.client
            .request(transaction, 1, put(0, Some(n(9.0)), ""));
        databases.flush();
    }
    let databases = folder.databases();
    let user = User::new(&databases);
    user.client.list(&user.key, 1);
    let list = Event::List {
        request: 1,
        databases: vec![(name("d"), 1)],
    };
    assert_eq!(user.event(), list);
    let (connection, _) = user.opened("d");
    let transaction = user.begin(connection, &[0], true);
    let entries = [(5.0, "i=5"), (8.0, "i=8")];
    assert_eq!(user.all(transaction, 0, Some(1)), texts(&entries));
    let count = Operation::Count {
        source: Source {
            store: 0,
            index: None,
        },
        range: KeyRange::default(),
    };
    assert_eq!(user.done(transaction, count), Ok(Outcome::Count(3)));
    let range = KeyRange::only(s("blob"));
    let source = Source {
        store: 0,
        index: None,
    };
    let blob = user.done(transaction, Operation::Get { source, range });
    let Ok(Outcome::Record(Some((.., value)))) = blob else {
        panic!("{blob:?}")
    };
    assert_eq!(value.parts, [Arc::new(vec![7; 1000]), Arc::default()]);
    user.commit(transaction);
    // A new version is a new file in the same place, a deletion removes it.
    user.client.close(connection);
    let (connection, transaction, _) = user.upgrade("d", 4);
    user.client.change(transaction, create("g", None, true));
    user.done(transaction, put(2, None, "")).unwrap();
    user.commit_upgrade(transaction);
    user.client.close(connection);
    databases.flush();
    assert_eq!(folder.files().len(), 1);
    drop((user, databases));
    let user = User::new(&folder.databases());
    let (connection, schema) = user.opened("d");
    assert_eq!(schema.len(), 2);
    let transaction = user.begin(connection, &[2], true);
    let next = user.done(transaction, put(2, None, ""));
    assert_eq!(next, Ok(Outcome::Key(n(2.0))));
    user.commit(transaction);
    user.client.close(connection);
    user.client.delete(&user.key, &name("d"), 1);
    let deleted = Event::Deleted {
        request: 1,
        old_version: 4,
    };
    assert_eq!(user.event(), deleted);
    assert_eq!(folder.files().len(), 0);
}

#[test]
fn a_file_that_ends_early_keeps_whole_transactions() {
    let folder = Folder::new();
    let mut sizes = Vec::new();
    {
        let databases = folder.databases();
        let user = User::new(&databases);
        let connection = simple(&user, "d");
        let file = folder.files().remove(0);
        for number in 0..5 {
            sizes.push(fs::metadata(&file).unwrap().len());
            let transaction = user.begin(connection, &[0], true);
            for part in 0..3 {
                let key = f64::from(10 * number + part);
                user.put(transaction, 0, 100.0 + key, "i=1").unwrap();
            }
            user.commit(transaction);
        }
    }
    let file = folder.files().remove(0);
    let whole = fs::read(&file).unwrap();
    let read = |bytes: &[u8]| {
        fs::write(&file, bytes).unwrap();
        let databases = folder.databases();
        let user = User::new(&databases);
        user.open("d", None);
        let records = match user.event() {
            Event::Opened { connection, .. } => {
                let transaction = user.begin(connection, &[0], true);
                let count = user.all(transaction, 0, None).len();
                // The file takes new transactions after the cut.
                user.put(transaction, 0, 1e6, "").unwrap();
                user.commit(transaction);
                Some(count)
            }
            // The file has no use: a new database.
            Event::UpgradeNeeded { .. } => None,
            event => panic!("{event:?}"),
        };
        drop(user);
        databases.flush();
        if let Some(count) = records {
            let databases = folder.databases();
            let user = User::new(&databases);
            let (connection, _) = user.opened("d");
            let transaction = user.begin(connection, &[0], false);
            assert_eq!(user.all(transaction, 0, None).len(), count + 1);
        }
        records
    };
    let header = sizes[0] as usize;
    for cut in (header..=whole.len()).step_by(7).chain([whole.len()]) {
        let expected = sizes.iter().filter(|size| **size as usize <= cut).count() - 1;
        let expected = if cut == whole.len() { 5 } else { expected };
        assert_eq!(read(&whole[..cut]), Some(2 + 3 * expected), "{cut}");
    }
    // Damage anywhere gives fewer records or none, never a panic.
    for place in (0..whole.len()).step_by(5) {
        let mut bytes = whole.clone();
        bytes[place] ^= 0x55;
        let _ = read(&bytes);
        // The next round needs the file under this name.
        for other in folder.files() {
            if other != file {
                fs::remove_file(other).unwrap();
            }
        }
    }
    for cut in [0, 3, 8, 12, 30, header - 1] {
        let _ = read(&whole[..cut]);
        for other in folder.files() {
            fs::remove_file(other).unwrap();
        }
    }
    // A later format stays.
    fs::write(&file, b"swbidb99 something").unwrap();
    assert_eq!(User::new(&folder.databases()).upgrade("d", 1).2, 0);
    assert!(file.exists());
}

#[test]
fn a_file_does_not_grow_without_end() {
    let folder = Folder::new();
    let databases = folder.databases();
    let user = User::new(&databases);
    let connection = simple(&user, "d");
    let large = "x".repeat(200_000);
    for _ in 0..100 {
        let transaction = user.begin(connection, &[0], true);
        user.put(transaction, 0, 1.0, &large).unwrap();
        user.commit(transaction);
    }
    databases.flush();
    let size = fs::metadata(&folder.files()[0]).unwrap().len();
    assert!(size < 3 << 20, "{size}");
    drop((user, databases));
    let user = User::new(&folder.databases());
    let (connection, _) = user.opened("d");
    let transaction = user.begin(connection, &[0], true);
    assert_eq!(user.all(transaction, 0, None)[0], (1.0, large));
}

#[test]
fn clearing_removes_everything() {
    let folder = Folder::new();
    let databases = folder.databases();
    let (user, other) = (User::new(&databases), User::new(&databases));
    let connection = simple(&user, "d");
    let transaction = user.begin(connection, &[0], true);
    let waiting = user.begin(connection, &[0], true);
    other.open("d", Some(2));
    databases.clear();
    let asked = Event::VersionChange {
        connection,
        old_version: 1,
        new_version: Some(2),
    };
    assert_eq!(user.event(), asked);
    for transaction in [waiting, transaction] {
        let error = Some(Error::Closed);
        assert_eq!(user.event(), Event::Aborted { transaction, error });
    }
    assert_eq!(user.event(), Event::ForceClosed { connection });
    // The request that waited finds nothing.
    let (_, transaction, old) = other.upgrade_starts();
    assert_eq!(old, 0);
    databases.clear();
    let error = Some(Error::Closed);
    assert_eq!(other.event(), Event::Aborted { transaction, error });
    assert!(matches!(other.event(), Event::OpenFailed { .. }));
    databases.flush();
    assert_eq!(folder.files().len(), 0);
    assert_eq!(user.client.shared.lock().sizes(), (0, 0, 0));
    assert_eq!(databases.usage(&user.key).0, 0);
    // Before the first use too.
    simple(&user, "d");
    drop((user, other));
    databases.flush();
    // The browser ends at once. The lock holds back the report of the scan, and with many
    // files it shows if they go only after the flush.
    for number in 100..400 {
        fs::write(folder.0.join(format!("{number}.idb")), b"swbidb99").unwrap();
    }
    let databases = folder.databases();
    let done = {
        let mut core = databases.0.lock();
        core.clear();
        core.flush().unwrap()
    };
    done.recv().unwrap();
    assert_eq!(folder.files().len(), 0);
    // A request that came before the end of the scan finds nothing, and its file stays.
    let user = User::new(&databases);
    simple(&user, "d");
    drop((user, databases));
    let databases = folder.databases();
    let user = User::new(&databases);
    databases.clear();
    simple(&user, "d");
    databases.flush();
    assert_eq!(folder.files().len(), 1);
}

#[test]
fn a_file_that_one_start_cannot_read_is_not_lost() {
    let folder = Folder::new();
    let restart = |test: &dyn Fn(&User)| {
        let databases = folder.databases();
        test(&User::new(&databases));
        databases.flush();
    };
    let records = |user: &User| {
        let (connection, _) = user.opened("d");
        let transaction = user.begin(connection, &[0], false);
        user.all(transaction, 0, None).len()
    };
    restart(&|user| {
        simple(user, "d");
    });
    let old = folder.files().remove(0);
    let content = fs::read(&old).unwrap();
    // A folder in its place cannot be read. The page makes the database anew.
    let kept = folder.0.join("kept");
    fs::rename(&old, &kept).unwrap();
    fs::create_dir(&old).unwrap();
    restart(&|user| {
        let connection = simple(user, "d");
        let transaction = user.begin(connection, &[0], true);
        user.put(transaction, 0, 3.0, "").unwrap();
        user.commit(transaction);
    });
    fs::remove_dir(&old).unwrap();
    fs::rename(&kept, &old).unwrap();
    // Both can be read: the new one counts, and the old one is aside.
    let aside = old.with_extension("old");
    for _ in 0..2 {
        restart(&|user| assert_eq!(records(user), 3));
        assert!(!old.exists());
        assert_eq!(fs::read(&aside).unwrap(), content);
    }
    // It does not come back when the page deletes the database, and no later file takes
    // its number.
    restart(&|user| {
        user.client.delete(&user.key, &name("d"), 1);
        assert!(matches!(user.event(), Event::Deleted { .. }));
    });
    assert_eq!(folder.files(), [aside.as_path()]);
    restart(&|user| {
        assert_eq!(user.upgrade("d", 1).2, 0);
        simple(user, "e");
    });
    assert!(!old.exists());
    assert_eq!(fs::read(&aside).unwrap(), content);
    // The user removes it with the data of all sites.
    let databases = folder.databases();
    databases.clear();
    databases.flush();
    assert_eq!(folder.files().len(), 0);
}

#[test]
fn all_clients_of_a_database_wait_for_its_jobs() {
    let folder = Folder::new();
    let databases = folder.databases();
    let users = [(); 3].map(|()| User::new(&databases));
    let [user, other, idle] = &users;
    let connection = simple(user, "d");
    databases.flush();
    let waits = || [user, other, idle].map(|user| user.client.waits_for_disk());
    assert_eq!(waits(), [false; 3]);
    let (second, _) = other.opened("d");
    // The reports of the disk wait for the lock, so nothing ends in between.
    let check = |commands: &dyn Fn(&mut Core), expected: [bool; 3]| {
        let mut core = user.client.shared.lock();
        commands(&mut core);
        let ids = [user, other, idle].map(|user| user.client.id);
        assert_eq!(ids.map(|id| core.waits_for_disk(id)), expected);
    };
    // A transaction that waits for the one that is written.
    let first = user.begin(connection, &[0], true);
    user.put(first, 0, 3.0, "").unwrap();
    let waiting = other.begin(second, &[0], true);
    assert_eq!(waits(), [false; 3]);
    check(&|core| core.commit(first), [true, true, false]);
    assert_eq!(user.event(), Event::Completed { transaction: first });
    assert_eq!(waits(), [false; 3]);
    other.commit(waiting);
    drop(users);
    drop(databases);
    // Two requests for a database that is read.
    let databases = folder.databases();
    let users = [(); 3].map(|()| User::new(&databases));
    let [user, other, idle] = &users;
    idle.client.usage(&idle.key, 1);
    assert!(matches!(idle.event(), Event::Usage { .. }));
    let mut core = user.client.shared.lock();
    let ids = [user, other, idle].map(|user| user.client.id);
    for id in &ids[..2] {
        core.open(*id, &user.key, &name("d"), None, 1);
    }
    assert_eq!(ids.map(|id| core.waits_for_disk(id)), [true, true, false]);
    drop(core);
    for user in [user, other] {
        assert!(matches!(user.event(), Event::Opened { .. }));
        assert!(!user.client.waits_for_disk());
    }
}

#[test]
fn a_disk_that_fails_aborts_the_transaction() {
    let folder = Folder::new();
    // The place of the folder is a file.
    fs::write(&folder.0, b"").unwrap();
    let user = User::new(&folder.databases());
    let (_, transaction, _) = user.upgrade("d", 1);
    user.client.commit(transaction);
    let error = Some(Error::Unknown);
    assert_eq!(user.event(), Event::Aborted { transaction, error });
    assert!(matches!(user.event(), Event::OpenFailed { .. }));
    fs::remove_file(&folder.0).unwrap();
    // The file of a database goes while it is open.
    let connection = simple(&user, "d");
    remove_files(&folder.0);
    let transaction = user.begin(connection, &[0], true);
    user.put(transaction, 0, 1.0, "").unwrap();
    user.client.commit(transaction);
    let error = Some(Error::Unknown);
    assert_eq!(user.event(), Event::Aborted { transaction, error });
    let transaction = user.begin(connection, &[0], false);
    assert_eq!(user.all(transaction, 0, None)[0], (1.0, "i=5,6".to_owned()));
}

fn remove_files(folder: &Path) {
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn unused_databases_leave_the_memory() {
    let folder = Folder::new();
    let databases = folder.databases();
    let user = User::new(&databases);
    let large = "x".repeat(30 << 20);
    for text in ["a", "b", "c"] {
        let user = User::with_key(&databases, text);
        let connection = simple(&user, "d");
        let transaction = user.begin(connection, &[0], true);
        // The third storage key passes the budget of all.
        if user.put(transaction, 0, 1.0, &large).is_ok() {
            user.commit(transaction);
        }
    }
    let loaded = user.client.shared.lock().loaded_bytes();
    assert!(loaded < 65 << 20, "{loaded}");
    for text in ["a", "b"] {
        let user = User::with_key(&databases, text);
        let (connection, _) = user.opened("d");
        let transaction = user.begin(connection, &[0], false);
        assert_eq!(user.all(transaction, 0, None)[0].1.len(), large.len());
    }
}

#[test]
fn a_client_wakes_once_for_the_events_of_others() {
    let databases = Databases::in_memory(&Text, LIMITS);
    let user = User::new(&databases);
    let connection = simple(&user, "d");
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    let other = databases.client(Arc::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
    }));
    other.delete(&user.key, &name("d"), 1);
    other.open(&user.key, &name("d"), Some(1), 2);
    assert!(!other.has_events() && user.client.has_events());
    assert_eq!(wakes.load(Ordering::Relaxed), 0);
    user.event();
    user.client.close(connection);
    // The deletion and the start of the version change.
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    assert!(matches!(other.next_event(), Some(Event::Deleted { .. })));
    assert!(matches!(
        other.next_event(),
        Some(Event::UpgradeNeeded { .. })
    ));
    assert!(!other.waits_for_disk());
}

/// A database `d` of version 1 in `folder` with a unique index, and one record in it.
fn with_unique_index(user: &User) {
    let (connection, transaction, _) = user.upgrade("d", 1);
    user.client.change(transaction, create("s", None, false));
    user.client.change(transaction, index(0, "i", false, true));
    user.put(transaction, 0, 1.0, "i=5").unwrap();
    user.commit_upgrade(transaction);
    user.client.close(connection);
}

/// Checks that `d` is as [`with_unique_index`] made it, in a version change that aborts.
fn has_unique_index(user: &User) {
    let (_, transaction, old) = user.upgrade("d", 9);
    assert_eq!(old, 1);
    let schema = user.client.shared.lock().schema_of("d");
    let index = schema.store_by_id(0).unwrap().indexes.values().next();
    let index = index.expect("the index is there").id;
    let expected = texts(&[(5.0, "i=5")]);
    assert_eq!(user.all(transaction, 0, Some(index)), expected);
    assert!(constraint(&user.put(transaction, 0, 2.0, "i=5")));
    user.client.abort(transaction);
    assert!(matches!(user.event(), Event::Aborted { .. }));
    assert!(matches!(user.event(), Event::OpenFailed { .. }));
}

#[test]
fn a_version_change_that_the_disk_refuses_leaves_everything() {
    for skip in 0.. {
        let folder = Folder::new();
        let user = User::new(&folder.databases());
        with_unique_index(&user);
        let (_, transaction, _) = user.upgrade("d", 2);
        let change = Change::DeleteIndex(0, name("i"));
        user.client.change(transaction, change);
        user.client.change(transaction, create("t", None, false));
        faults::set(&folder.0, skip, 1);
        user.client.commit(transaction);
        // A fast disk can be done before the question.
        assert!(user.client.waits_for_disk() || user.client.has_events());
        let ended = user.event();
        assert!(!user.client.waits_for_disk());
        if faults::end(&folder.0) == 1 {
            assert_eq!(ended, Event::Completed { transaction });
            assert!(skip > 5, "{skip} steps");
            break;
        }
        let error = Some(Error::Quota);
        assert_eq!(ended, Event::Aborted { transaction, error });
        assert!(matches!(user.event(), Event::OpenFailed { .. }));
        has_unique_index(&user);
        drop(user);
        has_unique_index(&User::new(&folder.databases()));
    }
}

#[test]
fn a_transaction_that_the_disk_refuses_leaves_everything() {
    for skip in 0.. {
        let folder = Folder::new();
        let databases = folder.databases();
        let user = User::new(&databases);
        let connection = simple(&user, "d");
        let write = |key| {
            let transaction = user.client.begin(connection, vec![0], true, true).unwrap();
            user.put(transaction, 0, key, "").unwrap();
            user.client.commit(transaction);
            (transaction, user.event())
        };
        faults::set(&folder.0, skip, 1);
        let (transaction, ended) = write(100.0);
        let worked = faults::end(&folder.0) == 1;
        let error = Some(Error::Quota);
        let expected = if worked {
            Event::Completed { transaction }
        } else {
            Event::Aborted { transaction, error }
        };
        assert_eq!(ended, expected);
        // The next one works, and is behind whole frames.
        let (transaction, ended) = write(101.0);
        assert_eq!(ended, Event::Completed { transaction });
        databases.flush();
        drop((user, databases));
        let user = User::new(&folder.databases());
        let (connection, _) = user.opened("d");
        let transaction = user.begin(connection, &[0], false);
        let keys: Vec<f64> = (user.all(transaction, 0, None).iter())
            .map(|(key, _)| *key)
            .filter(|key| *key >= 100.0)
            .collect();
        assert_eq!(keys.contains(&100.0), worked);
        assert!(keys.contains(&101.0));
        if worked {
            assert!(skip > 1, "{skip} steps");
            break;
        }
    }
}

#[test]
fn a_file_that_stays_is_no_deleted_database() {
    let folder = Folder::new();
    let databases = folder.databases();
    let user = User::new(&databases);
    let connection = simple(&user, "d");
    user.client.close(connection);
    // Neither the removal nor the way around it works.
    faults::set(&folder.0, 0, 2);
    user.client.delete(&user.key, &name("d"), 7);
    let error = Error::Quota;
    assert_eq!(user.event(), Event::OpenFailed { request: 7, error });
    assert_eq!(faults::end(&folder.0), 0);
    // It is as before.
    let (connection, _) = user.opened("d");
    let transaction = user.begin(connection, &[0], true);
    user.put(transaction, 0, 50.0, "").unwrap();
    user.commit(transaction);
    user.client.close(connection);
    // An empty file is no database.
    faults::set(&folder.0, 0, 1);
    user.client.delete(&user.key, &name("d"), 8);
    let deleted = Event::Deleted {
        request: 8,
        old_version: 1,
    };
    assert_eq!(user.event(), deleted);
    assert_eq!(folder.files().len(), 1);
    drop((user, databases));
    let user = User::new(&folder.databases());
    assert_eq!(user.upgrade("d", 1).2, 0);
}

#[test]
fn files_of_a_later_format_stay() {
    let folder = Folder::new();
    fs::create_dir(&folder.0).unwrap();
    let later = folder.0.join("3.idb");
    fs::write(&later, b"swbidb99 from the future").unwrap();
    // A file that cannot be read has a number too, and other names have none.
    let unreadable = folder.0.join("7.idb");
    fs::create_dir(&unreadable).unwrap();
    for other in ["09.idb", "18446744073709551615.idb", "x.idb", "20.txt"] {
        fs::write(folder.0.join(other), b"swbidb99").unwrap();
    }
    let databases = folder.databases();
    let user = User::new(&databases);
    for text in ["a", "b", "c", "d"] {
        simple(&user, text);
    }
    databases.flush();
    assert_eq!(fs::read(&later).unwrap(), b"swbidb99 from the future");
    assert!(unreadable.is_dir());
    for number in 8..12 {
        assert!(folder.0.join(format!("{number}.idb")).is_file(), "{number}");
    }
    // A file that came after the scan is safe too.
    fs::write(folder.0.join("12.idb"), b"mine").unwrap();
    let (_, transaction, _) = user.upgrade("e", 1);
    user.client.commit(transaction);
    assert!(matches!(user.event(), Event::Aborted { .. }));
    assert!(matches!(user.event(), Event::OpenFailed { .. }));
    assert_eq!(fs::read(folder.0.join("12.idb")).unwrap(), b"mine");
    simple(&user, "e");
    // The user removes the data of all sites, also what this browser cannot read.
    databases.clear();
    databases.flush();
    let left: Vec<_> = (folder.files().iter())
        .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    let others = [
        "09.idb",
        "18446744073709551615.idb",
        "20.txt",
        "7.idb",
        "x.idb",
    ];
    assert_eq!(left, others);
}

#[test]
fn a_frame_with_an_unknown_change_counts_as_a_whole() {
    let folder = Folder::new();
    let databases = folder.databases();
    let user = User::new(&databases);
    let connection = simple(&user, "d");
    let transaction = user.begin(connection, &[0], false);
    let before = user.all(transaction, 0, None);
    databases.flush();
    drop((user, databases));
    let mut frame = Writer::default();
    frame.record(0, &Key::number(70.0).unwrap(), &value("late"));
    frame.0.push(99);
    let mut bytes = u32::try_from(frame.0.len()).unwrap().to_le_bytes().to_vec();
    bytes.extend(crc32fast::hash(&frame.0).to_le_bytes());
    bytes.extend(&frame.0);
    let file = folder.files().remove(0);
    let whole = fs::read(&file).unwrap();
    fs::write(&file, [whole, bytes].concat()).unwrap();
    let user = User::new(&folder.databases());
    let (connection, _) = user.opened("d");
    let transaction = user.begin(connection, &[0], false);
    assert_eq!(user.all(transaction, 0, None), before);
}

#[test]
fn the_first_question_waits_for_the_folder() {
    let folder = Folder::new();
    let databases = folder.databases();
    simple(&User::new(&databases), "d");
    let used = databases.usage("https://a.test").0;
    databases.flush();
    drop(databases);
    let user = User::new(&folder.databases());
    user.client.usage(&user.key, 5);
    let Event::Usage {
        request,
        used: found,
        quota,
    } = user.event()
    else {
        panic!("no answer");
    };
    assert_eq!((request, quota), (5, LIMITS.storage_key));
    // Before a database is read, the size of its file counts.
    assert!(found > 0 && found < 2 * used, "{found} {used}");
    assert!(!user.client.waits_for_disk());
}

#[test]
fn a_transaction_cannot_note_keys_without_end() {
    let databases = Databases::in_memory(&Text, LIMITS);
    let user = User::new(&databases);
    let connection = simple(&user, "d");
    let transaction = user.begin(connection, &[0], true);
    let text: Vec<u16> = vec![u16::from(b'k'); 1 << 20];
    let mut refused = None;
    for number in 0..400_u32 {
        let mut writer = KeyWriter::default();
        writer.string(&[&text[..], &[number as u16 + 1]].concat());
        let key = writer.finish().unwrap();
        let operation = put(0, Some(key.clone()), "");
        if let Err(error) = user.done(transaction, operation) {
            refused = Some((number, error));
            break;
        }
        let range = KeyRange::only(key);
        let operation = Operation::Delete { store: 0, range };
        user.done(transaction, operation).unwrap();
    }
    let (number, error) = refused.expect("a limit");
    assert_eq!(error, Error::Quota);
    // Twice the budget of the storage key.
    assert!((120..=130).contains(&number), "{number}");
    user.client.abort(transaction);
    assert!(matches!(user.event(), Event::Aborted { .. }));
}
