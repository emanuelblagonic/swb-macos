//! The underlying sink of a writable stream (Streams §5.2.3,
//! <https://streams.spec.whatwg.org/#underlying-sink-api>): the conversion
//! of the page's object to the dictionary `UnderlyingSink` and the write,
//! close and abort algorithms of a controller ([`Sink`]).
//!
//! The dictionary is converted here, not by the generated glue, for
//! Chromium's messages ("underlyingSink.write must be a function or
//! undefined"); the members are read in the standard's order
//! (lexicographic: `abort`, `close`, `start`, `type`, `write`; Chromium
//! reads `type` first, a listed departure). A `type` is a `RangeError`.

use swb_js::{Gc, Object, Runtime, Tracer, Value, VmResult};

use super::source::callback;
use crate::bindings::{self as b, Exception};
use crate::generated::types::{
    UnderlyingSinkAbortCallback, UnderlyingSinkCloseCallback, UnderlyingSinkWriteCallback,
};
use crate::state::WebState;

/// The page's underlying sink after the conversion.
#[derive(Clone, Copy)]
pub(crate) struct UnderlyingSink {
    /// The object: the callback this value of the algorithms.
    pub(crate) object: Value,
    pub(crate) start: Option<Gc<Object>>,
    pub(crate) write: Option<Gc<Object>>,
    pub(crate) close: Option<Gc<Object>>,
    pub(crate) abort: Option<Gc<Object>>,
}

/// The write, close and abort algorithms of a writable controller.
pub(crate) enum Sink {
    /// Cleared (`WritableStreamDefaultControllerClearAlgorithms`): each
    /// algorithm gives a promise resolved with `undefined`.
    Cleared,
    /// A page's underlying sink; a missing function gives a promise
    /// resolved with `undefined`.
    Page {
        object: Value,
        write: Option<Gc<Object>>,
        close: Option<Gc<Object>>,
        abort: Option<Gc<Object>>,
    },
    /// The writable side of a transform stream (Streams §6.4.3): the
    /// `TransformStream`.
    Transform(Gc<Object>),
}

impl Sink {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        match self {
            Sink::Cleared => {}
            Sink::Page {
                object,
                write,
                close,
                abort,
            } => {
                tracer.value(*object);
                for function in [write, close, abort].into_iter().flatten() {
                    tracer.object(*function);
                }
            }
            Sink::Transform(stream) => tracer.object(*stream),
        }
    }
}

/// Converts `value` (the constructor's argument, `null` when it is
/// missing) to an `UnderlyingSink` (Web IDL §3.2.17), then refuses a
/// `type` (§5.2.4 step 3, Chromium's message).
pub(crate) fn convert(rt: &mut Runtime, value: Value) -> b::Result<UnderlyingSink> {
    let dict = b::convert::dictionary_object(value, "UnderlyingSink")?;
    let abort = callback(rt, dict, "underlyingSink", "abort")?;
    let close = callback(rt, dict, "underlyingSink", "close")?;
    let start = callback(rt, dict, "underlyingSink", "start")?;
    let kind = b::convert::member(rt, dict, "type")?;
    let write = callback(rt, dict, "underlyingSink", "write")?;
    if !kind.is_undefined() {
        return Err(Exception::range_error("Invalid type is specified"));
    }
    Ok(UnderlyingSink {
        object: value,
        start,
        write,
        close,
        abort,
    })
}

/// What an algorithm of a sink calls.
enum Target {
    /// The page's object and its function (`None`: a promise resolved with
    /// `undefined`).
    Page(Value, Option<Gc<Object>>),
    /// The transform stream of the writable side.
    Transform(Gc<Object>),
}

/// The target of an algorithm of the controller's sink: the function that
/// `pick` chooses of a page's sink.
fn target(
    rt: &mut Runtime,
    controller: Gc<Object>,
    pick: fn(&Sink) -> Option<Gc<Object>>,
) -> VmResult<Target> {
    let sink = &super::writable_controller::data(rt, controller)?.sink;
    Ok(match sink {
        Sink::Page { object, .. } => Target::Page(*object, pick(sink)),
        Sink::Transform(stream) => Target::Transform(*stream),
        Sink::Cleared => Target::Page(Value::Undefined, None),
    })
}

/// The write algorithm of the controller `controller`: a promise.
pub(crate) fn write(
    rt: &mut Runtime,
    controller: Gc<Object>,
    chunk: Value,
) -> VmResult<Gc<Object>> {
    let realm = super::realm_of(rt, controller);
    let pick = |sink: &Sink| match sink {
        Sink::Page { write, .. } => *write,
        _ => None,
    };
    let (object, function) = match target(rt, controller, pick)? {
        Target::Transform(stream) => return super::transform_stream::sink_write(rt, stream, chunk),
        Target::Page(_, None) => return super::resolved_undefined(rt, realm),
        Target::Page(object, Some(function)) => (object, function),
    };
    UnderlyingSinkWriteCallback(function)
        .invoke::<WebState>(rt, realm, object, chunk, controller)
        .map_err(Exception::into_vm_error)
}

/// The close algorithm of the controller `controller`: a promise.
pub(crate) fn close(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<Gc<Object>> {
    let realm = super::realm_of(rt, controller);
    let pick = |sink: &Sink| match sink {
        Sink::Page { close, .. } => *close,
        _ => None,
    };
    let (object, function) = match target(rt, controller, pick)? {
        Target::Transform(stream) => return super::transform_stream::sink_close(rt, stream),
        Target::Page(_, None) => return super::resolved_undefined(rt, realm),
        Target::Page(object, Some(function)) => (object, function),
    };
    UnderlyingSinkCloseCallback(function)
        .invoke::<WebState>(rt, realm, object)
        .map_err(Exception::into_vm_error)
}

/// The abort algorithm of the controller `controller` with `reason`: a
/// promise.
pub(crate) fn abort(
    rt: &mut Runtime,
    controller: Gc<Object>,
    reason: Value,
) -> VmResult<Gc<Object>> {
    let realm = super::realm_of(rt, controller);
    let pick = |sink: &Sink| match sink {
        Sink::Page { abort, .. } => *abort,
        _ => None,
    };
    let (object, function) = match target(rt, controller, pick)? {
        Target::Transform(stream) => {
            return super::transform_stream::sink_abort(rt, stream, reason);
        }
        Target::Page(_, None) => return super::resolved_undefined(rt, realm),
        Target::Page(object, Some(function)) => (object, function),
    };
    UnderlyingSinkAbortCallback(function)
        .invoke::<WebState>(rt, realm, object, Some(reason))
        .map_err(Exception::into_vm_error)
}
