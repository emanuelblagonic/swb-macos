//! `IDBDatabase` (<https://w3c.github.io/IndexedDB/#database-interface>): a connection.

use std::rc::Rc;
use std::sync::Arc;

use swb_idb::{Change, ConnectionId, KeyPath, Name, Schema};
use swb_js::{Gc, HostData, Object, Runtime, Tracer, VmResult};

use super::{
    Place, Target, client, error_exception, factory, illegal, keys, new_target, pump, store,
    target_of, transaction,
};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::{
    DomStringOrDomStringSequence, IDBObjectStoreParameters, IDBTransactionDurability,
    IDBTransactionMode, IDBTransactionOptions,
};
use crate::state::{WebState, state};

/// The state of an `IDBDatabase`.
#[derive(Debug)]
pub(crate) struct Database {
    /// The connection ends with the object.
    place: Place,
    name: Name,
    pub(super) version: u64,
    /// The stores as the connection sees them.
    pub(super) schema: Arc<Schema>,
    /// The transaction of the upgrade that runs.
    pub(super) upgrade: Option<Gc<Object>>,
    /// The close pending flag.
    pub(super) closed: bool,
}

impl Database {
    pub(super) fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(transaction) = self.upgrade {
            tracer.object(transaction);
        }
    }
}

pub(super) fn database_mut(rt: &mut Runtime, object: Gc<Object>) -> VmResult<&mut Database> {
    target_of(rt, object, |target| match target {
        Target::Database(database) => Some(database),
        _ => None,
    })
}

/// The object of the new connection `connection`.
pub(super) fn new(
    rt: &mut Runtime,
    realm: u32,
    connection: ConnectionId,
    name: Name,
    version: u64,
    schema: Arc<Schema>,
) -> VmResult<Gc<Object>> {
    let table = Rc::clone(&state(rt)?.idb.connections);
    let database = Database {
        place: Place {
            id: connection,
            table: Rc::clone(&table),
        },
        name,
        version,
        schema,
        upgrade: None,
        closed: false,
    };
    let object = new_target(rt, realm, g::IDB_DATABASE, Target::Database(database))?;
    let Some((_, HostData::Generic(data))) = rt.host_object(object.into()) else {
        return Err(illegal());
    };
    table.open.borrow_mut().insert(connection, (object, data));
    Ok(object)
}

/// The names of the stores, sorted.
pub(super) fn store_names(rt: &mut Runtime, object: Gc<Object>) -> VmResult<Vec<Name>> {
    let database = database_mut(rt, object)?;
    let stores = database.schema.stores();
    Ok(stores.map(|(name, _)| name.clone()).collect())
}

/// The key path of an option; `None` if it is not valid.
pub(super) fn key_path(path: &DomStringOrDomStringSequence) -> Option<KeyPath> {
    let valid = |path: &String| {
        let path = swb_idb::name(path);
        keys::is_valid_path(&path).then_some(path)
    };
    match path {
        DomStringOrDomStringSequence::DomString(path) => valid(path).map(KeyPath::One),
        DomStringOrDomStringSequence::DomStringSequence(paths) => {
            let paths: Option<Vec<Name>> = paths.iter().map(valid).collect();
            paths.filter(|paths| !paths.is_empty()).map(KeyPath::Many)
        }
    }
}

/// The transaction of the upgrade that runs, which must be active.
fn active_upgrade(rt: &mut Runtime, object: Gc<Object>) -> b::Result<Gc<Object>> {
    let Some(upgrade) = database_mut(rt, object)?.upgrade else {
        return Err(Exception::dom(
            "InvalidStateError",
            "The database is not running a version change transaction.",
        ));
    };
    transaction::transaction_mut(rt, upgrade)?.check_active()?;
    Ok(upgrade)
}

/// Gives `change` to the databases; the schema of the connection has it already.
pub(super) fn change(rt: &mut Runtime, transaction: Gc<Object>, change: Change) -> VmResult<()> {
    let id = transaction::transaction_mut(rt, transaction)?.id;
    client(rt)?.change(id, change);
    pump(rt)
}

impl g::idb_database::IDBDatabaseImpl for WebState {
    fn name(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        let database = database_mut(cx.rt, this.object)?;
        Ok(String::from_utf16_lossy(&database.name))
    }

    fn version(cx: &mut Cx<'_>, this: Platform) -> b::Result<u64> {
        Ok(database_mut(cx.rt, this.object)?.version)
    }

    fn object_store_names(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let names = store_names(cx.rt, this.object)?;
        Ok(factory::string_list(cx.rt, cx.realm(), names)?)
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbdatabase-close>
    fn close(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        let database = database_mut(cx.rt, this.object)?;
        if std::mem::replace(&mut database.closed, true) {
            return Ok(());
        }
        let connection = database.place.id;
        let agent = &state(cx.rt)?.idb;
        agent.connections.open.borrow_mut().remove(&connection);
        client(cx.rt)?.close(connection);
        Ok(pump(cx.rt)?)
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbdatabase-createobjectstore>
    fn create_object_store(
        cx: &mut Cx<'_>,
        this: Platform,
        name: String,
        options: IDBObjectStoreParameters,
    ) -> b::Result<Gc<Object>> {
        let upgrade = active_upgrade(cx.rt, this.object)?;
        let path = match &options.key_path {
            Some(path) => Some(key_path(path).ok_or_else(|| {
                Exception::dom("SyntaxError", "The keyPath option is not a valid key path.")
            })?),
            None => None,
        };
        let name = swb_idb::name(&name);
        let database = database_mut(cx.rt, this.object)?;
        if database.schema.store(&name).is_some() {
            return Err(Exception::dom(
                "ConstraintError",
                "An object store with the specified name already exists.",
            ));
        }
        let has_place = !matches!(&path, Some(KeyPath::One(path)) if path.is_empty())
            && !matches!(path, Some(KeyPath::Many(_)));
        if options.auto_increment && !has_place {
            return Err(Exception::dom(
                "InvalidAccessError",
                "The autoIncrement option was set but the keyPath option was empty or an array.",
            ));
        }
        let schema = Arc::make_mut(&mut database.schema);
        let id = schema.create_store(name.clone(), path.clone(), options.auto_increment);
        let id = id.ok_or_else(illegal)?;
        let new = Change::CreateStore {
            name,
            key_path: path,
            auto_increment: options.auto_increment,
        };
        change(cx.rt, upgrade, new)?;
        Ok(store::object_of(cx.rt, upgrade, id)?)
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbdatabase-deleteobjectstore>
    fn delete_object_store(cx: &mut Cx<'_>, this: Platform, name: String) -> b::Result<()> {
        let upgrade = active_upgrade(cx.rt, this.object)?;
        let database = database_mut(cx.rt, this.object)?;
        let store = database.schema.store(&swb_idb::name(&name));
        let Some(id) = store.map(|store| store.id) else {
            return Err(Exception::dom(
                "NotFoundError",
                "The specified object store was not found.",
            ));
        };
        Arc::make_mut(&mut database.schema).delete_store(id);
        let transaction = transaction::transaction_mut(cx.rt, upgrade)?;
        transaction.stores.remove(&id);
        Ok(change(cx.rt, upgrade, Change::DeleteStore(id))?)
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbdatabase-transaction>
    fn transaction(
        cx: &mut Cx<'_>,
        this: Platform,
        store_names: DomStringOrDomStringSequence,
        mode: IDBTransactionMode,
        options: IDBTransactionOptions,
    ) -> b::Result<Gc<Object>> {
        let invalid = |text| Err(Exception::dom("InvalidStateError", text));
        let database = database_mut(cx.rt, this.object)?;
        if database.upgrade.is_some() {
            return invalid("A version change transaction is running.");
        }
        if database.closed {
            return invalid("The database connection is closing.");
        }
        let mut names: Vec<Name> = match store_names {
            DomStringOrDomStringSequence::DomString(name) => vec![swb_idb::name(&name)],
            DomStringOrDomStringSequence::DomStringSequence(names) => {
                names.iter().map(|name| swb_idb::name(name)).collect()
            }
        };
        names.sort_unstable();
        names.dedup();
        let find = |name: &Name| database.schema.store(name).map(|store| store.id);
        let stores: Option<Vec<u64>> = names.iter().map(find).collect();
        let Some(stores) = stores else {
            return Err(Exception::dom(
                "NotFoundError",
                "One of the specified object stores was not found.",
            ));
        };
        if stores.is_empty() {
            return Err(Exception::dom(
                "InvalidAccessError",
                "The storeNames parameter was empty.",
            ));
        }
        if mode == IDBTransactionMode::Versionchange {
            return Err(Exception::type_error(
                "The mode provided ('versionchange') is not one of 'readonly' or 'readwrite'.",
            ));
        }
        let connection = database.place.id;
        let write = mode == IDBTransactionMode::Readwrite;
        let strict = options.durability == IDBTransactionDurability::Strict;
        let client = client(cx.rt)?;
        let id = client
            .begin(connection, stores, write, strict)
            .map_err(|error| error_exception(&error))?;
        let made = transaction::start(cx.rt, this.object, id, mode, options.durability, names);
        if made.is_err() {
            client.abort(id);
        }
        Ok(made?)
    }
}
