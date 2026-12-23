//! The Streams Standard (<https://streams.spec.whatwg.org/>; ADR 0058):
//! `ReadableStream` with its default reader and controller, `tee`, the
//! asynchronous iteration, `pipeTo` and `pipeThrough`, `WritableStream`
//! with its writer and controller, `TransformStream` with its controller,
//! the queuing strategies, and `TextDecoderStream` and `TextEncoderStream`
//! of the Encoding Standard. Byte streams and the transfer of streams are
//! not here (ADR 0058 section 1).
//!
//! The classes are natives with the standard's names for the abstract
//! operations (ADR 0058 section 2): one module per class
//! (`readable_stream`, `default_reader`, `default_controller`,
//! `writable_stream`, `default_writer`, `writable_controller`,
//! `transform_stream`, `strategies`, `text_streams`), `tee` for
//! `ReadableStreamDefaultTee`, `pipe` for `ReadableStreamPipeTo`,
//! `iteration` for the asynchronous iterator, `source` and `sink` for the
//! underlying source and sink, `body_source` for the native source of a body
//! that is complete (`fetch/body.rs`, `Blob.stream()`; ADR 0058 section 4).
//! The internal slots are the generic data of the platform objects, traced
//! by the collector. A read request is a
//! [`default_reader::ReadRequest`], so `tee`, the pipes and the iterator
//! read without promises that a page could see (`fetch/consume.rs` adds the
//! one that collects a body).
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
//! a step runs later in the same turn. A pipe writes its chunks and goes
//! on after an abort of its signal in microtasks, and its other steps
//! follow promises, so a chain of pipes and transforms (also pipes whose
//! signals are the signals of the controllers of other pipes'
//! destinations) does not nest. Paths through a page's callback (`pull`,
//! `size`, `start`, `cancel`, `write`, `transform`, the listeners of an
//! abort) nest only as deep as the script engine lets a native call
//! script.
//!
//! **Memory.** Each queue that a page can grow (the queues of the
//! controllers, the write requests of a writable stream, the read requests
//! of a reader) charges its growth to the heap before it grows
//! ([`reserve_one`]): a loop that enqueues numbers allocates no heap object
//! that would start a collection.

pub(crate) mod body_source;
mod compression;
pub(crate) mod default_controller;
pub(crate) mod default_reader;
mod default_writer;
mod deflate;
mod iteration;
mod pipe;
mod queue;
pub(crate) mod readable_stream;
mod sink;
mod source;
mod strategies;
mod tee;
mod text_streams;
mod transform_stream;
mod writable_controller;
mod writable_stream;

use std::collections::VecDeque;

use swb_js::{
    ClassId, ClassSpec, Gc, GenericData, HostData, Object, ReactionKind, Runtime, ThrowKind,
    Tracer, Value, VmError, VmResult,
};

use crate::bindings::glue::realm_of;
use crate::bindings::{self as b, Exception};
use crate::generated as g;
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
pub(crate) fn new_internal<T: GenericData>(
    rt: &mut Runtime,
    realm: u32,
    data: T,
) -> VmResult<Gc<Object>> {
    let class = state(rt)?.streams.internal.ok_or(VmError::invariant(
        "the internal class of the streams is missing",
    ))?;
    let data = rt.alloc_host_data(data)?;
    rt.new_host_object_with_proto(realm, None, class, data)
}

/// The generic data of a platform or internal object as a `T`.
pub(crate) fn data_mut<T: GenericData>(rt: &mut Runtime, object: Gc<Object>) -> VmResult<&mut T> {
    let illegal = || VmError::type_error("Illegal invocation");
    let Some((_, HostData::Generic(handle))) = rt.host_object(object.into()) else {
        return Err(illegal());
    };
    rt.heap_mut()
        .generic_mut::<T>(handle)
        .map_err(|_| illegal())
}

/// The value of an exception, to error a stream with (an exception of the
/// engine becomes its error object); a termination passes.
pub(crate) fn exception_value(rt: &mut Runtime, exception: Exception) -> VmResult<Value> {
    // A `DOMException` (the `DataCloneError` of a chunk that a clone cannot
    // copy) stays one.
    if let Exception::Dom { name, message } = &exception {
        let realm = rt.running_realm();
        return b::dom_exception::create(rt, realm, g::DOM_EXCEPTION, name, message)
            .map(Into::into);
    }
    match exception.into_vm_error() {
        VmError::Throw(value) => Ok(value),
        VmError::Raise { kind, message } => Ok(rt.new_error(kind, &message)?.into()),
        other => Err(other),
    }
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

/// Two objects for a reaction: the promises of [`follow`], or a promise
/// and the stream or controller whose algorithm waits.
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
    settle_as(rt, target, kind, value)?;
    Ok(Value::Undefined)
}

/// Resolves the pending promise `target` with `value`, or rejects it with
/// `value`, as `kind` says.
fn settle_as(
    rt: &mut Runtime,
    target: Gc<Object>,
    kind: ReactionKind,
    value: Value,
) -> VmResult<()> {
    match kind {
        ReactionKind::Fulfill => rt.resolve_pending_promise(target, value),
        ReactionKind::Reject => rt.reject_pending_promise(target, value),
    }
}

/// A new promise of the realm of `promise` resolved with `promise` (the
/// resolve function: the job of the thenable, then the reaction).
fn resolved_with(rt: &mut Runtime, promise: Gc<Object>) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, promise);
    let result = rt.new_pending_promise(realm)?;
    rt.resolve_pending_promise(result, promise.into())?;
    Ok(result)
}

/// A pending promise of the realm of `source` that takes the settlement of
/// `source` one job after it (the promise of a `then` without handlers,
/// without a read of `then`). Chromium's pipes wait for some promises in
/// this way (measured, `tools/probes/streams-writable.json`).
fn derived(rt: &mut Runtime, source: Gc<Object>) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, source);
    let target = rt.new_pending_promise(realm)?;
    rt.upon_settlement(source, settle_like, target.into())?;
    Ok(target)
}

/// A pending promise of the realm of `source` that is fulfilled with
/// `undefined` one job after `source` settles, either way (the promise of
/// a `then` whose handlers return `undefined`).
fn derived_settled(rt: &mut Runtime, source: Gc<Object>) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, source);
    let target = rt.new_pending_promise(realm)?;
    rt.upon_settlement(source, fulfill_target, target.into())?;
    Ok(target)
}

/// Fulfills the promise `data` with `undefined` ([`derived_settled`]).
fn fulfill_target(rt: &mut Runtime, data: Value, _: ReactionKind, _: Value) -> VmResult<Value> {
    if let Value::Object(target) = data {
        rt.resolve_pending_promise(target, Value::Undefined)?;
    }
    Ok(Value::Undefined)
}

/// Settles the promise `data` as its source settled ([`derived`]).
fn settle_like(rt: &mut Runtime, data: Value, kind: ReactionKind, value: Value) -> VmResult<Value> {
    if let Value::Object(target) = data {
        settle_as(rt, target, kind, value)?;
    }
    Ok(Value::Undefined)
}

/// Starts a controller of [`default_controller::Start::Later`] with the
/// promise of a transform's start: a new promise resolved with it (two
/// jobs: Chromium's order for the sides of a transform stream), then the
/// start steps `on_settled` of the controller.
fn start_with(
    rt: &mut Runtime,
    controller: Gc<Object>,
    start: Gc<Object>,
    on_settled: fn(&mut Runtime, Value, ReactionKind, Value) -> VmResult<Value>,
) -> VmResult<()> {
    let promise = resolved_with(rt, start)?;
    rt.upon_settlement(promise, on_settled, controller.into())
}

/// Makes room for one more entry in a queue of host data that a page can
/// grow, and charges the growth to the heap before the queue grows. A
/// sweep measures the queue (`heap_size`), but a loop that adds numbers
/// allocates nothing that starts one (M22 step 5.1 review). The charge
/// comes before the allocation, so a queue that does not fit ends the
/// script at the heap limit without allocating the next, doubled block.
/// The charge can collect: the caller keeps or traces every value that it
/// holds.
fn reserve_one<T>(
    rt: &mut Runtime,
    queue: impl Fn(&mut Runtime) -> VmResult<&mut VecDeque<T>>,
) -> VmResult<()> {
    let entries = queue(rt)?;
    if entries.len() < entries.capacity() {
        return Ok(());
    }
    let more = entries.capacity().max(4);
    rt.charge_host_growth(more.saturating_mul(size_of::<T>()))?;
    queue(rt)?.reserve_exact(more);
    Ok(())
}

/// Gives back the memory of a queue that shrank to a quarter of its
/// capacity.
fn shrink<T>(queue: &mut VecDeque<T>) {
    if queue.capacity() > 64 && queue.len() < queue.capacity() / 4 {
        queue.shrink_to_fit();
    }
}

/// "Queue a microtask" with a native step: a reaction to a promise that is
/// already resolved runs in the next job.
pub(crate) fn queue_microtask(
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

/// The two branches of a tee of `stream` (`ReadableStreamDefaultTee` with
/// `cloneForBranch2` true): the `clone()` of a body that has a stream.
pub(crate) fn tee_for_clone(rt: &mut Runtime, stream: Gc<Object>) -> b::Result<[Gc<Object>; 2]> {
    tee::tee(rt, stream, true)
}

/// The abort algorithm of the pipe `pipe` (an internal object): its signal
/// aborted (`abort.rs`).
pub(crate) fn pipe_signal_aborted(rt: &mut Runtime, pipe: Gc<Object>) -> VmResult<()> {
    pipe::abort_algorithm(rt, pipe)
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
