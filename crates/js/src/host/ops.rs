//! The ECMAScript abstract operations that the Web IDL bindings use
//! (ADR 0028 section 5; Web IDL §3.2,
//! <https://webidl.spec.whatwg.org/#es-type-mapping>): conversions,
//! property access, iteration, arrays and objects, promises and error
//! objects. Each method is a thin public entry to the engine's own
//! implementation of the operation, so the bindings convert values as the
//! built-in functions do.
//!
//! Values that these methods return are recorded in the current handle
//! scope (inside a native function, the scope of the call), as the other
//! results of the embedding API. Outside a native function (the host's own
//! setup), each method runs in a scope of its own, and the caller stores a
//! result in its traced state before the next allocation.

use crate::error::ThrowKind;
use crate::heap::Gc;
use crate::object::{Object, Property, PropertyDescriptor};
use crate::runtime::Runtime;
use crate::string::PropertyKey;
use crate::value::Value;
use crate::vm::{Intrinsic, IteratorRecord, VmError, VmResult};

/// An iterator that a native function steps (ECMA-262 §7.4.1, an
/// Iterator Record): made by [`Runtime::iterator_from_method`], stepped by
/// [`Runtime::iterator_next`]. Its values are recorded in the handle scope
/// that was open when it was made, so it must not outlive that scope.
#[derive(Clone, Copy, Debug)]
pub struct ScriptIterator(IteratorRecord);

impl Runtime {
    /// `ToNumber(value)` (ECMA-262 §7.1.4). Can run script code
    /// (`valueOf`, `toString`).
    pub fn number_of(&mut self, value: Value) -> VmResult<f64> {
        self.in_scope(|rt| rt.to_number(value))
    }

    /// `ToString(value)` (ECMA-262 §7.1.17) as code units: unpaired
    /// surrogates stay (Web IDL `DOMString`, which `TextEncoderStream`
    /// needs to join a surrogate pair that two chunks split). Can run
    /// script code.
    pub fn to_string_units(&mut self, value: Value) -> VmResult<Vec<u16>> {
        self.in_scope(|rt| {
            let string = rt.to_string(value)?;
            rt.string_units(string)
        })
    }

    /// `ToBoolean(value)` (ECMA-262 §7.1.2).
    pub fn truthy(&self, value: Value) -> VmResult<bool> {
        self.to_boolean(value)
    }

    /// `IsCallable(value)` (ECMA-262 §7.2.3).
    pub fn callable(&self, value: Value) -> VmResult<bool> {
        self.is_callable(value)
    }

    /// The realm of the running code (of the innermost function or native;
    /// realm 0 when no script runs).
    pub fn running_realm(&self) -> u32 {
        self.current_realm()
    }

    /// `O.[[GetPrototypeOf]]()` (ECMA-262 §10.1.1; a proxy's trap can run
    /// script code). Charges a time step.
    pub fn prototype_of(&mut self, object: Gc<Object>) -> VmResult<Option<Gc<Object>>> {
        self.tick()?;
        self.in_scope(|rt| rt.get_prototype_of(object))
    }

    /// The own property `key` that `object` stores (`OrdinaryGetOwnProperty`,
    /// ECMA-262 §10.1.5.1), without the hooks of a host object: the
    /// expandos of a legacy platform object. A proxy has none. A lazy
    /// value of a global object (`lazy.rs`), which this read cannot
    /// create, is an internal error: legacy platform objects have none.
    pub fn stored_own_property(
        &self,
        object: Gc<Object>,
        key: PropertyKey,
    ) -> VmResult<Option<Property>> {
        if self.heap.is_proxy_like(object)? {
            return Ok(None);
        }
        match self.heap.get_own_property(object, key)? {
            Some(Property::Data {
                value: Value::Lazy(_),
                ..
            }) => Err(VmError::invariant(
                "a stored read of a lazy property that is not created",
            )),
            property => Ok(property),
        }
    }

    /// `GetV(base, key)` (ECMA-262 §7.3.3): a getter runs as a re-entry.
    pub fn get_key(&mut self, base: Value, key: PropertyKey) -> VmResult<Value> {
        self.in_scope(|rt| rt.get_value(base, key))
    }

    /// `Set(object, key, value, throw)` (ECMA-262 §7.3.4): with `throw`, a
    /// refused write throws a `TypeError`; without, it is ignored.
    pub fn set_key(
        &mut self,
        base: Value,
        key: PropertyKey,
        value: Value,
        throw: bool,
    ) -> VmResult<()> {
        self.in_scope(|rt| match rt.put_value(base, key, value, throw)? {
            crate::vm::SetOutcome::Done => Ok(()),
            crate::vm::SetOutcome::Setter { setter, receiver } => {
                rt.call(setter, receiver, &[value]).map(|_| ())
            }
        })
    }

    /// `object.[[GetOwnProperty]](key)` (ECMA-262 §10.1.5; the traps of a
    /// proxy and the hooks of a host object run).
    pub fn own_property_of(
        &mut self,
        object: Gc<Object>,
        key: PropertyKey,
    ) -> VmResult<Option<Property>> {
        self.in_scope(|rt| rt.own_property(object, key))
    }

    /// `object.[[OwnPropertyKeys]]()` (ECMA-262 §10.1.11).
    pub fn own_keys_of(&mut self, object: Gc<Object>) -> VmResult<Vec<PropertyKey>> {
        self.in_scope(|rt| rt.own_keys(object))
    }

    /// `CreateDataPropertyOrThrow(object, key, value)` (ECMA-262 §7.3.7).
    pub fn create_data_property(
        &mut self,
        object: Gc<Object>,
        key: PropertyKey,
        value: Value,
    ) -> VmResult<()> {
        self.in_scope(|rt| {
            rt.heap.record(object);
            rt.create_data_property_or_throw(object, key, value)
        })
    }

    /// Defines a property of a host's own object with a descriptor (the
    /// accessors of `[LegacyUnforgeable]` members, which are shared between
    /// the instances of an interface): `DefinePropertyOrThrow`, or the
    /// ordinary definition on a host object with hooks.
    pub fn define_property(
        &mut self,
        object: Gc<Object>,
        key: PropertyKey,
        desc: PropertyDescriptor,
    ) -> VmResult<()> {
        self.scoped(|rt| rt.define_by_host(object, key, desc))
    }

    /// `ToPropertyKey(value)` (ECMA-262 §7.1.19); the key of a proxy trap's
    /// argument. Can run script code (`toString`).
    pub fn property_key_of(&mut self, value: Value) -> VmResult<PropertyKey> {
        self.in_scope(|rt| {
            let key = rt.to_property_key(value)?;
            rt.heap.record(key);
            Ok(key)
        })
    }

    /// `ToPropertyDescriptor(value)` (ECMA-262 §6.2.6.5): the descriptor
    /// object of a `defineProperty` trap. The getters of the object run;
    /// the values are recorded in the current handle scope.
    pub fn property_descriptor_of(&mut self, value: Value) -> VmResult<PropertyDescriptor> {
        self.in_scope(|rt| rt.parse_property_descriptor(value))
    }

    /// `object.[[DefineOwnProperty]](key, desc)` (ECMA-262 §10.1.6): whether
    /// the property was defined.
    pub fn define_own(
        &mut self,
        object: Gc<Object>,
        key: PropertyKey,
        desc: PropertyDescriptor,
    ) -> VmResult<bool> {
        self.in_scope(|rt| rt.define_own_property(object, key, desc))
    }

    /// `object.[[Set]](key, value, receiver)` (ECMA-262 §10.1.9): whether
    /// the write happened (a setter that it found has run).
    pub fn set_with_receiver_of(
        &mut self,
        object: Gc<Object>,
        key: PropertyKey,
        value: Value,
        receiver: Value,
    ) -> VmResult<bool> {
        self.in_scope(
            |rt| match rt.set_with_receiver(object, key, value, receiver, false)? {
                crate::vm::proxy::SetDone::Done(done) => Ok(done),
                crate::vm::proxy::SetDone::Setter { setter, receiver } => {
                    rt.call(setter, receiver, &[value])?;
                    Ok(true)
                }
            },
        )
    }

    /// `object.[[Delete]](key)` (ECMA-262 §10.1.10): whether the property
    /// is gone.
    pub fn delete_key(&mut self, object: Gc<Object>, key: PropertyKey) -> VmResult<bool> {
        self.in_scope(|rt| rt.delete_property(object.into(), key, false))
    }

    /// `ProxyCreate(target, handler)` (ECMA-262 §10.5.15): a new proxy, for
    /// the exotic objects that Web IDL describes as proxies (the
    /// `ObservableArray` of `adoptedStyleSheets`, whose handler's traps are
    /// the host's natives).
    pub fn new_proxy(&mut self, target: Gc<Object>, handler: Gc<Object>) -> VmResult<Gc<Object>> {
        let proxy = self.in_scope(|rt| rt.proxy_create(target.into(), handler.into()))?;
        Ok(self.keep(proxy))
    }

    /// A new ordinary object with `%Object.prototype%` of `realm`.
    pub fn new_plain_object(&mut self, realm: u32) -> VmResult<Gc<Object>> {
        let proto = self.intrinsic(realm, Intrinsic::ObjectPrototype)?;
        let object = self.heap.new_object(Some(proto))?;
        Ok(self.keep(object))
    }

    /// `CreateArrayFromList(values)` (ECMA-262 §7.3.17) in `realm`. The
    /// values must be rooted by the caller.
    pub fn new_array_of(&mut self, realm: u32, values: &[Value]) -> VmResult<Gc<Object>> {
        let proto = self.intrinsic(realm, Intrinsic::ArrayPrototype)?;
        let array = self.heap.new_array_from(Some(proto), values, &self.vm)?;
        Ok(self.keep(array))
    }

    /// `GetIteratorFromMethod(value, method)` (ECMA-262 §7.4.2). Only
    /// inside a native function or an open handle scope, which keeps the
    /// iterator alive.
    pub fn iterator_from_method(
        &mut self,
        value: Value,
        method: Value,
    ) -> VmResult<ScriptIterator> {
        if self.heap.scope_depth() == 0 {
            return Err(VmError::invariant("an iterator outside a handle scope"));
        }
        Ok(ScriptIterator(
            self.get_iterator_from_method(value, method)?,
        ))
    }

    /// `IteratorStepValue(iterator)` (ECMA-262 §7.4.10): the next value, or
    /// `None` when the iterator is done. Each step ticks the time limit,
    /// so an endless iterator ends at the deadline.
    pub fn iterator_next(&mut self, iterator: &mut ScriptIterator) -> VmResult<Option<Value>> {
        if self.heap.scope_depth() == 0 {
            return Err(VmError::invariant("an iterator outside a handle scope"));
        }
        self.iterator_step_value(&mut iterator.0)
    }

    /// `PromiseResolve(%Promise%, value)` (ECMA-262 §27.2.4.7.1) of
    /// `realm`: `value` itself if it is a promise of that constructor,
    /// else a new promise resolved with it (Web IDL §3.2.24, the
    /// conversion to a promise type).
    pub fn resolved_promise(&mut self, realm: u32, value: Value) -> VmResult<Value> {
        let constructor = self.intrinsic(realm, Intrinsic::PromiseConstructor)?;
        self.in_scope(|rt| rt.promise_resolve(constructor, value, realm))
    }

    /// A new pending promise of `realm`. The host keeps it in traced state
    /// and settles it with [`Runtime::resolve_pending_promise`] or
    /// [`Runtime::reject_pending_promise`] from a later task (`fetch()`).
    pub fn new_pending_promise(&mut self, realm: u32) -> VmResult<Gc<Object>> {
        self.in_scope(|rt| rt.new_promise(realm))
    }

    /// Resolves a pending promise of [`Runtime::new_pending_promise`] with
    /// `value` (the promise resolve function: a thenable is followed).
    /// A promise that is not pending is left as it is.
    pub fn resolve_pending_promise(&mut self, promise: Gc<Object>, value: Value) -> VmResult<()> {
        self.in_scope(|rt| {
            if !rt.promise_is_pending(promise) {
                return Ok(());
            }
            rt.heap.record(value);
            rt.resolve_promise(promise, value)
        })
    }

    /// Fulfills a pending promise of [`Runtime::new_pending_promise`] with
    /// `value` as it is (`FulfillPromise`, ECMA-262 §27.2.1.4): a thenable is
    /// not followed and no property of `value` is read. A promise that is not
    /// pending is left as it is.
    pub fn fulfill_pending_promise(&mut self, promise: Gc<Object>, value: Value) -> VmResult<()> {
        self.in_scope(|rt| {
            if !rt.promise_is_pending(promise) {
                return Ok(());
            }
            rt.heap.record(value);
            rt.fulfill_promise(promise, value)
        })
    }

    /// Rejects a pending promise of [`Runtime::new_pending_promise`] with
    /// `reason`. A promise that is not pending is left as it is.
    pub fn reject_pending_promise(&mut self, promise: Gc<Object>, reason: Value) -> VmResult<()> {
        self.in_scope(|rt| {
            if !rt.promise_is_pending(promise) {
                return Ok(());
            }
            rt.heap.record(reason);
            rt.reject_promise(promise, reason)
        })
    }

    /// Web IDL "upon fulfillment" and "upon rejection" of a promise (the
    /// "react" of Web IDL §3.2.24 without a result promise): when `promise`
    /// settles, a job calls `func` with `data`, the kind of the settlement
    /// and the value; its result is ignored, a thrown value reaches the host
    /// from [`Runtime::run_jobs`]. No property of the promise is read
    /// (`then` is not looked up), and the promise counts as handled
    /// (`PerformPromiseThen`). `data` stays alive with the promise.
    pub fn upon_settlement(
        &mut self,
        promise: Gc<Object>,
        func: crate::vm::ContinuationFn,
        data: Value,
    ) -> VmResult<()> {
        match self.as_promise(promise.into())? {
            Some(promise) => self.in_scope(|rt| rt.then_internal(promise, func, data)),
            None => Err(VmError::invariant(
                "a reaction to an object that is not a promise",
            )),
        }
    }

    /// Sets `[[PromiseIsHandled]]` of a promise to true (Web IDL "mark as
    /// handled"): a rejection that follows is not tracked, so it reports no
    /// `unhandledrejection` (the `finished` promise of a cancelled
    /// animation). Call it on a promise that is still pending: it does not
    /// remove a promise that was already reported from the list of unhandled
    /// rejections, and it fires no `rejectionhandled`. A value that is not a
    /// promise is left alone.
    pub fn mark_promise_handled(&mut self, promise: Gc<Object>) {
        if self.as_promise(promise.into()).ok().flatten().is_some() {
            // Cannot fail: the object is a promise.
            let _ = self.set_promise_handled(promise);
        }
    }

    fn promise_is_pending(&self, promise: Gc<Object>) -> bool {
        self.promise_state(promise)
            .is_ok_and(|state| state.status == crate::vm::PromiseStatus::Pending)
    }

    /// A new promise of `realm` rejected with `reason` (Web IDL "a promise
    /// rejected with").
    pub fn rejected_promise(&mut self, realm: u32, reason: Value) -> VmResult<Value> {
        self.in_scope(|rt| {
            rt.heap.record(reason);
            let promise = rt.new_promise(realm)?;
            rt.reject_promise(promise, reason)?;
            Ok(promise.into())
        })
    }

    /// Runs `f` in the open handle scope, or in a scope of its own when
    /// none is open.
    fn in_scope<T>(&mut self, f: impl FnOnce(&mut Runtime) -> VmResult<T>) -> VmResult<T> {
        if self.heap.scope_depth() > 0 {
            f(self)
        } else {
            self.scoped(f)
        }
    }

    /// A new error object of `kind` with `message` in the current realm,
    /// with a `stack` of the running frames (what `new TypeError(message)`
    /// creates).
    pub fn new_error(&mut self, kind: ThrowKind, message: &str) -> VmResult<Gc<Object>> {
        let object = self.error_object(kind, message)?;
        Ok(self.keep(object))
    }
}
