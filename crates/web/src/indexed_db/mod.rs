//! `IndexedDB` (Indexed Database API 3.0, <https://w3c.github.io/IndexedDB/>; ADR 0069).
//!
//! The databases are in `swb-idb`: they run requests, order transactions and write files,
//! and know no JavaScript. This module is the API: the objects, the active flag of
//! transactions, the end of a transaction, the events. Each runtime is one
//! [`swb_idb::Client`] of the databases of the browser, made at the first use.
//!
//! - `keys`: keys of values and values of keys, `IDBKeyRange`.
//! - `request`: `IDBRequest`, the values of results.
//! - `factory`: `indexedDB`, `navigator.storage`, `DOMStringList`.
//! - `database`, `transaction`, `store` (also `IDBIndex`), `cursor`.
//! - This file: what a runtime has ([`Agent`]) and its events.
//!
//! The events of the databases come one by one: [`pump`] takes the next event and queues one
//! task for it ([`Task::IndexedDb`]) in the document of its object; the task fires the event
//! and queues the next. So a page that floods itself keeps the results in the databases,
//! which stop its transactions at a limit. An event for an object that has gone does
//! what is left to do without a script ([`drop_event`]).
//!
//! When a transaction ends:
//! - A transaction is active in the task that made it, up to the end of the microtasks
//!   ([`clean_up`], which the checkpoint calls), and while an event of one of its requests
//!   is dispatched.
//! - It commits when it is not active and all its requests have had their events.
//! - The databases answer an abort with an event, also that of a script: until it comes, the
//!   transaction only counts as ended, and then each request that waits gets its `error`
//!   event, in a task of its own, before `abort` is fired.
//!
//! The collector: a transaction that has not ended, a request to open or delete, and a
//! connection that listens to events are roots. A connection that nothing reaches closes
//! ([`Place`]).

mod cursor;
mod database;
mod factory;
mod keys;
mod request;
mod store;
mod transaction;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use swb_idb::{Client, ConnectionId, Databases, Error, Event, Limits, TransactionId};
use swb_js::{Gc, Generic, HostData, Object, Runtime, Tracer, Value, VmError, VmResult};

use crate::bindings::{self as b, Exception, dom_exception};
use crate::event_loop::{Task, page_now};
use crate::events::{Extra, Fired, TargetData, fire_bubbling, misc::Other};
use crate::generated as g;
use crate::live_table::state_of;
use crate::state::{DocKey, state, state_mut};

use database::Database;
pub(crate) use factory::{factory_object, storage_manager_object};
use request::Request;
use transaction::Transaction;

/// How much databases without files hold: in the memory of the browser.
const IN_MEMORY: Limits = Limits {
    storage_key: 256 << 20,
    total: 512 << 20,
    loaded: 512 << 20,
};

/// How much databases with files hold.
const IN_FILES: Limits = Limits {
    storage_key: 512 << 20,
    total: 2 << 30,
    loaded: 1 << 30,
};

/// The databases of a session without a profile: they end with the last clone.
pub fn databases_in_memory() -> Databases {
    Databases::in_memory(&crate::structured::RecordOps, IN_MEMORY)
}

/// Databases with their files in the folder `dir`, which one process may use at a time.
pub fn databases_in_folder(dir: std::path::PathBuf) -> Databases {
    Databases::in_folder(&crate::structured::RecordOps, IN_FILES, dir)
}

/// What an event target of this API is, in its [`TargetData`].
#[derive(Debug)]
pub(crate) enum Target {
    Request(Request),
    Database(Database),
    Transaction(Transaction),
}

impl Target {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        match self {
            Target::Request(request) => request.trace(tracer),
            Target::Database(database) => database.trace(tracer),
            Target::Transaction(transaction) => transaction.trace(tracer),
        }
    }

    /// The bytes that it holds outside the heap: its lists.
    pub(crate) fn heap_size(&self) -> usize {
        match self {
            Target::Transaction(transaction) => transaction.heap_size(),
            Target::Request(_) | Target::Database(_) => size_of::<Target>(),
        }
    }

    /// "Get the parent": a request has its transaction, a transaction its connection.
    fn parent(&self) -> Option<Gc<Object>> {
        match self {
            Target::Request(request) => request.transaction,
            Target::Database(_) => None,
            Target::Transaction(transaction) => Some(transaction.db),
        }
    }
}

/// A request that has no transaction.
#[derive(Clone, Copy, Debug)]
enum Asked {
    /// The `IDBOpenDBRequest` of `open()` or `deleteDatabase()`.
    Request(Gc<Object>),
    /// The promise of `databases()` or `navigator.storage.estimate()`, with its realm.
    Promise(Gc<Object>, u32),
}

impl Asked {
    fn object(self) -> Gc<Object> {
        match self {
            Asked::Request(object) | Asked::Promise(object, _) => object,
        }
    }
}

/// The object of each connection, with its data.
type OpenConnections = HashMap<ConnectionId, (Gc<Object>, Gc<Generic>)>;

/// The connections with their objects. An object that the collector frees leaves the table.
#[derive(Debug, Default)]
struct Connections {
    open: RefCell<OpenConnections>,
    /// Connections whose object has gone: [`clean_up`] closes them.
    doomed: RefCell<Vec<ConnectionId>>,
}

/// The place of an `IDBDatabase` in the table of connections. Its drop closes the
/// connection.
#[derive(Debug)]
pub(crate) struct Place {
    id: ConnectionId,
    table: Rc<Connections>,
}

impl Drop for Place {
    fn drop(&mut self) {
        // The tables are not borrowed while the collector runs.
        if let Ok(mut open) = self.table.open.try_borrow_mut()
            && open.remove(&self.id).is_some()
            && let Ok(mut doomed) = self.table.doomed.try_borrow_mut()
        {
            doomed.push(self.id);
        }
    }
}

/// What a runtime has of the databases.
#[derive(Default)]
pub(crate) struct Agent {
    client: Option<Rc<Client>>,
    connections: Rc<Connections>,
    /// The number of the last request.
    last_request: u64,
    asked: BTreeMap<u64, Asked>,
    /// The transactions that have not ended.
    transactions: BTreeMap<TransactionId, Gc<Object>>,
    /// The transactions that are active since a script made them.
    created: Vec<Gc<Object>>,
    /// The event of the task that is queued.
    next: Option<Event>,
    /// A task is queued or runs.
    pumping: bool,
}

impl Agent {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        for asked in self.asked.values() {
            tracer.object(asked.object());
        }
        for object in self.transactions.values() {
            tracer.object(*object);
        }
        let Ok(open) = self.connections.open.try_borrow() else {
            return;
        };
        for (object, data) in open.values() {
            let hears = tracer
                .peek::<TargetData>(*data)
                .is_some_and(|data| data.hears(&["versionchange", "close", "abort", "error"]));
            if hears {
                tracer.object(*object);
            }
        }
    }

    /// Whether an answer of the disk is on its way: the loops that wait for the activity of
    /// a page wait for it.
    pub(crate) fn waits_for_disk(&self) -> bool {
        self.client
            .as_ref()
            .is_some_and(|client| client.waits_for_disk())
    }

    /// Whether a connection is open: a worker that nobody can reach stays for its events.
    pub(crate) fn is_connected(&self) -> bool {
        !self.connections.open.borrow().is_empty() || !self.asked.is_empty()
    }
}

/// The client of the runtime.
fn client(rt: &mut Runtime) -> VmResult<Rc<Client>> {
    let app = state_mut(rt)?;
    if let Some(client) = &app.idb.client {
        return Ok(Rc::clone(client));
    }
    let wake = app.ports.database_wake();
    let client = Rc::new(app.page.databases().client(wake));
    app.idb.client = Some(Rc::clone(&client));
    Ok(client)
}

/// The number of a new request.
fn new_request(rt: &mut Runtime) -> VmResult<u64> {
    let agent = &mut state_mut(rt)?.idb;
    agent.last_request += 1;
    Ok(agent.last_request)
}

/// The realm of `object`, whose window it ends with.
fn realm_of(rt: &Runtime, object: Gc<Object>) -> u32 {
    rt.host_object_realm(object.into()).unwrap_or(0)
}

fn target_of<T>(
    rt: &mut Runtime,
    object: Gc<Object>,
    part: impl FnOnce(&mut Target) -> Option<&mut T>,
) -> VmResult<&mut T> {
    state_of(rt, object, |data| data.idb.as_deref_mut().and_then(part))
}

/// A new object of an event target of this API.
fn new_target(
    rt: &mut Runtime,
    realm: u32,
    class: swb_js::ClassId,
    target: Target,
) -> VmResult<Gc<Object>> {
    let mut data = TargetData::default();
    data.idb = Some(Box::new(target));
    let data = rt.alloc_host_data(data)?;
    let object = rt.new_host_object(realm, class, data)?;
    b::keep(rt, Value::Object(object));
    Ok(object)
}

/// The targets above the one with the data `handle` on the path of an event, nearest first.
pub(crate) fn parents(rt: &Runtime, handle: Gc<Generic>) -> Vec<Gc<Object>> {
    let above = |handle| {
        let data = rt.heap().generic::<TargetData>(handle).ok()?;
        data.idb.as_deref()?.parent()
    };
    let mut parents = Vec::new();
    let mut at = above(handle);
    while let Some(object) = at {
        parents.push(object);
        at = match rt.host_object(object.into()) {
            Some((_, HostData::Generic(handle))) => above(handle),
            _ => None,
        };
    }
    parents
}

/// The `DOMException` of an error of the databases.
fn error_object(rt: &mut Runtime, realm: u32, error: &Error) -> VmResult<Gc<Object>> {
    let (name, message) = error_text(error);
    new_error(rt, realm, name, &message)
}

fn error_text(error: &Error) -> (&'static str, String) {
    match error {
        Error::Constraint(message) => ("ConstraintError", message.clone()),
        Error::Data(message) => ("DataError", message.clone()),
        Error::Version {
            requested,
            existing,
        } => (
            "VersionError",
            format!(
                "The requested version ({requested}) is less than the existing version ({existing})."
            ),
        ),
        Error::Quota => (
            "QuotaExceededError",
            "The databases of the site are full.".to_owned(),
        ),
        Error::Aborted => (
            "AbortError",
            "Version change transaction was aborted in upgradeneeded event handler.".to_owned(),
        ),
        Error::Closed => ("AbortError", "The connection was closed.".to_owned()),
        Error::Unknown => ("UnknownError", "Internal error of the database.".to_owned()),
    }
}

fn error_exception(error: &Error) -> Exception {
    let (name, message) = error_text(error);
    Exception::dom(name, message)
}

fn new_error(rt: &mut Runtime, realm: u32, name: &str, message: &str) -> VmResult<Gc<Object>> {
    let object = dom_exception::create(rt, realm, g::DOM_EXCEPTION, name, message)?;
    b::keep(rt, Value::Object(object));
    Ok(object)
}

// ----- Events -----

/// The object whose window an event belongs to, if it is still there.
fn object_of(rt: &Runtime, event: &Event) -> Option<Gc<Object>> {
    let agent = &state(rt).ok()?.idb;
    match event {
        Event::Opened { request, .. }
        | Event::UpgradeNeeded { request, .. }
        | Event::Blocked { request, .. }
        | Event::OpenFailed { request, .. }
        | Event::Deleted { request, .. }
        | Event::List { request, .. }
        | Event::Usage { request, .. } => agent.asked.get(request).map(|asked| asked.object()),
        Event::VersionChange { connection, .. } | Event::ForceClosed { connection } => agent
            .connections
            .open
            .borrow()
            .get(connection)
            .map(|(object, _)| *object),
        Event::Done { transaction, .. }
        | Event::Completed { transaction }
        | Event::Aborted { transaction, .. } => agent.transactions.get(transaction).copied(),
    }
}

/// The document whose task `event` is.
fn document_of(rt: &Runtime, event: &Event) -> Option<DocKey> {
    let object = object_of(rt, event)?;
    let app = state(rt).ok()?;
    let realm = match event {
        Event::List { request, .. } | Event::Usage { request, .. } => {
            match app.idb.asked.get(request) {
                Some(Asked::Promise(_, realm)) => *realm,
                _ => return None,
            }
        }
        _ => realm_of(rt, object),
    };
    let key = crate::state::document_of_realm(app, realm);
    crate::state::task_document(app, key)
}

/// Queues the task of the next event of the databases, if there is one and no task is
/// queued.
pub(crate) fn pump(rt: &mut Runtime) -> VmResult<()> {
    loop {
        let agent = &mut state_mut(rt)?.idb;
        let Some(client) = agent.client.clone() else {
            return Ok(());
        };
        if agent.pumping {
            return Ok(());
        }
        let Some(event) = agent.next.take().or_else(|| client.next_event()) else {
            return Ok(());
        };
        let Some(document) = document_of(rt, &event) else {
            drop_event(rt, &client, &event)?;
            continue;
        };
        let now = page_now(rt);
        let app = state_mut(rt)?;
        app.idb.next = Some(event);
        app.idb.pumping = true;
        let seq = app.event_loop.tasks.take_seq();
        app.event_loop
            .tasks
            .push_for(document, now, seq, Task::IndexedDb);
        return Ok(());
    }
}

/// Another client of the databases, or their disk, has caused events for this runtime.
pub(crate) fn woken(rt: &mut Runtime) -> VmResult<()> {
    pump(rt)
}

/// The event that the queued task was for.
fn take_event(rt: &mut Runtime) -> VmResult<Option<(Rc<Client>, Event)>> {
    let agent = &mut state_mut(rt)?.idb;
    let event = agent.next.take();
    Ok(agent.client.clone().zip(event))
}

/// The task: the next event.
pub(crate) fn run_task(rt: &mut Runtime) -> VmResult<()> {
    let Some((client, event)) = take_event(rt)? else {
        state_mut(rt)?.idb.pumping = false;
        return pump(rt);
    };
    let result = deliver(rt, &client, event);
    state_mut(rt)?.idb.pumping = false;
    // Also after a termination: the other transactions go on.
    pump(rt)?;
    result
}

/// The queued task does not run, because its document has gone.
pub(crate) fn forget_task(rt: &mut Runtime) -> VmResult<()> {
    let event = take_event(rt)?;
    state_mut(rt)?.idb.pumping = false;
    if let Some((client, event)) = event {
        drop_event(rt, &client, &event)?;
    }
    pump(rt)
}

/// Does what `event` needs when no script sees it.
fn drop_event(rt: &mut Runtime, client: &Client, event: &Event) -> VmResult<()> {
    let agent = &mut state_mut(rt)?.idb;
    match event {
        Event::Opened {
            request,
            connection,
            ..
        } => {
            agent.asked.remove(request);
            client.close(*connection);
        }
        Event::UpgradeNeeded {
            request,
            connection,
            transaction,
            ..
        } => {
            agent.asked.remove(request);
            client.abort(*transaction);
            client.close(*connection);
        }
        Event::VersionChange { connection, .. } => {
            client.close(*connection);
            client.version_change_handled(*connection);
        }
        Event::Blocked { .. } | Event::Done { .. } => {}
        Event::OpenFailed { request, .. }
        | Event::Deleted { request, .. }
        | Event::List { request, .. }
        | Event::Usage { request, .. } => {
            agent.asked.remove(request);
        }
        Event::ForceClosed { connection } => {
            agent.connections.open.borrow_mut().remove(connection);
        }
        Event::Completed { transaction } | Event::Aborted { transaction, .. } => {
            agent.transactions.remove(transaction);
        }
    }
    Ok(())
}

/// Fires the event `kind` that neither bubbles nor can be canceled at `target`.
fn fire(rt: &mut Runtime, target: Gc<Object>, kind: &str) -> VmResult<Fired> {
    fire_bubbling(rt, target, g::EVENT, kind, (false, false), Extra::None)
}

/// Fires an `IDBVersionChangeEvent`.
fn fire_version_change(
    rt: &mut Runtime,
    target: Gc<Object>,
    kind: &str,
    old_version: u64,
    new_version: Option<u64>,
) -> VmResult<Fired> {
    let extra = Extra::Other(Box::new(Other::VersionChange {
        old_version,
        new_version,
    }));
    let class = g::IDB_VERSION_CHANGE_EVENT;
    fire_bubbling(rt, target, class, kind, (false, false), extra)
}

/// Fires the event, and does what follows it.
fn deliver(rt: &mut Runtime, client: &Client, event: Event) -> VmResult<()> {
    let Some(object) = object_of(rt, &event) else {
        return drop_event(rt, client, &event);
    };
    b::keep(rt, Value::Object(object));
    match event {
        Event::List { request, databases } => {
            let asked = state_mut(rt)?.idb.asked.remove(&request);
            if let Some(Asked::Promise(promise, realm)) = asked {
                factory::resolve_list(rt, promise, realm, &databases)?;
            }
        }
        Event::Usage {
            request,
            used,
            quota,
        } => {
            let asked = state_mut(rt)?.idb.asked.remove(&request);
            if let Some(Asked::Promise(promise, realm)) = asked {
                factory::resolve_estimate(rt, promise, realm, used, quota)?;
            }
        }
        Event::Opened {
            request,
            connection,
            version,
            schema,
        } => {
            state_mut(rt)?.idb.asked.remove(&request);
            request::opened(rt, object, connection, version, schema)?;
        }
        Event::UpgradeNeeded {
            connection,
            transaction,
            old_version,
            new_version,
            schema,
            ..
        } => {
            let versions = (old_version, new_version);
            transaction::upgrade(
                rt,
                client,
                object,
                connection,
                transaction,
                versions,
                schema,
            )?;
        }
        Event::Blocked {
            old_version,
            new_version,
            ..
        } => {
            fire_version_change(rt, object, "blocked", old_version, new_version)?;
        }
        Event::OpenFailed { request, error } => {
            state_mut(rt)?.idb.asked.remove(&request);
            request::open_failed(rt, object, &error)?;
        }
        Event::Deleted {
            request,
            old_version,
        } => {
            state_mut(rt)?.idb.asked.remove(&request);
            request::deleted(rt, object, old_version)?;
        }
        Event::VersionChange {
            connection,
            old_version,
            new_version,
        } => {
            let result = fire_version_change(rt, object, "versionchange", old_version, new_version);
            // Also after a termination: the other connection waits for it.
            client.version_change_handled(connection);
            result?;
        }
        Event::ForceClosed { connection } => {
            let agent = &state(rt)?.idb;
            agent.connections.open.borrow_mut().remove(&connection);
            database::database_mut(rt, object)?.closed = true;
            fire(rt, object, "close")?;
        }
        Event::Done {
            request, result, ..
        } => transaction::request_done(rt, client, object, request, result)?,
        Event::Completed { transaction } => {
            state_mut(rt)?.idb.transactions.remove(&transaction);
            transaction::completed(rt, object)?;
        }
        Event::Aborted { transaction, error } => {
            transaction::note_abort(rt, object, error.as_ref())?;
            if transaction::has_requests(rt, object)? {
                // One request in each task; the event is the next one again.
                state_mut(rt)?.idb.next = Some(Event::Aborted { transaction, error });
                return transaction::request_aborted(rt, object);
            }
            state_mut(rt)?.idb.transactions.remove(&transaction);
            transaction::aborted(rt, object)?;
        }
    }
    Ok(())
}

// ----- The end of a task, of a document and of the runtime -----

/// "Cleanup Indexed Database transactions"
/// (<https://w3c.github.io/IndexedDB/#cleanup-indexed-database-transactions>), at the end of
/// a microtask checkpoint, also of one that a limit ended.
#[inline]
pub(crate) fn clean_up(rt: &mut Runtime) {
    if state(rt).is_ok_and(|app| !app.idb.created.is_empty())
        && let Err(error) = end_creation(rt)
    {
        log::warn!("cannot end the task of a transaction: {error:?}");
    }
}

#[cold]
fn end_creation(rt: &mut Runtime) -> VmResult<()> {
    let created = std::mem::take(&mut state_mut(rt)?.idb.created);
    let client = client(rt)?;
    for object in created {
        transaction::transaction_mut(rt, object)?.active = false;
        transaction::commit_if_idle(rt, &client, object)?;
    }
    pump(rt)
}

/// Closes the connections whose objects the collector freed.
#[inline]
pub(crate) fn close_collected(rt: &mut Runtime) {
    let Ok(app) = state(rt) else {
        return;
    };
    let doomed = &app.idb.connections.doomed;
    if doomed.borrow().is_empty() {
        return;
    }
    let doomed = std::mem::take(&mut *doomed.borrow_mut());
    if let Some(client) = &app.idb.client {
        for connection in doomed {
            client.close(connection);
        }
    }
    if let Err(error) = pump(rt) {
        log::warn!("cannot queue an event of a database: {error:?}");
    }
}

/// The window of the realm `realm` has gone: its connections close, and its transactions
/// abort ("close a database connection" with the forced flag, without events).
pub(crate) fn end_realm(rt: &mut Runtime, realm: u32) {
    let Ok(app) = state(rt) else {
        return;
    };
    let agent = &app.idb;
    let Some(client) = agent.client.clone() else {
        return;
    };
    let is_gone = |object: Gc<Object>| realm_of(rt, object) == realm;
    let transactions: Vec<TransactionId> = agent
        .transactions
        .iter()
        .filter(|&(_, &object)| is_gone(object))
        .map(|(&id, _)| id)
        .collect();
    let connections: Vec<ConnectionId> = agent
        .connections
        .open
        .borrow()
        .iter()
        .filter(|&(_, &(object, _))| is_gone(object))
        .map(|(&id, _)| id)
        .collect();
    let asked: Vec<u64> = agent
        .asked
        .iter()
        .filter(|&(_, asked)| match asked {
            Asked::Request(object) => is_gone(*object),
            Asked::Promise(_, of) => *of == realm,
        })
        .map(|(&id, _)| id)
        .collect();
    let created: Vec<Gc<Object>> = agent
        .created
        .iter()
        .copied()
        .filter(|&object| !is_gone(object))
        .collect();
    let Ok(app) = state_mut(rt) else {
        return;
    };
    let agent = &mut app.idb;
    agent.created = created;
    // Their events find no object, and are dropped.
    for id in transactions {
        agent.transactions.remove(&id);
        client.abort(id);
    }
    for id in connections {
        agent.connections.open.borrow_mut().remove(&id);
        client.close(id);
    }
    for id in asked {
        agent.asked.remove(&id);
    }
    if let Err(error) = pump(rt) {
        log::warn!("cannot queue an event of a database: {error:?}");
    }
}

/// The scripts of the runtime end: its connections close.
pub(crate) fn end_all(rt: &mut Runtime) {
    if let Ok(app) = state_mut(rt) {
        // The drop of the client closes them.
        app.idb = Agent::default();
    }
}

/// The databases of a page that nobody gave any.
pub(crate) fn databases_of(shared: &std::sync::OnceLock<Databases>) -> &Databases {
    shared.get_or_init(databases_in_memory)
}

fn illegal() -> VmError {
    VmError::type_error("Illegal invocation")
}

/// The storage key of the current document: the databases of equal keys are the same.
/// `None` if the document may have none.
fn storage_key(rt: &mut Runtime) -> Option<Arc<str>> {
    let key = crate::storage::current_key(rt).ok()?;
    Some(Arc::from(key.text()))
}
