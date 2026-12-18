//! The Streams Standard (<https://streams.spec.whatwg.org/>; ADR 0058):
//! `ReadableStream` with its default reader and controller, `tee`, the
//! asynchronous iteration and the queuing strategies. Byte streams, the
//! writable side and the pipes are not here (ADR 0058 sections 1 and 8).
//!
//! The classes are natives with the standard's names for the abstract
//! operations (ADR 0058 section 2): one module per class
//! (`readable_stream`, `default_reader`, `default_controller`,
//! `strategies`), `tee` for `ReadableStreamDefaultTee`, `iteration` for the
//! asynchronous iterator, `source` for the underlying source. The internal
//! slots are the generic data of the platform objects, traced by the
//! collector. A read request is a [`default_reader::ReadRequest`], so `tee`
//! and the iterator read without promises that a page could see.
//!
//! **Promises.** Each "upon fulfillment" and "upon rejection" of the
//! standard is one reaction (`Runtime::upon_settlement`) with a native
//! function and an object as its data; no property of a promise that the
//! algorithms made is read. "Resolve p with q" for two such promises
//! ([`follow`]) takes the jobs that the standard's resolution takes (the
//! job of the thenable, then the reaction), without the read of `then`.
//! The value that a page's callback returns is converted as Web IDL says
//! (`PromiseResolve`, which reads `constructor` of a promise).
//!
//! **Recursion.** The algorithms call each other where the standard does.
//! The paths that could nest without a script in between are a tee of a
//! tee of ... : a pull, a close and a cancel go from one level to the next.
//! [`Nesting`] counts the levels of these steps; past [`MAX_NESTING`] the
//! step waits in a list ([`TeeStep`]) that the outermost step runs when it
//! ends. Below the limit the order of the steps is the standard's; above it
//! a step runs later in the same turn. Paths through a page's callback
//! (`pull`, `size`, `start`, `cancel`) nest only as deep as the script
//! engine lets a native call script.

pub(crate) mod default_controller;
pub(crate) mod default_reader;
mod iteration;
pub(crate) mod readable_stream;
mod source;
mod strategies;
mod tee;

use std::collections::VecDeque;

use swb_js::{
    ClassId, ClassSpec, Gc, GenericData, HostData, Object, ReactionKind, Runtime, ThrowKind,
    Tracer, Value, VmError, VmResult,
};

use crate::bindings as b;
use crate::state::{state, state_mut};

/// The depth of the nested tee steps after which a step waits for the
/// outermost one to end.
const MAX_NESTING: u32 = 32;

/// The streams state of a runtime (in `WebState`).
#[derive(Default)]
pub(crate) struct StreamsState {
    /// The class of the internal objects (a tee, a pair of promises),
    /// registered after the generated classes. They have no prototype and
    /// no script sees them.
    internal: Option<ClassId>,
    /// The size functions of the strategies of each realm (§7.2.2 and
    /// §7.3.2): `[byte length, count]`, made at their first use.
    pub(crate) size_functions: Vec<(u32, [Option<Gc<Object>>; 2])>,
    /// The depth of the nested tee steps.
    depth: u32,
    /// The tee steps that wait for the outermost one.
    deferred: VecDeque<TeeStep>,
}

impl StreamsState {
    /// Reports the objects that the state holds.
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        for (_, functions) in &self.size_functions {
            for function in functions.iter().flatten() {
                tracer.object(*function);
            }
        }
        for step in &self.deferred {
            let (TeeStep::Pull(tee) | TeeStep::Close(tee) | TeeStep::Cancel(tee)) = step;
            tracer.object(*tee);
        }
    }
}

/// A tee step that waits for the outermost step ([`Nesting`]).
#[derive(Clone, Copy)]
enum TeeStep {
    /// The pull algorithm of a tee: a read of its stream.
    Pull(Gc<Object>),
    /// The close steps of a tee's read request.
    Close(Gc<Object>),
    /// The cancel of a tee's stream after both branches were canceled.
    Cancel(Gc<Object>),
}

/// Registers the internal class (after the generated classes).
pub(crate) fn define_class(rt: &mut Runtime) -> VmResult<ClassId> {
    let class = rt.define_class(ClassSpec::new("StreamInternal"))?;
    state_mut(rt)?.streams.internal = Some(class);
    Ok(class)
}

/// A new internal object of `realm` with `data`.
fn new_internal<T: GenericData>(rt: &mut Runtime, realm: u32, data: T) -> VmResult<Gc<Object>> {
    let class = state(rt)?.streams.internal.ok_or(VmError::invariant(
        "the internal class of the streams is missing",
    ))?;
    let data = rt.alloc_host_data(data)?;
    rt.new_host_object_with_proto(realm, None, class, data)
}

/// The generic data of a platform or internal object as a `T`.
fn data_mut<T: GenericData>(rt: &mut Runtime, object: Gc<Object>) -> VmResult<&mut T> {
    let illegal = || VmError::type_error("Illegal invocation");
    let Some((_, HostData::Generic(handle))) = rt.host_object(object.into()) else {
        return Err(illegal());
    };
    rt.heap_mut()
        .generic_mut::<T>(handle)
        .map_err(|_| illegal())
}

/// The realm of a platform or internal object.
fn realm_of(rt: &Runtime, object: Gc<Object>) -> u32 {
    rt.host_object_realm(object.into())
        .unwrap_or_else(|| rt.running_realm())
}

/// A new `TypeError` with `message` (an exception value that a promise
/// rejects with).
fn type_error(rt: &mut Runtime, message: &str) -> VmResult<Value> {
    Ok(rt.new_error(ThrowKind::TypeError, message)?.into())
}

/// A promise of `realm` resolved with `undefined`.
fn resolved_undefined(rt: &mut Runtime, realm: u32) -> VmResult<Gc<Object>> {
    let promise = rt.new_pending_promise(realm)?;
    rt.resolve_pending_promise(promise, Value::Undefined)?;
    Ok(promise)
}

/// A promise of `realm` rejected with `reason`.
fn rejected(rt: &mut Runtime, realm: u32, reason: Value) -> VmResult<Gc<Object>> {
    let promise = rt.new_pending_promise(realm)?;
    rt.reject_pending_promise(promise, reason)?;
    Ok(promise)
}

/// A pair of promises: [`follow`].
struct Pair {
    target: Gc<Object>,
    source: Gc<Object>,
}

impl GenericData for Pair {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.target);
        tracer.object(self.source);
    }

    fn heap_size(&self) -> usize {
        16
    }
}

/// "Resolve `target` with `source`", both promises that the algorithms
/// made: `target` takes the settlement of `source` after the jobs of the
/// standard's resolution (a job for the thenable, then the reaction to
/// `source`), without a read of `then`.
fn follow(rt: &mut Runtime, target: Gc<Object>, source: Gc<Object>) -> VmResult<()> {
    let realm = realm_of(rt, target);
    let pair = new_internal(rt, realm, Pair { target, source })?;
    let hop = resolved_undefined(rt, realm)?;
    rt.upon_settlement(hop, follow_hop, pair.into())
}

/// The job of the thenable of [`follow`]: react to the source.
fn follow_hop(rt: &mut Runtime, data: Value, _: ReactionKind, _: Value) -> VmResult<Value> {
    let Value::Object(pair) = data else {
        return Ok(Value::Undefined);
    };
    let source = data_mut::<Pair>(rt, pair)?.source;
    rt.upon_settlement(source, follow_settled, data)?;
    Ok(Value::Undefined)
}

/// The source of [`follow`] settled: settle the target the same way.
fn follow_settled(
    rt: &mut Runtime,
    data: Value,
    kind: ReactionKind,
    value: Value,
) -> VmResult<Value> {
    let Value::Object(pair) = data else {
        return Ok(Value::Undefined);
    };
    let target = data_mut::<Pair>(rt, pair)?.target;
    match kind {
        ReactionKind::Fulfill => rt.resolve_pending_promise(target, value)?,
        ReactionKind::Reject => rt.reject_pending_promise(target, value)?,
    }
    Ok(Value::Undefined)
}

/// "Queue a microtask" with a native step: a reaction to a promise that is
/// already resolved runs in the next job.
fn queue_microtask(
    rt: &mut Runtime,
    realm: u32,
    step: fn(&mut Runtime, Value, ReactionKind, Value) -> VmResult<Value>,
    data: Value,
) -> VmResult<()> {
    let hop = resolved_undefined(rt, realm)?;
    rt.upon_settlement(hop, step, data)
}

/// The count of nested tee steps ([`TeeStep`]): `enter` before such a
/// step, `leave` after it; the outermost `leave` runs the steps that wait.
struct Nesting;

impl Nesting {
    /// Enters a tee step: false if the step must wait (too deep).
    fn enter(rt: &mut Runtime, step: TeeStep) -> VmResult<bool> {
        let streams = &mut state_mut(rt)?.streams;
        if streams.depth >= MAX_NESTING {
            streams.deferred.push_back(step);
            return Ok(false);
        }
        streams.depth += 1;
        Ok(true)
    }

    /// Leaves a tee step; at the outermost level, runs the steps that wait,
    /// each at depth 1, in their order.
    fn leave(rt: &mut Runtime) -> VmResult<()> {
        let streams = &mut state_mut(rt)?.streams;
        streams.depth = streams.depth.saturating_sub(1);
        if streams.depth > 0 {
            return Ok(());
        }
        loop {
            let streams = &mut state_mut(rt)?.streams;
            let Some(step) = streams.deferred.pop_front() else {
                return Ok(());
            };
            streams.depth = 1;
            let (TeeStep::Pull(tee) | TeeStep::Close(tee) | TeeStep::Cancel(tee)) = step;
            b::keep(rt, tee.into());
            let result = tee::run_deferred(rt, step);
            state_mut(rt)?.streams.depth = 0;
            result?;
        }
    }
}

/// Runs a tee step under [`Nesting`]: now, or later when it is too deep.
fn nested(
    rt: &mut Runtime,
    step: TeeStep,
    run: impl FnOnce(&mut Runtime) -> VmResult<()>,
) -> VmResult<()> {
    if !Nesting::enter(rt, step)? {
        return Ok(());
    }
    let result = run(rt);
    let left = Nesting::leave(rt);
    result.and(left)
}
