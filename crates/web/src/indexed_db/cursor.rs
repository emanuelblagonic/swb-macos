//! `IDBCursor` and `IDBCursorWithValue`
//! (<https://w3c.github.io/IndexedDB/#cursor-interface>).
//!
//! The databases know no cursors: each step tells them where the cursor is. So 100 000 open
//! cursors cost the memory of their objects.

use swb_idb::{CursorRecord, Direction, Key, KeyRange, Operation, Source};
use swb_js::{Gc, GenericData, HostData, Object, Runtime, Tracer, Value, VmResult};

use super::request::{Kind, request_mut, value_of};
use super::store::{self, Usable, Write, usable};
use super::transaction::{ask, send, transaction_mut};
use super::{illegal, keys, new_request};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::{IDBCursorDirection, IDBTransactionMode};
use crate::state::WebState;

/// The data of a cursor.
struct CursorData {
    /// The `IDBObjectStore` or `IDBIndex`.
    source: Gc<Object>,
    reads: Source,
    transaction: Gc<Object>,
    /// The request of all its steps, once it is made.
    request: Option<Gc<Object>>,
    range: KeyRange,
    direction: IDBCursorDirection,
    with_value: bool,
    /// The record where it is.
    position: Option<(Key, Key)>,
    /// The got value flag: it is at a record, and no step runs.
    ready: bool,
    key: Value,
    primary: Value,
    value: Value,
}

impl GenericData for CursorData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.source);
        tracer.object(self.transaction);
        if let Some(request) = self.request {
            tracer.object(request);
        }
        for value in [self.key, self.primary, self.value] {
            tracer.value(value);
        }
    }

    fn heap_size(&self) -> usize {
        let position = self.position.as_ref();
        position.map_or(0, |(key, primary)| key.size() + primary.size())
    }
}

fn cursor_mut(rt: &mut Runtime, object: Gc<Object>) -> VmResult<&mut CursorData> {
    let Some((_, HostData::Generic(handle))) = rt.host_object(object.into()) else {
        return Err(illegal());
    };
    rt.heap_mut()
        .generic_mut::<CursorData>(handle)
        .map_err(|_| illegal())
}

pub(super) fn direction_of(direction: IDBCursorDirection) -> Direction {
    match direction {
        IDBCursorDirection::Next => Direction::Next,
        IDBCursorDirection::Nextunique => Direction::NextUnique,
        IDBCursorDirection::Prev => Direction::Prev,
        IDBCursorDirection::Prevunique => Direction::PrevUnique,
    }
}

/// `openCursor()` and `openKeyCursor()` of `object`: the request of the first step.
pub(super) fn open(
    rt: &mut Runtime,
    realm: u32,
    object: Gc<Object>,
    usable: Usable,
    range: KeyRange,
    direction: IDBCursorDirection,
    with_value: bool,
) -> b::Result<Gc<Object>> {
    let data = CursorData {
        source: object,
        reads: usable.source,
        transaction: usable.transaction,
        request: None,
        range,
        direction,
        with_value,
        position: None,
        ready: false,
        key: Value::Undefined,
        primary: Value::Undefined,
        value: Value::Undefined,
    };
    let operation = step(&data, 1, None);
    let data = rt.alloc_host_data(data)?;
    let class = if with_value {
        g::IDB_CURSOR_WITH_VALUE
    } else {
        g::IDB_CURSOR
    };
    let cursor = rt.new_host_object(realm, class, data)?;
    b::keep(rt, cursor.into());
    let kind = Kind::Cursor(cursor);
    let transaction = usable.transaction;
    let request = ask(rt, realm, transaction, object, kind, Some(operation))?;
    cursor_mut(rt, cursor)?.request = Some(request);
    Ok(request)
}

/// The operation of a step of `count` records, to `target` at least.
fn step(cursor: &CursorData, count: u32, target: Option<(Key, Option<Key>)>) -> Operation {
    Operation::Iterate {
        source: cursor.reads,
        range: cursor.range.clone(),
        direction: direction_of(cursor.direction),
        position: cursor.position.clone(),
        target,
        count,
        with_value: cursor.with_value,
    }
}

/// The cursor `object` is at `record`, or past its end: the result of its request.
pub(super) fn reached(
    rt: &mut Runtime,
    realm: u32,
    object: Gc<Object>,
    record: Option<CursorRecord>,
) -> b::Result<Value> {
    let Some(record) = record else {
        // The attributes keep the last record (measured).
        return Ok(Value::Null);
    };
    let key = keys::from_key(rt, realm, &record.key)?;
    let primary = keys::from_key(rt, realm, &record.primary)?;
    let value = match &record.value {
        Some(value) => value_of(rt, realm, value)?,
        None => Value::Undefined,
    };
    let cursor = cursor_mut(rt, object)?;
    cursor.position = Some((record.key, record.primary));
    cursor.ready = true;
    (cursor.key, cursor.primary, cursor.value) = (key, primary, value);
    Ok(object.into())
}

/// The transaction of the cursor is active and its source is there; the source.
fn check(rt: &mut Runtime, object: Gc<Object>) -> b::Result<(Gc<Object>, Gc<Object>)> {
    let cursor = cursor_mut(rt, object)?;
    let (transaction, source) = (cursor.transaction, cursor.source);
    transaction_mut(rt, transaction)?.check_active()?;
    Ok((transaction, source))
}

/// The cursor is at a record; the record.
fn position(rt: &mut Runtime, object: Gc<Object>) -> b::Result<(Key, Key)> {
    let cursor = cursor_mut(rt, object)?;
    match &cursor.position {
        Some(position) if cursor.ready => Ok(position.clone()),
        _ => Err(Exception::dom(
            "InvalidStateError",
            "The cursor is being iterated or has iterated past its end.",
        )),
    }
}

/// The checks of `advance()` and `continue()`; the record where the cursor is.
fn check_step(rt: &mut Runtime, object: Gc<Object>) -> b::Result<(Key, Key)> {
    let (_, source) = check(rt, object)?;
    usable(rt, source)?;
    position(rt, object)
}

/// The cursor goes on: its request waits again.
fn go(
    rt: &mut Runtime,
    object: Gc<Object>,
    count: u32,
    target: Option<(Key, Option<Key>)>,
) -> b::Result<()> {
    // A getter of a key can have moved the cursor.
    let (transaction, _) = check(rt, object)?;
    position(rt, object)?;
    let cursor = cursor_mut(rt, object)?;
    cursor.ready = false;
    let operation = step(cursor, count, target);
    let request = cursor.request.ok_or_else(illegal)?;
    let id = new_request(rt)?;
    request_mut(rt, request)?.restart(id);
    Ok(send(rt, transaction, request, id, Some(operation))?)
}

/// An error if `is_before` for the direction: the target must be after the position.
fn check_target(forward: bool, is_after: std::cmp::Ordering) -> b::Result<()> {
    let expected = if forward {
        std::cmp::Ordering::Greater
    } else {
        std::cmp::Ordering::Less
    };
    if is_after == expected {
        return Ok(());
    }
    Err(keys::data_error(if forward {
        "The parameter is less than or equal to this cursor's position."
    } else {
        "The parameter is greater than or equal to this cursor's position."
    }))
}

/// The checks of `update()` and `delete()`; the store object and the key of the record.
fn check_write(
    rt: &mut Runtime,
    object: Gc<Object>,
    read_only: &'static str,
) -> b::Result<(Gc<Object>, Key)> {
    let (transaction, source) = check(rt, object)?;
    if transaction_mut(rt, transaction)?.mode == IDBTransactionMode::Readonly {
        return Err(Exception::dom("ReadOnlyError", read_only));
    }
    usable(rt, source)?;
    let with_value = cursor_mut(rt, object)?.with_value;
    let (_, primary) = position(rt, object)?;
    if !with_value {
        return Err(Exception::dom(
            "InvalidStateError",
            "The cursor is a key cursor.",
        ));
    }
    Ok((store::store_of(rt, source)?, primary))
}

impl g::idb_cursor::IDBCursorImpl for WebState {
    fn source(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        Ok(cursor_mut(cx.rt, this.object)?.source.into())
    }

    fn direction(cx: &mut Cx<'_>, this: Platform) -> b::Result<IDBCursorDirection> {
        Ok(cursor_mut(cx.rt, this.object)?.direction)
    }

    fn key(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        Ok(cursor_mut(cx.rt, this.object)?.key)
    }

    fn primary_key(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        Ok(cursor_mut(cx.rt, this.object)?.primary)
    }

    fn request(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let request = cursor_mut(cx.rt, this.object)?.request;
        request.ok_or_else(|| illegal().into())
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbcursor-advance>
    fn advance(cx: &mut Cx<'_>, this: Platform, count: u32) -> b::Result<()> {
        if count == 0 {
            return Err(Exception::type_error(
                "A count argument with value 0 (zero) was supplied, must be greater than 0.",
            ));
        }
        check_step(cx.rt, this.object)?;
        go(cx.rt, this.object, count, None)
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbcursor-continue>
    fn continue_(cx: &mut Cx<'_>, this: Platform, key: Value) -> b::Result<()> {
        let (at, _) = check_step(cx.rt, this.object)?;
        let target = if key.is_undefined() {
            None
        } else {
            let key = keys::key_of(cx.rt, key)?;
            let direction = cursor_mut(cx.rt, this.object)?.direction;
            check_target(direction_of(direction).is_forward(), key.cmp(&at))?;
            Some((key, None))
        };
        go(cx.rt, this.object, 1, target)
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbcursor-continueprimarykey>
    fn continue_primary_key(
        cx: &mut Cx<'_>,
        this: Platform,
        key: Value,
        primary_key: Value,
    ) -> b::Result<()> {
        let (_, source) = check(cx.rt, this.object)?;
        let invalid = |text| Err(Exception::dom("InvalidAccessError", text));
        let reads = usable(cx.rt, source)?.source;
        if reads.index.is_none() {
            return invalid("The cursor's source is not an index.");
        }
        let direction = direction_of(cursor_mut(cx.rt, this.object)?.direction);
        if direction.is_unique() {
            return invalid("The cursor's direction is not 'next' or 'prev'.");
        }
        let at = position(cx.rt, this.object)?;
        let key = keys::key_of(cx.rt, key)?;
        let primary = keys::key_of(cx.rt, primary_key)?;
        let order = (&key, &primary).cmp(&(&at.0, &at.1));
        check_target(direction.is_forward(), order)?;
        go(cx.rt, this.object, 1, Some((key, Some(primary))))
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbcursor-delete>
    fn delete(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let text = "The record may not be deleted inside a read-only transaction.";
        let (store, key) = check_write(cx.rt, this.object, text)?;
        store::delete(cx, store, this.object, |_| Ok(KeyRange::only(key)))
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbcursor-update>
    fn update(cx: &mut Cx<'_>, this: Platform, value: Value) -> b::Result<Gc<Object>> {
        let text = "The record may not be updated inside a read-only transaction.";
        let (store, key) = check_write(cx.rt, this.object, text)?;
        let write = Write::Update(key);
        store::write(cx, store, this.object, value, Value::Undefined, write)
    }
}

impl g::idb_cursor_with_value::IDBCursorWithValueImpl for WebState {
    fn value(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        Ok(cursor_mut(cx.rt, this.object)?.value)
    }
}
