//! `ReadableStreamDefaultController` (Streams §4.6 and §4.9.4,
//! <https://streams.spec.whatwg.org/#rs-default-controller-class>): the
//! queue of a readable stream and the calls of its underlying source.

use std::collections::VecDeque;

use swb_js::{Gc, GenericData, Object, ReactionKind, Runtime, Tracer, Value, VmError, VmResult};

use super::readable_stream::{self as rs, StreamState};
use super::source::{self, Source, UnderlyingSource};
use super::{data_mut, default_reader, realm_of};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::{QueuingStrategySize, UnderlyingSourceStartCallback};
use crate::state::WebState;

/// The internal slots of a `ReadableStreamDefaultController` (§4.6.2).
pub(crate) struct ControllerData {
    /// `[[stream]]`.
    pub(crate) stream: Gc<Object>,
    /// `[[queue]]`: the chunks with their sizes (§8.1).
    queue: VecDeque<(Value, f64)>,
    /// `[[queueTotalSize]]`.
    total: f64,
    started: bool,
    close_requested: bool,
    pull_again: bool,
    pulling: bool,
    /// `[[strategyHWM]]`.
    high_water_mark: f64,
    /// `[[strategySizeAlgorithm]]`: the page's `size` function; `None`
    /// returns 1.
    size: Option<Gc<Object>>,
    /// `[[pullAlgorithm]]` and `[[cancelAlgorithm]]`.
    pub(crate) source: Source,
}

impl GenericData for ControllerData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.stream);
        for (value, _) in &self.queue {
            tracer.value(*value);
        }
        if let Some(size) = self.size {
            tracer.object(size);
        }
        self.source.trace(tracer);
    }

    fn heap_size(&self) -> usize {
        96 + self.queue.capacity() * size_of::<(Value, f64)>() + self.source.heap_size()
    }
}

/// The slots of the controller `controller`.
pub(crate) fn data(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<&mut ControllerData> {
    data_mut::<ControllerData>(rt, controller)
}

/// How a controller starts: no algorithm, the page's `start`, or later
/// with [`start_with`] (the sides of a transform stream, which start when
/// the transformer's `start` has run).
#[derive(Clone, Copy)]
pub(crate) enum Start {
    None,
    Page { function: Gc<Object>, object: Value },
    Later,
}

impl Start {
    /// Runs the start algorithm of a controller (an exception of `start`
    /// passes) and returns the start promise: "a promise resolved with
    /// startResult"; `None` for [`Start::Later`].
    pub(crate) fn run(
        self,
        rt: &mut Runtime,
        realm: u32,
        controller: Gc<Object>,
    ) -> b::Result<Option<Gc<Object>>> {
        match self {
            Start::None => Ok(Some(super::resolved_undefined(rt, realm)?)),
            Start::Later => Ok(None),
            // `PromiseResolve`: a promise of the realm is itself, another
            // thenable is followed (Chromium calls its `then`, M22 step 5.1;
            // a rejected promise from a sink's `start` errors the stream one
            // job later, case `writer-abort`).
            // The start callbacks of a source, a sink and a transformer take
            // the controller and return `any`: one invocation fits all.
            Start::Page { function, object } => {
                let result = UnderlyingSourceStartCallback(function)
                    .invoke::<WebState>(rt, realm, object, controller)?;
                match rt.resolved_promise(realm, result)? {
                    Value::Object(promise) => Ok(Some(promise)),
                    _ => Err(VmError::invariant("PromiseResolve gave no promise").into()),
                }
            }
        }
    }
}

/// `SetUpReadableStreamDefaultControllerFromUnderlyingSource` (§4.9.4).
pub(crate) fn set_up_from_source(
    rt: &mut Runtime,
    stream: Gc<Object>,
    underlying: UnderlyingSource,
    high_water_mark: f64,
    size: Option<Gc<Object>>,
) -> b::Result<()> {
    let start = match underlying.start {
        Some(function) => Start::Page {
            function,
            object: underlying.object,
        },
        None => Start::None,
    };
    let source = Source::Page {
        object: underlying.object,
        pull: underlying.pull,
        cancel: underlying.cancel,
    };
    set_up(rt, stream, start, source, high_water_mark, size)
}

/// `SetUpReadableStreamDefaultController` (§4.9.4): a new controller of
/// `stream`, then the start algorithm (an exception of `start` passes).
pub(crate) fn set_up(
    rt: &mut Runtime,
    stream: Gc<Object>,
    start: Start,
    source: Source,
    high_water_mark: f64,
    size: Option<Gc<Object>>,
) -> b::Result<()> {
    let realm = realm_of(rt, stream);
    let data = rt.alloc_host_data(ControllerData {
        stream,
        queue: VecDeque::new(),
        total: 0.0,
        started: false,
        close_requested: false,
        pull_again: false,
        pulling: false,
        high_water_mark,
        size,
        source,
    })?;
    let controller = rt.new_host_object(realm, g::READABLE_STREAM_DEFAULT_CONTROLLER, data)?;
    rs::data(rt, stream)?.controller = Some(controller);
    if let Some(promise) = start.run(rt, realm, controller)? {
        rt.upon_settlement(promise, start_settled, controller.into())?;
    }
    Ok(())
}

/// Starts a controller of [`Start::Later`] with the promise of a
/// transform's start: a new promise resolved with it (two jobs: Chromium's
/// order for the sides of a transform stream), then the start steps.
pub(crate) fn start_with(
    rt: &mut Runtime,
    controller: Gc<Object>,
    start: Gc<Object>,
) -> VmResult<()> {
    let promise = super::resolved_with(rt, start)?;
    rt.upon_settlement(promise, start_settled, controller.into())
}

/// The start promise settled.
fn start_settled(
    rt: &mut Runtime,
    data: Value,
    kind: ReactionKind,
    value: Value,
) -> VmResult<Value> {
    let Value::Object(controller) = data else {
        return Ok(Value::Undefined);
    };
    match kind {
        ReactionKind::Fulfill => {
            self::data(rt, controller)?.started = true;
            call_pull_if_needed(rt, controller)?;
        }
        ReactionKind::Reject => error(rt, controller, value)?,
    }
    Ok(Value::Undefined)
}

/// `ReadableStreamDefaultControllerCallPullIfNeeded`.
pub(crate) fn call_pull_if_needed(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<()> {
    if !should_call_pull(rt, controller)? {
        return Ok(());
    }
    let state = data(rt, controller)?;
    if state.pulling {
        state.pull_again = true;
        return Ok(());
    }
    state.pulling = true;
    let promise = source::pull(rt, controller)?;
    rt.upon_settlement(promise, pull_settled, controller.into())
}

/// The pull promise settled.
fn pull_settled(
    rt: &mut Runtime,
    data: Value,
    kind: ReactionKind,
    value: Value,
) -> VmResult<Value> {
    let Value::Object(controller) = data else {
        return Ok(Value::Undefined);
    };
    match kind {
        ReactionKind::Fulfill => {
            let state = self::data(rt, controller)?;
            state.pulling = false;
            if state.pull_again {
                state.pull_again = false;
                call_pull_if_needed(rt, controller)?;
            }
        }
        ReactionKind::Reject => error(rt, controller, value)?,
    }
    Ok(Value::Undefined)
}

/// `ReadableStreamDefaultControllerShouldCallPull`.
pub(crate) fn should_call_pull(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<bool> {
    if !can_close_or_enqueue(rt, controller)? {
        return Ok(false);
    }
    let state = data(rt, controller)?;
    if !state.started {
        return Ok(false);
    }
    let stream = state.stream;
    if rs::is_locked(rt, stream)? && rs::num_read_requests(rt, stream)? > 0 {
        return Ok(true);
    }
    Ok(desired_size(rt, controller)?.is_some_and(|size| size > 0.0))
}

/// `ReadableStreamDefaultControllerClearAlgorithms`.
fn clear_algorithms(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<()> {
    let state = data(rt, controller)?;
    state.source = Source::Cleared;
    state.size = None;
    Ok(())
}

/// `ResetQueue` (§8.1).
fn reset_queue(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<()> {
    let state = data(rt, controller)?;
    state.queue = VecDeque::new();
    state.total = 0.0;
    Ok(())
}

/// `ReadableStreamDefaultControllerClose`.
pub(crate) fn close(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<()> {
    if !can_close_or_enqueue(rt, controller)? {
        return Ok(());
    }
    let state = data(rt, controller)?;
    state.close_requested = true;
    if state.queue.is_empty() {
        let stream = state.stream;
        clear_algorithms(rt, controller)?;
        rs::close(rt, stream)?;
    }
    Ok(())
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

/// Chromium's message of a size function that returns a bad size.
pub(crate) const BAD_SIZE: &str = "The return value of a queuing strategy's size function must be a finite, non-NaN, non-negative number";

/// `ReadableStreamDefaultControllerEnqueue`: an exception of the size
/// algorithm or of `EnqueueValueWithSize` errors the stream and is thrown.
pub(crate) fn enqueue(rt: &mut Runtime, controller: Gc<Object>, chunk: Value) -> b::Result<()> {
    enqueue_for(rt, controller, chunk, "ReadableStreamDefaultController")
}

/// [`enqueue`] for the method `enqueue` of `interface`, whose name is in
/// the prefix of the message of a bad size (Chromium's message).
pub(crate) fn enqueue_for(
    rt: &mut Runtime,
    controller: Gc<Object>,
    chunk: Value,
    interface: &str,
) -> b::Result<()> {
    if !can_close_or_enqueue(rt, controller)? {
        return Ok(());
    }
    let state = data(rt, controller)?;
    let (stream, size) = (state.stream, state.size);
    if rs::is_locked(rt, stream)? && rs::num_read_requests(rt, stream)? > 0 {
        rs::fulfill_read_request(rt, stream, chunk, false)?;
    } else {
        b::keep(rt, chunk);
        let realm = realm_of(rt, controller);
        let chunk_size = match size {
            None => Ok(1.0),
            Some(function) => {
                QueuingStrategySize(function).invoke::<WebState>(rt, realm, Value::Undefined, chunk)
            }
        };
        // `EnqueueValueWithSize` (§8.1).
        let checked = chunk_size.and_then(|size| {
            if size.is_nan() || size < 0.0 || size == f64::INFINITY {
                // The error object is the stream's error too, so it has
                // the prefix of the glue (Chromium's message).
                Err(Exception::range_error(format!(
                    "Failed to execute 'enqueue' on '{interface}': {BAD_SIZE}"
                )))
            } else {
                Ok(size)
            }
        });
        match checked {
            Ok(size) => {
                reserve_entry(rt, controller)?;
                let state = data(rt, controller)?;
                state.queue.push_back((chunk, size));
                state.total += size;
            }
            Err(exception) => {
                let value = exception_value(rt, exception)?;
                error(rt, controller, value)?;
                return Err(Exception::Js(VmError::Throw(value)));
            }
        }
    }
    call_pull_if_needed(rt, controller)?;
    Ok(())
}

/// Makes room in the queue for one more entry ([`super::reserve_one`]).
/// The chunk is kept and the queue is traced, so the collection that the
/// charge can start keeps both.
fn reserve_entry(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<()> {
    super::reserve_one(rt, |rt| Ok(&mut data(rt, controller)?.queue))
}

/// `ReadableStreamDefaultControllerError`.
pub(crate) fn error(rt: &mut Runtime, controller: Gc<Object>, e: Value) -> VmResult<()> {
    let stream = data(rt, controller)?.stream;
    if rs::data(rt, stream)?.state != StreamState::Readable {
        return Ok(());
    }
    reset_queue(rt, controller)?;
    clear_algorithms(rt, controller)?;
    rs::error(rt, stream, e)
}

/// `ReadableStreamDefaultControllerGetDesiredSize`: `None` for an errored
/// stream.
pub(crate) fn desired_size(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<Option<f64>> {
    let state = data(rt, controller)?;
    let (stream, high, total) = (state.stream, state.high_water_mark, state.total);
    Ok(match rs::data(rt, stream)?.state {
        StreamState::Errored => None,
        StreamState::Closed => Some(0.0),
        StreamState::Readable => Some(high - total),
    })
}

/// `ReadableStreamDefaultControllerCanCloseOrEnqueue`.
pub(crate) fn can_close_or_enqueue(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<bool> {
    let state = data(rt, controller)?;
    let (stream, requested) = (state.stream, state.close_requested);
    Ok(!requested && rs::data(rt, stream)?.state == StreamState::Readable)
}

/// `[[CancelSteps]]` (§4.6.4): a promise.
pub(crate) fn cancel_steps(
    rt: &mut Runtime,
    controller: Gc<Object>,
    reason: Value,
) -> VmResult<Gc<Object>> {
    reset_queue(rt, controller)?;
    let result = source::cancel(rt, controller, reason)?;
    clear_algorithms(rt, controller)?;
    Ok(result)
}

/// `[[PullSteps]]` (§4.6.4).
pub(crate) fn pull_steps(
    rt: &mut Runtime,
    controller: Gc<Object>,
    request: default_reader::ReadRequest,
) -> VmResult<()> {
    let state = data(rt, controller)?;
    let stream = state.stream;
    if let Some((chunk, size)) = state.queue.pop_front() {
        // `DequeueValue` (§8.1).
        state.total = (state.total - size).max(0.0);
        let empty = state.queue.is_empty();
        super::shrink(&mut state.queue);
        let close_requested = state.close_requested;
        b::keep(rt, chunk);
        if close_requested && empty {
            clear_algorithms(rt, controller)?;
            rs::close(rt, stream)?;
        } else {
            call_pull_if_needed(rt, controller)?;
        }
        default_reader::chunk_steps(rt, request, chunk)
    } else {
        rs::add_read_request(rt, stream, request)?;
        call_pull_if_needed(rt, controller)
    }
}

impl g::readable_stream_default_controller::ReadableStreamDefaultControllerImpl for WebState {
    fn desired_size(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<f64>> {
        Ok(desired_size(cx.rt, this.object)?)
    }

    fn close(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        check_can_close_or_enqueue(cx.rt, this.object, "close")?;
        Ok(close(cx.rt, this.object)?)
    }

    fn enqueue(cx: &mut Cx<'_>, this: Platform, chunk: Value) -> b::Result<()> {
        check_can_close_or_enqueue(cx.rt, this.object, "enqueue")?;
        enqueue(cx.rt, this.object, chunk)
    }

    fn error(cx: &mut Cx<'_>, this: Platform, e: Value) -> b::Result<()> {
        Ok(error(cx.rt, this.object, e)?)
    }
}

/// The `TypeError` of `close()` and `enqueue()` when the stream cannot take
/// them (Chromium's messages).
pub(crate) fn check_can_close_or_enqueue(
    rt: &mut Runtime,
    controller: Gc<Object>,
    what: &str,
) -> b::Result<()> {
    if can_close_or_enqueue(rt, controller)? {
        return Ok(());
    }
    let state = data(rt, controller)?;
    let (stream, requested) = (state.stream, state.close_requested);
    let errored = rs::data(rt, stream)?.state == StreamState::Errored;
    // Chromium says "errored" for a close of a canceled stream too.
    let message = match (what, requested, errored) {
        ("close", true, _) => {
            "Cannot close a readable stream that has already been requested to be closed"
        }
        ("close", false, _) => "Cannot close an errored readable stream",
        (_, true, _) => {
            "Cannot enqueue a chunk into a readable stream that is closed or has been requested to be closed"
        }
        (_, false, true) => "Cannot enqueue a chunk into an errored readable stream",
        _ => "Cannot enqueue a chunk into a closed readable stream",
    };
    Err(Exception::type_error(message))
}
