//! The underlying source of a readable stream (Streams §4.2.3,
//! <https://streams.spec.whatwg.org/#underlying-source-api>): the
//! conversion of the page's object to the dictionary `UnderlyingSource`
//! and the pull and cancel algorithms of a controller ([`Source`]).
//!
//! The dictionary is converted here, not by the generated glue, for
//! Chromium's messages of the callbacks ("underlyingSource.start must be a
//! function or undefined"); the members are read in the standard's order
//! (lexicographic: `autoAllocateChunkSize`, `cancel`, `pull`, `start`,
//! `type`). `type: "bytes"` is refused (no byte streams, ADR 0058 section
//! 1).

use swb_js::{Gc, Object, Runtime, Tracer, Value, VmResult};

use crate::bindings::{self as b, Exception};
use crate::generated::types::{UnderlyingSourceCancelCallback, UnderlyingSourcePullCallback};
use crate::state::WebState;

/// The page's underlying source after the conversion.
#[derive(Clone, Copy)]
pub(crate) struct UnderlyingSource {
    /// The object: the callback this value of the algorithms.
    pub(crate) object: Value,
    pub(crate) start: Option<Gc<Object>>,
    pub(crate) pull: Option<Gc<Object>>,
    pub(crate) cancel: Option<Gc<Object>>,
}

/// The pull and cancel algorithms of a default controller.
pub(crate) enum Source {
    /// Cleared (`ReadableStreamDefaultControllerClearAlgorithms`): a pull or
    /// a cancel gives a promise resolved with `undefined`.
    Cleared,
    /// A page's underlying source (`SetUpReadableStreamDefaultController
    /// FromUnderlyingSource`); a missing function gives a promise resolved
    /// with `undefined`.
    Page {
        object: Value,
        pull: Option<Gc<Object>>,
        cancel: Option<Gc<Object>>,
    },
    /// A branch of a tee (`ReadableStreamDefaultTee`): the tee's object and
    /// whether it is the second branch.
    Tee { tee: Gc<Object>, second: bool },
    /// The readable side of a transform stream (Streams §6.4.4): the
    /// `TransformStream`.
    Transform(Gc<Object>),
    /// A body that is complete: the bytes of a `Request`, a `Response` or a
    /// `Blob` (`body_source.rs`, ADR 0058 section 4).
    Bytes(super::body_source::Bytes),
    /// The body of a `fetch()` response that arrives in parts
    /// (`body_source.rs`, ADR 0058 section 5).
    Network(super::body_source::NetSource),
}

impl Source {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        match self {
            Source::Cleared | Source::Bytes(_) => {}
            Source::Network(source) => source.trace(tracer),
            Source::Page {
                object,
                pull,
                cancel,
            } => {
                tracer.value(*object);
                for function in [pull, cancel].into_iter().flatten() {
                    tracer.object(*function);
                }
            }
            Source::Tee { tee, .. } | Source::Transform(tee) => tracer.object(*tee),
        }
    }

    /// The bytes that the source keeps alive.
    pub(crate) fn heap_size(&self) -> usize {
        match self {
            Source::Bytes(bytes) => bytes.heap_size(),
            // The parts count in the document's budget.
            Source::Network(_) => crate::fetch::network::BODY_COST,
            _ => 0,
        }
    }
}

/// A callback member of the dictionary `owner` (`underlyingSource`,
/// `underlyingSink`, `transformer`): `undefined`, or a function (Chromium's
/// message otherwise).
pub(crate) fn callback(
    rt: &mut Runtime,
    dict: Option<Gc<Object>>,
    owner: &str,
    name: &str,
) -> b::Result<Option<Gc<Object>>> {
    let value = b::convert::member(rt, dict, name)?;
    // The value of a page's getter lives only here until the controller
    // holds it.
    b::keep(rt, value);
    match value {
        Value::Undefined => Ok(None),
        Value::Object(object) if rt.callable(value)? => Ok(Some(object)),
        _ => Err(Exception::type_error(format!(
            "{owner}.{name} must be a function or undefined"
        ))),
    }
}

/// Converts `value` (the constructor's argument, `null` when it is
/// missing) to an `UnderlyingSource` (Web IDL §3.2.17).
pub(crate) fn convert(rt: &mut Runtime, value: Value) -> b::Result<UnderlyingSource> {
    let dict = b::convert::dictionary_object(value, "UnderlyingSource")?;
    let size = b::convert::member(rt, dict, "autoAllocateChunkSize")?;
    if !size.is_undefined() {
        // Converted for its exceptions; only byte streams use it.
        b::convert::unsigned_long_long(rt, size, b::convert::IntMode::EnforceRange)
            .map_err(|e| e.member("autoAllocateChunkSize", "UnderlyingSource"))?;
    }
    let cancel = callback(rt, dict, "underlyingSource", "cancel")?;
    let pull = callback(rt, dict, "underlyingSource", "pull")?;
    let start = callback(rt, dict, "underlyingSource", "start")?;
    let kind = b::convert::member(rt, dict, "type")?;
    if !kind.is_undefined() {
        let text =
            b::convert::dom_string(rt, kind).map_err(|e| e.member("type", "UnderlyingSource"))?;
        if text == "bytes" {
            return Err(Exception::type_error(
                "Byte streams (type 'bytes') are not supported",
            ));
        }
        return Err(Exception::type_error(format!(
            "The provided value '{text}' is not a valid enum value of type ReadableStreamType."
        ))
        .member("type", "UnderlyingSource"));
    }
    Ok(UnderlyingSource {
        object: value,
        start,
        pull,
        cancel,
    })
}

/// The pull algorithm of the controller `controller`: a promise.
pub(crate) fn pull(rt: &mut Runtime, controller: Gc<Object>) -> VmResult<Gc<Object>> {
    let realm = super::realm_of(rt, controller);
    let (object, function, tee) = match &super::default_controller::data(rt, controller)?.source {
        Source::Page {
            object,
            pull: Some(function),
            ..
        } => (*object, Some(*function), None),
        Source::Tee { tee, .. } => (Value::Undefined, None, Some(*tee)),
        Source::Transform(stream) => {
            let stream = *stream;
            return super::transform_stream::source_pull(rt, stream);
        }
        Source::Bytes(_) => return super::body_source::pull(rt, controller),
        Source::Network(_) => return super::body_source::network_pull(rt, controller),
        _ => (Value::Undefined, None, None),
    };
    if let Some(tee) = tee {
        return super::tee::pull(rt, tee);
    }
    let Some(function) = function else {
        return super::resolved_undefined(rt, realm);
    };
    UnderlyingSourcePullCallback(function)
        .invoke::<WebState>(rt, realm, object, controller)
        .map_err(Exception::into_vm_error)
}

/// The cancel algorithm of the controller `controller` with `reason`: a
/// promise.
pub(crate) fn cancel(
    rt: &mut Runtime,
    controller: Gc<Object>,
    reason: Value,
) -> VmResult<Gc<Object>> {
    let realm = super::realm_of(rt, controller);
    let (object, function, tee) = match &super::default_controller::data(rt, controller)?.source {
        Source::Page {
            object,
            cancel: Some(function),
            ..
        } => (*object, Some(*function), None),
        Source::Tee { tee, second } => (Value::Undefined, None, Some((*tee, *second))),
        Source::Transform(stream) => {
            let stream = *stream;
            return super::transform_stream::source_cancel(rt, stream, reason);
        }
        _ => (Value::Undefined, None, None),
    };
    if let Some((tee, second)) = tee {
        return super::tee::cancel(rt, tee, second, reason);
    }
    let Some(function) = function else {
        return super::resolved_undefined(rt, realm);
    };
    UnderlyingSourceCancelCallback(function)
        .invoke::<WebState>(rt, realm, object, Some(reason))
        .map_err(Exception::into_vm_error)
}
