//! `WritableStreamDefaultController` (Streams §5.4 and §5.5.4,
//! <https://streams.spec.whatwg.org/#ws-default-controller-class>): the
//! queue of a writable stream and the calls of its underlying sink.

use std::collections::VecDeque;

use swb_js::{Gc, GenericData, Object, ReactionKind, Runtime, Tracer, Value, VmResult};

use super::default_controller::{BAD_SIZE, Start};
use super::sink::{self, Sink, UnderlyingSink};
use super::writable_stream::{self as ws, WritableState};
use super::{data_mut, realm_of};
use crate::bindings::{self as b, Cx, Platform};
use crate::generated as g;
use crate::generated::types::QueuingStrategySize;
use crate::state::WebState;

/// An entry of the queue: a chunk, or the close sentinel.
#[derive(Clone, Copy)]
enum Entry {
    Chunk(Value),
    Close,
}

/// The internal slots of a `WritableStreamDefaultController` (§5.4.2).
pub(crate) struct ControllerData {
    /// `[[stream]]`.
    pub(crate) stream: Gc<Object>,
    /// `[[queue]]` with the sizes (§8.1).
    queue: VecDeque<(Entry, f64)>,
    /// `[[queueTotalSize]]`.
    total: f64,
    pub(crate) started: bool,
    /// `[[strategyHWM]]`.
    high_water_mark: f64,
    /// `[[strategySizeAlgorithm]]`: the page's `size` function; `None`
    /// returns 1.
    size: Option<Gc<Object>>,
    /// `[[writeAlgorithm]]`, `[[closeAlgorithm]]` and `[[abortAlgorithm]]`.
    pub(crate) sink: Sink,
    /// The signal of `[[abortController]]`.
    pub(crate) signal: Gc<Object>,
}

impl GenericData for ControllerData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.stream);
        for (entry, _) in &self.queue {
            if let Entry::Chunk(value) = entry {
                tracer.value(*value);
            }
        }
        if let Some(size) = self.size {
            tracer.object(size);
        }
        self.sink.trace(tracer);
        tracer.object(self.signal);
    }

    fn heap_size(&self) -> usize {
        112 + self.queue.capacity() * size_of::<(Entry, f64)>()
    }
}

/// The slots of the controller `controller`.
pub(crate) fn data(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<&mut ControllerData> {
    data_mut::<ControllerData>(rt, controller)
}

/// `SetUpWritableStreamDefaultControllerFromUnderlyingSink` (§5.5.4).
pub(crate) fn set_up_from_sink(
    rt: &mut Runtime,
    stream: Gc<Object>,
    underlying: UnderlyingSink,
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
    let sink = Sink::Page {
        object: underlying.object,
        write: underlying.write,
        close: underlying.close,
        abort: underlying.abort,
    };
    set_up(rt, stream, start, sink, high_water_mark, size)
}

/// `SetUpWritableStreamDefaultController` (§5.5.4): a new controller of
/// `stream`, then the start algorithm (an exception of `start` passes).
pub(crate) fn set_up(
    rt: &mut Runtime,
    stream: Gc<Object>,
    start: Start,
    sink: Sink,
    high_water_mark: f64,
    size: Option<Gc<Object>>,
) -> b::Result<()> {
    let realm = realm_of(rt, stream);
    let signal = crate::abort::new_signal(rt, realm)?;
    b::keep(rt, signal.into());
    let data = rt.alloc_host_data(ControllerData {
        stream,
        queue: VecDeque::new(),
        total: 0.0,
        started: false,
        high_water_mark,
        size,
        sink,
        signal,
    })?;
    let controller = rt.new_host_object(realm, g::WRITABLE_STREAM_DEFAULT_CONTROLLER, data)?;
    ws::data(rt, stream)?.controller = Some(controller);
    let backpressure = get_backpressure(rt, controller)?;
    ws::update_backpressure(rt, stream, backpressure)?;
    if let Some(promise) = start.run(rt, realm, controller)? {
        rt.upon_settlement(promise, start_settled, controller.into())?;
    }
    Ok(())
}

/// Starts a controller of [`Start::Later`] (the writable side of a
/// transform stream) as `default_controller::start_with` does.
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
    self::data(rt, controller)?.started = true;
    match kind {
        ReactionKind::Fulfill => advance_queue_if_needed(rt, controller)?,
        ReactionKind::Reject => {
            let stream = self::data(rt, controller)?.stream;
            ws::deal_with_rejection(rt, stream, value)?;
        }
    }
    Ok(Value::Undefined)
}

/// `WritableStreamDefaultControllerAdvanceQueueIfNeeded`.
fn advance_queue_if_needed(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<()> {
    let state = data(rt, controller)?;
    let (stream, started) = (state.stream, state.started);
    if !started || ws::has_write_in_flight(rt, stream)? {
        return Ok(());
    }
    match ws::data(rt, stream)?.state {
        WritableState::Erroring => return ws::finish_erroring(rt, stream),
        // The standard asserts that the stream is neither closed nor
        // errored; a sink that errors its stream from `close` while the
        // close is in flight could reach this.
        WritableState::Closed | WritableState::Errored => return Ok(()),
        WritableState::Writable => {}
    }
    let Some((entry, _)) = data(rt, controller)?.queue.front().copied() else {
        return Ok(());
    };
    match entry {
        Entry::Close => process_close(rt, controller),
        Entry::Chunk(chunk) => process_write(rt, controller, chunk),
    }
}

/// `WritableStreamDefaultControllerClearAlgorithms`.
pub(crate) fn clear_algorithms(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<()> {
    let state = data(rt, controller)?;
    state.sink = Sink::Cleared;
    state.size = None;
    Ok(())
}

/// `WritableStreamDefaultControllerClose`.
pub(crate) fn close(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<()> {
    super::reserve_one(rt, |rt| Ok(&mut data(rt, controller)?.queue))?;
    data(rt, controller)?.queue.push_back((Entry::Close, 0.0));
    advance_queue_if_needed(rt, controller)
}

/// `WritableStreamDefaultControllerError`.
pub(crate) fn error(rt: &mut Runtime, controller: Gc<Object>, e: Value) -> VmResult<()> {
    let stream = data(rt, controller)?.stream;
    clear_algorithms(rt, controller)?;
    ws::start_erroring(rt, stream, e)
}

/// `WritableStreamDefaultControllerErrorIfNeeded`.
pub(crate) fn error_if_needed(rt: &mut Runtime, controller: Gc<Object>, e: Value) -> VmResult<()> {
    let stream = data(rt, controller)?.stream;
    if ws::data(rt, stream)?.state == WritableState::Writable {
        error(rt, controller, e)?;
    }
    Ok(())
}

/// `WritableStreamDefaultControllerGetBackpressure`.
pub(crate) fn get_backpressure(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<bool> {
    Ok(desired_size(rt, controller)? <= 0.0)
}

/// `WritableStreamDefaultControllerGetChunkSize`: an exception of the size
/// algorithm errors the stream, and the size is then 1.
pub(crate) fn get_chunk_size(
    rt: &mut Runtime,
    controller: Gc<Object>,
    chunk: Value,
) -> VmResult<f64> {
    let Some(size) = data(rt, controller)?.size else {
        return Ok(1.0);
    };
    let realm = realm_of(rt, controller);
    match QueuingStrategySize(size).invoke::<WebState>(rt, realm, Value::Undefined, chunk) {
        Ok(size) => Ok(size),
        Err(exception) => {
            let value = super::default_controller::exception_value(rt, exception)?;
            error_if_needed(rt, controller, value)?;
            Ok(1.0)
        }
    }
}

/// `WritableStreamDefaultControllerGetDesiredSize`.
pub(crate) fn desired_size(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<f64> {
    let state = data(rt, controller)?;
    Ok(state.high_water_mark - state.total)
}

/// `DequeueValue` (§8.1).
fn dequeue(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<()> {
    let state = data(rt, controller)?;
    if let Some((_, size)) = state.queue.pop_front() {
        state.total = (state.total - size).max(0.0);
    }
    super::shrink(&mut state.queue);
    Ok(())
}

/// `WritableStreamDefaultControllerProcessClose`.
fn process_close(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<()> {
    let stream = data(rt, controller)?.stream;
    ws::mark_close_request_in_flight(rt, stream)?;
    dequeue(rt, controller)?;
    let promise = sink::close(rt, controller)?;
    clear_algorithms(rt, controller)?;
    rt.upon_settlement(promise, close_settled, stream.into())
}

/// The promise of the sink's close settled.
fn close_settled(
    rt: &mut Runtime,
    data: Value,
    kind: ReactionKind,
    value: Value,
) -> VmResult<Value> {
    let Value::Object(stream) = data else {
        return Ok(Value::Undefined);
    };
    match kind {
        ReactionKind::Fulfill => ws::finish_in_flight_close(rt, stream)?,
        ReactionKind::Reject => ws::finish_in_flight_close_with_error(rt, stream, value)?,
    }
    Ok(Value::Undefined)
}

/// `WritableStreamDefaultControllerProcessWrite`.
fn process_write(rt: &mut Runtime, controller: Gc<Object>, chunk: Value) -> VmResult<()> {
    let stream = data(rt, controller)?.stream;
    ws::mark_first_write_request_in_flight(rt, stream)?;
    let promise = sink::write(rt, controller, chunk)?;
    rt.upon_settlement(promise, write_settled, controller.into())
}

/// The promise of the sink's write settled.
fn write_settled(
    rt: &mut Runtime,
    data: Value,
    kind: ReactionKind,
    value: Value,
) -> VmResult<Value> {
    let Value::Object(controller) = data else {
        return Ok(Value::Undefined);
    };
    let stream = self::data(rt, controller)?.stream;
    match kind {
        ReactionKind::Fulfill => {
            ws::finish_in_flight_write(rt, stream)?;
            let state = ws::data(rt, stream)?.state;
            dequeue(rt, controller)?;
            if !ws::close_queued_or_in_flight(rt, stream)? && state == WritableState::Writable {
                let backpressure = get_backpressure(rt, controller)?;
                ws::update_backpressure(rt, stream, backpressure)?;
            }
            advance_queue_if_needed(rt, controller)?;
        }
        ReactionKind::Reject => {
            if ws::data(rt, stream)?.state == WritableState::Writable {
                clear_algorithms(rt, controller)?;
            }
            ws::finish_in_flight_write_with_error(rt, stream, value)?;
        }
    }
    Ok(Value::Undefined)
}

/// `WritableStreamDefaultControllerWrite`: `EnqueueValueWithSize` fails
/// for a bad size (the stream errors with a `RangeError` whose message has
/// the prefix of `writer.write()`, as Chromium's).
pub(crate) fn write(
    rt: &mut Runtime,
    controller: Gc<Object>,
    chunk: Value,
    chunk_size: f64,
) -> VmResult<()> {
    if chunk_size.is_nan() || chunk_size < 0.0 || chunk_size == f64::INFINITY {
        let message =
            format!("Failed to execute 'write' on 'WritableStreamDefaultWriter': {BAD_SIZE}");
        let error = rt.new_error(swb_js::ThrowKind::RangeError, &message)?;
        return error_if_needed(rt, controller, error.into());
    }
    b::keep(rt, chunk);
    super::reserve_one(rt, |rt| Ok(&mut data(rt, controller)?.queue))?;
    let state = data(rt, controller)?;
    state.queue.push_back((Entry::Chunk(chunk), chunk_size));
    state.total += chunk_size;
    let stream = state.stream;
    if !ws::close_queued_or_in_flight(rt, stream)?
        && ws::data(rt, stream)?.state == WritableState::Writable
    {
        let backpressure = get_backpressure(rt, controller)?;
        ws::update_backpressure(rt, stream, backpressure)?;
    }
    advance_queue_if_needed(rt, controller)
}

/// `[[AbortSteps]]` (§5.4.4): a promise.
pub(crate) fn abort_steps(
    rt: &mut Runtime,
    controller: Gc<Object>,
    reason: Value,
) -> VmResult<Gc<Object>> {
    let result = sink::abort(rt, controller, reason)?;
    clear_algorithms(rt, controller)?;
    Ok(result)
}

/// `[[ErrorSteps]]` (§5.4.4): `ResetQueue`.
pub(crate) fn error_steps(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<()> {
    let state = data(rt, controller)?;
    state.queue = VecDeque::new();
    state.total = 0.0;
    Ok(())
}

impl g::writable_stream_default_controller::WritableStreamDefaultControllerImpl for WebState {
    fn signal(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        Ok(data(cx.rt, this.object)?.signal)
    }

    fn error(cx: &mut Cx<'_>, this: Platform, e: Value) -> b::Result<()> {
        let stream = data(cx.rt, this.object)?.stream;
        if ws::data(cx.rt, stream)?.state != WritableState::Writable {
            return Ok(());
        }
        Ok(error(cx.rt, this.object, e)?)
    }
}
