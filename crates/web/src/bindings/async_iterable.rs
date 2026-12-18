//! Asynchronously iterable declarations (Web IDL §3.7.10,
//! <https://webidl.spec.whatwg.org/#es-asynchronous-iterable>).
//!
//! The generated glue of an interface with `async_iterable<V>` defines
//! `values` and `@@asyncIterator` (one function) and the asynchronous
//! iterator prototype object of the interface ([`iterator_prototype`]:
//! `next`, `return` and `@@toStringTag`, `[[Prototype]]`
//! `%AsyncIteratorPrototype%`). A default asynchronous iterator object is a
//! host object of the iterator class (`"X AsyncIterator"`) with an
//! [`IteratorState`]: its target, the host's steps ([`Steps`], plain
//! functions of the generated glue), the ongoing promise, "is finished",
//! and a value that the host keeps with it ([`set_slot`]: the reader of a
//! `ReadableStream`).
//!
//! The algorithms of `next` and `return` are those of §3.7.10.2. Their
//! built-in functions for promise reactions are internal continuations
//! ([`swb_js::Runtime::upon_settlement`]) with a record as their data: a
//! host object of the iterator class without a prototype whose data is a
//! [`Record`] (so it fails the brand check of an iterator). A step that
//! resolves a promise with the result of other steps resolves it with
//! that promise, as the capability of `PerformPromiseThen` does, so the
//! number of jobs is the standard's.

use swb_js::{
    Attributes, ClassId, Gc, GenericData, HostData, NativeCall, NativeReturn, Object, ReactionKind,
    Runtime, Tracer, Value, VmError, VmResult,
};

use super::{Exception, Host, Platform, Result, glue_state};

/// "Get the next iteration result" of the host: a promise that the host
/// settles with the next value, with [`end_of_iteration`] or with a
/// rejection. Called with the realm of the iterator, its target and the
/// iterator.
pub type NextFn = fn(&mut Runtime, u32, Platform, Gc<Object>) -> Result<Gc<Object>>;

/// The asynchronous iterator return algorithm of the host, given the
/// argument of `return`: a promise.
pub type ReturnFn = fn(&mut Runtime, u32, Platform, Gc<Object>, Value) -> Result<Gc<Object>>;

/// The host's steps of an iterator.
#[derive(Clone, Copy)]
pub struct Steps {
    /// "Get the next iteration result".
    pub next: NextFn,
    /// The asynchronous iterator return algorithm.
    pub ret: ReturnFn,
}

/// The internal values of a default asynchronous iterator object
/// (§3.7.10.1).
struct IteratorState {
    target: Gc<Object>,
    steps: Steps,
    /// The ongoing promise.
    ongoing: Option<Gc<Object>>,
    /// "Is finished".
    finished: bool,
    /// The host's value.
    slot: Value,
}

impl GenericData for IteratorState {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.target);
        if let Some(ongoing) = self.ongoing {
            tracer.object(ongoing);
        }
        tracer.value(self.slot);
    }

    fn heap_size(&self) -> usize {
        64
    }
}

/// The data of an internal continuation: the iterator, the promise that
/// the continuation settles and the argument of `return`.
struct Record {
    iterator: Gc<Object>,
    promise: Gc<Object>,
    value: Value,
}

impl GenericData for Record {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.iterator);
        tracer.object(self.promise);
        tracer.value(self.value);
    }

    fn heap_size(&self) -> usize {
        32
    }
}

/// Creates the asynchronous iterator prototype object of an interface in
/// `realm` (§3.7.10.2) and keeps it in the glue state: `next` (length 0)
/// and `return` (length 1), `@@toStringTag` (the name of the iterator
/// class, `"X AsyncIterator"`), and `%AsyncIteratorPrototype%` as its
/// prototype.
pub fn iterator_prototype<H: Host>(
    rt: &mut Runtime,
    realm: u32,
    class: ClassId,
    next: swb_js::NativeFn,
    ret: swb_js::NativeFn,
) -> VmResult<Gc<Object>> {
    let prototype = rt.new_plain_object(realm)?;
    let prototypes = &mut glue_state::<H>(rt)?.iterator_prototypes;
    prototypes.retain(|(key, _)| *key != (realm, class));
    prototypes.push(((realm, class), prototype));
    let parent = rt.async_iterator_prototype(realm)?;
    rt.heap_mut()
        .set_prototype_of(prototype, Some(parent))
        .map_err(VmError::from)?;
    rt.define_method(realm, prototype, "next", 0, next, Attributes::MEMBER)?;
    rt.define_method(realm, prototype, "return", 1, ret, Attributes::MEMBER)?;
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

/// `@@asyncIterator` of a value asynchronously iterable declaration: the
/// `values` function, not enumerable (`DefineMethodProperty`).
pub fn define_async_iterator(
    rt: &mut Runtime,
    prototype: Gc<Object>,
    values: Gc<Object>,
) -> VmResult<()> {
    let key = rt.async_iterator_key();
    rt.define_value_with_key(prototype, key, values.into(), Attributes::HIDDEN)
}

/// A new default asynchronous iterator object of the iterator class
/// `class` for `target`, not finished, without an ongoing promise.
pub fn new_iterator<H: Host>(
    rt: &mut Runtime,
    realm: u32,
    class: ClassId,
    target: Gc<Object>,
    steps: Steps,
) -> VmResult<Gc<Object>> {
    let prototype = glue_state::<H>(rt)?
        .iterator_prototypes
        .iter()
        .find(|(key, _)| *key == (realm, class))
        .map(|&(_, prototype)| prototype)
        .ok_or(VmError::type_error("the iterator prototype is missing"))?;
    let data = rt.alloc_host_data(IteratorState {
        target,
        steps,
        ongoing: None,
        finished: false,
        slot: Value::Undefined,
    })?;
    rt.new_host_object_with_proto(realm, Some(prototype), class, data)
}

/// Keeps `value` with the iterator (the host's own internal value).
pub fn set_slot(rt: &mut Runtime, iterator: Gc<Object>, value: Value) -> VmResult<()> {
    state_mut(rt, iterator)?.slot = value;
    Ok(())
}

/// The value that the host keeps with the iterator.
pub fn slot(rt: &mut Runtime, iterator: Gc<Object>) -> VmResult<Value> {
    Ok(state_mut(rt, iterator)?.slot)
}

/// The value with which the host's promise of "get the next iteration
/// result" fulfills at the end ("end of iteration"): one object of the
/// runtime without a prototype, which no script sees.
pub fn end_of_iteration<H: Host>(rt: &mut Runtime) -> VmResult<Value> {
    if let Some(marker) = glue_state::<H>(rt)?.end_of_iteration {
        return Ok(marker.into());
    }
    let realm = rt.running_realm();
    let marker = rt.new_plain_object(realm)?;
    rt.heap_mut()
        .set_prototype_of(marker, None)
        .map_err(VmError::from)?;
    glue_state::<H>(rt)?.end_of_iteration = Some(marker);
    Ok(marker.into())
}

/// The state of an iterator object.
fn state_mut(rt: &mut Runtime, iterator: Gc<Object>) -> VmResult<&mut IteratorState> {
    let Some((_, HostData::Generic(handle))) = rt.host_object(iterator.into()) else {
        return Err(VmError::type_error("not an asynchronous iterator"));
    };
    rt.heap_mut()
        .generic_mut::<IteratorState>(handle)
        .map_err(|_| VmError::type_error("not an asynchronous iterator"))
}

/// The iterator `value` if it is a default asynchronous iterator object of
/// `class`.
fn iterator_of(rt: &Runtime, value: Value, class: ClassId) -> Option<Gc<Object>> {
    let (found, HostData::Generic(handle)) = rt.host_object(value)? else {
        return None;
    };
    let Value::Object(object) = value else {
        return None;
    };
    (found == class && rt.heap().generic::<IteratorState>(handle).is_ok()).then_some(object)
}

/// A promise of `realm` rejected with a new `TypeError` (the failed brand
/// check of `next` and `return`), with Chromium's message: `Failed to
/// execute 'next' on 'AsyncIterator_ReadableStream': Illegal invocation`.
fn rejected_type_error(
    rt: &mut Runtime,
    realm: u32,
    class: ClassId,
    method: &str,
) -> VmResult<NativeReturn> {
    let interface = rt
        .class_name(class)
        .map(|name| name.trim_end_matches(" AsyncIterator").to_owned())
        .unwrap_or_default();
    let message =
        format!("Failed to execute '{method}' on 'AsyncIterator_{interface}': Illegal invocation");
    let error = rt.new_error(swb_js::ThrowKind::TypeError, &message)?;
    Ok(NativeReturn::Value(
        rt.rejected_promise(realm, error.into())?,
    ))
}

/// A record object for an internal continuation.
fn record(
    rt: &mut Runtime,
    iterator: Gc<Object>,
    promise: Gc<Object>,
    value: Value,
) -> VmResult<Value> {
    let (class, _) = rt
        .host_object(iterator.into())
        .ok_or(VmError::invariant("an iterator that is no host object"))?;
    let realm = realm_of(rt, iterator);
    let data = rt.alloc_host_data(Record {
        iterator,
        promise,
        value,
    })?;
    Ok(rt
        .new_host_object_with_proto(realm, None, class, data)?
        .into())
}

/// The fields of a record object.
fn record_fields(rt: &Runtime, data: Value) -> VmResult<(Gc<Object>, Gc<Object>, Value)> {
    let Some((_, HostData::Generic(handle))) = rt.host_object(data) else {
        return Err(VmError::invariant("a continuation without its record"));
    };
    let record = rt.heap().generic::<Record>(handle).map_err(VmError::from)?;
    Ok((record.iterator, record.promise, record.value))
}

/// The realm of an object of the bindings.
fn realm_of(rt: &Runtime, object: Gc<Object>) -> u32 {
    rt.host_object_realm(object.into())
        .unwrap_or_else(|| rt.running_realm())
}

/// `CreateIteratorResultObject(value, done)` (ECMA-262 §7.4.14) in
/// Chromium's order of the properties (measured: `done` first, as in
/// [`super::iterable::iterator_result`]).
fn iterator_result(rt: &mut Runtime, realm: u32, value: Value, done: bool) -> VmResult<Value> {
    super::keep(rt, value);
    let object = rt.new_plain_object(realm)?;
    super::to_js::dictionary_member(rt, object, "done", Value::Bool(done))?;
    super::to_js::dictionary_member(rt, object, "value", value)?;
    Ok(object.into())
}

/// `next` of an asynchronous iterator prototype object (§3.7.10.2).
pub fn next<H: Host>(
    rt: &mut Runtime,
    call: &NativeCall,
    class: ClassId,
) -> VmResult<NativeReturn> {
    let realm = call.realm();
    let Some(iterator) = iterator_of(rt, call.this(), class) else {
        return rejected_type_error(rt, realm, class, "next");
    };
    let ongoing = state_mut(rt, iterator)?.ongoing;
    let promise = match ongoing {
        Some(ongoing) => {
            let after = rt.new_pending_promise(realm)?;
            let data = record(rt, iterator, after, Value::Undefined)?;
            rt.upon_settlement(ongoing, after_ongoing_next::<H>, data)?;
            after
        }
        None => next_steps::<H>(rt, iterator)?,
    };
    state_mut(rt, iterator)?.ongoing = Some(promise);
    Ok(NativeReturn::Value(promise.into()))
}

/// The steps "nextSteps" of `next`: a promise of the next result.
fn next_steps<H: Host>(rt: &mut Runtime, iterator: Gc<Object>) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, iterator);
    let promise = rt.new_pending_promise(realm)?;
    let state = state_mut(rt, iterator)?;
    if state.finished {
        let result = iterator_result(rt, realm, Value::Undefined, true)?;
        rt.resolve_pending_promise(promise, result)?;
        return Ok(promise);
    }
    let (target, steps) = (state.target, state.steps);
    let target = platform(rt, target)?;
    let next = (steps.next)(rt, realm, target, iterator).map_err(Exception::into_vm_error)?;
    let data = record(rt, iterator, promise, Value::Undefined)?;
    rt.upon_settlement(next, next_settled::<H>, data)?;
    Ok(promise)
}

/// The target as a platform object.
fn platform(rt: &Runtime, target: Gc<Object>) -> VmResult<Platform> {
    let (_, data) = rt.host_object(target.into()).ok_or(VmError::invariant(
        "the target of an iterator is no platform object",
    ))?;
    Ok(Platform {
        object: target,
        data,
    })
}

/// The ongoing promise of `next` settled: run "nextSteps" and resolve the
/// promise of this `next` with their promise.
fn after_ongoing_next<H: Host>(
    rt: &mut Runtime,
    data: Value,
    _: ReactionKind,
    _: Value,
) -> VmResult<Value> {
    let (iterator, after, _) = record_fields(rt, data)?;
    let promise = next_steps::<H>(rt, iterator)?;
    rt.resolve_pending_promise(after, promise.into())?;
    Ok(Value::Undefined)
}

/// The host's promise of the next result settled: "fulfillSteps" or
/// "rejectSteps" of `next`.
fn next_settled<H: Host>(
    rt: &mut Runtime,
    data: Value,
    kind: ReactionKind,
    value: Value,
) -> VmResult<Value> {
    let (iterator, promise, _) = record_fields(rt, data)?;
    let realm = realm_of(rt, iterator);
    let end = end_of_iteration::<H>(rt)?;
    let state = state_mut(rt, iterator)?;
    state.ongoing = None;
    match kind {
        ReactionKind::Fulfill => {
            let done = value == end;
            if done {
                state.finished = true;
            }
            let value = if done { Value::Undefined } else { value };
            let result = iterator_result(rt, realm, value, done)?;
            rt.resolve_pending_promise(promise, result)?;
        }
        ReactionKind::Reject => {
            state.finished = true;
            rt.reject_pending_promise(promise, value)?;
        }
    }
    Ok(Value::Undefined)
}

/// `return` of an asynchronous iterator prototype object (§3.7.10.2).
pub fn return_steps<H: Host>(
    rt: &mut Runtime,
    call: &NativeCall,
    class: ClassId,
) -> VmResult<NativeReturn> {
    let realm = call.realm();
    let Some(iterator) = iterator_of(rt, call.this(), class) else {
        return rejected_type_error(rt, realm, class, "return");
    };
    let value = rt.arg(call, 0);
    let ongoing = match state_mut(rt, iterator)?.ongoing {
        Some(ongoing) => {
            let after = rt.new_pending_promise(realm)?;
            let data = record(rt, iterator, after, value)?;
            rt.upon_settlement(ongoing, after_ongoing_return, data)?;
            after
        }
        None => run_return_steps(rt, iterator, value)?,
    };
    state_mut(rt, iterator)?.ongoing = Some(ongoing);
    let promise = rt.new_pending_promise(realm)?;
    let data = record(rt, iterator, promise, value)?;
    rt.upon_settlement(ongoing, return_settled, data)?;
    Ok(NativeReturn::Value(promise.into()))
}

/// The steps "returnSteps" of `return`.
fn run_return_steps(rt: &mut Runtime, iterator: Gc<Object>, value: Value) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, iterator);
    let state = state_mut(rt, iterator)?;
    if state.finished {
        let promise = rt.new_pending_promise(realm)?;
        let result = iterator_result(rt, realm, value, true)?;
        rt.resolve_pending_promise(promise, result)?;
        return Ok(promise);
    }
    state.finished = true;
    let (target, steps) = (state.target, state.steps);
    let target = platform(rt, target)?;
    (steps.ret)(rt, realm, target, iterator, value).map_err(Exception::into_vm_error)
}

/// The ongoing promise of `return` settled: run "returnSteps".
fn after_ongoing_return(
    rt: &mut Runtime,
    data: Value,
    _: ReactionKind,
    _: Value,
) -> VmResult<Value> {
    let (iterator, after, value) = record_fields(rt, data)?;
    let promise = run_return_steps(rt, iterator, value)?;
    rt.resolve_pending_promise(after, promise.into())?;
    Ok(Value::Undefined)
}

/// The promise of "returnSteps" settled: the result `{ value, done: true }`,
/// or its rejection.
fn return_settled(
    rt: &mut Runtime,
    data: Value,
    kind: ReactionKind,
    reason: Value,
) -> VmResult<Value> {
    let (iterator, promise, value) = record_fields(rt, data)?;
    match kind {
        ReactionKind::Fulfill => {
            let realm = realm_of(rt, iterator);
            let result = iterator_result(rt, realm, value, true)?;
            rt.resolve_pending_promise(promise, result)?;
        }
        ReactionKind::Reject => rt.reject_pending_promise(promise, reason)?,
    }
    Ok(Value::Undefined)
}
