//! The state behind the lock: databases, connections, transactions and the queues between
//! them.
//!
//! - Requests to open or delete a database wait in the queue of its name ("connection
//!   queue"), one at a time.
//! - A transaction waits for its stores: each store has a queue in the order of creation;
//!   a writer needs it alone, readers share it ("transaction scheduling",
//!   <https://w3c.github.io/IndexedDB/#transaction-scheduling>). The end of a transaction
//!   looks only at the heads of the queues, not at all transactions.
//! - A transaction runs its requests when it has all its stores. The results wait in the
//!   queue of the client; when they hold [`MAX_HELD`] bytes, the requests wait until the
//!   client took some.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use crate::disk::{Disk, Found, Identity, Job, Loaded, Report, Snapshot, Writer};
use crate::schema::{Schema, StoreId, index_size, store_size};
use crate::store::{Put, Step, StoreData, StoreUndo};
use crate::value::{Name, ValueOps};
use crate::{Change, Error, Event, EventQueue, Operation, Outcome, Wake};

type ReportTo = Arc<dyn Fn(Report) + Send + Sync>;

/// The bytes of results that wait for a client before its requests stop.
const MAX_HELD: usize = 32 << 20;
/// The bytes of requests of one client that wait for their transactions.
const MAX_QUEUED: usize = 256 << 20;
/// The stores in the scopes of all transactions of one client that did not end.
const MAX_SCOPES: usize = 1 << 21;
/// The bytes of databases without connections that stay in memory beside their files.
const MAX_CACHED: u64 = 64 << 20;
/// What a database, a request and a result cost beside their bytes.
const DATABASE_COST: usize = 1024;
const REQUEST_COST: usize = 256;
/// The outdated bytes that a file can have beside as many bytes as the records take.
const MAX_OUTDATED: u64 = 1 << 20;

/// How much the databases hold.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The most bytes of one storage key.
    pub storage_key: u64,
    /// The most bytes of all.
    pub total: u64,
    /// The most bytes of databases with files that are in memory at a time.
    pub loaded: u64,
}

#[derive(Default)]
struct ClientState {
    wake: Option<Wake>,
    events: EventQueue,
    /// The bytes of `events`.
    held: usize,
    /// The bytes of the requests that wait.
    queued: usize,
    /// The stores in the scopes of its transactions.
    scopes: usize,
    /// Whether `wake` ran since the last event was taken.
    woken: bool,
    /// Transactions that wait until the client takes results.
    stalled: VecDeque<u64>,
    connections: BTreeSet<u64>,
    /// The databases that it asked to open or delete, with the number of requests.
    asked: BTreeMap<u64, usize>,
    /// The databases in which it has transactions, with their number.
    live: BTreeMap<u64, usize>,
    /// Its questions that wait for the scan of the folder.
    questions: usize,
}

struct Connection {
    client: u64,
    database: u64,
    transactions: BTreeSet<u64>,
    /// "close pending flag".
    closing: bool,
}

/// A request to open (`Some(version)` or the one there is) or to delete a database.
struct OpenRequest {
    client: u64,
    request: u64,
    kind: OpenKind,
}

#[derive(Clone, Copy)]
enum OpenKind {
    Open(Option<u64>),
    Delete,
}

/// A question of a client about the databases of a storage key.
#[derive(Clone, Copy)]
enum Question {
    List,
    Usage,
}

/// A job of the disk that clients wait for, as its report names it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Awaited {
    /// The transaction is written.
    Written(u64),
    /// The database is read or removed.
    Database(u64),
}

/// How far the first request of a database is.
enum Stage {
    Idle,
    /// The disk or a version change works for it.
    Busy,
    /// The connections that did not yet handle their `versionchange` event.
    Asking(BTreeSet<u64>),
    /// It waits until the other connections close.
    Blocked,
}

/// The queue of a store.
#[derive(Default)]
struct StoreLock {
    /// The transactions that wait, and whether they write.
    waiting: BTreeMap<u64, bool>,
    readers: usize,
    writer: bool,
}

struct Database {
    storage_key: Arc<str>,
    name: Name,
    /// The version that is committed, 0 if the database does not exist yet.
    version: u64,
    /// The stores, `None` while they are only on the disk.
    data: Option<Data>,
    /// Its bytes in the budget.
    size: u64,
    file: Option<u64>,
    requests: VecDeque<OpenRequest>,
    stage: Stage,
    connections: BTreeSet<u64>,
    locks: BTreeMap<StoreId, StoreLock>,
    /// Its place in the list of the databases that can leave the memory.
    unused: Option<u64>,
    /// Whether the file is written whole now, so that it is not asked for twice.
    compacting: bool,
}

#[derive(Default)]
struct Data {
    schema: Arc<Schema>,
    stores: BTreeMap<StoreId, StoreData>,
}

#[derive(PartialEq)]
enum State {
    /// The transaction waits for its stores or takes requests.
    Live,
    /// No request follows.
    Committing,
    /// The disk writes it.
    Writing,
}

struct Transaction {
    client: u64,
    connection: u64,
    database: u64,
    write: bool,
    strict: bool,
    scope: Vec<StoreId>,
    /// The stores that it waits for.
    blocked: usize,
    state: State,
    requests: VecDeque<(u64, Operation, usize)>,
    undo: BTreeMap<StoreId, StoreUndo>,
    /// The bytes that `undo` holds.
    undo_size: usize,
    upgrade: Option<Upgrade>,
    /// Whether it is in the list of transactions that wait for their client.
    stalled: bool,
}

/// What a version change needs to go back.
struct Upgrade {
    request: u64,
    version: u64,
    schema: Arc<Schema>,
    deleted: Vec<(StoreId, StoreData)>,
}

/// The disk: started at the first use.
struct Backing {
    dir: PathBuf,
    disk: Option<Disk>,
    /// Whether the databases of the folder are known.
    ready: bool,
    /// Whether all databases go as soon as they are known.
    clear: bool,
    next_file: u64,
}

pub(crate) struct Core {
    ops: &'static dyn ValueOps,
    limits: Limits,
    report: ReportTo,
    backing: Option<Backing>,
    clients: BTreeMap<u64, ClientState>,
    databases: BTreeMap<u64, Database>,
    names: BTreeMap<(Arc<str>, Name), u64>,
    connections: BTreeMap<u64, Connection>,
    transactions: BTreeMap<u64, Transaction>,
    /// Questions of clients with their storage keys and numbers, until the folder is read.
    questions: Vec<(u64, Arc<str>, u64, Question)>,
    /// The jobs of the disk that clients wait for, with their databases.
    awaited: HashMap<Awaited, u64>,
    /// The databases with such jobs, with the number of jobs.
    busy: BTreeMap<u64, usize>,
    usage: HashMap<Arc<str>, u64>,
    total: u64,
    /// The bytes of the databases with files that are in memory.
    loaded: u64,
    /// Databases with files and without connections, the one that was used longest ago
    /// first.
    unused: BTreeMap<u64, u64>,
    /// Transactions that can run now.
    ready: VecDeque<u64>,
    /// Whether [`Core::run`] works on `ready`.
    running: bool,
    next: u64,
    caller: u64,
    wakes: Vec<Wake>,
}

impl Core {
    pub(crate) fn new(
        ops: &'static dyn ValueOps,
        limits: Limits,
        dir: Option<PathBuf>,
        report: ReportTo,
    ) -> Core {
        Core {
            ops,
            limits,
            report,
            backing: dir.map(|dir| Backing {
                dir,
                disk: None,
                ready: false,
                clear: false,
                next_file: 1,
            }),
            clients: BTreeMap::new(),
            databases: BTreeMap::new(),
            names: BTreeMap::new(),
            connections: BTreeMap::new(),
            transactions: BTreeMap::new(),
            questions: Vec::new(),
            awaited: HashMap::new(),
            busy: BTreeMap::new(),
            usage: HashMap::new(),
            total: 0,
            loaded: 0,
            unused: BTreeMap::new(),
            ready: VecDeque::new(),
            running: false,
            next: 1,
            caller: 0,
            wakes: Vec::new(),
        }
    }

    fn new_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    // ----- Clients and events -----

    pub(crate) fn take_wakes(&mut self) -> Vec<Wake> {
        self.caller = 0;
        std::mem::take(&mut self.wakes)
    }

    pub(crate) fn set_caller(&mut self, client: u64) {
        self.caller = client;
    }

    pub(crate) fn add_client(&mut self, wake: Wake) -> u64 {
        let id = self.new_id();
        let client = ClientState {
            wake: Some(wake),
            ..ClientState::default()
        };
        self.clients.insert(id, client);
        id
    }

    pub(crate) fn remove_client(&mut self, id: u64) {
        let Some(client) = self.clients.remove(&id) else {
            return;
        };
        for connection in client.connections {
            self.drop_connection(connection);
        }
        for database in client.asked.into_keys() {
            self.advance(database);
        }
    }

    /// Closes a connection whose client or document is gone: what is not yet committed
    /// aborts.
    fn drop_connection(&mut self, id: u64) {
        let Some(connection) = self.connections.get(&id) else {
            return;
        };
        for transaction in connection.transactions.clone() {
            let writing = (self.transactions.get(&transaction))
                .is_some_and(|transaction| transaction.state == State::Writing);
            if !writing {
                self.abort(transaction, None);
            }
        }
        self.close(id);
    }

    fn send(&mut self, client: u64, event: Event) {
        let Some(state) = self.clients.get_mut(&client) else {
            return;
        };
        let size = REQUEST_COST + event_size(&event);
        state.held += size;
        state.events.push_back((event, size));
        if client != self.caller && !state.woken {
            state.woken = true;
            self.wakes.extend(state.wake.clone());
        }
    }

    pub(crate) fn next_event(&mut self, client: u64) -> Option<Event> {
        let state = self.clients.get_mut(&client)?;
        let Some((event, size)) = state.events.pop_front() else {
            state.woken = false;
            return None;
        };
        state.held -= size;
        while let Some(state) = self.clients.get_mut(&client)
            && state.held < MAX_HELD
            && let Some(transaction) = state.stalled.pop_front()
        {
            if let Some(transaction) = self.transactions.get_mut(&transaction) {
                transaction.stalled = false;
            }
            self.run(transaction);
        }
        if let Some(state) = self.clients.get_mut(&client)
            && state.events.is_empty()
        {
            state.woken = false;
        }
        Some(event)
    }

    pub(crate) fn has_events(&self, client: u64) -> bool {
        (self.clients.get(&client)).is_some_and(|state| !state.events.is_empty())
    }

    /// Whether the client waits for the disk: a job works on a database in which it has
    /// requests or transactions, whichever client the job is for. A page asks at each turn
    /// of its loop, so this looks at nothing while no job runs.
    pub(crate) fn waits_for_disk(&self, client: u64) -> bool {
        let Some(state) = self.clients.get(&client) else {
            return false;
        };
        if !self.is_ready() && (!state.asked.is_empty() || state.questions > 0) {
            return true;
        }
        !self.busy.is_empty()
            && (state.asked.keys().chain(state.live.keys())).any(|id| self.busy.contains_key(id))
    }

    // ----- The disk -----

    fn is_ready(&self) -> bool {
        self.backing.as_ref().is_none_or(|backing| backing.ready)
    }

    /// Starts the thread of the disk at the first use. Without it the databases stay in
    /// memory.
    fn start(&mut self) {
        let Some(backing) = &mut self.backing else {
            return;
        };
        if backing.disk.is_some() {
            return;
        }
        let report = self.report.clone();
        match Disk::start(backing.dir.clone(), self.ops, move |done| report(done)) {
            Ok(disk) => {
                disk.send(Job::Scan);
                backing.disk = Some(disk);
            }
            Err(error) => {
                log::warn!("IndexedDB: no thread for the disk: {error}");
                self.backing = None;
            }
        }
    }

    fn job(&self, job: Job) {
        if let Some(disk) = self.backing.as_ref().and_then(|b| b.disk.as_ref()) {
            disk.send(job);
        }
    }

    /// Gives the disk a job for `database` that clients wait for until its report comes.
    fn job_for(&mut self, database: u64, awaited: Awaited, job: Job) {
        if self.awaited.insert(awaited, database).is_none() {
            *self.busy.entry(database).or_default() += 1;
        }
        self.job(job);
    }

    /// The report of a job came.
    fn arrived(&mut self, awaited: Awaited) {
        if let Some(database) = self.awaited.remove(&awaited) {
            count_down(&mut self.busy, database);
        }
    }

    pub(crate) fn flush(&self) -> Option<Receiver<()>> {
        Some(self.backing.as_ref()?.disk.as_ref()?.flush())
    }

    pub(crate) fn receive(&mut self, report: Report) {
        match report {
            Report::Scanned { found, last } => self.scanned(found, last),
            Report::Loaded { token, result } => {
                self.arrived(Awaited::Database(token));
                self.database_loaded(token, result);
            }
            Report::Written { token, result } => {
                self.arrived(Awaited::Written(token));
                if self.transactions.contains_key(&token) {
                    self.transaction_written(token, result);
                } else if let Some(database) = self.databases.get_mut(&token) {
                    database.compacting = false;
                }
            }
            // Nobody waits for a file that was removed because it is damaged.
            Report::Removed { token: 0, .. } => {}
            Report::Removed {
                token,
                file,
                result,
            } => {
                self.arrived(Awaited::Database(token));
                match result {
                    Ok(()) => self.finish_delete(token),
                    Err(error) => {
                        if let Some(database) = self.databases.get_mut(&token) {
                            database.file = Some(file);
                            self.finish_request(token, |request| Event::OpenFailed {
                                request,
                                error,
                            });
                        }
                    }
                }
                self.advance(token);
            }
        }
    }

    fn scanned(&mut self, mut found: Vec<Found>, last: u64) {
        let clear = match &mut self.backing {
            Some(backing) => {
                backing.ready = true;
                backing.next_file = backing.next_file.max(last + 1);
                std::mem::take(&mut backing.clear)
            }
            None => false,
        };
        if clear {
            // The disk removes them after the scan.
            found.clear();
        }
        for (file, identity, size) in found {
            let id = self.database(&identity.storage_key, &identity.name);
            if let Some(database) = self.databases.get_mut(&id) {
                database.version = identity.version;
                database.file = Some(file);
            }
            self.charge(id, size as i64);
        }
        for id in self.databases.keys().copied().collect::<Vec<_>>() {
            self.advance(id);
        }
        for (client, storage_key, request, question) in std::mem::take(&mut self.questions) {
            if let Some(client) = self.clients.get_mut(&client) {
                client.questions -= 1;
            }
            self.answer(client, &storage_key, request, question);
        }
    }

    fn database_loaded(&mut self, id: u64, result: Result<Option<Loaded>, Error>) {
        let Some(database) = self.databases.get_mut(&id) else {
            return;
        };
        database.stage = Stage::Idle;
        match result {
            Ok(Some(loaded)) => {
                database.data = Some(Data {
                    schema: Arc::new(loaded.schema),
                    stores: loaded.stores,
                });
                let size = database.whole_size() as i64 - database.size as i64;
                self.loaded += database.size;
                self.charge(id, size);
                self.compact(id, loaded.file_size);
            }
            Ok(None) => {
                log::warn!("IndexedDB: a damaged database goes");
                let file = database.file.take();
                database.version = 0;
                let size = database.size as i64;
                self.charge(id, -size);
                if let Some(file) = file {
                    self.job(Job::Remove { token: 0, file });
                }
            }
            Err(error) => {
                // The next request can try again.
                self.finish_request(id, |request| Event::OpenFailed { request, error });
            }
        }
        self.advance(id);
    }

    // ----- The budget -----

    pub(crate) fn usage(&self, storage_key: &str) -> (u64, u64) {
        let used = self.usage.get(storage_key).copied().unwrap_or(0);
        (used, self.limits.storage_key)
    }

    /// Adds `change` bytes to the budgets of a database.
    fn charge(&mut self, id: u64, change: i64) {
        let Some(database) = self.databases.get_mut(&id) else {
            return;
        };
        let add = |value: &mut u64| *value = value.saturating_add_signed(change);
        if change != 0 {
            add(&mut database.size);
            add(&mut self.total);
            if database.data.is_some() && self.backing.is_some() {
                add(&mut self.loaded);
            }
            let used = self.usage.entry(database.storage_key.clone()).or_default();
            add(used);
            if *used == 0 {
                self.usage.remove(&database.storage_key);
            }
        }
    }

    /// The bytes that a database may still add.
    fn budget(&self, id: u64) -> usize {
        let Some(database) = self.databases.get(&id) else {
            return 0;
        };
        let used = self.usage.get(&database.storage_key).copied().unwrap_or(0);
        let left = (self.limits.storage_key.saturating_sub(used))
            .min(self.limits.total.saturating_sub(self.total));
        usize::try_from(left).unwrap_or(usize::MAX)
    }

    // ----- Databases and their requests -----

    /// The number of a database, which is made with version 0 if there is none.
    fn database(&mut self, storage_key: &Arc<str>, name: &Name) -> u64 {
        if let Some(&id) = self.names.get(&(storage_key.clone(), name.clone())) {
            return id;
        }
        let id = self.new_id();
        self.names.insert((storage_key.clone(), name.clone()), id);
        self.databases.insert(
            id,
            Database {
                storage_key: storage_key.clone(),
                name: name.clone(),
                version: 0,
                data: None,
                size: 0,
                file: None,
                requests: VecDeque::new(),
                stage: Stage::Idle,
                connections: BTreeSet::new(),
                locks: BTreeMap::new(),
                unused: None,
                compacting: false,
            },
        );
        id
    }

    pub(crate) fn open(
        &mut self,
        client: u64,
        storage_key: &Arc<str>,
        name: &Name,
        version: Option<u64>,
        request: u64,
    ) {
        self.ask(client, storage_key, name, request, OpenKind::Open(version));
    }

    pub(crate) fn delete(
        &mut self,
        client: u64,
        storage_key: &Arc<str>,
        name: &Name,
        request: u64,
    ) {
        self.ask(client, storage_key, name, request, OpenKind::Delete);
    }

    fn ask(&mut self, client: u64, key: &Arc<str>, name: &Name, request: u64, kind: OpenKind) {
        self.start();
        let id = self.database(key, name);
        if let Some(database) = self.databases.get_mut(&id) {
            if let Some(unused) = database.unused.take() {
                self.unused.remove(&unused);
            }
            database.requests.push_back(OpenRequest {
                client,
                request,
                kind,
            });
        }
        if let Some(client) = self.clients.get_mut(&client) {
            *client.asked.entry(id).or_default() += 1;
        }
        self.advance(id);
    }

    pub(crate) fn list(&mut self, client: u64, storage_key: &Arc<str>, request: u64) {
        self.question(client, storage_key, request, Question::List);
    }

    pub(crate) fn ask_usage(&mut self, client: u64, storage_key: &Arc<str>, request: u64) {
        self.question(client, storage_key, request, Question::Usage);
    }

    /// Answers a question, as soon as it is known what is on the disk.
    fn question(&mut self, client: u64, key: &Arc<str>, request: u64, question: Question) {
        self.start();
        if self.is_ready() {
            self.answer(client, key, request, question);
        } else {
            if let Some(client) = self.clients.get_mut(&client) {
                client.questions += 1;
            }
            (self.questions).push((client, key.clone(), request, question));
        }
    }

    fn answer(&mut self, client: u64, key: &Arc<str>, request: u64, question: Question) {
        match question {
            Question::List => self.answer_list(client, key, request),
            Question::Usage => {
                let (used, quota) = self.usage(key);
                let event = Event::Usage {
                    request,
                    used,
                    quota,
                };
                self.send(client, event);
            }
        }
    }

    fn answer_list(&mut self, client: u64, storage_key: &Arc<str>, request: u64) {
        let first = (storage_key.clone(), Name::default());
        let databases = (self.names.range(first..))
            .take_while(|((key, _), _)| key == storage_key)
            .filter_map(|((_, name), id)| Some((name.clone(), self.databases.get(id)?.version)))
            .filter(|(_, version)| *version > 0)
            .collect();
        self.send(client, Event::List { request, databases });
    }

    /// Works on the requests of a database as far as it can.
    fn advance(&mut self, id: u64) {
        if !self.is_ready() {
            return;
        }
        while let Some(database) = self.databases.get_mut(&id) {
            let Some(request) = database.requests.front() else {
                self.settle(id);
                return;
            };
            let (client, number) = (request.client, request.request);
            let new_version = match request.kind {
                OpenKind::Open(version) => version,
                OpenKind::Delete => None,
            };
            if matches!(database.stage, Stage::Busy) {
                return;
            }
            if !self.clients.contains_key(&client) {
                database.stage = Stage::Idle;
                database.requests.pop_front();
                continue;
            }
            match &database.stage {
                Stage::Asking(asked) if !asked.is_empty() => return,
                Stage::Asking(_) if !database.connections.is_empty() => {
                    database.stage = Stage::Blocked;
                    let old_version = database.version;
                    let event = Event::Blocked {
                        request: number,
                        old_version,
                        new_version,
                    };
                    self.send(client, event);
                    return;
                }
                Stage::Blocked if !database.connections.is_empty() => return,
                Stage::Asking(_) | Stage::Blocked => self.perform(id),
                Stage::Idle | Stage::Busy => self.start_request(id),
            }
        }
    }

    /// Ends the first request of a database with an event.
    fn finish_request(&mut self, id: u64, event: impl FnOnce(u64) -> Event) {
        let Some(database) = self.databases.get_mut(&id) else {
            return;
        };
        database.stage = Stage::Idle;
        let Some(request) = database.requests.pop_front() else {
            return;
        };
        if let Some(client) = self.clients.get_mut(&request.client) {
            count_down(&mut client.asked, id);
        }
        self.send(request.client, event(request.request));
    }

    /// The first steps of "open a database" and "delete a database".
    fn start_request(&mut self, id: u64) {
        let Some(database) = self.databases.get_mut(&id) else {
            return;
        };
        let Some(request) = database.requests.front() else {
            return;
        };
        let existing = database.version;
        let new_version = match request.kind {
            OpenKind::Delete if existing == 0 => {
                self.finish_request(id, |request| Event::Deleted {
                    request,
                    old_version: 0,
                });
                return;
            }
            OpenKind::Delete => None,
            OpenKind::Open(version) => {
                let client = request.client;
                if database.data.is_none() {
                    if let Some(file) = database.file {
                        let size = database.size;
                        if self.loaded.saturating_add(size) > self.limits.loaded {
                            self.unload(self.limits.loaded.saturating_sub(size));
                            if self.loaded > 0
                                && self.loaded.saturating_add(size) > self.limits.loaded
                            {
                                self.finish_request(id, |request| Event::OpenFailed {
                                    request,
                                    error: Error::Quota,
                                });
                                return;
                            }
                        }
                        if let Some(database) = self.databases.get_mut(&id) {
                            database.stage = Stage::Busy;
                        }
                        let job = Job::Load { token: id, file };
                        self.job_for(id, Awaited::Database(id), job);
                        return;
                    }
                    database.data = Some(Data::default());
                }
                let requested = version.unwrap_or(existing.max(1));
                if requested < existing {
                    let error = Error::Version {
                        requested,
                        existing,
                    };
                    self.finish_request(id, |request| Event::OpenFailed { request, error });
                    return;
                }
                if requested == existing {
                    let schema = database.schema();
                    let connection = self.connect(client, id);
                    self.finish_request(id, |request| Event::Opened {
                        request,
                        connection,
                        version: existing,
                        schema,
                    });
                    return;
                }
                Some(requested)
            }
        };
        // "Fire a version change event" at the open connections.
        let open: Vec<(u64, u64)> = (database.connections.iter())
            .filter_map(|id| Some((*id, self.connections.get(id)?)))
            .filter(|(_, connection)| !connection.closing)
            .map(|(id, connection)| (id, connection.client))
            .collect();
        database.stage = Stage::Asking(open.iter().map(|(id, _)| *id).collect());
        for (connection, client) in open {
            let event = Event::VersionChange {
                connection,
                old_version: existing,
                new_version,
            };
            self.send(client, event);
        }
    }

    pub(crate) fn version_change_handled(&mut self, connection: u64) {
        let Some(database) = self.connections.get(&connection).map(|c| c.database) else {
            return;
        };
        if let Some(Database {
            stage: Stage::Asking(asked),
            ..
        }) = self.databases.get_mut(&database)
            && asked.remove(&connection)
        {
            self.advance(database);
        }
    }

    /// The other connections are closed: starts the version change or the deletion.
    fn perform(&mut self, id: u64) {
        let budget = self.budget(id);
        let Some(database) = self.databases.get_mut(&id) else {
            return;
        };
        let Some(request) = database.requests.front() else {
            return;
        };
        let (client, number, kind) = (request.client, request.request, request.kind);
        database.stage = Stage::Busy;
        let version = match kind {
            OpenKind::Open(version) => version.unwrap_or(1),
            OpenKind::Delete => {
                match database.file.take() {
                    Some(file) => {
                        let job = Job::Remove { token: id, file };
                        self.job_for(id, Awaited::Database(id), job);
                    }
                    None => self.finish_delete(id),
                }
                return;
            }
        };
        let old_version = database.version;
        let schema = database.schema();
        if old_version == 0 {
            let size = database.whole_size();
            if size > budget {
                database.data = None;
                self.finish_request(id, |request| Event::OpenFailed {
                    request,
                    error: Error::Quota,
                });
                return;
            }
            self.charge(id, size as i64);
        }
        let connection = self.connect(client, id);
        let transaction = self.new_id();
        if let Some(connection) = self.connections.get_mut(&connection) {
            connection.transactions.insert(transaction);
        }
        self.add_transaction(
            transaction,
            Transaction {
                client,
                connection,
                database: id,
                write: true,
                strict: false,
                scope: Vec::new(),
                blocked: 0,
                state: State::Live,
                requests: VecDeque::new(),
                undo: BTreeMap::new(),
                undo_size: 0,
                upgrade: Some(Upgrade {
                    request: number,
                    version,
                    schema: schema.clone(),
                    deleted: Vec::new(),
                }),
                stalled: false,
            },
        );
        self.send(
            client,
            Event::UpgradeNeeded {
                request: number,
                connection,
                transaction,
                old_version,
                new_version: version,
                schema,
            },
        );
    }

    /// The database of the first request, a deletion, is gone from the disk.
    fn finish_delete(&mut self, id: u64) {
        let Some(database) = self.databases.get_mut(&id) else {
            return;
        };
        let old_version = std::mem::take(&mut database.version);
        let size = database.size as i64;
        self.charge(id, -size);
        if let Some(database) = self.databases.get_mut(&id) {
            database.data = None;
        }
        self.finish_request(id, |request| Event::Deleted {
            request,
            old_version,
        });
    }

    /// A database without requests: it goes if it does not exist, and can leave the memory
    /// if it has a file and no connections.
    fn settle(&mut self, id: u64) {
        let Some(database) = self.databases.get_mut(&id) else {
            return;
        };
        if !database.connections.is_empty() {
            return;
        }
        if database.version == 0 {
            let size = database.size as i64;
            self.charge(id, -size);
            if let Some(database) = self.databases.remove(&id) {
                self.names.remove(&(database.storage_key, database.name));
            }
        } else if database.file.is_some() && database.data.is_some() && database.unused.is_none() {
            self.next += 1;
            database.unused = Some(self.next);
            self.unused.insert(self.next, id);
            self.unload(MAX_CACHED);
        }
    }

    /// Forgets databases that have files and no connections until at most `keep` bytes are
    /// loaded.
    fn unload(&mut self, keep: u64) {
        while self.loaded > keep
            && let Some((_, id)) = self.unused.pop_first()
        {
            if let Some(database) = self.databases.get_mut(&id) {
                database.unused = None;
                database.data = None;
                self.loaded = self.loaded.saturating_sub(database.size);
            }
        }
    }

    // ----- Connections -----

    fn connect(&mut self, client: u64, database: u64) -> u64 {
        let id = self.new_id();
        self.connections.insert(
            id,
            Connection {
                client,
                database,
                transactions: BTreeSet::new(),
                closing: false,
            },
        );
        if let Some(database) = self.databases.get_mut(&database) {
            database.connections.insert(id);
        }
        if let Some(client) = self.clients.get_mut(&client) {
            client.connections.insert(id);
        }
        id
    }

    /// "Close a database connection".
    pub(crate) fn close(&mut self, id: u64) {
        if let Some(connection) = self.connections.get_mut(&id) {
            connection.closing = true;
            self.close_if_done(id);
        }
    }

    /// Removes a connection that closes and has no transactions.
    fn close_if_done(&mut self, id: u64) {
        let done = (self.connections.get(&id))
            .is_some_and(|connection| connection.closing && connection.transactions.is_empty());
        if !done {
            return;
        }
        let Some(connection) = self.connections.remove(&id) else {
            return;
        };
        if let Some(client) = self.clients.get_mut(&connection.client) {
            client.connections.remove(&id);
        }
        if let Some(database) = self.databases.get_mut(&connection.database) {
            database.connections.remove(&id);
            if let Stage::Asking(asked) = &mut database.stage {
                asked.remove(&id);
            }
        }
        self.advance(connection.database);
    }

    // ----- Transactions -----

    pub(crate) fn begin(
        &mut self,
        connection_id: u64,
        mut scope: Vec<StoreId>,
        write: bool,
        strict: bool,
    ) -> Result<u64, Error> {
        scope.sort_unstable();
        scope.dedup();
        let id = self.new_id();
        let connection = self.connections.get_mut(&connection_id);
        let connection = connection.ok_or(Error::Closed)?;
        let database = self.databases.get_mut(&connection.database);
        let database = database.ok_or(Error::Closed)?;
        if let Some(client) = self.clients.get_mut(&connection.client) {
            // The transaction itself counts too: its cost is not only its stores.
            if client.scopes + scope.len() + 4 > MAX_SCOPES {
                return Err(Error::Quota);
            }
            client.scopes += scope.len() + 4;
        }
        connection.transactions.insert(id);
        let (client, database_id) = (connection.client, connection.database);
        for &store in &scope {
            let lock = database.locks.entry(store).or_default();
            lock.waiting.insert(id, write);
        }
        self.add_transaction(
            id,
            Transaction {
                client,
                connection: connection_id,
                database: database_id,
                write,
                strict,
                blocked: scope.len(),
                scope: scope.clone(),
                state: State::Live,
                requests: VecDeque::new(),
                undo: BTreeMap::new(),
                undo_size: 0,
                upgrade: None,
                stalled: false,
            },
        );
        self.grant(connection_id, &scope);
        Ok(id)
    }

    fn add_transaction(&mut self, id: u64, transaction: Transaction) {
        if let Some(client) = self.clients.get_mut(&transaction.client) {
            *client.live.entry(transaction.database).or_default() += 1;
        }
        self.transactions.insert(id, transaction);
    }

    /// Gives stores to the transactions at the heads of their queues; runs those that now
    /// have all their stores.
    fn grant(&mut self, connection: u64, stores: &[StoreId]) {
        let Some(database) = self.connections.get(&connection).map(|c| c.database) else {
            return;
        };
        let ready = self.grant_in(database, stores);
        for transaction in ready {
            self.run(transaction);
        }
    }

    fn grant_in(&mut self, database: u64, stores: &[StoreId]) -> Vec<u64> {
        let mut ready = Vec::new();
        let Some(database) = self.databases.get_mut(&database) else {
            return ready;
        };
        for store in stores {
            let Some(lock) = database.locks.get_mut(store) else {
                continue;
            };
            while let Some((&id, &write)) = lock.waiting.first_key_value() {
                if lock.writer || write && lock.readers > 0 {
                    break;
                }
                lock.waiting.pop_first();
                if write {
                    lock.writer = true;
                } else {
                    lock.readers += 1;
                }
                if let Some(transaction) = self.transactions.get_mut(&id) {
                    transaction.blocked -= 1;
                    if transaction.blocked == 0 {
                        ready.push(id);
                    }
                }
            }
            if lock.waiting.is_empty() && lock.readers == 0 && !lock.writer {
                database.locks.remove(store);
            }
        }
        ready.sort_unstable();
        ready
    }

    pub(crate) fn request(&mut self, id: u64, request: u64, operation: Operation) {
        let Some(transaction) = self.transactions.get_mut(&id) else {
            return;
        };
        if transaction.state != State::Live {
            return;
        }
        let size = REQUEST_COST + operation_size(&operation);
        transaction.requests.push_back((request, operation, size));
        if let Some(client) = self.clients.get_mut(&transaction.client) {
            client.queued += size;
        }
        self.run(id);
        let queued = (self.transactions.get(&id))
            .and_then(|transaction| self.clients.get(&transaction.client))
            .map_or(0, |client| client.queued);
        if queued > MAX_QUEUED {
            self.abort(id, Some(Error::Quota));
        }
    }

    pub(crate) fn commit(&mut self, id: u64) {
        if let Some(transaction) = self.transactions.get_mut(&id)
            && transaction.state == State::Live
        {
            transaction.state = State::Committing;
            self.run(id);
        }
    }

    /// Runs the requests of a transaction that has its stores, and commits it if no more
    /// follow.
    fn run(&mut self, id: u64) {
        // The end of one transaction starts others: they queue here instead of on the
        // stack.
        self.ready.push_back(id);
        if std::mem::replace(&mut self.running, true) {
            return;
        }
        while let Some(id) = self.ready.pop_front() {
            self.run_one(id);
        }
        self.running = false;
    }

    fn run_one(&mut self, id: u64) {
        loop {
            let Some(transaction) = self.transactions.get_mut(&id) else {
                return;
            };
            if transaction.blocked > 0 || transaction.stalled {
                return;
            }
            let client = self.clients.get_mut(&transaction.client);
            if let Some(client) = client {
                if client.held >= MAX_HELD && !transaction.requests.is_empty() {
                    transaction.stalled = true;
                    client.stalled.push_back(id);
                    return;
                }
                if let Some((.., size)) = transaction.requests.front() {
                    client.queued = client.queued.saturating_sub(*size);
                }
            }
            let Some((request, operation, _)) = transaction.requests.pop_front() else {
                if transaction.state == State::Committing {
                    self.write_out(id);
                }
                return;
            };
            let client = transaction.client;
            let result = self.execute(id, operation);
            self.send(
                client,
                Event::Done {
                    transaction: id,
                    request,
                    result,
                },
            );
        }
    }

    fn execute(&mut self, id: u64, operation: Operation) -> Result<Outcome, Error> {
        let database_id = (self.transactions.get(&id).ok_or(Error::Unknown)?).database;
        let store = store_of(&operation);
        let budget = self.budget(database_id);
        let max_undo = 2 * self.limits.storage_key;
        let transaction = self.transactions.get_mut(&id).ok_or(Error::Unknown)?;
        let database = self.databases.get_mut(&database_id);
        let data = database.and_then(|database| database.data.as_mut());
        let data = data.ok_or(Error::Unknown)?;
        let info = data.schema.store_by_id(store).ok_or(Error::Unknown)?;
        let records = data.stores.get_mut(&store).ok_or(Error::Unknown)?;
        let before = records.size;
        let noted = transaction.undo.get(&store).map_or(0, |undo| undo.size);
        let writes = matches!(
            operation,
            Operation::Put { .. } | Operation::Delete { .. } | Operation::Clear { .. }
        );
        if writes && !transaction.write {
            return Err(Error::Unknown);
        }
        let outcome = match operation {
            // A page can write and delete new keys without end; each stays noted.
            Operation::Put { .. } if transaction.undo_size as u64 > max_undo => Err(Error::Quota),
            Operation::Put {
                key,
                value,
                overwrite,
                ..
            } => {
                let put = Put {
                    key,
                    value,
                    overwrite,
                };
                let undo = transaction.undo.entry(store).or_default();
                (records.put(info, self.ops, undo, put, budget)).map(Outcome::Key)
            }
            Operation::Delete { range, .. } => {
                records.delete(&range, transaction.undo.entry(store).or_default());
                Ok(Outcome::Nothing)
            }
            Operation::Clear { .. } => {
                records.clear(transaction.undo.entry(store).or_default());
                Ok(Outcome::Nothing)
            }
            Operation::Get { source, range } => {
                Ok(Outcome::Record(records.get(source.index, &range)))
            }
            Operation::GetAll {
                source,
                range,
                direction,
                count,
            } => {
                let count = count.map_or(usize::MAX, |count| count as usize);
                let found = records.get_all(source.index, &range, direction, count);
                Ok(Outcome::Records(found))
            }
            Operation::Count { source, range } => {
                Ok(Outcome::Count(records.count(source.index, &range)))
            }
            Operation::Iterate {
                source,
                range,
                direction,
                position,
                target,
                count,
                with_value,
            } => {
                let step = Step { position, target };
                Ok(Outcome::Cursor(records.iterate(
                    source.index,
                    &range,
                    direction,
                    step,
                    count,
                    with_value,
                )))
            }
        };
        let change = records.size as i64 - before as i64;
        transaction.undo_size += transaction.undo.get(&store).map_or(0, |undo| undo.size) - noted;
        self.charge(database_id, change);
        outcome
    }

    pub(crate) fn change(&mut self, id: u64, change: Change) {
        let Some(database_id) = self.transactions.get(&id).map(|t| t.database) else {
            return;
        };
        let budget = self.budget(database_id);
        let Some(transaction) = self.transactions.get_mut(&id) else {
            return;
        };
        let Some(upgrade) = &mut transaction.upgrade else {
            return;
        };
        let database = self.databases.get_mut(&database_id);
        let Some(data) = database.and_then(|database| database.data.as_mut()) else {
            return;
        };
        let schema = Arc::make_mut(&mut data.schema);
        let mut size = 0;
        let mut failed = None;
        match change {
            Change::CreateStore {
                name,
                key_path,
                auto_increment,
            } => {
                size = store_size(&name, key_path.as_ref()) as i64;
                if let Some(store) = schema.create_store(name, key_path, auto_increment) {
                    data.stores.insert(store, StoreData::default());
                }
            }
            Change::DeleteStore(store) => {
                if schema.delete_store(store).is_some()
                    && let Some(records) = data.stores.remove(&store)
                {
                    size -= records.size as i64;
                    if upgrade.schema.store_by_id(store).is_some() {
                        upgrade.deleted.push((store, records));
                    } else if let Some(undo) = transaction.undo.remove(&store) {
                        transaction.undo_size -= undo.size;
                    }
                }
            }
            Change::RenameStore(store, name) => {
                schema.rename_store(store, name);
            }
            Change::CreateIndex {
                store,
                name,
                key_path,
                multi_entry,
                unique,
            } => {
                size = index_size(&name, &key_path) as i64;
                let index = schema.create_index(store, name, key_path, multi_entry, unique);
                if let (Some(index), Some(info), Some(records)) = (
                    index,
                    schema.store_by_id(store),
                    data.stores.get_mut(&store),
                ) {
                    let before = records.size;
                    failed = records.add_index(info, index, self.ops).err();
                    size += records.size as i64 - before as i64;
                }
            }
            Change::DeleteIndex(store, name) => {
                if let (Some(index), Some(records)) = (
                    schema.delete_index(store, &name),
                    data.stores.get_mut(&store),
                ) {
                    records.delete_index(index.id);
                }
            }
            Change::RenameIndex(store, old, new) => {
                schema.rename_index(store, &old, new);
            }
        }
        if size > budget as i64 {
            failed = Some(Error::Quota);
        }
        self.charge(database_id, size);
        if failed.is_some() {
            self.abort(id, failed);
        }
    }

    /// The last step of a commit: gives the changes to the disk, or ends the transaction if
    /// there is none.
    fn write_out(&mut self, id: u64) {
        let Some(transaction) = self.transactions.get_mut(&id) else {
            return;
        };
        let database_id = transaction.database;
        let has_disk = self.backing.as_ref().is_some_and(|b| b.disk.is_some());
        let Some(database) = self.databases.get_mut(&database_id) else {
            return;
        };
        if let Some(upgrade) = &transaction.upgrade {
            let version = upgrade.version;
            if has_disk {
                transaction.state = State::Writing;
                // A new file, also for a database that has one: until the new one is
                // whole, the old one counts.
                let file = match (database.file, &mut self.backing) {
                    (Some(file), _) => file,
                    (None, Some(backing)) => {
                        backing.next_file += 1;
                        backing.next_file - 1
                    }
                    (None, None) => return,
                };
                database.file = Some(file);
                let job = database.rewrite(id, file, version, &BTreeMap::new());
                self.job_for(database_id, Awaited::Written(id), job);
            } else {
                self.end_transaction(id, Ok(()));
            }
            return;
        }
        let file = database.file.filter(|_| has_disk);
        let changed: Vec<_> = (transaction.undo.iter())
            .filter(|(_, undo)| !undo.is_empty())
            .collect();
        let (Some(file), false) = (file, changed.is_empty()) else {
            self.end_transaction(id, Ok(()));
            return;
        };
        let mut frame = Writer::default();
        for (&store, undo) in changed {
            let Some(records) = database.data.as_ref().and_then(|d| d.stores.get(&store)) else {
                continue;
            };
            if undo.generator.is_some() {
                frame.generator(store, records.generator());
            }
            for key in undo.records.keys() {
                match records.record(key) {
                    Some(record) => frame.record(store, key, &record.value),
                    None => frame.removed(store, key),
                }
            }
        }
        let job = Job::Append {
            token: id,
            file,
            frame: frame.0,
            sync: transaction.strict,
        };
        transaction.state = State::Writing;
        self.job_for(database_id, Awaited::Written(id), job);
    }

    fn transaction_written(&mut self, id: u64, result: Result<u64, Error>) {
        let Some(database) = self.transactions.get(&id).map(|t| t.database) else {
            return;
        };
        match result {
            Ok(size) => {
                self.end_transaction(id, Ok(()));
                self.compact(database, size);
            }
            Err(error) => self.end_transaction(id, Err(Some(error))),
        }
    }

    /// Writes the file of a database whole if most of its bytes are outdated.
    fn compact(&mut self, id: u64, file_size: u64) {
        let Some(database) = self.databases.get_mut(&id) else {
            return;
        };
        let (Some(file), false) = (database.file, database.compacting) else {
            return;
        };
        if database.data.is_none() || file_size <= 2 * database.size + MAX_OUTDATED {
            return;
        }
        let running: Vec<&Transaction> = (database.connections.iter())
            .filter_map(|id| self.connections.get(id))
            .flat_map(|connection| &connection.transactions)
            .filter_map(|id| self.transactions.get(id))
            .collect();
        if running
            .iter()
            .any(|transaction| transaction.state == State::Writing)
        {
            // Nobody knows yet whether its changes count: the next commit tries again.
            return;
        }
        database.compacting = true;
        // The changes of transactions that did not end are not in the new file.
        let undo: BTreeMap<StoreId, &StoreUndo> = (running.iter())
            .flat_map(|transaction| &transaction.undo)
            .map(|(store, undo)| (*store, undo))
            .collect();
        let job = database.rewrite(id, file, database.version, &undo);
        self.job(job);
    }

    pub(crate) fn abort(&mut self, id: u64, error: Option<Error>) {
        if let Some(transaction) = self.transactions.get(&id)
            && transaction.state != State::Writing
        {
            self.end_transaction(id, Err(error));
        }
    }

    /// Ends a transaction: with the changes, or without them (`Err`).
    fn end_transaction(&mut self, id: u64, result: Result<(), Option<Error>>) {
        let Some(transaction) = self.transactions.remove(&id) else {
            return;
        };
        let Transaction {
            client,
            connection,
            database: database_id,
            write,
            scope,
            requests,
            undo,
            mut upgrade,
            ..
        } = transaction;
        if let Some(client) = self.clients.get_mut(&client) {
            let queued: usize = requests.iter().map(|(.., size)| size).sum();
            client.queued = client.queued.saturating_sub(queued);
            count_down(&mut client.live, database_id);
            if upgrade.is_none() {
                client.scopes = client.scopes.saturating_sub(scope.len() + 4);
            }
        }
        let committed = result.is_ok();
        if let Some(database) = self.databases.get_mut(&database_id) {
            if !committed {
                database.roll_back(undo, upgrade.as_mut());
            } else if let Some(upgrade) = &upgrade {
                database.forget_deleted_indexes(&upgrade.schema);
            }
            for store in &scope {
                let Some(lock) = database.locks.get_mut(store) else {
                    continue;
                };
                if lock.waiting.remove(&id).is_none() {
                    if write {
                        lock.writer = false;
                    } else {
                        lock.readers -= 1;
                    }
                }
            }
        }
        if let Some(connection) = self.connections.get_mut(&connection) {
            connection.transactions.remove(&id);
        }
        self.send(
            client,
            match result {
                Ok(()) => Event::Completed { transaction: id },
                Err(error) => Event::Aborted {
                    transaction: id,
                    error,
                },
            },
        );
        if let Some(upgrade) = upgrade {
            self.end_upgrade(database_id, connection, &upgrade, committed);
        } else {
            if !committed {
                self.size_again(database_id);
            }
            for transaction in self.grant_in(database_id, &scope) {
                self.run(transaction);
            }
            self.close_if_done(connection);
        }
    }

    /// Counts the bytes of a database again, after records came back or indexes went.
    fn size_again(&mut self, id: u64) {
        if let Some(database) = self.databases.get(&id) {
            let size = database.whole_size() as i64 - database.size as i64;
            self.charge(id, size);
        }
    }

    /// The version change of the first request of a database ended.
    fn end_upgrade(&mut self, id: u64, connection: u64, upgrade: &Upgrade, committed: bool) {
        if let Some(database) = self.databases.get_mut(&id) {
            if committed {
                database.version = upgrade.version;
            } else if database.version == 0 {
                // The database never was.
                database.file = None;
            }
        }
        self.size_again(id);
        let closing = (self.connections.get(&connection)).is_none_or(|open| open.closing);
        let error = match (committed, closing) {
            (true, false) => None,
            (true, true) => Some(Error::Closed),
            (false, _) => Some(Error::Aborted),
        };
        let event = match (error, self.databases.get(&id)) {
            (None, Some(database)) => Event::Opened {
                request: upgrade.request,
                connection,
                version: upgrade.version,
                schema: database.schema(),
            },
            (error, _) => Event::OpenFailed {
                request: upgrade.request,
                error: error.unwrap_or(Error::Unknown),
            },
        };
        let failed = matches!(event, Event::OpenFailed { .. });
        self.finish_request(id, |_| event);
        if failed {
            self.close(connection);
        }
        self.advance(id);
    }

    // ----- Clearing -----

    /// Removes everything, also what is on the disk.
    pub(crate) fn clear(&mut self) {
        self.start();
        // Before the files that the requests that wait make later, and before the browser
        // ends: a scan that still runs is ahead of it.
        self.job(Job::RemoveAll);
        if let Some(backing) = &mut self.backing
            && !backing.ready
        {
            backing.clear = true;
            return;
        }
        for id in self.databases.keys().copied().collect::<Vec<_>>() {
            self.clear_database(id);
        }
    }

    fn clear_database(&mut self, id: u64) {
        let Some(database) = self.databases.get_mut(&id) else {
            return;
        };
        let connections = database.connections.clone();
        // The request whose version change runs ends with it; the others begin again.
        let upgrades = (connections.iter())
            .filter_map(|id| self.connections.get(id))
            .flat_map(|connection| &connection.transactions)
            .filter_map(|id| self.transactions.get(id))
            .any(|transaction| transaction.upgrade.is_some());
        let first = usize::from(upgrades).min(database.requests.len());
        let requests = database.requests.split_off(first);
        let (key, name) = (database.storage_key.clone(), database.name.clone());
        if let Some(unused) = database.unused.take() {
            self.unused.remove(&unused);
        }
        for connection in connections {
            let Some(open) = self.connections.get_mut(&connection) else {
                continue;
            };
            let client = open.client;
            open.closing = true;
            // The last one closes the connection.
            for transaction in open.transactions.clone().into_iter().rev() {
                self.end_transaction(transaction, Err(Some(Error::Closed)));
            }
            self.close(connection);
            if !upgrades {
                self.send(client, Event::ForceClosed { connection });
            }
        }
        if let Some(size) = self.databases.get(&id).map(|database| database.size as i64) {
            self.charge(id, -size);
            self.databases.remove(&id);
            self.names.remove(&(key.clone(), name.clone()));
        }
        // Reports for the old number find nothing.
        for client in self.clients.values_mut() {
            client.asked.remove(&id);
        }
        for request in requests {
            self.ask(request.client, &key, &name, request.request, request.kind);
        }
    }
}

#[cfg(test)]
impl Core {
    /// The numbers of databases, connections and transactions.
    pub(crate) fn sizes(&self) -> (usize, usize, usize) {
        let connections = self.connections.len();
        (self.databases.len(), connections, self.transactions.len())
    }

    /// The stores of the first database with the name `text`.
    pub(crate) fn schema_of(&self, text: &str) -> Arc<Schema> {
        let name = crate::name(text);
        let mut databases = self.databases.values();
        (databases.find(|database| database.name == name))
            .map_or_else(Arc::default, Database::schema)
    }

    /// The bytes of the results that wait for a client.
    pub(crate) fn held(&self, client: u64) -> usize {
        self.clients[&client].held
    }

    /// The bytes of the databases with files that are in memory.
    pub(crate) fn loaded_bytes(&self) -> u64 {
        self.loaded
    }
}

impl Database {
    fn schema(&self) -> Arc<Schema> {
        (self.data.as_ref())
            .map(|data| data.schema.clone())
            .unwrap_or_default()
    }

    /// The bytes that the database takes in the budget.
    fn whole_size(&self) -> usize {
        let data = self.data.as_ref().map_or(0, |data| {
            let records: usize = data.stores.values().map(|store| store.size).sum();
            data.schema.size() + records
        });
        DATABASE_COST + self.name.len() * 2 + data
    }

    /// The job that writes the committed state of the database as a new file. `undo` is
    /// what transactions that did not end changed.
    fn rewrite(
        &self,
        token: u64,
        file: u64,
        version: u64,
        undo: &BTreeMap<StoreId, &StoreUndo>,
    ) -> Job {
        let mut snapshots = Vec::new();
        for (&store, records) in self.data.iter().flat_map(|data| &data.stores) {
            let undo = undo.get(&store);
            let before = undo.map(|undo| &undo.records);
            let changed = |key| before.is_some_and(|before| before.contains_key(key));
            let mut snapshot: Vec<_> = (records.records())
                .filter(|(key, _)| !changed(key))
                .map(|(key, record)| (key.clone(), record.value.clone()))
                .collect();
            for (key, record) in before.into_iter().flatten() {
                if let Some(record) = record {
                    snapshot.push((key.clone(), record.value.clone()));
                }
            }
            snapshots.push(Snapshot {
                store,
                generator: undo
                    .and_then(|undo| undo.generator)
                    .unwrap_or(records.generator()),
                records: snapshot,
            });
        }
        Job::Rewrite {
            token,
            file,
            identity: Identity {
                storage_key: self.storage_key.clone(),
                name: self.name.clone(),
                version,
            },
            schema: self.schema(),
            stores: snapshots,
        }
    }

    /// Forgets the indexes that a version change deleted, now that it is committed. `before`
    /// has the stores before it.
    fn forget_deleted_indexes(&mut self, before: &Schema) {
        let Some(data) = &mut self.data else {
            return;
        };
        for (store, records) in &mut data.stores {
            let new = data.schema.store_by_id(*store);
            let old = before.store_by_id(*store);
            if let (Some(new), Some(old)) = (new, old)
                && old.indexes != new.indexes
            {
                records.forget_indexes(new);
            }
        }
    }

    /// Writes back what a transaction changed, also the stores and indexes if it was a
    /// version change.
    fn roll_back(&mut self, undo: BTreeMap<StoreId, StoreUndo>, upgrade: Option<&mut Upgrade>) {
        let Some(data) = &mut self.data else {
            return;
        };
        let schema = upgrade.map(|upgrade| {
            data.stores
                .append(&mut std::mem::take(&mut upgrade.deleted).into_iter().collect());
            &upgrade.schema
        });
        for (store, undo) in undo {
            if let Some(records) = data.stores.get_mut(&store) {
                records.undo(undo);
            }
        }
        let Some(schema) = schema else {
            return;
        };
        data.stores
            .retain(|id, _| schema.store_by_id(*id).is_some());
        for (_, store) in schema.stores() {
            let now = data.schema.store_by_id(store.id).map(|now| &now.indexes);
            if now != Some(&store.indexes)
                && let Some(records) = data.stores.get_mut(&store.id)
            {
                records.restore_indexes(store);
            }
        }
        data.schema = schema.clone();
    }
}

/// The bytes that an event holds: the values may be gone from the stores already.
fn event_size(event: &Event) -> usize {
    match event {
        Event::Done {
            result: Ok(outcome),
            ..
        } => match outcome {
            Outcome::Record(Some((.., value))) => value.size(),
            Outcome::Records(records) => (records.iter())
                .map(|(key, _, value)| 64 + key.bytes().len() + value.size())
                .sum(),
            Outcome::Cursor(Some(record)) => record.value.as_ref().map_or(0, |v| v.size()),
            _ => 0,
        },
        _ => 0,
    }
}

/// Takes one from the count of `id`; a count of 0 goes.
fn count_down(counts: &mut BTreeMap<u64, usize>, id: u64) {
    if let Some(count) = counts.get_mut(&id) {
        *count = count.saturating_sub(1);
        if *count == 0 {
            counts.remove(&id);
        }
    }
}

/// The store that an operation reads or writes.
fn store_of(operation: &Operation) -> StoreId {
    match operation {
        Operation::Put { store, .. }
        | Operation::Delete { store, .. }
        | Operation::Clear { store } => *store,
        Operation::Get { source, .. }
        | Operation::GetAll { source, .. }
        | Operation::Count { source, .. }
        | Operation::Iterate { source, .. } => source.store,
    }
}

fn operation_size(operation: &Operation) -> usize {
    match operation {
        Operation::Put { value, key, .. } => {
            value.size() + key.as_ref().map_or(0, |key| key.bytes().len())
        }
        _ => 0,
    }
}
