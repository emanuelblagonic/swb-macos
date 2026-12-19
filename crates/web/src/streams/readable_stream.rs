//! `ReadableStream` (Streams §4.2 and §4.9.1, §4.9.2,
//! <https://streams.spec.whatwg.org/#rs-class>): the constructor, `locked`,
//! `cancel`, `getReader`, `tee` and the asynchronous iteration, and the
//! abstract operations on a stream.

use swb_js::{Gc, GenericData, Object, ReactionKind, Runtime, Tracer, Value, VmResult};

use super::default_controller::{self as controller, Start};
use super::default_reader::{self as reader, ReadRequest};
use super::source::{self, Source};
use super::{data_mut, realm_of, strategies};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::{
    QueuingStrategy, ReadableStreamGetReaderOptions, ReadableStreamIteratorOptions,
    ReadableWritablePair, StreamPipeOptions,
};
use crate::state::WebState;

/// `[[state]]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StreamState {
    Readable,
    Closed,
    Errored,
}

/// The internal slots of a `ReadableStream` (§4.2.2).
pub(crate) struct StreamData {
    pub(crate) state: StreamState,
    /// `[[storedError]]`.
    pub(crate) stored_error: Value,
    pub(crate) disturbed: bool,
    /// `[[reader]]`.
    pub(crate) reader: Option<Gc<Object>>,
    /// `[[controller]]`; set by the controller's set-up.
    pub(crate) controller: Option<Gc<Object>>,
}

impl GenericData for StreamData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.value(self.stored_error);
        for object in [self.reader, self.controller].into_iter().flatten() {
            tracer.object(object);
        }
    }

    fn heap_size(&self) -> usize {
        48
    }
}

impl StreamData {
    /// `InitializeReadableStream`.
    fn new() -> StreamData {
        StreamData {
            state: StreamState::Readable,
            stored_error: Value::Undefined,
            disturbed: false,
            reader: None,
            controller: None,
        }
    }
}

/// The slots of the stream `stream`.
pub(crate) fn data(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<&mut StreamData> {
    data_mut::<StreamData>(rt, stream)
}

/// The controller of `stream`.
pub(crate) fn controller_of(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<Gc<Object>> {
    data(rt, stream)?
        .controller
        .ok_or(swb_js::VmError::invariant(
            "a readable stream without a controller",
        ))
}

/// `CreateReadableStream` (§4.9.1) with a native source, the high water
/// mark 1 and the size algorithm that returns 1.
pub(crate) fn create(rt: &mut Runtime, realm: u32, source: Source) -> b::Result<Gc<Object>> {
    create_with(rt, realm, Start::None, source, 1.0, None)
}

/// `CreateReadableStream` (§4.9.1) with a native source, a start, a high
/// water mark and a size function (`None` returns 1).
pub(crate) fn create_with(
    rt: &mut Runtime,
    realm: u32,
    start: Start,
    source: Source,
    high_water_mark: f64,
    size: Option<Gc<Object>>,
) -> b::Result<Gc<Object>> {
    let data = rt.alloc_host_data(StreamData::new())?;
    let stream = rt.new_host_object(realm, g::READABLE_STREAM, data)?;
    controller::set_up(rt, stream, start, source, high_water_mark, size)?;
    Ok(stream)
}

/// `IsReadableStreamLocked`.
pub(crate) fn is_locked(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<bool> {
    Ok(data(rt, stream)?.reader.is_some())
}

/// `ReadableStreamGetNumReadRequests` (0 without a reader).
pub(crate) fn num_read_requests(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<usize> {
    match data(rt, stream)?.reader {
        Some(r) => Ok(reader::data(rt, r)?.requests.len()),
        None => Ok(0),
    }
}

/// `ReadableStreamAddReadRequest`.
pub(crate) fn add_read_request(
    rt: &mut Runtime,
    stream: Gc<Object>,
    request: ReadRequest,
) -> VmResult<()> {
    let r = data(rt, stream)?.reader.ok_or(swb_js::VmError::invariant(
        "a read request without a reader",
    ))?;
    // The charge can collect: the request is not in the list yet.
    request.keep(rt);
    super::reserve_one(rt, |rt| Ok(&mut reader::data(rt, r)?.requests))?;
    reader::data(rt, r)?.requests.push_back(request);
    Ok(())
}

/// `ReadableStreamFulfillReadRequest`.
pub(crate) fn fulfill_read_request(
    rt: &mut Runtime,
    stream: Gc<Object>,
    chunk: Value,
    done: bool,
) -> VmResult<()> {
    let Some(r) = data(rt, stream)?.reader else {
        return Ok(());
    };
    let Some(request) = reader::data(rt, r)?.requests.pop_front() else {
        return Ok(());
    };
    // Out of the list, nothing else may hold the request's objects.
    request.keep(rt);
    b::keep(rt, chunk);
    if done {
        reader::close_steps(rt, request)
    } else {
        reader::chunk_steps(rt, request, chunk)
    }
}

/// `ReadableStreamCancel`: a promise.
pub(crate) fn cancel(rt: &mut Runtime, stream: Gc<Object>, reason: Value) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, stream);
    let state = data(rt, stream)?;
    state.disturbed = true;
    match state.state {
        StreamState::Closed => return super::resolved_undefined(rt, realm),
        StreamState::Errored => {
            let error = state.stored_error;
            return super::rejected(rt, realm, error);
        }
        StreamState::Readable => {}
    }
    b::keep(rt, reason);
    close(rt, stream)?;
    let controller = controller_of(rt, stream)?;
    let source_cancel = controller::cancel_steps(rt, controller, reason)?;
    // "Reacting to sourceCancelPromise with a fulfillment step that returns
    // undefined".
    let promise = rt.new_pending_promise(realm)?;
    rt.upon_settlement(source_cancel, cancel_settled, promise.into())?;
    Ok(promise)
}

/// The promise of the source's cancel settled.
fn cancel_settled(
    rt: &mut Runtime,
    data: Value,
    kind: ReactionKind,
    value: Value,
) -> VmResult<Value> {
    let Value::Object(promise) = data else {
        return Ok(Value::Undefined);
    };
    match kind {
        ReactionKind::Fulfill => rt.resolve_pending_promise(promise, Value::Undefined)?,
        ReactionKind::Reject => rt.reject_pending_promise(promise, value)?,
    }
    Ok(Value::Undefined)
}

/// `ReadableStreamClose`.
pub(crate) fn close(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<()> {
    let state = data(rt, stream)?;
    state.state = StreamState::Closed;
    let Some(r) = state.reader else {
        return Ok(());
    };
    let reader_state = reader::data(rt, r)?;
    let closed = reader_state.closed;
    let requests = std::mem::take(&mut reader_state.requests);
    rt.resolve_pending_promise(closed, Value::Undefined)?;
    for request in &requests {
        request.keep(rt);
    }
    for request in requests {
        reader::close_steps(rt, request)?;
    }
    Ok(())
}

/// `ReadableStreamError`.
pub(crate) fn error(rt: &mut Runtime, stream: Gc<Object>, e: Value) -> VmResult<()> {
    let state = data(rt, stream)?;
    state.state = StreamState::Errored;
    state.stored_error = e;
    let Some(r) = state.reader else {
        return Ok(());
    };
    let closed = reader::data(rt, r)?.closed;
    rt.reject_pending_promise(closed, e)?;
    rt.mark_promise_handled(closed);
    reader::error_read_requests(rt, r, e)
}

impl g::readable_stream::ReadableStreamImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        underlying_source: Value,
        strategy: QueuingStrategy,
    ) -> b::Result<Gc<Object>> {
        // `optional object`: a missing argument is `null` (§4.2.4 step 1).
        let underlying_source = match underlying_source {
            Value::Undefined => Value::Null,
            Value::Object(_) => underlying_source,
            Value::Null => {
                return Err(Exception::type_error(
                    "Cannot convert undefined or null to object",
                ));
            }
            _ => return Err(Exception::NotOfType("object".into()).argument(0)),
        };
        // The strategy is converted at the IDL layer, before the source.
        let size = strategies::size_algorithm(cx.rt, &strategy)?;
        // The values of a page's getters live only here.
        if let Some(size) = size {
            b::keep(cx.rt, size.into());
        }
        let underlying = source::convert(cx.rt, underlying_source)?;
        let high_water_mark = strategies::extract_high_water_mark(&strategy, 1.0)?;
        let data = cx.rt.alloc_host_data(StreamData::new())?;
        let stream = cx.new_instance::<WebState>(data)?;
        controller::set_up_from_source(cx.rt, stream, underlying, high_water_mark, size)?;
        Ok(stream)
    }

    fn locked(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        Ok(is_locked(cx.rt, this.object)?)
    }

    fn cancel(cx: &mut Cx<'_>, this: Platform, reason: Value) -> b::Result<Gc<Object>> {
        if is_locked(cx.rt, this.object)? {
            return Err(Exception::type_error("Cannot cancel a locked stream"));
        }
        Ok(cancel(cx.rt, this.object, reason)?)
    }

    fn get_reader(
        cx: &mut Cx<'_>,
        this: Platform,
        options: ReadableStreamGetReaderOptions,
    ) -> b::Result<Gc<Object>> {
        if options.mode.is_some() {
            return Err(Exception::type_error(
                "Cannot use a BYOB reader with a non-byte stream",
            ));
        }
        let realm = cx.realm();
        reader::acquire(cx.rt, realm, this.object)
    }

    fn pipe_through(
        cx: &mut Cx<'_>,
        this: Platform,
        transform: ReadableWritablePair,
        options: StreamPipeOptions,
    ) -> b::Result<Gc<Object>> {
        super::pipe::pipe_through_method(cx, this, &transform, &options)
    }

    fn pipe_to(
        cx: &mut Cx<'_>,
        this: Platform,
        destination: Platform,
        options: StreamPipeOptions,
    ) -> b::Result<Gc<Object>> {
        super::pipe::pipe_to_method(cx, this, destination, &options)
    }

    fn tee(cx: &mut Cx<'_>, this: Platform) -> b::Result<Vec<Gc<Object>>> {
        let branches = super::tee::tee(cx.rt, this.object, false)?;
        Ok(branches.to_vec())
    }

    fn async_iterator_init(
        cx: &mut Cx<'_>,
        this: Platform,
        iterator: Gc<Object>,
        options: ReadableStreamIteratorOptions,
    ) -> b::Result<()> {
        super::iteration::init(cx, this.object, iterator, options.prevent_cancel)
    }

    fn async_iterator_next(
        cx: &mut Cx<'_>,
        _this: Platform,
        iterator: Gc<Object>,
    ) -> b::Result<Gc<Object>> {
        Ok(super::iteration::next(cx.rt, iterator)?)
    }

    fn async_iterator_return(
        cx: &mut Cx<'_>,
        _this: Platform,
        iterator: Gc<Object>,
        value: Value,
    ) -> b::Result<Gc<Object>> {
        Ok(super::iteration::return_steps(cx.rt, iterator, value)?)
    }
}
