//! `IDBObjectStore` and `IDBIndex`
//! (<https://w3c.github.io/IndexedDB/#object-store-interface>,
//! <https://w3c.github.io/IndexedDB/#index-interface>).
//!
//! An object names a store or an index of its transaction by number; what it is now is in
//! the schema of the connection. So a deletion, another name and the abort of an upgrade
//! need no work on the objects.

use std::collections::BTreeMap;
use std::sync::Arc;

use swb_idb::{Change, IndexId, IndexInfo, KeyPath, KeyRange, Name, Operation, Source, StoreId};
use swb_js::{Gc, GenericData, HostData, Object, Runtime, Tracer, Value, VmResult};

use super::request::Kind;
use super::transaction::{Phase, ask, transaction_mut};
use super::{cursor, database, factory, illegal, keys};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::{
    DomStringOrDomStringSequence, IDBCursorDirection, IDBGetAllOptions, IDBIndexParameters,
    IDBTransactionMode,
};
use crate::state::WebState;
use crate::structured::{KeyAt, serialize_for_storage};

/// The data of an `IDBObjectStore`.
struct StoreData {
    transaction: Gc<Object>,
    id: StoreId,
    /// The last name that a script saw or gave, for a store that has gone.
    name: Name,
    /// The value of `keyPath`: the same object at each read.
    path_value: Value,
    path: Option<KeyPath>,
    auto_increment: bool,
    /// The `IDBIndex` objects.
    indexes: BTreeMap<IndexId, Gc<Object>>,
}

impl GenericData for StoreData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.transaction);
        tracer.value(self.path_value);
        for index in self.indexes.values() {
            tracer.object(*index);
        }
    }

    fn heap_size(&self) -> usize {
        self.indexes.len() * 64
    }
}

/// The data of an `IDBIndex`.
struct IndexData {
    store: Gc<Object>,
    id: IndexId,
    /// The last name that is known.
    name: Name,
    path_value: Value,
    multi_entry: bool,
    unique: bool,
}

impl GenericData for IndexData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.store);
        tracer.value(self.path_value);
    }

    fn heap_size(&self) -> usize {
        0
    }
}

fn data_mut<T: GenericData>(rt: &mut Runtime, object: Gc<Object>) -> VmResult<&mut T> {
    let Some((_, HostData::Generic(handle))) = rt.host_object(object.into()) else {
        return Err(illegal());
    };
    rt.heap_mut()
        .generic_mut::<T>(handle)
        .map_err(|_| illegal())
}

fn store_mut(rt: &mut Runtime, object: Gc<Object>) -> VmResult<&mut StoreData> {
    data_mut(rt, object)
}

fn index_mut(rt: &mut Runtime, object: Gc<Object>) -> VmResult<&mut IndexData> {
    data_mut(rt, object)
}

/// The `IDBObjectStore` of the store `id` in the transaction `transaction`: one object.
pub(super) fn object_of(
    rt: &mut Runtime,
    transaction: Gc<Object>,
    id: StoreId,
) -> VmResult<Gc<Object>> {
    let state = transaction_mut(rt, transaction)?;
    if let Some(object) = state.stores.get(&id) {
        return Ok(*object);
    }
    let db = state.db;
    let schema = Arc::clone(&database::database_mut(rt, db)?.schema);
    let (Some(store), Some(name)) = (schema.store_by_id(id), schema.store_name(id)) else {
        return Err(illegal());
    };
    let realm = super::realm_of(rt, transaction);
    let data = StoreData {
        transaction,
        id,
        name: name.clone(),
        path_value: keys::path_value(rt, realm, store.key_path.as_ref())?,
        path: store.key_path.clone(),
        auto_increment: store.auto_increment,
        indexes: BTreeMap::new(),
    };
    let data = rt.alloc_host_data(data)?;
    let object = rt.new_host_object(realm, g::IDB_OBJECT_STORE, data)?;
    b::keep(rt, object.into());
    transaction_mut(rt, transaction)?.stores.insert(id, object);
    Ok(object)
}

/// The `IDBIndex` of the index `name` of the store object `store`, if there is one.
fn index_object(rt: &mut Runtime, store: Gc<Object>, name: &[u16]) -> VmResult<Option<Gc<Object>>> {
    let (db, id) = home_of(rt, store)?;
    let info = &database::database_mut(rt, db)?.schema;
    let info = info
        .store_by_id(id)
        .and_then(|s| s.indexes.get_key_value(name));
    let Some((name, info)) = info.map(|(name, info)| (name.clone(), info.clone())) else {
        return Ok(None);
    };
    if let Some(object) = store_mut(rt, store)?.indexes.get(&info.id) {
        return Ok(Some(*object));
    }
    let realm = super::realm_of(rt, store);
    let data = IndexData {
        store,
        id: info.id,
        name,
        path_value: keys::path_value(rt, realm, Some(&info.key_path))?,
        multi_entry: info.multi_entry,
        unique: info.unique,
    };
    let data = rt.alloc_host_data(data)?;
    let object = rt.new_host_object(realm, g::IDB_INDEX, data)?;
    b::keep(rt, object.into());
    store_mut(rt, store)?.indexes.insert(info.id, object);
    Ok(Some(object))
}

/// The connection of the store object `store`, and the number of the store.
fn home_of(rt: &mut Runtime, store: Gc<Object>) -> VmResult<(Gc<Object>, StoreId)> {
    let data = store_mut(rt, store)?;
    let (transaction, id) = (data.transaction, data.id);
    Ok((transaction_mut(rt, transaction)?.db, id))
}

/// The name of the store of `store`; the last one if the store has gone.
fn store_name(rt: &mut Runtime, store: Gc<Object>) -> VmResult<(Name, bool)> {
    let (db, id) = home_of(rt, store)?;
    let now = database::database_mut(rt, db)?
        .schema
        .store_name(id)
        .cloned();
    let data = store_mut(rt, store)?;
    let exists = now.is_some();
    if let Some(now) = now {
        data.name = now;
    }
    Ok((data.name.clone(), exists))
}

/// The name of the index of `index`, and whether it is still there.
fn index_name(rt: &mut Runtime, index: Gc<Object>) -> VmResult<(Name, bool)> {
    let data = index_mut(rt, index)?;
    let (store, id, name) = (data.store, data.id, data.name.clone());
    let transaction = store_mut(rt, store)?.transaction;
    let live = transaction_mut(rt, transaction)?.phase == Phase::Live;
    let (db, store) = home_of(rt, store)?;
    let schema = &database::database_mut(rt, db)?.schema;
    let Some(info) = schema.store_by_id(store) else {
        return Ok((name, false));
    };
    let is_it = |info: &IndexInfo| info.id == id;
    if info.indexes.get(&name).is_some_and(is_it) {
        return Ok((name, true));
    }
    // The abort of an upgrade gives the index the name from before.
    let old = (info.indexes.iter()).find(|(_, info)| !live && is_it(info));
    let Some(old) = old.map(|(name, _)| name.clone()) else {
        return Ok((name, false));
    };
    index_mut(rt, index)?.name = old.clone();
    Ok((old, true))
}

fn no_upgrade() -> Exception {
    Exception::dom(
        "InvalidStateError",
        "The database is not running a version change transaction.",
    )
}

fn store_gone() -> Exception {
    Exception::dom("InvalidStateError", "The object store has been deleted.")
}

fn index_gone() -> Exception {
    Exception::dom(
        "InvalidStateError",
        "The index or its object store has been deleted.",
    )
}

/// What a request on the store or index `object` reads, with its transaction. The store
/// must exist and the transaction must be active.
#[derive(Clone, Copy)]
pub(super) struct Usable {
    pub(super) transaction: Gc<Object>,
    pub(super) source: Source,
}

/// Whether `object` is an `IDBIndex`.
fn is_index(rt: &Runtime, object: Gc<Object>) -> bool {
    matches!(rt.host_object(object.into()), Some((class, _)) if class == g::IDB_INDEX)
}

/// The store or index of `object` may be used: it has not been deleted, and the
/// transaction takes requests.
pub(super) fn usable(rt: &mut Runtime, object: Gc<Object>) -> b::Result<Usable> {
    let (store, index) = if is_index(rt, object) {
        if !index_name(rt, object)?.1 {
            return Err(index_gone());
        }
        let data = index_mut(rt, object)?;
        (data.store, Some(data.id))
    } else {
        (object, None)
    };
    if !store_name(rt, store)?.1 {
        return Err(store_gone());
    }
    let data = store_mut(rt, store)?;
    let (transaction, store) = (data.transaction, data.id);
    transaction_mut(rt, transaction)?.check_active()?;
    Ok(Usable {
        transaction,
        source: Source { store, index },
    })
}

/// [`usable`] for a request that writes.
fn writable(rt: &mut Runtime, object: Gc<Object>) -> b::Result<Usable> {
    let usable = usable(rt, object)?;
    if transaction_mut(rt, usable.transaction)?.mode == IDBTransactionMode::Readonly {
        return Err(Exception::dom(
            "ReadOnlyError",
            "The transaction is read-only.",
        ));
    }
    Ok(usable)
}

/// The upgrade that the store object `store` belongs to: it runs, the store is there and
/// the transaction is active.
fn upgrading(rt: &mut Runtime, store: Gc<Object>) -> b::Result<Usable> {
    let transaction = store_mut(rt, store)?.transaction;
    let state = transaction_mut(rt, transaction)?;
    if state.upgrade.is_none() || state.phase == Phase::Finished {
        return Err(no_upgrade());
    }
    usable(rt, store)
}

// ----- Reading requests -----

fn read(
    cx: &mut Cx<'_>,
    object: Gc<Object>,
    usable: Usable,
    kind: Kind,
    operation: Operation,
) -> b::Result<Gc<Object>> {
    let realm = cx.realm();
    ask(
        cx.rt,
        realm,
        usable.transaction,
        object,
        kind,
        Some(operation),
    )
}

/// `get()` and `getKey()`.
fn get(cx: &mut Cx<'_>, object: Gc<Object>, query: Value, kind: Kind) -> b::Result<Gc<Object>> {
    let usable = usable(cx.rt, object)?;
    let range = keys::to_range(cx.rt, query, true)?;
    let source = usable.source;
    read(cx, object, usable, kind, Operation::Get { source, range })
}

fn count(cx: &mut Cx<'_>, object: Gc<Object>, query: Value) -> b::Result<Gc<Object>> {
    let usable = usable(cx.rt, object)?;
    let range = keys::to_range(cx.rt, query, false)?;
    let source = usable.source;
    read(
        cx,
        object,
        usable,
        Kind::Plain,
        Operation::Count { source, range },
    )
}

/// `getAll()` and `getAllKeys()`: the first argument is a range or the options.
fn get_all(
    cx: &mut Cx<'_>,
    object: Gc<Object>,
    query: Value,
    count: Option<u32>,
    kind: Kind,
) -> b::Result<Gc<Object>> {
    // The transaction and the store come first, before the getters of the options.
    usable(cx.rt, object)?;
    let options = if keys::may_be_range(cx.rt, query)? {
        IDBGetAllOptions {
            count,
            direction: IDBCursorDirection::Next,
            query,
        }
    } else {
        let realm = cx.realm();
        IDBGetAllOptions::from_js(cx.rt, realm, query)?
    };
    b::keep(cx.rt, options.query);
    get_all_with(cx, object, &options, kind)
}

fn get_all_with(
    cx: &mut Cx<'_>,
    object: Gc<Object>,
    options: &IDBGetAllOptions,
    kind: Kind,
) -> b::Result<Gc<Object>> {
    let usable = usable(cx.rt, object)?;
    let range = keys::to_range(cx.rt, options.query, false)?;
    let operation = Operation::GetAll {
        source: usable.source,
        range,
        direction: cursor::direction_of(options.direction),
        count: options.count.filter(|&count| count != 0),
    };
    read(cx, object, usable, kind, operation)
}

/// `openCursor()` and `openKeyCursor()`.
fn open_cursor(
    cx: &mut Cx<'_>,
    object: Gc<Object>,
    query: Value,
    direction: IDBCursorDirection,
    with_value: bool,
) -> b::Result<Gc<Object>> {
    let usable = usable(cx.rt, object)?;
    let range = keys::to_range(cx.rt, query, false)?;
    let realm = cx.realm();
    cursor::open(cx.rt, realm, object, usable, range, direction, with_value)
}

// ----- Writing requests -----

/// What `add()`, `put()` and `update()` write.
pub(super) enum Write {
    Add,
    Put,
    /// `update()` of a cursor at this key.
    Update(swb_idb::Key),
}

/// "Add or put" (<https://w3c.github.io/IndexedDB/#add-or-put>), also of a cursor. `source`
/// is the source of the request.
pub(super) fn write(
    cx: &mut Cx<'_>,
    store: Gc<Object>,
    source: Gc<Object>,
    value: Value,
    key: Value,
    what: Write,
) -> b::Result<Gc<Object>> {
    let usable = writable(cx.rt, store)?;
    let data = store_mut(cx.rt, store)?;
    let (path, auto_increment) = (data.path.clone(), data.auto_increment);
    let overwrite = !matches!(what, Write::Add);
    let mut key = match what {
        Write::Update(key) => Some(key),
        _ if path.is_some() && !key.is_undefined() => {
            return Err(keys::data_error(
                "The object store uses in-line keys and the key parameter was provided.",
            ));
        }
        _ if path.is_none() && !auto_increment && key.is_undefined() => {
            return Err(keys::data_error(
                "The object store uses out-of-line keys and has no key generator and the key \
                 parameter was not provided.",
            ));
        }
        _ if key.is_undefined() => None,
        _ => Some(keys::key_of(cx.rt, key)?),
    };
    let Some(record) = clone_value(cx.rt, usable.transaction, value)? else {
        // A getter has aborted the transaction: the request gets the error of that.
        let realm = cx.realm();
        let transaction = usable.transaction;
        return ask(cx.rt, realm, transaction, source, Kind::Plain, None);
    };
    if let Some(path) = &path {
        // Only a cursor has a key already.
        match (record.key_at(path), &key) {
            (KeyAt::Key(found), Some(effective)) if found == *effective => {}
            (_, Some(_)) => {
                return Err(keys::data_error(
                    "The effective object store of this cursor uses in-line keys and \
                     evaluating the key path of the value parameter results in a different \
                     value than the cursor's effective key.",
                ));
            }
            (KeyAt::Key(found), None) => key = Some(found),
            (KeyAt::Invalid, None) => {
                return Err(keys::data_error(
                    "Evaluating the object store's key path yielded a value that is not a \
                     valid key.",
                ));
            }
            (KeyAt::Nothing, None) if !auto_increment => {
                return Err(keys::data_error(
                    "Evaluating the object store's key path did not yield a value.",
                ));
            }
            (KeyAt::Nothing, None) if !record.takes_key_at(path) => {
                return Err(keys::data_error(
                    "A generated key could not be inserted into the value.",
                ));
            }
            (KeyAt::Nothing, None) => {}
        }
    }
    let operation = Operation::Put {
        store: usable.source.store,
        key,
        value: Arc::new(record.to_stored()),
        overwrite,
    };
    read(cx, source, usable, Kind::Plain, operation)
}

/// "Clone a value" (<https://w3c.github.io/IndexedDB/#clone-a-value>): the transaction is
/// inactive meanwhile. `None` if it was aborted.
fn clone_value(
    rt: &mut Runtime,
    transaction: Gc<Object>,
    value: Value,
) -> b::Result<Option<crate::structured::Serialized>> {
    transaction_mut(rt, transaction)?.active = false;
    let record = serialize_for_storage(rt, value);
    let state = transaction_mut(rt, transaction)?;
    let live = state.phase == Phase::Live;
    state.active = live;
    let record = record?;
    Ok(live.then_some(record))
}

/// Deletes the records of `range`, for `source`.
pub(super) fn delete(
    cx: &mut Cx<'_>,
    store: Gc<Object>,
    source: Gc<Object>,
    range: impl FnOnce(&mut Runtime) -> b::Result<KeyRange>,
) -> b::Result<Gc<Object>> {
    let usable = writable(cx.rt, store)?;
    let range = range(cx.rt)?;
    let store = usable.source.store;
    let operation = Operation::Delete { store, range };
    read(cx, source, usable, Kind::Plain, operation)
}

/// The store object of the source `object` of a cursor.
pub(super) fn store_of(rt: &mut Runtime, object: Gc<Object>) -> VmResult<Gc<Object>> {
    if is_index(rt, object) {
        return Ok(index_mut(rt, object)?.store);
    }
    Ok(object)
}

// ----- IDBObjectStore -----

impl g::idb_object_store::IDBObjectStoreImpl for WebState {
    fn name(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        Ok(String::from_utf16_lossy(&store_name(cx.rt, this.object)?.0))
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbobjectstore-name>
    fn set_name(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        let transaction = upgrading(cx.rt, this.object)?.transaction;
        let (old, _) = store_name(cx.rt, this.object)?;
        let new = swb_idb::name(&value);
        if new == old {
            return Ok(());
        }
        let (db, id) = home_of(cx.rt, this.object)?;
        let schema = &mut database::database_mut(cx.rt, db)?.schema;
        if schema.store(&new).is_some() {
            return Err(Exception::dom(
                "ConstraintError",
                "An object store with the specified name already exists.",
            ));
        }
        Arc::make_mut(schema).rename_store(id, new.clone());
        Ok(database::change(
            cx.rt,
            transaction,
            Change::RenameStore(id, new),
        )?)
    }

    fn key_path(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        Ok(store_mut(cx.rt, this.object)?.path_value)
    }

    fn index_names(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let (db, id) = home_of(cx.rt, this.object)?;
        let store = database::database_mut(cx.rt, db)?.schema.store_by_id(id);
        let names = store.map_or(Vec::new(), |store| store.indexes.keys().cloned().collect());
        Ok(factory::string_list(cx.rt, cx.realm(), names)?)
    }

    fn transaction(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        Ok(store_mut(cx.rt, this.object)?.transaction)
    }

    fn auto_increment(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        Ok(store_mut(cx.rt, this.object)?.auto_increment)
    }

    fn add(cx: &mut Cx<'_>, this: Platform, value: Value, key: Value) -> b::Result<Gc<Object>> {
        write(cx, this.object, this.object, value, key, Write::Add)
    }

    fn put(cx: &mut Cx<'_>, this: Platform, value: Value, key: Value) -> b::Result<Gc<Object>> {
        write(cx, this.object, this.object, value, key, Write::Put)
    }

    fn delete(cx: &mut Cx<'_>, this: Platform, query: Value) -> b::Result<Gc<Object>> {
        delete(cx, this.object, this.object, |rt| {
            keys::to_range(rt, query, true)
        })
    }

    fn clear(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let usable = writable(cx.rt, this.object)?;
        let store = usable.source.store;
        read(
            cx,
            this.object,
            usable,
            Kind::Plain,
            Operation::Clear { store },
        )
    }

    fn count(cx: &mut Cx<'_>, this: Platform, query: Value) -> b::Result<Gc<Object>> {
        count(cx, this.object, query)
    }

    fn get(cx: &mut Cx<'_>, this: Platform, query: Value) -> b::Result<Gc<Object>> {
        get(cx, this.object, query, Kind::Value)
    }

    fn get_key(cx: &mut Cx<'_>, this: Platform, query: Value) -> b::Result<Gc<Object>> {
        get(cx, this.object, query, Kind::PrimaryKey)
    }

    fn get_all(
        cx: &mut Cx<'_>,
        this: Platform,
        query: Value,
        count: Option<u32>,
    ) -> b::Result<Gc<Object>> {
        get_all(cx, this.object, query, count, Kind::Values)
    }

    fn get_all_keys(
        cx: &mut Cx<'_>,
        this: Platform,
        query: Value,
        count: Option<u32>,
    ) -> b::Result<Gc<Object>> {
        get_all(cx, this.object, query, count, Kind::PrimaryKeys)
    }

    fn get_all_records(
        cx: &mut Cx<'_>,
        this: Platform,
        options: IDBGetAllOptions,
    ) -> b::Result<Gc<Object>> {
        get_all_with(cx, this.object, &options, Kind::Records)
    }

    fn open_cursor(
        cx: &mut Cx<'_>,
        this: Platform,
        query: Value,
        direction: IDBCursorDirection,
    ) -> b::Result<Gc<Object>> {
        open_cursor(cx, this.object, query, direction, true)
    }

    fn open_key_cursor(
        cx: &mut Cx<'_>,
        this: Platform,
        query: Value,
        direction: IDBCursorDirection,
    ) -> b::Result<Gc<Object>> {
        open_cursor(cx, this.object, query, direction, false)
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbobjectstore-createindex>
    fn create_index(
        cx: &mut Cx<'_>,
        this: Platform,
        name: String,
        key_path: DomStringOrDomStringSequence,
        options: IDBIndexParameters,
    ) -> b::Result<Gc<Object>> {
        let usable = upgrading(cx.rt, this.object)?;
        let name = swb_idb::name(&name);
        let (db, id) = home_of(cx.rt, this.object)?;
        let schema = &mut database::database_mut(cx.rt, db)?.schema;
        if (schema.store_by_id(id)).is_some_and(|store| store.indexes.contains_key(&name)) {
            return Err(Exception::dom(
                "ConstraintError",
                "An index with the specified name already exists.",
            ));
        }
        let Some(path) = database::key_path(&key_path) else {
            return Err(Exception::dom(
                "SyntaxError",
                "The keyPath argument contains an invalid key path.",
            ));
        };
        if options.multi_entry && matches!(path, KeyPath::Many(_)) {
            return Err(Exception::dom(
                "InvalidAccessError",
                "The keyPath argument was an array and the multiEntry option is true.",
            ));
        }
        let (multi_entry, unique) = (options.multi_entry, options.unique);
        let schema = Arc::make_mut(schema);
        schema.create_index(id, name.clone(), path.clone(), multi_entry, unique);
        let change = Change::CreateIndex {
            store: id,
            name: name.clone(),
            key_path: path,
            multi_entry,
            unique,
        };
        database::change(cx.rt, usable.transaction, change)?;
        let index = index_object(cx.rt, this.object, &name)?;
        index.ok_or_else(|| illegal().into())
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbobjectstore-deleteindex>
    fn delete_index(cx: &mut Cx<'_>, this: Platform, name: String) -> b::Result<()> {
        let usable = upgrading(cx.rt, this.object)?;
        let name = swb_idb::name(&name);
        let (db, id) = home_of(cx.rt, this.object)?;
        let schema = &mut database::database_mut(cx.rt, db)?.schema;
        let Some(index) = Arc::make_mut(schema).delete_index(id, &name) else {
            return Err(no_index());
        };
        store_mut(cx.rt, this.object)?.indexes.remove(&index.id);
        let change = Change::DeleteIndex(id, name);
        Ok(database::change(cx.rt, usable.transaction, change)?)
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbobjectstore-index>
    fn index(cx: &mut Cx<'_>, this: Platform, name: String) -> b::Result<Gc<Object>> {
        let transaction = store_mut(cx.rt, this.object)?.transaction;
        if transaction_mut(cx.rt, transaction)?.phase != Phase::Live {
            return Err(Exception::dom(
                "InvalidStateError",
                "The transaction has finished.",
            ));
        }
        if !store_name(cx.rt, this.object)?.1 {
            return Err(store_gone());
        }
        index_object(cx.rt, this.object, &swb_idb::name(&name))?.ok_or_else(no_index)
    }
}

fn no_index() -> Exception {
    Exception::dom("NotFoundError", "The specified index was not found.")
}

// ----- IDBIndex -----

impl g::idb_index::IDBIndexImpl for WebState {
    fn name(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        Ok(String::from_utf16_lossy(&index_name(cx.rt, this.object)?.0))
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbindex-name>
    fn set_name(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        let store = index_mut(cx.rt, this.object)?.store;
        let usable = upgrading(cx.rt, store)?;
        let (old, exists) = index_name(cx.rt, this.object)?;
        if !exists {
            return Err(index_gone());
        }
        let new = swb_idb::name(&value);
        if new == old {
            return Ok(());
        }
        let (db, id) = home_of(cx.rt, store)?;
        let schema = Arc::make_mut(&mut database::database_mut(cx.rt, db)?.schema);
        if !schema.rename_index(id, &old, new.clone()) {
            return Err(Exception::dom(
                "ConstraintError",
                "An index with the specified name already exists.",
            ));
        }
        index_mut(cx.rt, this.object)?.name = new.clone();
        let change = Change::RenameIndex(id, old, new);
        Ok(database::change(cx.rt, usable.transaction, change)?)
    }

    fn object_store(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        Ok(index_mut(cx.rt, this.object)?.store)
    }

    fn key_path(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        Ok(index_mut(cx.rt, this.object)?.path_value)
    }

    fn multi_entry(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        Ok(index_mut(cx.rt, this.object)?.multi_entry)
    }

    fn unique(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        Ok(index_mut(cx.rt, this.object)?.unique)
    }

    fn count(cx: &mut Cx<'_>, this: Platform, query: Value) -> b::Result<Gc<Object>> {
        count(cx, this.object, query)
    }

    fn get(cx: &mut Cx<'_>, this: Platform, query: Value) -> b::Result<Gc<Object>> {
        get(cx, this.object, query, Kind::Value)
    }

    fn get_key(cx: &mut Cx<'_>, this: Platform, query: Value) -> b::Result<Gc<Object>> {
        get(cx, this.object, query, Kind::PrimaryKey)
    }

    fn get_all(
        cx: &mut Cx<'_>,
        this: Platform,
        query: Value,
        count: Option<u32>,
    ) -> b::Result<Gc<Object>> {
        get_all(cx, this.object, query, count, Kind::Values)
    }

    fn get_all_keys(
        cx: &mut Cx<'_>,
        this: Platform,
        query: Value,
        count: Option<u32>,
    ) -> b::Result<Gc<Object>> {
        get_all(cx, this.object, query, count, Kind::PrimaryKeys)
    }

    fn get_all_records(
        cx: &mut Cx<'_>,
        this: Platform,
        options: IDBGetAllOptions,
    ) -> b::Result<Gc<Object>> {
        get_all_with(cx, this.object, &options, Kind::Records)
    }

    fn open_cursor(
        cx: &mut Cx<'_>,
        this: Platform,
        query: Value,
        direction: IDBCursorDirection,
    ) -> b::Result<Gc<Object>> {
        open_cursor(cx, this.object, query, direction, true)
    }

    fn open_key_cursor(
        cx: &mut Cx<'_>,
        this: Platform,
        query: Value,
        direction: IDBCursorDirection,
    ) -> b::Result<Gc<Object>> {
        open_cursor(cx, this.object, query, direction, false)
    }
}
