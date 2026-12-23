//! `indexedDB` (<https://w3c.github.io/IndexedDB/#factory-interface>), `navigator.storage`
//! (<https://storage.spec.whatwg.org/#storagemanager>) and `DOMStringList`.

use swb_idb::Name;
use swb_js::{Gc, GenericData, HostData, Object, Runtime, Tracer, VmResult};

use super::keys::key_of;
use super::{Asked, client, illegal, new_request, pump, request, storage_key};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::{IDBDatabaseInfo, StorageEstimate};
use crate::state::{WebState, state_mut, window_object};

/// The data of an object that has none.
struct NoData;

impl GenericData for NoData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        0
    }
}

/// `self.indexedDB`: one object per window or worker.
pub(crate) fn factory_object(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
    window_object(
        cx,
        |doc| &mut doc.indexed_db,
        g::IDB_FACTORY,
        |rt| rt.alloc_host_data(NoData),
    )
}

/// `navigator.storage`: one object per window or worker.
pub(crate) fn storage_manager_object(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
    window_object(
        cx,
        |doc| &mut doc.storage_manager,
        g::STORAGE_MANAGER,
        |rt| rt.alloc_host_data(NoData),
    )
}

fn denied() -> Exception {
    Exception::security("access to the Indexed Database API is denied in this context.")
}

/// A new `IDBOpenDBRequest` for the database `name` that waits in the table of the runtime,
/// with its number.
fn ask_open(cx: &mut Cx<'_>, name: Name) -> b::Result<(u64, Gc<Object>)> {
    let id = new_request(cx.rt)?;
    let realm = cx.realm();
    let object = request::new_open_request(cx.rt, realm, id, name)?;
    let asked = &mut state_mut(cx.rt)?.idb.asked;
    asked.insert(id, Asked::Request(object));
    Ok((id, object))
}

/// The promise of `databases()` gets its value.
pub(super) fn resolve_list(
    rt: &mut Runtime,
    promise: Gc<Object>,
    realm: u32,
    databases: &[(Name, u64)],
) -> VmResult<()> {
    let list = b::to_js::sequence(rt, realm, databases, |rt, (name, version)| {
        let info = IDBDatabaseInfo {
            name: Some(String::from_utf16_lossy(name)),
            version: Some(*version),
        };
        info.to_js::<WebState>(rt, realm)
    })?;
    b::keep(rt, list);
    rt.resolve_pending_promise(promise, list)?;
    Ok(())
}

/// The promise of `estimate()` gets its value.
pub(super) fn resolve_estimate(
    rt: &mut Runtime,
    promise: Gc<Object>,
    realm: u32,
    used: u64,
    quota: u64,
) -> VmResult<()> {
    let estimate = StorageEstimate {
        quota: Some(quota),
        usage: Some(used),
    };
    let value = estimate.to_js::<WebState>(rt, realm)?;
    b::keep(rt, value);
    rt.resolve_pending_promise(promise, value)?;
    Ok(())
}

/// A promise for the answer of the databases, with the number of its request.
fn ask_promise(cx: &mut Cx<'_>) -> b::Result<(u64, Gc<Object>)> {
    let realm = cx.realm();
    let promise = cx.rt.new_pending_promise(realm)?;
    b::keep(cx.rt, promise.into());
    let id = new_request(cx.rt)?;
    let asked = &mut state_mut(cx.rt)?.idb.asked;
    asked.insert(id, Asked::Promise(promise, realm));
    Ok((id, promise))
}

impl g::idb_factory::IDBFactoryImpl for WebState {
    /// <https://w3c.github.io/IndexedDB/#dom-idbfactory-cmp>
    fn cmp(
        cx: &mut Cx<'_>,
        _this: Platform,
        first: swb_js::Value,
        second: swb_js::Value,
    ) -> b::Result<i16> {
        let first = key_of(cx.rt, first)?;
        let second = key_of(cx.rt, second)?;
        Ok(first.cmp(&second) as i16)
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbfactory-databases>
    fn databases(cx: &mut Cx<'_>, _this: Platform) -> b::Result<Gc<Object>> {
        let Some(key) = storage_key(cx.rt) else {
            return Err(Exception::dom(
                "SecurityError",
                "Access to the IndexedDB API is denied in this context.",
            ));
        };
        let (id, promise) = ask_promise(cx)?;
        client(cx.rt)?.list(&key, id);
        pump(cx.rt)?;
        Ok(promise)
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbfactory-deletedatabase>
    fn delete_database(cx: &mut Cx<'_>, _this: Platform, name: String) -> b::Result<Gc<Object>> {
        let key = storage_key(cx.rt).ok_or_else(denied)?;
        let name = swb_idb::name(&name);
        let (id, object) = ask_open(cx, name.clone())?;
        client(cx.rt)?.delete(&key, &name, id);
        pump(cx.rt)?;
        Ok(object)
    }

    /// <https://w3c.github.io/IndexedDB/#dom-idbfactory-open>
    fn open(
        cx: &mut Cx<'_>,
        _this: Platform,
        name: String,
        version: Option<u64>,
    ) -> b::Result<Gc<Object>> {
        if version == Some(0) {
            return Err(Exception::type_error("The version provided must not be 0."));
        }
        let key = storage_key(cx.rt).ok_or_else(denied)?;
        let name = swb_idb::name(&name);
        let (id, object) = ask_open(cx, name.clone())?;
        client(cx.rt)?.open(&key, &name, version, id);
        pump(cx.rt)?;
        Ok(object)
    }
}

// ----- navigator.storage -----

impl g::storage_manager::StorageManagerImpl for WebState {
    /// What the databases of the storage key use, and may use. The other storage of a page
    /// (`localStorage`, cookies) does not count, as the standard says for
    /// `localStorage`.
    fn estimate(cx: &mut Cx<'_>, _this: Platform) -> b::Result<Gc<Object>> {
        let Some(key) = storage_key(cx.rt) else {
            return Err(Exception::type_error(
                "The operation is not supported in this context.",
            ));
        };
        let (id, promise) = ask_promise(cx)?;
        client(cx.rt)?.usage(&key, id);
        pump(cx.rt)?;
        Ok(promise)
    }

    /// Nobody deletes the data of a site but the user.
    fn persisted(cx: &mut Cx<'_>, _this: Platform) -> b::Result<Gc<Object>> {
        resolved(cx, false.into())
    }

    /// swb asks nobody: the answer is no.
    fn persist(cx: &mut Cx<'_>, _this: Platform) -> b::Result<Gc<Object>> {
        resolved(cx, false.into())
    }
}

fn resolved(cx: &mut Cx<'_>, value: swb_js::Value) -> b::Result<Gc<Object>> {
    b::keep(cx.rt, value);
    let realm = cx.realm();
    let promise = cx.rt.new_pending_promise(realm)?;
    cx.rt.resolve_pending_promise(promise, value)?;
    Ok(promise)
}

// ----- DOMStringList -----

/// The data of a `DOMStringList`: sorted strings.
struct StringList(Vec<Name>);

impl GenericData for StringList {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        // The strings belong to the schema.
        self.0.capacity() * size_of::<Name>()
    }
}

/// A new `DOMStringList` of sorted names.
pub(super) fn string_list(rt: &mut Runtime, realm: u32, names: Vec<Name>) -> VmResult<Gc<Object>> {
    let data = rt.alloc_host_data(StringList(names))?;
    rt.new_host_object(realm, g::DOM_STRING_LIST, data)
}

fn strings<'a>(cx: &'a Cx<'_>, this: Platform) -> b::Result<&'a [Name]> {
    match this.data {
        HostData::Generic(handle) => match cx.rt.heap().generic::<StringList>(handle) {
            Ok(list) => Ok(&list.0),
            Err(_) => Err(illegal().into()),
        },
        HostData::Word(_) => Err(illegal().into()),
    }
}

impl g::dom_string_list::DOMStringListImpl for WebState {
    fn length(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Self::index_count(cx, this)
    }

    fn contains(cx: &mut Cx<'_>, this: Platform, string: String) -> b::Result<bool> {
        let name = swb_idb::name(&string);
        Ok(strings(cx, this)?.binary_search(&name).is_ok())
    }

    fn item(cx: &mut Cx<'_>, this: Platform, index: u32) -> b::Result<Option<String>> {
        let name = strings(cx, this)?.get(index as usize);
        Ok(name.map(|name| String::from_utf16_lossy(name)))
    }

    fn index_count(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Ok(u32::try_from(strings(cx, this)?.len()).unwrap_or(u32::MAX))
    }
}
