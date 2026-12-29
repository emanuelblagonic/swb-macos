//! `TransformStream` and `TransformStreamDefaultController` (Streams §6,
//! <https://streams.spec.whatwg.org/#ts-class>): the constructor, the
//! transformer, the default sink of the writable side and the default
//! source of the readable side, and "set up" for the transform streams of
//! other standards (§9.3.1, `TextDecoderStream` and `TextEncoderStream`).
//!
//! Chromium 148 has no `cancel` of a transformer (ADR 0058, measured: it
//! neither reads nor calls it), and its algorithms are those of the
//! standard before `cancel` came (measured, case `transform-errors` of
//! `tools/probes/streams-writable.json`): an abort of the writable side
//! errors the transform at once, a cancel of the readable side errors the
//! writable side at once, and both give a promise resolved with
//! `undefined`; the close of the writable side flushes, then closes the
//! readable side or errors the transform. swb does the same (the web
//! platform tests of `cancel` fail in both).
//!
//! **Start.** The transformer's `start` runs after both sides exist; each
//! side then starts with a promise resolved with the promise of the start
//! (Chromium's order, measured, case `transform-order`: the sides start
//! three jobs after a `start` that returns `undefined`, a promise or a
//! thenable).

use swb_js::{Gc, GenericData, Object, ReactionKind, Runtime, Tracer, Value, VmError, VmResult};

use super::default_controller::{self as rc, Start};
use super::readable_stream::{self as rs, StreamState};
use super::sink::Sink;
use super::source::{Source, callback};
use super::writable_stream::{self as ws, WritableState};
use super::{Pair, data_mut, realm_of, strategies, writable_controller as wc};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::{
    QueuingStrategy, TransformerFlushCallback, TransformerStartCallback,
    TransformerTransformCallback,
};
use crate::state::WebState;

/// Chromium's message of the error of the writable side of a terminated
/// transform.
const TERMINATED: &str = "The transform stream has been terminated";

/// The internal slots of a `TransformStream` (§6.2.2).
pub(crate) struct TransformData {
    /// `[[readable]]` and `[[writable]]`; set by the initialization.
    readable: Option<Gc<Object>>,
    writable: Option<Gc<Object>>,
    /// `[[controller]]`.
    controller: Option<Gc<Object>>,
    /// `[[backpressure]]`: `None` until the initialization sets it.
    backpressure: Option<bool>,
    /// `[[backpressureChangePromise]]`.
    backpressure_change: Option<Gc<Object>>,
}

impl GenericData for TransformData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        let slots = [
            self.readable,
            self.writable,
            self.controller,
            self.backpressure_change,
        ];
        for object in slots.into_iter().flatten() {
            tracer.object(object);
        }
    }

    fn heap_size(&self) -> usize {
        48
    }
}

/// The transform and flush algorithms of a controller.
pub(crate) enum Transformer {
    /// Cleared (`TransformStreamDefaultControllerClearAlgorithms`): each
    /// algorithm gives a promise resolved with `undefined`.
    Cleared,
    /// A page's transformer; without `transform` a chunk is enqueued as it
    /// is, without `flush` a flush gives a promise resolved with
    /// `undefined`.
    Page {
        object: Value,
        transform: Option<Gc<Object>>,
        flush: Option<Gc<Object>>,
    },
    /// A `TextDecoderStream`: the object.
    Decoder(Gc<Object>),
    /// A `TextEncoderStream`: the object.
    Encoder(Gc<Object>),
    /// A `CompressionStream` or a `DecompressionStream`: the object.
    Codec(Gc<Object>),
}

impl Transformer {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        match self {
            Transformer::Cleared => {}
            Transformer::Page {
                object,
                transform,
                flush,
            } => {
                tracer.value(*object);
                for function in [transform, flush].into_iter().flatten() {
                    tracer.object(*function);
                }
            }
            Transformer::Decoder(object)
            | Transformer::Encoder(object)
            | Transformer::Codec(object) => tracer.object(*object),
        }
    }
}

/// The internal slots of a `TransformStreamDefaultController` (§6.3.2).
struct ControllerData {
    /// `[[stream]]`.
    stream: Gc<Object>,
    /// `[[transformAlgorithm]]` and `[[flushAlgorithm]]`.
    transformer: Transformer,
}

impl GenericData for ControllerData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.stream);
        self.transformer.trace(tracer);
    }

    fn heap_size(&self) -> usize {
        48
    }
}

/// The slots of the stream `stream`.
fn data(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<&mut TransformData> {
    data_mut::<TransformData>(rt, stream)
}

/// The slots of the controller `controller`.
fn controller_data(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<&mut ControllerData> {
    data_mut::<ControllerData>(rt, controller)
}

/// The readable side of `stream`.
pub(crate) fn readable_of(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<Gc<Object>> {
    data(rt, stream)?.readable.ok_or(VmError::invariant(
        "a transform stream without its readable side",
    ))
}

/// The writable side of `stream`.
pub(crate) fn writable_of(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<Gc<Object>> {
    data(rt, stream)?.writable.ok_or(VmError::invariant(
        "a transform stream without its writable side",
    ))
}

/// The controller of `stream`.
fn controller_of(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<Gc<Object>> {
    data(rt, stream)?.controller.ok_or(VmError::invariant(
        "a transform stream without a controller",
    ))
}

/// The controller of the readable side of `stream`.
fn readable_controller(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<Gc<Object>> {
    let readable = readable_of(rt, stream)?;
    rs::controller_of(rt, readable)
}

/// The slots of a new stream before the initialization.
fn new_data() -> TransformData {
    TransformData {
        readable: None,
        writable: None,
        controller: None,
        backpressure: None,
        backpressure_change: None,
    }
}

/// The strategies of the two sides.
struct Strategies {
    writable_high_water_mark: f64,
    writable_size: Option<Gc<Object>>,
    readable_high_water_mark: f64,
    readable_size: Option<Gc<Object>>,
}

/// `InitializeTransformStream` (§6.4.1), with sides that start later
/// ([`start_sides`]).
fn initialize(rt: &mut Runtime, stream: Gc<Object>, strategies: &Strategies) -> b::Result<()> {
    let realm = realm_of(rt, stream);
    let writable = ws::create(
        rt,
        realm,
        Sink::Transform(stream),
        strategies.writable_high_water_mark,
        strategies.writable_size,
    )?;
    data(rt, stream)?.writable = Some(writable);
    let readable = rs::create_with(
        rt,
        realm,
        Start::Later,
        Source::Transform(stream),
        strategies.readable_high_water_mark,
        strategies.readable_size,
    )?;
    data(rt, stream)?.readable = Some(readable);
    set_backpressure(rt, stream, true)?;
    Ok(())
}

/// Starts both sides with the promise of the transformer's start: the
/// writable side first.
fn start_sides(rt: &mut Runtime, stream: Gc<Object>, start: Gc<Object>) -> VmResult<()> {
    let writable = writable_of(rt, stream)?;
    let writable_controller = ws::controller_of(rt, writable)?;
    wc::start_with(rt, writable_controller, start)?;
    let readable = readable_controller(rt, stream)?;
    rc::start_with(rt, readable, start)
}

/// `SetUpTransformStreamDefaultController` (§6.4.2): the new controller.
fn set_up_controller(
    rt: &mut Runtime,
    stream: Gc<Object>,
    transformer: Transformer,
) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, stream);
    let data = rt.alloc_host_data(ControllerData {
        stream,
        transformer,
    })?;
    let controller = rt.new_host_object(realm, g::TRANSFORM_STREAM_DEFAULT_CONTROLLER, data)?;
    self::data(rt, stream)?.controller = Some(controller);
    Ok(controller)
}

/// "Set up" a new `TransformStream` of `realm` for another standard
/// (Streams §9.3.1) with the transform and flush algorithms of `owner` (a
/// `TextDecoderStream`, a `TextEncoderStream` or a compression stream: `make`
/// is the variant of [`Transformer`]).
pub(crate) fn set_up_for(
    rt: &mut Runtime,
    realm: u32,
    owner: Gc<Object>,
    make: fn(Gc<Object>) -> Transformer,
) -> b::Result<Gc<Object>> {
    let data = rt.alloc_host_data(new_data())?;
    let stream = rt.new_host_object(realm, g::TRANSFORM_STREAM, data)?;
    let strategies = Strategies {
        writable_high_water_mark: 1.0,
        writable_size: None,
        readable_high_water_mark: 0.0,
        readable_size: None,
    };
    initialize(rt, stream, &strategies)?;
    set_up_controller(rt, stream, make(owner))?;
    let start = super::resolved_undefined(rt, realm)?;
    start_sides(rt, stream, start)?;
    Ok(stream)
}

/// `TransformStreamError`.
pub(crate) fn error(rt: &mut Runtime, stream: Gc<Object>, e: Value) -> VmResult<()> {
    let readable = readable_controller(rt, stream)?;
    rc::error(rt, readable, e)?;
    error_writable_and_unblock_write(rt, stream, e)
}

/// `TransformStreamErrorWritableAndUnblockWrite`.
fn error_writable_and_unblock_write(
    rt: &mut Runtime,
    stream: Gc<Object>,
    e: Value,
) -> VmResult<()> {
    let controller = controller_of(rt, stream)?;
    controller_data(rt, controller)?.transformer = Transformer::Cleared;
    let writable = writable_of(rt, stream)?;
    let writable_controller = ws::controller_of(rt, writable)?;
    wc::error_if_needed(rt, writable_controller, e)?;
    unblock_write(rt, stream)
}

/// `TransformStreamSetBackpressure`.
fn set_backpressure(rt: &mut Runtime, stream: Gc<Object>, backpressure: bool) -> VmResult<()> {
    let realm = realm_of(rt, stream);
    if let Some(promise) = data(rt, stream)?.backpressure_change {
        rt.resolve_pending_promise(promise, Value::Undefined)?;
    }
    let promise = rt.new_pending_promise(realm)?;
    let state = data(rt, stream)?;
    state.backpressure_change = Some(promise);
    state.backpressure = Some(backpressure);
    Ok(())
}

/// `TransformStreamUnblockWrite`.
fn unblock_write(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<()> {
    if data(rt, stream)?.backpressure == Some(true) {
        set_backpressure(rt, stream, false)?;
    }
    Ok(())
}

/// `TransformStreamDefaultControllerEnqueue`: the exception of a bad chunk
/// size errors both sides and is thrown.
pub(crate) fn enqueue(rt: &mut Runtime, controller: Gc<Object>, chunk: Value) -> b::Result<()> {
    let stream = controller_data(rt, controller)?.stream;
    let readable = readable_controller(rt, stream)?;
    rc::check_can_close_or_enqueue(rt, readable, "enqueue")?;
    if let Err(exception) = rc::enqueue_for(rt, readable, chunk, "TransformStreamDefaultController")
    {
        let value = super::exception_value(rt, exception)?;
        error_writable_and_unblock_write(rt, stream, value)?;
        let readable = readable_of(rt, stream)?;
        let stored = rs::data(rt, readable)?.stored_error;
        return Err(Exception::Js(VmError::Throw(stored)));
    }
    let backpressure = !rc::should_call_pull(rt, readable)?;
    if Some(backpressure) != data(rt, stream)?.backpressure && backpressure {
        set_backpressure(rt, stream, true)?;
    }
    Ok(())
}

/// The promise that settles when the back pressure of `stream` changes, if
/// there is back pressure now (the transform algorithm of a standard that
/// makes many chunks for one input waits for it between chunks).
pub(crate) fn backpressure_wait(
    rt: &mut Runtime,
    stream: Gc<Object>,
) -> VmResult<Option<Gc<Object>>> {
    let state = data(rt, stream)?;
    Ok(match (state.backpressure, state.backpressure_change) {
        (Some(true), Some(change)) => Some(change),
        _ => None,
    })
}

/// "Enqueue" `chunk` into the transform stream `stream` (Streams §9.3.1).
pub(crate) fn enqueue_into(rt: &mut Runtime, stream: Gc<Object>, chunk: Value) -> b::Result<()> {
    let controller = controller_of(rt, stream)?;
    enqueue(rt, controller, chunk)
}

/// `TransformStreamDefaultControllerTerminate`.
fn terminate(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<()> {
    let stream = controller_data(rt, controller)?.stream;
    let readable = readable_controller(rt, stream)?;
    rc::close(rt, readable)?;
    let error = super::type_error(rt, TERMINATED)?;
    error_writable_and_unblock_write(rt, stream, error)
}

/// The transform algorithm of `controller` for `chunk`: a promise.
fn transform_algorithm(
    rt: &mut Runtime,
    controller: Gc<Object>,
    chunk: Value,
) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, controller);
    let (object, function) = match &controller_data(rt, controller)?.transformer {
        Transformer::Cleared => return super::resolved_undefined(rt, realm),
        Transformer::Page {
            object, transform, ..
        } => (*object, *transform),
        Transformer::Decoder(owner) => {
            let owner = *owner;
            return super::text_streams::decode_and_enqueue(rt, owner, chunk);
        }
        Transformer::Encoder(owner) => {
            let owner = *owner;
            return super::text_streams::encode_and_enqueue(rt, owner, chunk);
        }
        Transformer::Codec(owner) => {
            let owner = *owner;
            return super::compression::transform(rt, owner, chunk);
        }
    };
    match function {
        Some(function) => TransformerTransformCallback(function)
            .invoke::<WebState>(rt, realm, object, chunk, controller)
            .map_err(Exception::into_vm_error),
        // The identity: enqueue the chunk; its exception rejects.
        None => match enqueue(rt, controller, chunk) {
            Ok(()) => super::resolved_undefined(rt, realm),
            Err(exception) => {
                let value = super::exception_value(rt, exception)?;
                super::rejected(rt, realm, value)
            }
        },
    }
}

/// The flush algorithm of `controller`: a promise.
fn flush_algorithm(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, controller);
    let (object, function) = match &controller_data(rt, controller)?.transformer {
        Transformer::Cleared => return super::resolved_undefined(rt, realm),
        Transformer::Page { object, flush, .. } => (*object, *flush),
        Transformer::Decoder(owner) => {
            let owner = *owner;
            return super::text_streams::flush_decoder(rt, owner);
        }
        Transformer::Encoder(owner) => {
            let owner = *owner;
            return super::text_streams::flush_encoder(rt, owner);
        }
        Transformer::Codec(owner) => {
            let owner = *owner;
            return super::compression::flush(rt, owner);
        }
    };
    match function {
        Some(function) => TransformerFlushCallback(function)
            .invoke::<WebState>(rt, realm, object, controller)
            .map_err(Exception::into_vm_error),
        None => super::resolved_undefined(rt, realm),
    }
}

/// `TransformStreamDefaultControllerPerformTransform`: a promise that
/// settles as the transform's, and a rejection errors the stream.
fn perform_transform(
    rt: &mut Runtime,
    controller: Gc<Object>,
    chunk: Value,
) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, controller);
    let transform = transform_algorithm(rt, controller, chunk)?;
    let promise = rt.new_pending_promise(realm)?;
    let wait = super::new_internal(
        rt,
        realm,
        Pair {
            target: promise,
            source: controller,
        },
    )?;
    rt.upon_settlement(transform, transform_settled, wait.into())?;
    Ok(promise)
}

/// The promise of a transform settled.
fn transform_settled(
    rt: &mut Runtime,
    data: Value,
    kind: ReactionKind,
    value: Value,
) -> VmResult<Value> {
    let Value::Object(wait) = data else {
        return Ok(Value::Undefined);
    };
    let Pair {
        target: promise,
        source: controller,
    } = *data_mut::<Pair>(rt, wait)?;
    match kind {
        ReactionKind::Fulfill => rt.resolve_pending_promise(promise, value)?,
        ReactionKind::Reject => {
            let stream = controller_data(rt, controller)?.stream;
            error(rt, stream, value)?;
            rt.reject_pending_promise(promise, value)?;
        }
    }
    Ok(Value::Undefined)
}

/// A write that waits for the change of the back pressure: the stream, the
/// chunk and the promise of the write.
struct WriteWait {
    stream: Gc<Object>,
    chunk: Value,
    promise: Gc<Object>,
}

impl GenericData for WriteWait {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.stream);
        tracer.value(self.chunk);
        tracer.object(self.promise);
    }

    fn heap_size(&self) -> usize {
        32
    }
}

/// `TransformStreamDefaultSinkWriteAlgorithm`: a promise.
pub(crate) fn sink_write(
    rt: &mut Runtime,
    stream: Gc<Object>,
    chunk: Value,
) -> VmResult<Gc<Object>> {
    let controller = controller_of(rt, stream)?;
    let state = data(rt, stream)?;
    let (backpressure, change) = (state.backpressure, state.backpressure_change);
    let (Some(true), Some(change)) = (backpressure, change) else {
        return perform_transform(rt, controller, chunk);
    };
    let realm = realm_of(rt, stream);
    let promise = rt.new_pending_promise(realm)?;
    let wait = super::new_internal(
        rt,
        realm,
        WriteWait {
            stream,
            chunk,
            promise,
        },
    )?;
    rt.upon_settlement(change, write_after_backpressure, wait.into())?;
    Ok(promise)
}

/// The back pressure changed: the write goes on unless the writable side
/// is erroring.
fn write_after_backpressure(
    rt: &mut Runtime,
    data: Value,
    kind: ReactionKind,
    value: Value,
) -> VmResult<Value> {
    let Value::Object(wait) = data else {
        return Ok(Value::Undefined);
    };
    let WriteWait {
        stream,
        chunk,
        promise,
    } = *data_mut::<WriteWait>(rt, wait)?;
    if kind == ReactionKind::Reject {
        rt.reject_pending_promise(promise, value)?;
        return Ok(Value::Undefined);
    }
    let writable = writable_of(rt, stream)?;
    let state = ws::data(rt, writable)?;
    if state.state == WritableState::Erroring {
        let error = state.stored_error;
        rt.reject_pending_promise(promise, error)?;
        return Ok(Value::Undefined);
    }
    let controller = controller_of(rt, stream)?;
    let result = perform_transform(rt, controller, chunk)?;
    super::follow(rt, promise, result)?;
    Ok(Value::Undefined)
}

/// `TransformStreamDefaultSinkAbortAlgorithm` as in Chromium 148 (the
/// standard before transformers had `cancel`): the transform errors.
pub(crate) fn sink_abort(
    rt: &mut Runtime,
    stream: Gc<Object>,
    reason: Value,
) -> VmResult<Gc<Object>> {
    error(rt, stream, reason)?;
    let realm = realm_of(rt, stream);
    super::resolved_undefined(rt, realm)
}

/// `TransformStreamDefaultSinkCloseAlgorithm` as in Chromium 148: flush,
/// then close the readable side, or error the transform with the flush's
/// rejection.
pub(crate) fn sink_close(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<Gc<Object>> {
    let realm = realm_of(rt, stream);
    let controller = controller_of(rt, stream)?;
    let flush = flush_algorithm(rt, controller)?;
    controller_data(rt, controller)?.transformer = Transformer::Cleared;
    let promise = rt.new_pending_promise(realm)?;
    let wait = super::new_internal(
        rt,
        realm,
        Pair {
            target: promise,
            source: stream,
        },
    )?;
    rt.upon_settlement(flush, flush_settled, wait.into())?;
    Ok(promise)
}

/// The promise of the flush settled.
fn flush_settled(
    rt: &mut Runtime,
    data: Value,
    kind: ReactionKind,
    value: Value,
) -> VmResult<Value> {
    let Value::Object(wait) = data else {
        return Ok(Value::Undefined);
    };
    let Pair {
        target: promise,
        source: stream,
    } = *data_mut::<Pair>(rt, wait)?;
    let readable = readable_of(rt, stream)?;
    if kind == ReactionKind::Reject {
        error(rt, stream, value)?;
    } else if rs::data(rt, readable)?.state != StreamState::Errored {
        let controller = rs::controller_of(rt, readable)?;
        rc::close(rt, controller)?;
        rt.resolve_pending_promise(promise, Value::Undefined)?;
        return Ok(Value::Undefined);
    }
    let stored = rs::data(rt, readable)?.stored_error;
    rt.reject_pending_promise(promise, stored)?;
    Ok(Value::Undefined)
}

/// The cancel algorithm of the readable side, as in Chromium 148 (the
/// standard before transformers had `cancel`): the writable side errors at
/// once.
pub(crate) fn source_cancel(
    rt: &mut Runtime,
    stream: Gc<Object>,
    reason: Value,
) -> VmResult<Gc<Object>> {
    error_writable_and_unblock_write(rt, stream, reason)?;
    let realm = realm_of(rt, stream);
    super::resolved_undefined(rt, realm)
}

/// `TransformStreamDefaultSourcePullAlgorithm`.
pub(crate) fn source_pull(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<Gc<Object>> {
    set_backpressure(rt, stream, false)?;
    data(rt, stream)?
        .backpressure_change
        .ok_or(VmError::invariant("a transform stream without its promise"))
}

/// The page's transformer after the conversion.
struct PageTransformer {
    object: Value,
    flush: Option<Gc<Object>>,
    start: Option<Gc<Object>>,
    transform: Option<Gc<Object>>,
}

/// Converts `value` (`null` when it is missing) to a `Transformer` (Web
/// IDL §3.2.17), in the standard's order (`flush`, `readableType`,
/// `start`, `transform`, `writableType`; Chromium reads `writableType` and
/// `readableType` first), then refuses the types (Chromium's messages).
/// `cancel` is not read (Chromium 148).
fn convert(rt: &mut Runtime, value: Value) -> b::Result<PageTransformer> {
    let dict = b::convert::dictionary_object(value, "Transformer")?;
    let flush = callback(rt, dict, "transformer", "flush")?;
    let readable_type = b::convert::member(rt, dict, "readableType")?;
    let start = callback(rt, dict, "transformer", "start")?;
    let transform = callback(rt, dict, "transformer", "transform")?;
    let writable_type = b::convert::member(rt, dict, "writableType")?;
    if !readable_type.is_undefined() {
        return Err(Exception::range_error("Invalid readableType was specified"));
    }
    if !writable_type.is_undefined() {
        return Err(Exception::range_error("Invalid writableType was specified"));
    }
    Ok(PageTransformer {
        object: value,
        flush,
        start,
        transform,
    })
}

impl g::transform_stream::TransformStreamImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        transformer: Value,
        writable_strategy: QueuingStrategy,
        readable_strategy: QueuingStrategy,
    ) -> b::Result<Gc<Object>> {
        // `optional object`: a missing argument is `null` (§6.2.4 step 1).
        let transformer = match transformer {
            Value::Undefined => Value::Null,
            Value::Object(_) => transformer,
            Value::Null => {
                return Err(Exception::type_error(
                    "Cannot convert undefined or null to object",
                ));
            }
            _ => return Err(Exception::NotOfType("object".into()).argument(0)),
        };
        // The strategies are converted at the IDL layer, before the
        // transformer.
        let writable_size = strategies::size_algorithm(cx.rt, &writable_strategy)?;
        let readable_size = strategies::size_algorithm(cx.rt, &readable_strategy)?;
        for size in [writable_size, readable_size].into_iter().flatten() {
            b::keep(cx.rt, size.into());
        }
        let page = convert(cx.rt, transformer)?;
        let strategies = Strategies {
            readable_high_water_mark: strategies::extract_high_water_mark(&readable_strategy, 0.0)?,
            readable_size,
            writable_high_water_mark: strategies::extract_high_water_mark(&writable_strategy, 1.0)?,
            writable_size,
        };
        let realm = cx.realm();
        let data = cx.rt.alloc_host_data(new_data())?;
        let stream = cx.new_instance::<WebState>(data)?;
        initialize(cx.rt, stream, &strategies)?;
        let controller = set_up_controller(
            cx.rt,
            stream,
            Transformer::Page {
                object: page.object,
                transform: page.transform,
                flush: page.flush,
            },
        )?;
        let result = match page.start {
            Some(function) => TransformerStartCallback(function).invoke::<WebState>(
                cx.rt,
                realm,
                page.object,
                controller,
            )?,
            None => Value::Undefined,
        };
        // "A promise resolved with" the result (`PromiseResolve`).
        let Value::Object(start) = cx.rt.resolved_promise(realm, result)? else {
            return Err(VmError::invariant("PromiseResolve gave no promise").into());
        };
        start_sides(cx.rt, stream, start)?;
        Ok(stream)
    }

    fn readable(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        Ok(readable_of(cx.rt, this.object)?)
    }

    fn writable(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        Ok(writable_of(cx.rt, this.object)?)
    }
}

impl g::transform_stream_default_controller::TransformStreamDefaultControllerImpl for WebState {
    fn desired_size(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<f64>> {
        let stream = controller_data(cx.rt, this.object)?.stream;
        let readable = readable_controller(cx.rt, stream)?;
        Ok(rc::desired_size(cx.rt, readable)?)
    }

    fn enqueue(cx: &mut Cx<'_>, this: Platform, chunk: Value) -> b::Result<()> {
        enqueue(cx.rt, this.object, chunk)
    }

    fn error(cx: &mut Cx<'_>, this: Platform, reason: Value) -> b::Result<()> {
        let stream = controller_data(cx.rt, this.object)?.stream;
        Ok(error(cx.rt, stream, reason)?)
    }

    fn terminate(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        Ok(terminate(cx.rt, this.object)?)
    }
}
