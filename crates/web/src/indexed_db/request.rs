//! `IDBRequest` and `IDBOpenDBRequest`
//! (<https://w3c.github.io/IndexedDB/#request-api>), the values of their results, and
//! `IDBRecord`.

use std::sync::Arc;

use swb_idb::{ConnectionId, Error, FullRecord, Name, Outcome, Schema, StoredValue};
use swb_js::{Gc, GenericData, HostData, Object, Runtime, Tracer, Value, VmResult};

use super::{Target, database, illegal, keys, new_target, realm_of, target_of};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::events::{Extra, fire_bubbling};
use crate::generated as g;
use crate::generated::types::IDBRequestReadyState;
use crate::state::{WebState, state};
use crate::structured::Serialized;

/// What a request makes of its outcome.
#[derive(Clone, Debug)]
pub(super) enum Kind {
    /// `open()` and `deleteDatabase()` of the database with this name.
    Open(Name),
    /// `add()`, `put()`, `count()`, `delete()` and `clear()`.
    Plain,
    /// `get()`.
    Value,
    /// `getKey()`.
    PrimaryKey,
    /// `getAll()`.
    Values,
    /// `getAllKeys()`.
    PrimaryKeys,
    /// `getAllRecords()`.
    Records,
    /// A step of this cursor.
    Cursor(Gc<Object>),
}

/// The state of an `IDBRequest`.
#[derive(Debug)]
pub(crate) struct Request {
    /// The number of what it asked last.
    pub(super) id: u64,
    pub(super) kind: Kind,
    pub(super) source: Option<Gc<Object>>,
    pub(super) transaction: Option<Gc<Object>>,
    /// The done flag.
    pub(super) done: bool,
    pub(super) result: Value,
    pub(super) error: Option<Gc<Object>>,
}

impl Request {
    /// A request that waits for the answer to the number `id`.
    pub(super) fn new(id: u64, kind: Kind) -> Request {
        Request {
            id,
            kind,
            source: None,
            transaction: None,
            done: false,
            result: Value::Undefined,
            error: None,
        }
    }

    pub(super) fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.value(self.result);
        let cursor = match self.kind {
            Kind::Cursor(cursor) => Some(cursor),
            _ => None,
        };
        for object in [self.source, self.transaction, self.error, cursor]
            .into_iter()
            .flatten()
        {
            tracer.object(object);
        }
    }

    /// The request waits again: a cursor goes on.
    pub(super) fn restart(&mut self, id: u64) {
        self.id = id;
        self.done = false;
        self.result = Value::Undefined;
        self.error = None;
    }

    pub(super) fn succeed(&mut self, result: Value) {
        self.done = true;
        self.result = result;
        self.error = None;
    }

    pub(super) fn fail(&mut self, error: Gc<Object>) {
        self.done = true;
        self.result = Value::Undefined;
        self.error = Some(error);
    }
}

pub(super) fn request_mut(rt: &mut Runtime, object: Gc<Object>) -> VmResult<&mut Request> {
    target_of(rt, object, |target| match target {
        Target::Request(request) => Some(request),
        _ => None,
    })
}

/// A new `IDBOpenDBRequest` for the answer to the number `id`.
pub(super) fn new_open_request(
    rt: &mut Runtime,
    realm: u32,
    id: u64,
    name: Name,
) -> VmResult<Gc<Object>> {
    let request = Request::new(id, Kind::Open(name));
    new_target(rt, realm, g::IDB_OPEN_DB_REQUEST, Target::Request(request))
}

/// The name of the database of an open request.
pub(super) fn database_name(rt: &mut Runtime, object: Gc<Object>) -> VmResult<Name> {
    match &request_mut(rt, object)?.kind {
        Kind::Open(name) => Ok(name.clone()),
        _ => Err(illegal()),
    }
}

/// Fires `success` at the request `object`.
fn fire_success(rt: &mut Runtime, object: Gc<Object>) -> VmResult<()> {
    super::fire(rt, object, "success").map(drop)
}

/// The database of the request `object` is open.
pub(super) fn opened(
    rt: &mut Runtime,
    object: Gc<Object>,
    connection: ConnectionId,
    version: u64,
    schema: Arc<Schema>,
) -> VmResult<()> {
    // An upgrade has made the object of the connection.
    let known = state(rt)?
        .idb
        .connections
        .open
        .borrow()
        .get(&connection)
        .map(|(object, _)| *object);
    let database = if let Some(database) = known {
        database
    } else if !matches!(request_mut(rt, object)?.result, Value::Undefined) {
        // The upgrade gave the request its database, and the listeners of `complete` closed
        // that: "if connection was closed, return a newly created AbortError".
        return open_failed(rt, object, &Error::Closed);
    } else {
        let name = database_name(rt, object)?;
        let realm = realm_of(rt, object);
        database::new(rt, realm, connection, name, version, schema)?
    };
    let request = request_mut(rt, object)?;
    request.transaction = None;
    request.succeed(database.into());
    fire_success(rt, object)
}

/// The database of the request `object` cannot be opened or deleted.
pub(super) fn open_failed(rt: &mut Runtime, object: Gc<Object>, error: &Error) -> VmResult<()> {
    let realm = realm_of(rt, object);
    let error = super::error_object(rt, realm, error)?;
    let request = request_mut(rt, object)?;
    request.transaction = None;
    request.fail(error);
    fire_bubbling(rt, object, g::EVENT, "error", (true, true), Extra::None).map(drop)
}

/// The database of the request `object` is deleted.
pub(super) fn deleted(rt: &mut Runtime, object: Gc<Object>, old_version: u64) -> VmResult<()> {
    request_mut(rt, object)?.succeed(Value::Undefined);
    super::fire_version_change(rt, object, "success", old_version, None).map(drop)
}

// ----- Results -----

/// "Convert a value to a JavaScript value": the clone of a value of a database.
pub(super) fn value_of(rt: &mut Runtime, realm: u32, value: &StoredValue) -> b::Result<Value> {
    let record = Serialized::from_stored(value)
        .ok_or_else(|| Exception::dom("DataError", "The value in the database is damaged."))?;
    let (value, _) = crate::messaging::deserialize_message(rt, realm, &record)?;
    b::keep(rt, value);
    Ok(value)
}

/// The `result` of a request of the kind `kind`.
pub(super) fn result_of(
    rt: &mut Runtime,
    realm: u32,
    kind: &Kind,
    outcome: Outcome,
) -> b::Result<Value> {
    Ok(match (outcome, kind) {
        (Outcome::Nothing | Outcome::Record(None), _) => Value::Undefined,
        (Outcome::Key(key), _) => keys::from_key(rt, realm, &key)?,
        (Outcome::Count(count), _) => Value::number(count as f64),
        (Outcome::Record(Some((_, primary, _))), Kind::PrimaryKey) => {
            keys::from_key(rt, realm, &primary)?
        }
        (Outcome::Record(Some((_, _, value))), _) => value_of(rt, realm, &value)?,
        (Outcome::Records(records), kind) => {
            let mut values = Vec::with_capacity(records.len());
            for record in &records {
                rt.check_time()?;
                values.push(match kind {
                    Kind::PrimaryKeys => keys::from_key(rt, realm, &record.1)?,
                    Kind::Records => new_record(rt, realm, record)?,
                    _ => value_of(rt, realm, &record.2)?,
                });
            }
            rt.new_array_of(realm, &values)?.into()
        }
        (Outcome::Cursor(record), Kind::Cursor(cursor)) => {
            super::cursor::reached(rt, realm, *cursor, record)?
        }
        (Outcome::Cursor(_), _) => Value::Null,
    })
}

// ----- IDBRequest -----

/// The state of a request that is done.
fn done<'a>(cx: &'a mut Cx<'_>, this: Platform) -> b::Result<&'a Request> {
    let request = request_mut(cx.rt, this.object)?;
    if !request.done {
        return Err(Exception::dom(
            "InvalidStateError",
            "The request has not finished.",
        ));
    }
    Ok(request)
}

impl g::idb_request::IDBRequestImpl for WebState {
    fn result(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        Ok(done(cx, this)?.result)
    }

    fn error(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        Ok(done(cx, this)?.error)
    }

    fn source(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        let source = request_mut(cx.rt, this.object)?.source;
        Ok(source.map_or(Value::Null, Value::Object))
    }

    fn transaction(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        Ok(request_mut(cx.rt, this.object)?.transaction)
    }

    fn ready_state(cx: &mut Cx<'_>, this: Platform) -> b::Result<IDBRequestReadyState> {
        Ok(if request_mut(cx.rt, this.object)?.done {
            IDBRequestReadyState::Done
        } else {
            IDBRequestReadyState::Pending
        })
    }
}

// ----- IDBRecord -----

/// The data of an `IDBRecord`.
struct RecordData {
    key: Value,
    primary: Value,
    value: Value,
}

impl GenericData for RecordData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        for value in [self.key, self.primary, self.value] {
            tracer.value(value);
        }
    }

    fn heap_size(&self) -> usize {
        0
    }
}

fn new_record(rt: &mut Runtime, realm: u32, record: &FullRecord) -> b::Result<Value> {
    let (key, primary, value) = record;
    let data = RecordData {
        key: keys::from_key(rt, realm, key)?,
        primary: keys::from_key(rt, realm, primary)?,
        value: value_of(rt, realm, value)?,
    };
    let data = rt.alloc_host_data(data)?;
    let object = rt.new_host_object(realm, g::IDB_RECORD, data)?;
    b::keep(rt, object.into());
    Ok(object.into())
}

fn record_data<'a>(cx: &'a Cx<'_>, this: Platform) -> b::Result<&'a RecordData> {
    match this.data {
        HostData::Generic(handle) => {
            let data = cx.rt.heap().generic::<RecordData>(handle);
            data.map_err(|_| illegal().into())
        }
        HostData::Word(_) => Err(illegal().into()),
    }
}

impl g::idb_record::IDBRecordImpl for WebState {
    fn key(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        Ok(record_data(cx, this)?.key)
    }

    fn primary_key(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        Ok(record_data(cx, this)?.primary)
    }

    fn value(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        Ok(record_data(cx, this)?.value)
    }
}
