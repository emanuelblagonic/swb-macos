//! Iterable declarations (Web IDL §3.7.9,
//! <https://webidl.spec.whatwg.org/#es-iterable>).
//!
//! - A value iterator (`iterable<V>` on an interface with an indexed
//!   property getter) uses the functions of `%Array.prototype%`:
//!   `entries`, `keys`, `values` and `forEach` are those functions, and
//!   `@@iterator` of every interface that declares an indexed property
//!   getter is `%Array.prototype.values%` ([`define_value_iterator`],
//!   [`define_indexed_iterator`]). The functions are those that the realm
//!   had before any script ran (`glue::Builtins`): an interface is created
//!   at its first use, maybe after a script replaced them.
//! - A pair iterator (`iterable<K, V>`) has `entries` (also `@@iterator`),
//!   `keys`, `values` and `forEach` of its own; the first three return a
//!   default iterator object ([`new_iterator`]), a host object of the
//!   iterator class (named "X Iterator") whose prototype is the iterator
//!   prototype object of the interface ([`iterator_prototype`]: `next` and
//!   `@@toStringTag`, `[[Prototype]]` `%Iterator.prototype%`).
//!
//! Chromium's property order and attributes (measured in
//! `tools/probes/web-legacy.json`): a value iterator's four functions come
//! first on the prototype (`entries`, `keys`, `values`, `forEach`), a pair
//! iterator's after the operations (`entries`, `forEach`, `keys`,
//! `values`); `@@iterator` is not enumerable. Chromium's iterator results
//! list `done` before `value` ([`iterator_result`]).

use swb_js::{
    Attributes, ClassId, Gc, Generic, GenericData, HostData, Object, Runtime, Tracer, Value,
    VmError, VmResult,
};

use super::{Host, Platform, glue_state};

/// The kind of a default iterator object (§3.7.9.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `keys()`.
    Key,
    /// `values()`.
    Value,
    /// `entries()` and `@@iterator`.
    KeyValue,
}

/// The internal values of a default iterator object.
struct IteratorState {
    target: Gc<Object>,
    kind: Kind,
    index: u32,
    /// The elements of a `setlike` when the iterator was made.
    snapshot: Option<Vec<Value>>,
}

impl GenericData for IteratorState {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.target);
        for value in self.snapshot.iter().flatten() {
            tracer.value(*value);
        }
    }

    fn heap_size(&self) -> usize {
        self.snapshot
            .as_ref()
            .map_or(0, |values| values.capacity() * size_of::<Value>())
    }
}

/// The value iterator of an interface (§3.7.9 step 2): `entries`, `keys`,
/// `values` and `forEach` of `%Array.prototype%` on the prototype (the
/// functions as they were before any script ran, [`super::glue::Builtins`]).
pub fn define_value_iterator<H: Host>(
    rt: &mut Runtime,
    realm: u32,
    prototype: Gc<Object>,
) -> VmResult<()> {
    let builtins = super::glue::builtins::<H>(rt, realm)?;
    for (name, function) in [
        ("entries", builtins.array_entries),
        ("keys", builtins.array_keys),
        ("values", builtins.array_values),
        ("forEach", builtins.array_for_each),
    ] {
        rt.define_value(prototype, name, function, Attributes::MEMBER)?;
    }
    Ok(())
}

/// `@@iterator` of an interface with an indexed property getter (§3.7.9
/// step 1): `%Array.prototype.values%`, not enumerable.
pub fn define_indexed_iterator<H: Host>(
    rt: &mut Runtime,
    realm: u32,
    prototype: Gc<Object>,
) -> VmResult<()> {
    let values = super::glue::builtins::<H>(rt, realm)?.array_values;
    let key = rt.iterator_key();
    rt.define_value_with_key(prototype, key, values, Attributes::HIDDEN)
}

/// `@@iterator` of a pair iterator: the `entries` function (`values` for
/// `setlike`), not enumerable.
pub fn define_pair_iterator(
    rt: &mut Runtime,
    prototype: Gc<Object>,
    entries: Gc<Object>,
) -> VmResult<()> {
    let key = rt.iterator_key();
    rt.define_value_with_key(prototype, key, entries.into(), Attributes::HIDDEN)
}

/// Creates the iterator prototype object of an interface with a pair
/// iterator in `realm` (§3.7.9.2) and keeps it in the glue state: `next`
/// (the native function `next`) and `@@toStringTag` (the name of the
/// iterator class, "X Iterator"), with `%Iterator.prototype%` as its
/// prototype.
pub fn iterator_prototype<H: Host>(
    rt: &mut Runtime,
    realm: u32,
    class: ClassId,
    next: swb_js::NativeFn,
) -> VmResult<Gc<Object>> {
    let prototype = rt.new_plain_object(realm)?;
    // A creation that failed may have left one: the new one replaces it.
    let prototypes = &mut glue_state::<H>(rt)?.iterator_prototypes;
    prototypes.retain(|(key, _)| *key != (realm, class));
    prototypes.push(((realm, class), prototype));
    let parent = super::glue::builtins::<H>(rt, realm)?.iterator_prototype;
    rt.heap_mut()
        .set_prototype_of(prototype, Some(parent))
        .map_err(VmError::from)?;
    rt.define_method(realm, prototype, "next", 0, next, Attributes::MEMBER)?;
    let name = rt
        .class_name(class)
        .ok_or(VmError::type_error("an iterator class without a name"))?
        .to_owned();
    let tag = rt.string_value(&name)?;
    let key = rt.to_string_tag_key();
    let attributes = Attributes {
        writable: false,
        enumerable: false,
        configurable: true,
    };
    rt.define_value_with_key(prototype, key, tag, attributes)?;
    Ok(prototype)
}

/// A new default iterator object of the iterator class `class` for
/// `target` (§3.7.9.1), with the index 0.
pub fn new_iterator<H: Host>(
    rt: &mut Runtime,
    realm: u32,
    class: ClassId,
    target: Gc<Object>,
    kind: Kind,
) -> VmResult<Gc<Object>> {
    let prototype = glue_state::<H>(rt)?
        .iterator_prototypes
        .iter()
        .find(|(key, _)| *key == (realm, class))
        .map(|&(_, prototype)| prototype)
        .ok_or(VmError::type_error("the iterator prototype is missing"))?;
    let data = rt.alloc_host_data(IteratorState {
        target,
        kind,
        index: 0,
        snapshot: None,
    })?;
    rt.new_host_object_with_proto(realm, Some(prototype), class, data)
}

/// A new default iterator object over the elements `values` of a `setlike`
/// (the elements that it had when the iterator was made; Chromium does not
/// show a later change to the iterator, measured for `FontFaceSet`).
pub fn new_snapshot_iterator<H: Host>(
    rt: &mut Runtime,
    realm: u32,
    class: ClassId,
    target: Gc<Object>,
    kind: Kind,
    values: Vec<Value>,
) -> VmResult<Gc<Object>> {
    let prototype = glue_state::<H>(rt)?
        .iterator_prototypes
        .iter()
        .find(|(key, _)| *key == (realm, class))
        .map(|&(_, prototype)| prototype)
        .ok_or(VmError::type_error("the iterator prototype is missing"))?;
    let data = rt.alloc_host_data(IteratorState {
        target,
        kind,
        index: 0,
        snapshot: Some(values),
    })?;
    rt.new_host_object_with_proto(realm, Some(prototype), class, data)
}

/// A step of `next` of a snapshot iterator: the brand check, the kind and
/// the next element (`None` at the end).
pub fn snapshot_step(
    rt: &Runtime,
    call: &swb_js::NativeCall,
    class: ClassId,
) -> super::Result<(Gc<Generic>, Kind, Option<Value>)> {
    let HostData::Generic(handle) = rt.this_host_data(call, class)? else {
        return Err(VmError::type_error("Illegal invocation").into());
    };
    let state = rt
        .heap()
        .generic::<IteratorState>(handle)
        .map_err(VmError::from)?;
    let current = state
        .snapshot
        .as_ref()
        .and_then(|values| values.get(state.index as usize).copied());
    Ok((handle, state.kind, current))
}

/// A step of `next` (§3.7.9.2): the brand check of `this` (a default
/// iterator object of `class`, else `TypeError: Illegal invocation`), its
/// target (with the target's host data), kind and index.
pub fn step(
    rt: &Runtime,
    call: &swb_js::NativeCall,
    class: ClassId,
) -> super::Result<(Gc<Generic>, Platform, Kind, u32)> {
    let HostData::Generic(handle) = rt.this_host_data(call, class)? else {
        return Err(VmError::type_error("Illegal invocation").into());
    };
    let state = rt
        .heap()
        .generic::<IteratorState>(handle)
        .map_err(VmError::from)?;
    let (target, kind, index) = (state.target, state.kind, state.index);
    let (_, data) = rt
        .host_object(target.into())
        .ok_or(VmError::type_error("Illegal invocation"))?;
    Ok((
        handle,
        Platform {
            object: target,
            data,
        },
        kind,
        index,
    ))
}

/// Moves a default iterator object to the next pair.
pub fn advance(rt: &mut Runtime, handle: Gc<Generic>) -> VmResult<()> {
    let state = rt
        .heap_mut()
        .generic_mut::<IteratorState>(handle)
        .map_err(VmError::from)?;
    state.index = state.index.saturating_add(1);
    Ok(())
}

/// The iterator result object (`CreateIteratorResultObject`): `{ done,
/// value }`, in Chromium's order (measured: `done` first); `None` is the
/// end (`value` undefined).
pub fn iterator_result(rt: &mut Runtime, realm: u32, value: Option<Value>) -> VmResult<Value> {
    let object = rt.new_plain_object(realm)?;
    let done = Value::Bool(value.is_none());
    super::to_js::dictionary_member(rt, object, "done", done)?;
    super::to_js::dictionary_member(rt, object, "value", value.unwrap_or(Value::Undefined))?;
    Ok(object.into())
}

/// The `[key, value]` array of an entry.
pub fn entry(rt: &mut Runtime, realm: u32, key: Value, value: Value) -> VmResult<Value> {
    super::keep(rt, key);
    super::keep(rt, value);
    Ok(rt.new_array_of(realm, &[key, value])?.into())
}

/// The callback of `forEach` (converted to `Function`: a callable value,
/// else "parameter 1 is not of type 'Function'.").
pub fn callback(rt: &Runtime, value: Value) -> super::Result<Value> {
    if rt.callable(value)? {
        Ok(value)
    } else {
        Err(super::Exception::NotOfType("Function".into()))
    }
}
