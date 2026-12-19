//! `ReadableStreamDefaultReader` (Streams §4.3, §4.4 and §4.9.3,
//! <https://streams.spec.whatwg.org/#default-reader-class>) and the read
//! requests ([`ReadRequest`], ADR 0058 section 2).

use std::collections::VecDeque;

use swb_js::{Gc, GenericData, Object, Runtime, Tracer, Value, VmResult};

use super::readable_stream::{self as rs, StreamState};
use super::{data_mut, default_controller, type_error};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::state::WebState;

/// Chromium's message when a reader cannot lock a stream.
pub(crate) const LOCKED: &str = "ReadableStreamDefaultReader constructor can only accept readable streams that are not yet locked to a reader";

/// Chromium's messages of the errors of a released reader: `read()`,
/// `cancel()`, `closed`, and the reads that were pending.
const RELEASED_READ: &str = "This readable stream reader has been released and cannot be used to read from its previous owner stream";
const RELEASED_CANCEL: &str = "This readable stream reader has been released and cannot be used to cancel its previous owner stream";
const RELEASED_CLOSED: &str = "This readable stream reader has been released and cannot be used to monitor the stream's state";
const RELEASED_PENDING: &str = "Releasing Default reader";

/// A read request: the chunk, close and error steps of one read (§4.4.2).
/// The steps of the standard's kinds of reads, so that `tee`, the pipes and
/// the iterator need no promise that a page could see.
#[derive(Clone, Copy)]
pub(crate) enum ReadRequest {
    /// `read()`: settles the promise with `{ value, done }` (an object of
    /// the realm of the call) or rejects it.
    Promise { promise: Gc<Object>, realm: u32 },
    /// The asynchronous iterator: settles the promise with the chunk or the
    /// end of the iteration, or rejects it; releases the reader at the end.
    Iterate {
        promise: Gc<Object>,
        reader: Gc<Object>,
    },
    /// The read of a tee: its internal object.
    Tee(Gc<Object>),
    /// The read of a pipe: its internal object.
    Pipe(Gc<Object>),
    /// The read of `text()`, `json()` and the other methods of the Body
    /// mixin on a body with a stream: the internal object of the read
    /// (`fetch/consume.rs`).
    Collect(Gc<Object>),
}

impl ReadRequest {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        match self {
            ReadRequest::Promise { promise, .. }
            | ReadRequest::Tee(promise)
            | ReadRequest::Pipe(promise)
            | ReadRequest::Collect(promise) => {
                tracer.object(*promise);
            }
            ReadRequest::Iterate { promise, reader } => {
                tracer.object(*promise);
                tracer.object(*reader);
            }
        }
    }

    /// Records the objects in the open handle scope (a request that left
    /// its reader's list).
    pub(crate) fn keep(&self, rt: &mut Runtime) {
        match self {
            ReadRequest::Promise {
                promise: object, ..
            }
            | ReadRequest::Tee(object)
            | ReadRequest::Pipe(object)
            | ReadRequest::Collect(object) => {
                b::keep(rt, (*object).into());
            }
            ReadRequest::Iterate { promise, reader } => {
                b::keep(rt, (*promise).into());
                b::keep(rt, (*reader).into());
            }
        }
    }
}

/// The internal slots of a `ReadableStreamDefaultReader` (§4.3.2, §4.4.2).
pub(crate) struct ReaderData {
    /// `[[stream]]`.
    pub(crate) stream: Option<Gc<Object>>,
    /// `[[closedPromise]]`.
    pub(crate) closed: Gc<Object>,
    /// `[[readRequests]]`.
    pub(crate) requests: VecDeque<ReadRequest>,
    /// The "prevent cancel" of the asynchronous iterator that owns the
    /// reader.
    pub(crate) prevent_cancel: bool,
}

impl GenericData for ReaderData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(stream) = self.stream {
            tracer.object(stream);
        }
        tracer.object(self.closed);
        for request in &self.requests {
            request.trace(tracer);
        }
    }

    fn heap_size(&self) -> usize {
        48 + self.requests.capacity() * size_of::<ReadRequest>()
    }
}

/// The slots of the reader `reader`.
pub(crate) fn data(rt: &mut Runtime, reader: Gc<Object>) -> VmResult<&mut ReaderData> {
    data_mut::<ReaderData>(rt, reader)
}

/// The slots of a new reader of `stream` (`SetUpReadableStreamDefaultReader`
/// up to `ReadableStreamReaderGenericInitialize`): the closed promise
/// follows the state of the stream. The caller makes the object and calls
/// [`lock`].
fn new_data(rt: &mut Runtime, realm: u32, stream: Gc<Object>) -> b::Result<ReaderData> {
    if rs::is_locked(rt, stream)? {
        return Err(Exception::type_error(LOCKED));
    }
    let state = rs::data(rt, stream)?;
    let (kind, error) = (state.state, state.stored_error);
    let closed = rt.new_pending_promise(realm)?;
    match kind {
        StreamState::Readable => {}
        StreamState::Closed => rt.resolve_pending_promise(closed, Value::Undefined)?,
        StreamState::Errored => {
            rt.reject_pending_promise(closed, error)?;
            rt.mark_promise_handled(closed);
        }
    }
    Ok(ReaderData {
        stream: Some(stream),
        closed,
        requests: VecDeque::new(),
        prevent_cancel: false,
    })
}

/// Sets `[[reader]]` of the stream of a new reader.
fn lock(rt: &mut Runtime, reader: Gc<Object>) -> VmResult<()> {
    if let Some(stream) = data(rt, reader)?.stream {
        rs::data(rt, stream)?.reader = Some(reader);
    }
    Ok(())
}

/// `AcquireReadableStreamDefaultReader`: a new reader of `realm`.
pub(crate) fn acquire(rt: &mut Runtime, realm: u32, stream: Gc<Object>) -> b::Result<Gc<Object>> {
    let slots = new_data(rt, realm, stream)?;
    let data = rt.alloc_host_data(slots)?;
    let reader = rt.new_host_object(realm, g::READABLE_STREAM_DEFAULT_READER, data)?;
    lock(rt, reader)?;
    Ok(reader)
}

/// `ReadableStreamReaderGenericCancel`.
pub(crate) fn generic_cancel(
    rt: &mut Runtime,
    reader: Gc<Object>,
    reason: Value,
) -> VmResult<Gc<Object>> {
    let stream = data(rt, reader)?
        .stream
        .ok_or(swb_js::VmError::invariant("a cancel of a released reader"))?;
    rs::cancel(rt, stream, reason)
}

/// `ReadableStreamReaderGenericRelease`.
fn generic_release(rt: &mut Runtime, reader: Gc<Object>) -> VmResult<()> {
    let state = data(rt, reader)?;
    let (Some(stream), closed) = (state.stream, state.closed) else {
        return Ok(());
    };
    let error = type_error(rt, RELEASED_CLOSED)?;
    if rs::data(rt, stream)?.state == StreamState::Readable {
        rt.reject_pending_promise(closed, error)?;
        rt.mark_promise_handled(closed);
    } else {
        let realm = super::realm_of(rt, reader);
        let closed = super::rejected(rt, realm, error)?;
        rt.mark_promise_handled(closed);
        data(rt, reader)?.closed = closed;
    }
    // `[[ReleaseSteps]]` of a default controller does nothing.
    rs::data(rt, stream)?.reader = None;
    data(rt, reader)?.stream = None;
    Ok(())
}

/// `ReadableStreamDefaultReaderRelease`.
pub(crate) fn release(rt: &mut Runtime, reader: Gc<Object>) -> VmResult<()> {
    generic_release(rt, reader)?;
    let error = type_error(rt, RELEASED_PENDING)?;
    error_read_requests(rt, reader, error)
}

/// `ReadableStreamDefaultReaderErrorReadRequests`.
pub(crate) fn error_read_requests(rt: &mut Runtime, reader: Gc<Object>, e: Value) -> VmResult<()> {
    let requests = std::mem::take(&mut data(rt, reader)?.requests);
    b::keep(rt, e);
    for request in &requests {
        request.keep(rt);
    }
    for request in requests {
        error_steps(rt, request, e)?;
    }
    Ok(())
}

/// `ReadableStreamDefaultReaderRead`.
pub(crate) fn read(rt: &mut Runtime, reader: Gc<Object>, request: ReadRequest) -> VmResult<()> {
    let stream = data(rt, reader)?
        .stream
        .ok_or(swb_js::VmError::invariant("a read of a released reader"))?;
    let state = rs::data(rt, stream)?;
    state.disturbed = true;
    match state.state {
        StreamState::Closed => close_steps(rt, request),
        StreamState::Errored => {
            let error = state.stored_error;
            error_steps(rt, request, error)
        }
        StreamState::Readable => {
            let controller = rs::controller_of(rt, stream)?;
            default_controller::pull_steps(rt, controller, request)
        }
    }
}

/// The read result (the dictionary `ReadableStreamReadResult`: its
/// members in lexicographic order, `done` first, as in Chromium).
fn read_result(rt: &mut Runtime, realm: u32, value: Value, done: bool) -> VmResult<Value> {
    b::keep(rt, value);
    let object = rt.new_plain_object(realm)?;
    b::to_js::dictionary_member(rt, object, "done", Value::Bool(done))?;
    b::to_js::dictionary_member(rt, object, "value", value)?;
    Ok(object.into())
}

/// The chunk steps of a read request.
pub(crate) fn chunk_steps(rt: &mut Runtime, request: ReadRequest, chunk: Value) -> VmResult<()> {
    match request {
        ReadRequest::Promise { promise, realm } => {
            let result = read_result(rt, realm, chunk, false)?;
            rt.resolve_pending_promise(promise, result)
        }
        // Chromium gives a thenable chunk as it is (measured, case
        // `thenables`); the standard resolves the promise with it.
        ReadRequest::Iterate { promise, .. } => rt.fulfill_pending_promise(promise, chunk),
        ReadRequest::Tee(tee) => super::tee::chunk_steps(rt, tee, chunk),
        ReadRequest::Pipe(pipe) => super::pipe::chunk_steps(rt, pipe, chunk),
        ReadRequest::Collect(read) => crate::fetch::consume::chunk_steps(rt, read, chunk),
    }
}

/// The close steps of a read request.
pub(crate) fn close_steps(rt: &mut Runtime, request: ReadRequest) -> VmResult<()> {
    match request {
        ReadRequest::Promise { promise, realm } => {
            let result = read_result(rt, realm, Value::Undefined, true)?;
            rt.resolve_pending_promise(promise, result)
        }
        ReadRequest::Iterate { promise, reader } => {
            release(rt, reader)?;
            let end = b::async_iterable::end_of_iteration::<WebState>(rt)?;
            rt.fulfill_pending_promise(promise, end)
        }
        ReadRequest::Tee(tee) => super::tee::close_steps(rt, tee),
        ReadRequest::Pipe(pipe) => super::pipe::end_steps(rt, pipe),
        ReadRequest::Collect(read) => crate::fetch::consume::close_steps(rt, read),
    }
}

/// The error steps of a read request.
pub(crate) fn error_steps(rt: &mut Runtime, request: ReadRequest, e: Value) -> VmResult<()> {
    match request {
        ReadRequest::Promise { promise, .. } => rt.reject_pending_promise(promise, e),
        ReadRequest::Iterate { promise, reader } => {
            release(rt, reader)?;
            rt.reject_pending_promise(promise, e)
        }
        ReadRequest::Tee(tee) => super::tee::error_steps(rt, tee),
        ReadRequest::Pipe(pipe) => super::pipe::end_steps(rt, pipe),
        ReadRequest::Collect(read) => crate::fetch::consume::error_steps(rt, read),
    }
}

impl g::readable_stream_default_reader::ReadableStreamDefaultReaderImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, stream: Platform) -> b::Result<Gc<Object>> {
        let realm = cx.realm();
        let slots = new_data(cx.rt, realm, stream.object)?;
        let data = cx.rt.alloc_host_data(slots)?;
        let reader = cx.new_instance::<WebState>(data)?;
        lock(cx.rt, reader)?;
        Ok(reader)
    }

    fn read(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        if data(cx.rt, this.object)?.stream.is_none() {
            return Err(Exception::type_error(RELEASED_READ));
        }
        let realm = cx.realm();
        let promise = cx.rt.new_pending_promise(realm)?;
        read(cx.rt, this.object, ReadRequest::Promise { promise, realm })?;
        Ok(promise)
    }

    fn release_lock(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        if data(cx.rt, this.object)?.stream.is_none() {
            return Ok(());
        }
        Ok(release(cx.rt, this.object)?)
    }

    fn closed(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        Ok(data(cx.rt, this.object)?.closed)
    }

    fn cancel(cx: &mut Cx<'_>, this: Platform, reason: Value) -> b::Result<Gc<Object>> {
        if data(cx.rt, this.object)?.stream.is_none() {
            return Err(Exception::type_error(RELEASED_CANCEL));
        }
        Ok(generic_cancel(cx.rt, this.object, reason)?)
    }
}
