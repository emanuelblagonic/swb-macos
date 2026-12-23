//! `WebAssembly.compileStreaming()` and `instantiateStreaming()`
//! (<https://webassembly.github.io/spec/web-api/#streaming-modules>). The
//! module compiles when its whole body is here: validation takes less than a
//! tenth of a second for the largest modules.

use swb_js::{Gc, GenericData, NativeCall, NativeReturn, Object, ReactionKind, Runtime, Tracer};
use swb_js::{Value, VmError, VmResult};

use super::instance::check_imports;
use super::module::{Job, promise_of, queue};
use super::{ErrorClass, error};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::fetch::body::{self, Read};
use crate::fetch::response::{self, ResponseData};
use crate::generated as g;
use crate::streams::{data_mut, new_internal};

/// The start of Chromium's messages; it names `compile` for both functions.
const PREFIX: &str = "Failed to execute 'compile' on 'WebAssembly': ";

/// A call that waits for its response or the body.
struct Pending {
    promise: Gc<Object>,
    realm: u32,
    imports: Option<Value>,
    /// Whether the `Response` is known: the wait is for its body.
    body: bool,
}

impl GenericData for Pending {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.promise);
        if let Some(imports) = self.imports {
            tracer.value(imports);
        }
    }

    fn heap_size(&self) -> usize {
        0
    }
}

/// `WebAssembly.compileStreaming(source)`.
pub(super) fn compile(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let realm = call.realm();
    promise_of(rt, realm, |rt, promise| {
        start(rt, realm, promise, rt.arg(call, 0), None)
    })
}

/// `WebAssembly.instantiateStreaming(source, imports)`.
pub(super) fn instantiate(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let (realm, imports) = (call.realm(), rt.arg(call, 1));
    promise_of(rt, realm, |rt, promise| {
        check_imports("WebAssembly.instantiateStreaming()", imports)?;
        start(rt, realm, promise, rt.arg(call, 0), Some(imports))
    })
}

fn start(
    rt: &mut Runtime,
    realm: u32,
    promise: Gc<Object>,
    source: Value,
    imports: Option<Value>,
) -> VmResult<()> {
    let pending = new_internal(
        rt,
        realm,
        Pending {
            promise,
            realm,
            imports,
            body: false,
        },
    )?;
    b::keep(rt, pending.into());
    wait(rt, realm, source, pending)
}

/// Goes on with [`settled`] when `source` settles.
fn wait(rt: &mut Runtime, realm: u32, source: Value, pending: Gc<Object>) -> VmResult<()> {
    let source = rt.resolved_promise(realm, source)?;
    b::keep(rt, source);
    match source {
        Value::Object(source) => rt.upon_settlement(source, settled, pending.into()),
        _ => Err(VmError::invariant("a promise that is no object")),
    }
}

/// The response or its body is here.
fn settled(rt: &mut Runtime, data: Value, kind: ReactionKind, value: Value) -> VmResult<Value> {
    let Value::Object(pending) = data else {
        return Ok(Value::Undefined);
    };
    let promise = data_mut::<Pending>(rt, pending)?.promise;
    let next = match kind {
        ReactionKind::Reject => Err(VmError::Throw(value)),
        ReactionKind::Fulfill => step(rt, pending, value),
    };
    if let Err(failure) = next {
        let reason = rt.value_of_error(failure)?;
        rt.reject_pending_promise(promise, reason)?;
    }
    Ok(Value::Undefined)
}

fn step(rt: &mut Runtime, pending: Gc<Object>, value: Value) -> VmResult<()> {
    let state = data_mut::<Pending>(rt, pending)?;
    let (promise, realm, imports) = (state.promise, state.realm, state.imports);
    if !std::mem::replace(&mut state.body, true) {
        let body = read_response(rt, realm, value)?;
        return wait(rt, realm, body.into(), pending);
    }
    let Value::Object(buffer) = value else {
        return Err(VmError::invariant("a body without its bytes"));
    };
    let bytes = crate::file_api::buffer_bytes(rt, buffer)
        .map_err(Exception::into_vm_error)?
        .unwrap_or_default();
    let name = match imports {
        Some(_) => "WebAssembly.instantiateStreaming()",
        None => "WebAssembly.compileStreaming()",
    };
    queue(
        rt,
        Job {
            promise,
            realm,
            name,
            imports,
            bytes,
            response: true,
        },
    )
}

/// The checks of a response ("compile a potential WebAssembly response") and
/// the promise of its bytes.
fn read_response(rt: &mut Runtime, realm: u32, value: Value) -> VmResult<Gc<Object>> {
    let refuse = |text: &str| VmError::type_error(format!("{PREFIX}{text}"));
    let (Value::Object(object), true, Some((_, data))) = (
        value,
        rt.implements(value, g::RESPONSE),
        rt.host_object(value),
    ) else {
        return Err(refuse(
            "An argument must be provided, which must be a Response or Promise<Response> object",
        ));
    };
    let (ok, kind, empty) = response::status_and_type(rt, Platform { object, data })
        .map_err(Exception::into_vm_error)?;
    if !ok {
        return Err(refuse("HTTP status code is not ok"));
    }
    if !kind.is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/wasm")) {
        return Err(refuse(
            "Incorrect response MIME type. Expected 'application/wasm'.",
        ));
    }
    if empty {
        let text = format!("{PREFIX}Empty WebAssembly module");
        return Err(error(rt, realm, ErrorClass::Compile, &text));
    }
    let mut cx = Cx::without_call(rt, realm, g::RESPONSE);
    body::read::<ResponseData>(&mut cx, Platform { object, data }, Read::ArrayBuffer)
        // A body that was read or is locked.
        .map_err(|problem| match problem.into_vm_error() {
            VmError::Terminated(end) => VmError::Terminated(end),
            _ => refuse("Cannot compile WebAssembly.Module from an already read Response"),
        })
}
