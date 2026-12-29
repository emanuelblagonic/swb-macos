//! `WritableStreamDefaultWriter` (Streams §5.3 and §5.5.3,
//! <https://streams.spec.whatwg.org/#default-writer-class>).

use swb_js::{Gc, GenericData, Object, Runtime, Tracer, Value, VmError, VmResult};

use super::writable_controller as controller;
use super::writable_stream::{self as ws, WritableState};
use super::{data_mut, realm_of, type_error};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::state::WebState;

/// Chromium's message when a writer cannot lock a stream.
const LOCKED: &str = "Cannot create writer when WritableStream is locked";

/// Chromium's messages of the errors of a released writer.
const RELEASED_STATE: &str = "This writable stream writer has been released and cannot be used to monitor the stream's state";
const RELEASED_SIZE: &str =
    "This writable stream writer has been released and cannot be used to get the desiredSize";
const RELEASED_WRITE: &str =
    "This writable stream writer has been released and cannot be written to";
const RELEASED_CLOSE: &str = "This writable stream writer has been released and cannot be closed";
const RELEASED_ABORT: &str = "This writable stream writer has been released and cannot be aborted";

/// Chromium's message of a write to a stream that is closing or closed.
const CLOSING: &str = "Cannot write to a closing writable stream";
const CLOSED: &str = "Cannot write to a CLOSED writable stream";

/// The internal slots of a `WritableStreamDefaultWriter` (§5.3.2).
pub(crate) struct WriterData {
    /// `[[stream]]`.
    pub(crate) stream: Option<Gc<Object>>,
    /// `[[closedPromise]]`.
    pub(crate) closed: Gc<Object>,
    /// `[[readyPromise]]`.
    pub(crate) ready: Gc<Object>,
}

impl GenericData for WriterData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(stream) = self.stream {
            tracer.object(stream);
        }
        tracer.object(self.closed);
        tracer.object(self.ready);
    }

    fn heap_size(&self) -> usize {
        32
    }
}

/// The slots of the writer `writer`.
pub(crate) fn data(rt: &mut Runtime, writer: Gc<Object>) -> VmResult<&mut WriterData> {
    data_mut::<WriterData>(rt, writer)
}

/// The stream of a writer that is not released.
fn stream_of(rt: &mut Runtime, writer: Gc<Object>) -> VmResult<Gc<Object>> {
    data(rt, writer)?
        .stream
        .ok_or(VmError::invariant("a released writer"))
}

/// A settled promise of `realm`: resolved, or rejected with `error` and
/// handled.
fn settled(rt: &mut Runtime, realm: u32, error: Option<Value>) -> VmResult<Gc<Object>> {
    match error {
        None => super::resolved_undefined(rt, realm),
        Some(error) => {
            let promise = super::rejected(rt, realm, error)?;
            rt.mark_promise_handled(promise);
            Ok(promise)
        }
    }
}

/// The slots of a new writer of `stream` (`SetUpWritableStreamDefaultWriter`
/// before the lock). The caller makes the object and calls [`lock`].
fn new_data(rt: &mut Runtime, realm: u32, stream: Gc<Object>) -> b::Result<WriterData> {
    if ws::is_locked(rt, stream)? {
        return Err(Exception::type_error(LOCKED));
    }
    let state = ws::data(rt, stream)?;
    let (kind, error, backpressure) = (state.state, state.stored_error, state.backpressure);
    let (ready, closed) = match kind {
        WritableState::Writable => {
            let ready = if !ws::close_queued_or_in_flight(rt, stream)? && backpressure {
                rt.new_pending_promise(realm)?
            } else {
                super::resolved_undefined(rt, realm)?
            };
            b::keep(rt, ready.into());
            (ready, rt.new_pending_promise(realm)?)
        }
        WritableState::Erroring => {
            let ready = settled(rt, realm, Some(error))?;
            b::keep(rt, ready.into());
            (ready, rt.new_pending_promise(realm)?)
        }
        WritableState::Closed => {
            let ready = settled(rt, realm, None)?;
            b::keep(rt, ready.into());
            (ready, settled(rt, realm, None)?)
        }
        WritableState::Errored => {
            let ready = settled(rt, realm, Some(error))?;
            b::keep(rt, ready.into());
            (ready, settled(rt, realm, Some(error))?)
        }
    };
    b::keep(rt, closed.into());
    Ok(WriterData {
        stream: Some(stream),
        closed,
        ready,
    })
}

/// Sets `[[writer]]` of the stream of a new writer.
fn lock(rt: &mut Runtime, writer: Gc<Object>) -> VmResult<()> {
    if let Some(stream) = data(rt, writer)?.stream {
        ws::data(rt, stream)?.writer = Some(writer);
    }
    Ok(())
}

/// `AcquireWritableStreamDefaultWriter`: a new writer of `realm`.
pub(crate) fn acquire(rt: &mut Runtime, realm: u32, stream: Gc<Object>) -> b::Result<Gc<Object>> {
    let slots = new_data(rt, realm, stream)?;
    let data = rt.alloc_host_data(slots)?;
    let writer = rt.new_host_object(realm, g::WRITABLE_STREAM_DEFAULT_WRITER, data)?;
    lock(rt, writer)?;
    Ok(writer)
}

/// `WritableStreamDefaultWriterCloseWithErrorPropagation`.
pub(crate) fn close_with_error_propagation(
    rt: &mut Runtime,
    writer: Gc<Object>,
) -> VmResult<Gc<Object>> {
    let stream = stream_of(rt, writer)?;
    let realm = realm_of(rt, stream);
    let state = ws::data(rt, stream)?;
    let (kind, error) = (state.state, state.stored_error);
    if ws::close_queued_or_in_flight(rt, stream)? || kind == WritableState::Closed {
        return super::resolved_undefined(rt, realm);
    }
    if kind == WritableState::Errored {
        return super::rejected(rt, realm, error);
    }
    ws::close(rt, stream)
}

/// `WritableStreamDefaultWriterEnsureClosedPromiseRejected`.
fn ensure_closed_promise_rejected(
    rt: &mut Runtime,
    writer: Gc<Object>,
    error: Value,
) -> VmResult<()> {
    let closed = data(rt, writer)?.closed;
    let closed = replace_if_settled(rt, writer, closed, error)?;
    data(rt, writer)?.closed = closed;
    Ok(())
}

/// `WritableStreamDefaultWriterEnsureReadyPromiseRejected`.
pub(crate) fn ensure_ready_promise_rejected(
    rt: &mut Runtime,
    writer: Gc<Object>,
    error: Value,
) -> VmResult<()> {
    let ready = data(rt, writer)?.ready;
    let ready = replace_if_settled(rt, writer, ready, error)?;
    data(rt, writer)?.ready = ready;
    Ok(())
}

/// Rejects `promise` with `error` if it is pending, else gives a new
/// promise rejected with `error`; the result is handled.
fn replace_if_settled(
    rt: &mut Runtime,
    writer: Gc<Object>,
    promise: Gc<Object>,
    error: Value,
) -> VmResult<Gc<Object>> {
    let pending = matches!(
        rt.promise_settlement(promise.into()),
        Some((swb_js::PromiseStatus::Pending, _))
    );
    let promise = if pending {
        rt.reject_pending_promise(promise, error)?;
        promise
    } else {
        let realm = realm_of(rt, writer);
        super::rejected(rt, realm, error)?
    };
    rt.mark_promise_handled(promise);
    Ok(promise)
}

/// `WritableStreamDefaultWriterGetDesiredSize`.
pub(crate) fn get_desired_size(rt: &mut Runtime, writer: Gc<Object>) -> VmResult<Option<f64>> {
    let stream = stream_of(rt, writer)?;
    match ws::data(rt, stream)?.state {
        WritableState::Errored | WritableState::Erroring => Ok(None),
        WritableState::Closed => Ok(Some(0.0)),
        WritableState::Writable => {
            let controller = ws::controller_of(rt, stream)?;
            Ok(Some(controller::desired_size(rt, controller)?))
        }
    }
}

/// `WritableStreamDefaultWriterRelease`.
pub(crate) fn release(rt: &mut Runtime, writer: Gc<Object>) -> VmResult<()> {
    let Some(stream) = data(rt, writer)?.stream else {
        return Ok(());
    };
    let error = type_error(rt, RELEASED_STATE)?;
    ensure_ready_promise_rejected(rt, writer, error)?;
    ensure_closed_promise_rejected(rt, writer, error)?;
    ws::data(rt, stream)?.writer = None;
    data(rt, writer)?.stream = None;
    Ok(())
}

/// `WritableStreamDefaultWriterWrite`: a promise.
pub(crate) fn write(rt: &mut Runtime, writer: Gc<Object>, chunk: Value) -> VmResult<Gc<Object>> {
    let stream = stream_of(rt, writer)?;
    let realm = realm_of(rt, stream);
    let controller = ws::controller_of(rt, stream)?;
    b::keep(rt, chunk);
    let chunk_size = controller::get_chunk_size(rt, controller, chunk)?;
    // The size function can release the writer.
    if data(rt, writer)?.stream != Some(stream) {
        let error = type_error(rt, RELEASED_WRITE)?;
        return super::rejected(rt, realm, error);
    }
    let state = ws::data(rt, stream)?;
    let (kind, stored) = (state.state, state.stored_error);
    if kind == WritableState::Errored {
        return super::rejected(rt, realm, stored);
    }
    if ws::close_queued_or_in_flight(rt, stream)? || kind == WritableState::Closed {
        let message = if kind == WritableState::Closed {
            CLOSED
        } else {
            CLOSING
        };
        let error = type_error(rt, message)?;
        return super::rejected(rt, realm, error);
    }
    if kind == WritableState::Erroring {
        return super::rejected(rt, realm, stored);
    }
    let promise = ws::add_write_request(rt, stream)?;
    controller::write(rt, controller, chunk, chunk_size)?;
    Ok(promise)
}

impl g::writable_stream_default_writer::WritableStreamDefaultWriterImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, stream: Platform) -> b::Result<Gc<Object>> {
        let realm = cx.realm();
        let slots = new_data(cx.rt, realm, stream.object)?;
        let data = cx.rt.alloc_host_data(slots)?;
        let writer = cx.new_instance::<WebState>(data)?;
        lock(cx.rt, writer)?;
        Ok(writer)
    }

    fn closed(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        Ok(data(cx.rt, this.object)?.closed)
    }

    fn desired_size(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<f64>> {
        if data(cx.rt, this.object)?.stream.is_none() {
            return Err(Exception::type_error(RELEASED_SIZE));
        }
        Ok(get_desired_size(cx.rt, this.object)?)
    }

    fn ready(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        Ok(data(cx.rt, this.object)?.ready)
    }

    fn abort(cx: &mut Cx<'_>, this: Platform, reason: Value) -> b::Result<Gc<Object>> {
        let Some(stream) = data(cx.rt, this.object)?.stream else {
            return Err(Exception::type_error(RELEASED_ABORT));
        };
        Ok(ws::abort(cx.rt, stream, reason)?)
    }

    fn close(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let Some(stream) = data(cx.rt, this.object)?.stream else {
            return Err(Exception::type_error(RELEASED_CLOSE));
        };
        if ws::close_queued_or_in_flight(cx.rt, stream)? {
            return Err(Exception::type_error(ws::CLOSE_QUEUED));
        }
        let outer = crate::state::state_mut(cx.rt)?.writer_call.replace("close");
        let promise = ws::close(cx.rt, stream);
        crate::state::state_mut(cx.rt)?.writer_call = outer;
        Ok(promise?)
    }

    fn release_lock(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        Ok(release(cx.rt, this.object)?)
    }

    fn write(cx: &mut Cx<'_>, this: Platform, chunk: Value) -> b::Result<Gc<Object>> {
        if data(cx.rt, this.object)?.stream.is_none() {
            return Err(Exception::type_error(RELEASED_WRITE));
        }
        let outer = crate::state::state_mut(cx.rt)?.writer_call.replace("write");
        let promise = write(cx.rt, this.object, chunk);
        crate::state::state_mut(cx.rt)?.writer_call = outer;
        Ok(promise?)
    }
}
