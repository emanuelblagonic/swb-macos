//! `WritableStream` (Streams §5.2 and §5.5.1, §5.5.2,
//! <https://streams.spec.whatwg.org/#ws-class>): the constructor, `locked`,
//! `abort`, `close`, `getWriter`, and the abstract operations on a stream
//! that its controller and writer use.

use std::collections::VecDeque;

use swb_js::{Gc, GenericData, Object, ReactionKind, Runtime, Tracer, Value, VmError, VmResult};

use super::default_writer as writer;
use super::sink::{self, Sink};
use super::writable_controller as controller;
use super::{data_mut, realm_of, strategies, type_error};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::QueuingStrategy;
use crate::state::WebState;

/// `[[state]]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WritableState {
    Writable,
    Closed,
    Erroring,
    Errored,
}

/// A pending abort request (§5.2.2).
#[derive(Clone, Copy)]
struct AbortRequest {
    promise: Gc<Object>,
    reason: Value,
    was_already_erroring: bool,
}

/// The internal slots of a `WritableStream` (§5.2.2).
pub(crate) struct WritableData {
    pub(crate) state: WritableState,
    /// `[[storedError]]`.
    pub(crate) stored_error: Value,
    /// `[[writer]]`.
    pub(crate) writer: Option<Gc<Object>>,
    /// `[[controller]]`; set by the controller's set-up.
    pub(crate) controller: Option<Gc<Object>>,
    pub(crate) backpressure: bool,
    /// `[[closeRequest]]`.
    close_request: Option<Gc<Object>>,
    /// `[[inFlightCloseRequest]]`.
    in_flight_close: Option<Gc<Object>>,
    /// `[[inFlightWriteRequest]]`.
    in_flight_write: Option<Gc<Object>>,
    /// `[[pendingAbortRequest]]`.
    pending_abort: Option<AbortRequest>,
    /// `[[writeRequests]]`.
    write_requests: VecDeque<Gc<Object>>,
}

impl GenericData for WritableData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.value(self.stored_error);
        let slots = [
            self.writer,
            self.controller,
            self.close_request,
            self.in_flight_close,
            self.in_flight_write,
        ];
        for object in slots.into_iter().flatten() {
            tracer.object(object);
        }
        if let Some(request) = &self.pending_abort {
            tracer.object(request.promise);
            tracer.value(request.reason);
        }
        for promise in &self.write_requests {
            tracer.object(*promise);
        }
    }

    fn heap_size(&self) -> usize {
        112 + self.write_requests.capacity() * size_of::<Gc<Object>>()
    }
}

impl WritableData {
    /// `InitializeWritableStream`.
    fn new() -> WritableData {
        WritableData {
            state: WritableState::Writable,
            stored_error: Value::Undefined,
            writer: None,
            controller: None,
            backpressure: false,
            close_request: None,
            in_flight_close: None,
            in_flight_write: None,
            pending_abort: None,
            write_requests: VecDeque::new(),
        }
    }
}

/// The slots of the stream `stream`.
pub(crate) fn data(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<&mut WritableData> {
    data_mut::<WritableData>(rt, stream)
}

/// The controller of `stream`.
pub(crate) fn controller_of(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<Gc<Object>> {
    data(rt, stream)?
        .controller
        .ok_or(VmError::invariant("a writable stream without a controller"))
}

/// `CreateWritableStream` (§5.5.1) with a native sink whose controller
/// starts later (`writable_controller::start_with`).
pub(crate) fn create(
    rt: &mut Runtime,
    realm: u32,
    sink: Sink,
    high_water_mark: f64,
    size: Option<Gc<Object>>,
) -> b::Result<Gc<Object>> {
    let data = rt.alloc_host_data(WritableData::new())?;
    let stream = rt.new_host_object(realm, g::WRITABLE_STREAM, data)?;
    let start = super::default_controller::Start::Later;
    controller::set_up(rt, stream, start, sink, high_water_mark, size)?;
    Ok(stream)
}

/// `IsWritableStreamLocked`.
pub(crate) fn is_locked(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<bool> {
    Ok(data(rt, stream)?.writer.is_some())
}

/// `WritableStreamAbort`: a promise.
pub(crate) fn abort(rt: &mut Runtime, stream: Gc<Object>, reason: Value) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, stream);
    if matches!(
        data(rt, stream)?.state,
        WritableState::Closed | WritableState::Errored
    ) {
        return super::resolved_undefined(rt, realm);
    }
    b::keep(rt, reason);
    // "Signal abort on the controller's abort controller": the listeners
    // of the signal run here.
    let controller = controller_of(rt, stream)?;
    let signal = controller::data(rt, controller)?.signal;
    crate::abort::signal_abort(rt, realm, signal, reason)?;
    let state = data(rt, stream)?.state;
    if matches!(state, WritableState::Closed | WritableState::Errored) {
        return super::resolved_undefined(rt, realm);
    }
    if let Some(request) = data(rt, stream)?.pending_abort {
        return Ok(request.promise);
    }
    let was_already_erroring = state == WritableState::Erroring;
    let reason = if was_already_erroring {
        Value::Undefined
    } else {
        reason
    };
    let promise = rt.new_pending_promise(realm)?;
    data(rt, stream)?.pending_abort = Some(AbortRequest {
        promise,
        reason,
        was_already_erroring,
    });
    if !was_already_erroring {
        start_erroring(rt, stream, reason)?;
    }
    Ok(promise)
}

/// `WritableStreamClose`: a promise.
pub(crate) fn close(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, stream);
    let state = data(rt, stream)?.state;
    if let Some(message) = close_refusal(state) {
        let error = type_error(rt, message)?;
        return super::rejected(rt, realm, error);
    }
    let promise = rt.new_pending_promise(realm)?;
    let stream_data = data(rt, stream)?;
    stream_data.close_request = Some(promise);
    let (writer, backpressure) = (stream_data.writer, stream_data.backpressure);
    if let Some(w) = writer
        && backpressure
        && state == WritableState::Writable
    {
        let ready = writer::data(rt, w)?.ready;
        rt.resolve_pending_promise(ready, Value::Undefined)?;
    }
    let controller = controller_of(rt, stream)?;
    controller::close(rt, controller)?;
    Ok(promise)
}

/// Chromium's message of a close of a stream in `state` that cannot be
/// closed (the standard's `TypeError`).
fn close_refusal(state: WritableState) -> Option<&'static str> {
    match state {
        WritableState::Closed => Some("Cannot close a CLOSED writable stream"),
        WritableState::Errored => Some("Cannot close a ERRORED writable stream"),
        WritableState::Writable | WritableState::Erroring => None,
    }
}

/// `WritableStreamAddWriteRequest`: a promise.
pub(crate) fn add_write_request(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, stream);
    let promise = rt.new_pending_promise(realm)?;
    b::keep(rt, promise.into());
    super::reserve_one(rt, |rt| Ok(&mut data(rt, stream)?.write_requests))?;
    data(rt, stream)?.write_requests.push_back(promise);
    Ok(promise)
}

/// `WritableStreamCloseQueuedOrInFlight`.
pub(crate) fn close_queued_or_in_flight(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<bool> {
    let stream_data = data(rt, stream)?;
    Ok(stream_data.close_request.is_some() || stream_data.in_flight_close.is_some())
}

/// `WritableStreamDealWithRejection`.
pub(crate) fn deal_with_rejection(
    rt: &mut Runtime,
    stream: Gc<Object>,
    error: Value,
) -> VmResult<()> {
    if data(rt, stream)?.state == WritableState::Writable {
        return start_erroring(rt, stream, error);
    }
    finish_erroring(rt, stream)
}

/// `WritableStreamFinishErroring`.
pub(crate) fn finish_erroring(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<()> {
    let stream_data = data(rt, stream)?;
    stream_data.state = WritableState::Errored;
    let stored_error = stream_data.stored_error;
    let requests = std::mem::take(&mut stream_data.write_requests);
    let controller = controller_of(rt, stream)?;
    controller::error_steps(rt, controller)?;
    for promise in &requests {
        b::keep(rt, (*promise).into());
    }
    for promise in requests {
        rt.reject_pending_promise(promise, stored_error)?;
    }
    let Some(request) = data(rt, stream)?.pending_abort.take() else {
        return reject_close_and_closed_promise_if_needed(rt, stream);
    };
    b::keep(rt, request.promise.into());
    b::keep(rt, request.reason);
    if request.was_already_erroring {
        rt.reject_pending_promise(request.promise, stored_error)?;
        return reject_close_and_closed_promise_if_needed(rt, stream);
    }
    let promise = controller::abort_steps(rt, controller, request.reason)?;
    let pair = super::new_internal(
        rt,
        realm_of(rt, stream),
        AbortWait {
            stream,
            promise: request.promise,
        },
    )?;
    rt.upon_settlement(promise, abort_settled, pair.into())
}

/// The stream and the promise of an abort request while the sink aborts.
struct AbortWait {
    stream: Gc<Object>,
    promise: Gc<Object>,
}

impl GenericData for AbortWait {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.stream);
        tracer.object(self.promise);
    }

    fn heap_size(&self) -> usize {
        16
    }
}

/// The promise of the sink's abort settled.
fn abort_settled(
    rt: &mut Runtime,
    data: Value,
    kind: ReactionKind,
    value: Value,
) -> VmResult<Value> {
    let Value::Object(wait) = data else {
        return Ok(Value::Undefined);
    };
    let AbortWait { stream, promise } = *data_mut::<AbortWait>(rt, wait)?;
    match kind {
        ReactionKind::Fulfill => rt.resolve_pending_promise(promise, Value::Undefined)?,
        ReactionKind::Reject => rt.reject_pending_promise(promise, value)?,
    }
    reject_close_and_closed_promise_if_needed(rt, stream)?;
    Ok(Value::Undefined)
}

/// `WritableStreamFinishInFlightClose`.
pub(crate) fn finish_in_flight_close(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<()> {
    let stream_data = data(rt, stream)?;
    let Some(promise) = stream_data.in_flight_close.take() else {
        return Ok(());
    };
    rt.resolve_pending_promise(promise, Value::Undefined)?;
    let stream_data = data(rt, stream)?;
    if stream_data.state == WritableState::Erroring {
        stream_data.stored_error = Value::Undefined;
        if let Some(request) = stream_data.pending_abort.take() {
            rt.resolve_pending_promise(request.promise, Value::Undefined)?;
        }
    }
    let stream_data = data(rt, stream)?;
    stream_data.state = WritableState::Closed;
    if let Some(w) = stream_data.writer {
        let closed = writer::data(rt, w)?.closed;
        rt.resolve_pending_promise(closed, Value::Undefined)?;
    }
    Ok(())
}

/// `WritableStreamFinishInFlightCloseWithError`.
pub(crate) fn finish_in_flight_close_with_error(
    rt: &mut Runtime,
    stream: Gc<Object>,
    error: Value,
) -> VmResult<()> {
    let stream_data = data(rt, stream)?;
    let Some(promise) = stream_data.in_flight_close.take() else {
        return Ok(());
    };
    let abort = stream_data.pending_abort.take();
    rt.reject_pending_promise(promise, error)?;
    if let Some(request) = abort {
        rt.reject_pending_promise(request.promise, error)?;
    }
    deal_with_rejection(rt, stream, error)
}

/// `WritableStreamFinishInFlightWrite`.
pub(crate) fn finish_in_flight_write(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<()> {
    if let Some(promise) = data(rt, stream)?.in_flight_write.take() {
        rt.resolve_pending_promise(promise, Value::Undefined)?;
    }
    Ok(())
}

/// `WritableStreamFinishInFlightWriteWithError`.
pub(crate) fn finish_in_flight_write_with_error(
    rt: &mut Runtime,
    stream: Gc<Object>,
    error: Value,
) -> VmResult<()> {
    if let Some(promise) = data(rt, stream)?.in_flight_write.take() {
        rt.reject_pending_promise(promise, error)?;
    }
    deal_with_rejection(rt, stream, error)
}

/// `WritableStreamHasOperationMarkedInFlight`.
pub(crate) fn has_operation_marked_in_flight(
    rt: &mut Runtime,
    stream: Gc<Object>,
) -> VmResult<bool> {
    let stream_data = data(rt, stream)?;
    Ok(stream_data.in_flight_write.is_some() || stream_data.in_flight_close.is_some())
}

/// Whether a write is in flight (`[[inFlightWriteRequest]]` is set).
pub(crate) fn has_write_in_flight(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<bool> {
    Ok(data(rt, stream)?.in_flight_write.is_some())
}

/// `WritableStreamMarkCloseRequestInFlight`.
pub(crate) fn mark_close_request_in_flight(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<()> {
    let stream_data = data(rt, stream)?;
    stream_data.in_flight_close = stream_data.close_request.take();
    Ok(())
}

/// `WritableStreamMarkFirstWriteRequestInFlight`.
pub(crate) fn mark_first_write_request_in_flight(
    rt: &mut Runtime,
    stream: Gc<Object>,
) -> VmResult<()> {
    let stream_data = data(rt, stream)?;
    stream_data.in_flight_write = stream_data.write_requests.pop_front();
    super::shrink(&mut stream_data.write_requests);
    Ok(())
}

/// `WritableStreamRejectCloseAndClosedPromiseIfNeeded`.
fn reject_close_and_closed_promise_if_needed(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<()> {
    let stream_data = data(rt, stream)?;
    let stored_error = stream_data.stored_error;
    let writer = stream_data.writer;
    if let Some(promise) = stream_data.close_request.take() {
        rt.reject_pending_promise(promise, stored_error)?;
    }
    if let Some(w) = writer {
        let closed = writer::data(rt, w)?.closed;
        rt.reject_pending_promise(closed, stored_error)?;
        rt.mark_promise_handled(closed);
    }
    Ok(())
}

/// `WritableStreamStartErroring`.
pub(crate) fn start_erroring(rt: &mut Runtime, stream: Gc<Object>, reason: Value) -> VmResult<()> {
    let controller = controller_of(rt, stream)?;
    let stream_data = data(rt, stream)?;
    stream_data.state = WritableState::Erroring;
    stream_data.stored_error = reason;
    if let Some(w) = stream_data.writer {
        writer::ensure_ready_promise_rejected(rt, w, reason)?;
    }
    let started = controller::data(rt, controller)?.started;
    if !has_operation_marked_in_flight(rt, stream)? && started {
        finish_erroring(rt, stream)?;
    }
    Ok(())
}

/// `WritableStreamUpdateBackpressure`.
pub(crate) fn update_backpressure(
    rt: &mut Runtime,
    stream: Gc<Object>,
    backpressure: bool,
) -> VmResult<()> {
    let stream_data = data(rt, stream)?;
    let (writer, old) = (stream_data.writer, stream_data.backpressure);
    stream_data.backpressure = backpressure;
    if let Some(w) = writer
        && backpressure != old
    {
        if backpressure {
            let realm = realm_of(rt, w);
            let ready = rt.new_pending_promise(realm)?;
            writer::data(rt, w)?.ready = ready;
        } else {
            let ready = writer::data(rt, w)?.ready;
            rt.resolve_pending_promise(ready, Value::Undefined)?;
        }
    }
    Ok(())
}

impl g::writable_stream::WritableStreamImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        underlying_sink: Value,
        strategy: QueuingStrategy,
    ) -> b::Result<Gc<Object>> {
        // `optional object`: a missing argument is `null` (§5.2.4 step 1).
        let underlying_sink = match underlying_sink {
            Value::Undefined => Value::Null,
            Value::Object(_) => underlying_sink,
            Value::Null => {
                return Err(Exception::type_error(
                    "Cannot convert undefined or null to object",
                ));
            }
            _ => return Err(Exception::NotOfType("object".into()).argument(0)),
        };
        // The strategy is converted at the IDL layer, before the sink.
        let size = strategies::size_algorithm(cx.rt, &strategy)?;
        if let Some(size) = size {
            b::keep(cx.rt, size.into());
        }
        let underlying = sink::convert(cx.rt, underlying_sink)?;
        let high_water_mark = strategies::extract_high_water_mark(&strategy, 1.0)?;
        let data = cx.rt.alloc_host_data(WritableData::new())?;
        let stream = cx.new_instance::<WebState>(data)?;
        controller::set_up_from_sink(cx.rt, stream, underlying, high_water_mark, size)?;
        Ok(stream)
    }

    fn locked(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        Ok(is_locked(cx.rt, this.object)?)
    }

    fn abort(cx: &mut Cx<'_>, this: Platform, reason: Value) -> b::Result<Gc<Object>> {
        if is_locked(cx.rt, this.object)? {
            return Err(Exception::type_error("Cannot abort a locked stream"));
        }
        Ok(abort(cx.rt, this.object, reason)?)
    }

    fn close(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        if is_locked(cx.rt, this.object)? {
            return Err(Exception::type_error("Cannot close a locked stream"));
        }
        if close_queued_or_in_flight(cx.rt, this.object)? {
            return Err(Exception::type_error(
                "Cannot close a closed or closing stream",
            ));
        }
        Ok(close(cx.rt, this.object)?)
    }

    fn get_writer(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let realm = cx.realm();
        writer::acquire(cx.rt, realm, this.object)
    }
}

/// The message of a close when a close is queued or in flight.
pub(crate) const CLOSE_QUEUED: &str =
    "Cannot close a writable stream that has already been requested to be closed";
