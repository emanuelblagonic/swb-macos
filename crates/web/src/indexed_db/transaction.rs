//! `IDBTransaction` (<https://w3c.github.io/IndexedDB/#transaction>): its life, its requests
//! and their events, and the transaction of an upgrade.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use swb_idb::{
    Client, ConnectionId, Error, Name, Operation, Outcome, Schema, StoreId, TransactionId,
};
use swb_js::{Gc, Object, Runtime, Tracer, Value, VmError, VmResult};

use super::request::{Kind, Request, request_mut, result_of};
use super::{
    Target, client, database, error_object, factory, fire, fire_version_change, new_error,
    new_request, new_target, pump, realm_of, request, store, target_of,
};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::events::{Extra, Fired, fire_bubbling};
use crate::generated as g;
use crate::generated::types::{IDBTransactionDurability, IDBTransactionMode};
use crate::state::{WebState, state_mut};

/// Where a transaction is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    /// "active" or "inactive" ([`Transaction::active`]).
    Live,
    /// "committing": it takes no more requests, but those that wait get their events.
    Committing,
    /// It was aborted, and the events of the abort still come.
    Aborting,
    Finished,
}

/// The transaction of an upgrade.
#[derive(Debug)]
pub(super) struct Upgrade {
    /// The open request.
    request: Gc<Object>,
    /// The stores and the version before it.
    schema: Arc<Schema>,
    version: u64,
}

/// The state of an `IDBTransaction`.
#[derive(Debug)]
pub(crate) struct Transaction {
    pub(super) id: TransactionId,
    pub(super) db: Gc<Object>,
    pub(super) mode: IDBTransactionMode,
    durability: IDBTransactionDurability,
    /// The names of its stores; those of the connection for an upgrade.
    scope: Vec<Name>,
    pub(super) phase: Phase,
    pub(super) active: bool,
    /// The databases know that it commits.
    commit_sent: bool,
    error: Option<Gc<Object>>,
    /// The requests that wait for their event, in their order.
    requests: VecDeque<Gc<Object>>,
    /// The `IDBObjectStore` objects that scripts have seen.
    pub(super) stores: BTreeMap<StoreId, Gc<Object>>,
    pub(super) upgrade: Option<Upgrade>,
}

impl Transaction {
    pub(super) fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.db);
        let request = self.upgrade.as_ref().map(|upgrade| upgrade.request);
        for object in [self.error, request].into_iter().flatten() {
            tracer.object(object);
        }
        for object in self.requests.iter().chain(self.stores.values()) {
            tracer.object(*object);
        }
    }

    pub(super) fn heap_size(&self) -> usize {
        // The names belong to the schema.
        size_of::<Target>()
            + self.requests.capacity() * size_of::<Gc<Object>>()
            + self.stores.len() * 32
            + self.scope.capacity() * size_of::<Name>()
    }

    /// Whether a script may still abort it or read its stores.
    fn check_unfinished(&self) -> b::Result<()> {
        if self.phase == Phase::Live {
            return Ok(());
        }
        Err(Exception::dom(
            "InvalidStateError",
            "The transaction has finished.",
        ))
    }

    /// Whether a script may make a request.
    pub(super) fn check_active(&self) -> b::Result<()> {
        let message = match (self.phase, self.active) {
            (Phase::Live, true) => return Ok(()),
            (Phase::Live, false) => "The transaction is not active.",
            _ => "The transaction has finished.",
        };
        Err(Exception::dom("TransactionInactiveError", message))
    }
}

pub(super) fn transaction_mut(rt: &mut Runtime, object: Gc<Object>) -> VmResult<&mut Transaction> {
    target_of(rt, object, |target| match target {
        Target::Transaction(transaction) => Some(transaction),
        _ => None,
    })
}

/// A new transaction of the connection `db`, which the databases know as `id`.
fn new(
    rt: &mut Runtime,
    db: Gc<Object>,
    id: TransactionId,
    mode: IDBTransactionMode,
    durability: IDBTransactionDurability,
    scope: Vec<Name>,
    upgrade: Option<Upgrade>,
) -> VmResult<Gc<Object>> {
    let transaction = Transaction {
        id,
        db,
        mode,
        durability,
        scope,
        phase: Phase::Live,
        active: true,
        commit_sent: false,
        error: None,
        requests: VecDeque::new(),
        stores: BTreeMap::new(),
        upgrade,
    };
    let realm = realm_of(rt, db);
    let target = Target::Transaction(transaction);
    let object = new_target(rt, realm, g::IDB_TRANSACTION, target)?;
    state_mut(rt)?.idb.transactions.insert(id, object);
    Ok(object)
}

/// The transaction of `transaction()`: active until the end of the running task.
pub(super) fn start(
    rt: &mut Runtime,
    db: Gc<Object>,
    id: TransactionId,
    mode: IDBTransactionMode,
    durability: IDBTransactionDurability,
    scope: Vec<Name>,
) -> VmResult<Gc<Object>> {
    let object = new(rt, db, id, mode, durability, scope, None)?;
    state_mut(rt)?.idb.created.push(object);
    Ok(object)
}

/// "Upgrade a database" (<https://w3c.github.io/IndexedDB/#upgrade-a-database>): the
/// databases have started the transaction `id` for the open request `object`.
pub(super) fn upgrade(
    rt: &mut Runtime,
    client: &Client,
    object: Gc<Object>,
    connection: ConnectionId,
    id: TransactionId,
    versions: (u64, u64),
    schema: Arc<Schema>,
) -> VmResult<()> {
    let transaction = match new_upgrade(rt, object, connection, id, versions, schema) {
        Ok(transaction) => transaction,
        Err(error) => {
            client.abort(id);
            client.close(connection);
            return Err(error);
        }
    };
    let (old, new) = versions;
    let fired = fire_version_change(rt, object, "upgradeneeded", old, Some(new));
    after_dispatch(rt, client, transaction, fired, None)
}

fn new_upgrade(
    rt: &mut Runtime,
    object: Gc<Object>,
    connection: ConnectionId,
    id: TransactionId,
    (old_version, new_version): (u64, u64),
    schema: Arc<Schema>,
) -> VmResult<Gc<Object>> {
    let name = request::database_name(rt, object)?;
    let realm = realm_of(rt, object);
    let old = Arc::clone(&schema);
    let db = database::new(rt, realm, connection, name, new_version, schema)?;
    let upgrade = Upgrade {
        request: object,
        schema: old,
        version: old_version,
    };
    let mode = IDBTransactionMode::Versionchange;
    let durability = IDBTransactionDurability::Default;
    let transaction = new(rt, db, id, mode, durability, Vec::new(), Some(upgrade))?;
    database::database_mut(rt, db)?.upgrade = Some(transaction);
    let request = request_mut(rt, object)?;
    request.transaction = Some(transaction);
    request.succeed(db.into());
    Ok(transaction)
}

/// An event of a request of the transaction `object` was dispatched, or `upgradeneeded`.
/// `error` is the error of the request.
fn after_dispatch(
    rt: &mut Runtime,
    client: &Client,
    object: Gc<Object>,
    fired: VmResult<Fired>,
    error: Option<Gc<Object>>,
) -> VmResult<()> {
    transaction_mut(rt, object)?.active = false;
    let (threw, canceled) = match &fired {
        Ok(fired) => (fired.threw, fired.canceled),
        // A limit ended the listener.
        Err(_) => (true, false),
    };
    if threw {
        let realm = realm_of(rt, object);
        let text = "Uncaught exception in event handler.";
        let error = new_error(rt, realm, "AbortError", text)?;
        abort(rt, client, object, Some(error))?;
    } else if error.is_some() && !canceled {
        abort(rt, client, object, error)?;
    } else {
        commit_if_idle(rt, client, object)?;
    }
    fired.map(drop)
}

/// "Auto-commit": the transaction `object` commits if it is not active and no request
/// waits.
pub(super) fn commit_if_idle(
    rt: &mut Runtime,
    client: &Client,
    object: Gc<Object>,
) -> VmResult<()> {
    let transaction = transaction_mut(rt, object)?;
    let runs = matches!(transaction.phase, Phase::Live | Phase::Committing);
    if runs && !transaction.active && !transaction.commit_sent && transaction.requests.is_empty() {
        transaction.phase = Phase::Committing;
        transaction.commit_sent = true;
        client.commit(transaction.id);
    }
    Ok(())
}

/// "Abort a transaction" (<https://w3c.github.io/IndexedDB/#abort-a-transaction>), without
/// its events, which come after the answer of the databases.
fn abort(
    rt: &mut Runtime,
    client: &Client,
    object: Gc<Object>,
    error: Option<Gc<Object>>,
) -> VmResult<()> {
    let transaction = transaction_mut(rt, object)?;
    if matches!(transaction.phase, Phase::Live | Phase::Committing) {
        client.abort(transaction.id);
        take_back(rt, object, error)?;
    }
    Ok(())
}

/// The transaction `object` counts as aborted: what an upgrade changed is as before.
fn take_back(rt: &mut Runtime, object: Gc<Object>, error: Option<Gc<Object>>) -> VmResult<()> {
    let transaction = transaction_mut(rt, object)?;
    transaction.phase = Phase::Aborting;
    transaction.active = false;
    transaction.error = error;
    let db = transaction.db;
    if let Some(upgrade) = &transaction.upgrade {
        let (schema, version) = (Arc::clone(&upgrade.schema), upgrade.version);
        let database = database::database_mut(rt, db)?;
        database.schema = schema;
        database.version = version;
    }
    Ok(())
}

// ----- Requests -----

/// "Asynchronously execute a request": a new request of the transaction `transaction` with
/// the source `source`. Without an operation it only waits for the events of an abort.
pub(super) fn ask(
    rt: &mut Runtime,
    realm: u32,
    transaction: Gc<Object>,
    source: Gc<Object>,
    kind: Kind,
    operation: Option<Operation>,
) -> b::Result<Gc<Object>> {
    // A getter of an argument can have ended the transaction. After an abort the request
    // gets the error of that.
    let state = transaction_mut(rt, transaction)?;
    if state.phase != Phase::Aborting {
        state.check_active()?;
    }
    let id = new_request(rt)?;
    let mut request = Request::new(id, kind);
    request.source = Some(source);
    request.transaction = Some(transaction);
    let object = new_target(rt, realm, g::IDB_REQUEST, Target::Request(request))?;
    send(rt, transaction, object, id, operation)?;
    Ok(object)
}

/// The request `object` waits for the answer to `operation`, which has the number `id`.
pub(super) fn send(
    rt: &mut Runtime,
    transaction: Gc<Object>,
    object: Gc<Object>,
    id: u64,
    operation: Option<Operation>,
) -> VmResult<()> {
    let client = client(rt)?;
    let transaction = transaction_mut(rt, transaction)?;
    transaction.requests.push_back(object);
    if let Some(operation) = operation {
        client.request(transaction.id, id, operation);
    }
    pump(rt)
}

/// The databases have the result of the oldest request of the transaction `object`.
pub(super) fn request_done(
    rt: &mut Runtime,
    client: &Client,
    object: Gc<Object>,
    id: u64,
    result: Result<Outcome, Error>,
) -> VmResult<()> {
    let transaction = transaction_mut(rt, object)?;
    if !matches!(transaction.phase, Phase::Live | Phase::Committing) {
        // The events of the abort come for this request too.
        return Ok(());
    }
    let Some(request) = transaction.requests.pop_front() else {
        return Ok(());
    };
    b::keep(rt, request.into());
    let state = request_mut(rt, request)?;
    debug_assert_eq!(
        state.id, id,
        "the results come in the order of the requests"
    );
    let kind = state.kind.clone();
    let realm = realm_of(rt, request);
    let result = match result {
        Ok(outcome) => match result_of(rt, realm, &kind, outcome) {
            Ok(value) => Ok(value),
            Err(Exception::Js(error @ (VmError::Terminated(_) | VmError::Internal(_)))) => {
                // A limit ended the clone of the result.
                request_mut(rt, request)?.succeed(Value::Undefined);
                return after_dispatch(rt, client, object, Err(error), None);
            }
            Err(error) => {
                log::warn!("a result of a database has no value: {error:?}");
                let text = "The value in the database cannot be read.";
                Err(new_error(rt, realm, "DataError", text)?)
            }
        },
        Err(error) => Err(error_object(rt, realm, &error)?),
    };
    let (kind, flags, error) = match result {
        Ok(value) => {
            b::keep(rt, value);
            request_mut(rt, request)?.succeed(value);
            ("success", (false, false), None)
        }
        Err(error) => {
            request_mut(rt, request)?.fail(error);
            ("error", (true, true), Some(error))
        }
    };
    let transaction = transaction_mut(rt, object)?;
    transaction.active = transaction.phase == Phase::Live;
    let fired = fire_bubbling(rt, request, g::EVENT, kind, flags, Extra::None);
    after_dispatch(rt, client, object, fired, error)
}

// ----- The end -----

/// The databases have committed the transaction `object`.
pub(super) fn completed(rt: &mut Runtime, object: Gc<Object>) -> VmResult<()> {
    let transaction = transaction_mut(rt, object)?;
    transaction.phase = Phase::Finished;
    transaction.stores.clear();
    let db = transaction.db;
    let request = transaction.upgrade.as_ref().map(|upgrade| upgrade.request);
    if request.is_some() {
        database::database_mut(rt, db)?.upgrade = None;
    }
    let fired = fire(rt, object, "complete");
    if let Some(request) = request {
        request_mut(rt, request)?.transaction = None;
    }
    fired.map(drop)
}

/// The databases have aborted the transaction `object`, for `error` if a script did not do
/// it.
pub(super) fn note_abort(
    rt: &mut Runtime,
    object: Gc<Object>,
    error: Option<&Error>,
) -> VmResult<()> {
    if transaction_mut(rt, object)?.phase == Phase::Aborting {
        return Ok(());
    }
    let realm = realm_of(rt, object);
    let error = match error {
        Some(error) => Some(error_object(rt, realm, error)?),
        None => None,
    };
    take_back(rt, object, error)
}

pub(super) fn has_requests(rt: &mut Runtime, object: Gc<Object>) -> VmResult<bool> {
    Ok(!transaction_mut(rt, object)?.requests.is_empty())
}

/// The oldest request of the aborted transaction `object` gets its `error` event.
pub(super) fn request_aborted(rt: &mut Runtime, object: Gc<Object>) -> VmResult<()> {
    let Some(request) = transaction_mut(rt, object)?.requests.pop_front() else {
        return Ok(());
    };
    b::keep(rt, request.into());
    let realm = realm_of(rt, request);
    let text = "The transaction was aborted, so the request cannot be fulfilled.";
    let error = new_error(rt, realm, "AbortError", text)?;
    request_mut(rt, request)?.fail(error);
    let flags = (true, true);
    fire_bubbling(rt, request, g::EVENT, "error", flags, Extra::None).map(drop)
}

/// All requests of the aborted transaction `object` had their events.
pub(super) fn aborted(rt: &mut Runtime, object: Gc<Object>) -> VmResult<()> {
    let transaction = transaction_mut(rt, object)?;
    transaction.phase = Phase::Finished;
    transaction.stores.clear();
    let db = transaction.db;
    let request = transaction.upgrade.as_ref().map(|upgrade| upgrade.request);
    if request.is_some() {
        let database = database::database_mut(rt, db)?;
        database.upgrade = None;
        database.closed = true;
    }
    let fired = fire_bubbling(rt, object, g::EVENT, "abort", (true, false), Extra::None);
    if let Some(request) = request {
        let request = request_mut(rt, request)?;
        request.transaction = None;
        request.done = false;
        request.result = Value::Undefined;
    }
    fired.map(drop)
}

// ----- IDBTransaction -----

impl g::idb_transaction::IDBTransactionImpl for WebState {
    fn object_store_names(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let transaction = transaction_mut(cx.rt, this.object)?;
        let db = transaction.db;
        let names = if transaction.upgrade.is_some() {
            database::store_names(cx.rt, db)?
        } else {
            transaction.scope.clone()
        };
        Ok(factory::string_list(cx.rt, cx.realm(), names)?)
    }

    fn mode(cx: &mut Cx<'_>, this: Platform) -> b::Result<IDBTransactionMode> {
        Ok(transaction_mut(cx.rt, this.object)?.mode)
    }

    fn durability(cx: &mut Cx<'_>, this: Platform) -> b::Result<IDBTransactionDurability> {
        Ok(transaction_mut(cx.rt, this.object)?.durability)
    }

    fn db(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        Ok(transaction_mut(cx.rt, this.object)?.db)
    }

    fn error(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        Ok(transaction_mut(cx.rt, this.object)?.error)
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbtransaction-abort>
    fn abort(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        transaction_mut(cx.rt, this.object)?.check_unfinished()?;
        let client = client(cx.rt)?;
        abort(cx.rt, &client, this.object, None)?;
        Ok(pump(cx.rt)?)
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbtransaction-commit>
    fn commit(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        let transaction = transaction_mut(cx.rt, this.object)?;
        transaction.check_unfinished()?;
        if !transaction.active {
            return Err(Exception::dom(
                "InvalidStateError",
                "The transaction is not active.",
            ));
        }
        transaction.phase = Phase::Committing;
        transaction.active = false;
        let client = client(cx.rt)?;
        commit_if_idle(cx.rt, &client, this.object)?;
        Ok(pump(cx.rt)?)
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbtransaction-objectstore>
    fn object_store(cx: &mut Cx<'_>, this: Platform, name: String) -> b::Result<Gc<Object>> {
        let transaction = transaction_mut(cx.rt, this.object)?;
        transaction.check_unfinished()?;
        let name = swb_idb::name(&name);
        let in_scope =
            transaction.upgrade.is_some() || transaction.scope.binary_search(&name).is_ok();
        let db = transaction.db;
        let schema = &database::database_mut(cx.rt, db)?.schema;
        let id = schema
            .store(&name)
            .filter(|_| in_scope)
            .map(|store| store.id);
        let Some(id) = id else {
            return Err(Exception::dom(
                "NotFoundError",
                "The specified object store was not found.",
            ));
        };
        Ok(store::object_of(cx.rt, this.object, id)?)
    }
}
