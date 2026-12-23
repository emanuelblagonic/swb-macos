//! `WebAssembly.Module` (JS API §5.1,
//! <https://webassembly.github.io/spec/js-api/#modules>) and the functions of
//! the namespace that compile: `validate()`, `compile()` and `instantiate()`.
//!
//! The asynchronous functions copy the bytes at the call and compile in a
//! task of the event loop. The task validates; the bodies of a large module
//! are validated on several threads, and code is generated for a function at
//! its first call, so the task of a module of 20 MB takes tens of
//! milliseconds.

use std::collections::BTreeMap;
use std::sync::Arc;

use swb_js::VmResult;
use swb_js::{Gc, GenericData, HostData, NativeCall, NativeReturn, Object, Runtime, Tracer, Value};
use swb_wasm::Module;

use super::instance::{check_imports, instantiate};
use super::{ErrorClass, Kind, argument_error, classes, constructor_object, error};
use crate::bindings::{self as b, Exception};
use crate::event_loop::{Task, queue_task};
use crate::state::state_mut;

/// The data of a `WebAssembly.Module`.
struct ModuleData(Arc<Module>);

impl GenericData for ModuleData {
    fn trace(&self, _: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        self.0.bytes().len()
    }
}

/// The module of a value, if it is a `WebAssembly.Module`.
pub(crate) fn module_of(rt: &Runtime, value: Value) -> Option<Arc<Module>> {
    let class = classes(rt).ok()?.of(Kind::Module);
    let (found, HostData::Generic(handle)) = rt.host_object(value)? else {
        return None;
    };
    if found != class {
        return None;
    }
    let data = rt.heap().generic::<ModuleData>(handle).ok()?;
    Some(Arc::clone(&data.0))
}

/// A new `WebAssembly.Module` in `realm`.
pub(crate) fn new_module(
    rt: &mut Runtime,
    realm: u32,
    module: Arc<Module>,
    proto: Option<Gc<Object>>,
) -> VmResult<Gc<Object>> {
    let class = classes(rt)?.of(Kind::Module);
    let data = rt.alloc_host_data(ModuleData(module))?;
    let object = match proto {
        Some(proto) => rt.new_host_object_with_proto(realm, Some(proto), class, data)?,
        None => rt.new_host_object(realm, class, data)?,
    };
    b::keep(rt, object.into());
    Ok(object)
}

/// A copy of the bytes of a buffer source, `None` for another value.
fn bytes_of(rt: &mut Runtime, value: Value) -> VmResult<Option<Vec<u8>>> {
    let Value::Object(object) = value else {
        return Ok(None);
    };
    crate::file_api::buffer_bytes(rt, object).map_err(Exception::into_vm_error)
}

/// Compiles a module; the error is a `CompileError` with the name of the
/// function that compiles.
fn compile(rt: &mut Runtime, realm: u32, name: &str, bytes: Vec<u8>) -> VmResult<Arc<Module>> {
    if bytes.is_empty() {
        let text = format!("{name}: BufferSource argument is empty");
        return Err(error(rt, realm, ErrorClass::Compile, &text));
    }
    compile_response(rt, realm, name, bytes)
}

/// [`compile`] for the body of a response, which can be empty.
fn compile_response(
    rt: &mut Runtime,
    realm: u32,
    name: &str,
    bytes: Vec<u8>,
) -> VmResult<Arc<Module>> {
    Module::new(bytes).map_err(|failure| {
        error(
            rt,
            realm,
            ErrorClass::Compile,
            &format!("{name}: {failure}"),
        )
    })
}

/// `new WebAssembly.Module(bytes)`.
pub(super) fn construct(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.Module()";
    let proto = constructor_object(rt, call, Kind::Module)?;
    let Some(bytes) = bytes_of(rt, rt.arg(call, 0))? else {
        return Err(argument_error(NAME, "Argument 0 must be a buffer source"));
    };
    let module = compile(rt, call.realm(), NAME, bytes)?;
    let object = new_module(rt, call.realm(), module, Some(proto))?;
    Ok(NativeReturn::Value(object.into()))
}

/// `WebAssembly.validate(bytes)`.
pub(super) fn validate(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let Some(bytes) = bytes_of(rt, rt.arg(call, 0))? else {
        return Err(argument_error(
            "WebAssembly.validate()",
            "Argument 0 must be a buffer source",
        ));
    };
    Ok(NativeReturn::Value(Value::Bool(Module::new(bytes).is_ok())))
}

// --- The static methods of Module ---

fn module_argument(rt: &mut Runtime, call: &NativeCall, name: &str) -> VmResult<Arc<Module>> {
    module_of(rt, rt.arg(call, 0))
        .ok_or_else(|| argument_error(name, "Argument 0 must be a WebAssembly.Module"))
}

/// An object with string properties.
fn descriptor(rt: &mut Runtime, realm: u32, fields: &[(&str, &str)]) -> VmResult<Value> {
    let object = rt.new_plain_object(realm)?;
    b::keep(rt, object.into());
    for (name, text) in fields {
        let key = rt.key_from_str(name)?;
        let value = rt.string_value(text)?;
        rt.create_data_property(object, key, value)?;
    }
    Ok(object.into())
}

/// `WebAssembly.Module.exports(module)`.
pub(super) fn exports(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let module = module_argument(rt, call, "WebAssembly.Module.exports()")?;
    let mut list = Vec::with_capacity(module.exports().len());
    for export in module.exports() {
        let fields = [("name", &*export.name), ("kind", export.kind.name())];
        list.push(descriptor(rt, call.realm(), &fields)?);
    }
    Ok(NativeReturn::Value(
        rt.new_array_of(call.realm(), &list)?.into(),
    ))
}

/// `WebAssembly.Module.imports(module)`.
pub(super) fn imports(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let module = module_argument(rt, call, "WebAssembly.Module.imports()")?;
    let mut list = Vec::with_capacity(module.imports().len());
    for import in module.imports() {
        let fields = [
            ("module", &*import.module),
            ("name", &*import.name),
            ("kind", import.ty.kind().name()),
        ];
        list.push(descriptor(rt, call.realm(), &fields)?);
    }
    Ok(NativeReturn::Value(
        rt.new_array_of(call.realm(), &list)?.into(),
    ))
}

/// `WebAssembly.Module.customSections(module, name)`.
pub(super) fn custom_sections(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.Module.customSections()";
    let module = module_argument(rt, call, NAME)?;
    let name = rt.arg(call, 1);
    if name.is_undefined() {
        return Err(argument_error(NAME, "Argument 1 is required"));
    }
    let units = rt.to_string_units(name)?;
    // A name with a lone surrogate is no name of a section.
    let Ok(name) = String::from_utf16(&units) else {
        return Ok(NativeReturn::Value(
            rt.new_array_of(call.realm(), &[])?.into(),
        ));
    };
    let mut list = Vec::new();
    for section in module.custom_sections(&name) {
        let buffer = rt.create_array_buffer(call.realm(), section.to_vec(), None)?;
        b::keep(rt, buffer.into());
        list.push(buffer.into());
    }
    Ok(NativeReturn::Value(
        rt.new_array_of(call.realm(), &list)?.into(),
    ))
}

// --- The asynchronous functions ---

/// A call of an asynchronous function that waits for its task, which compiles
/// the bytes.
pub(super) struct Job {
    pub(super) promise: Gc<Object>,
    pub(super) realm: u32,
    /// The name of the function for the messages.
    pub(super) name: &'static str,
    /// The import object if the result is an instance.
    pub(super) imports: Option<Value>,
    pub(super) bytes: Vec<u8>,
    /// Whether the bytes are those of a response.
    pub(super) response: bool,
}

impl Job {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.promise);
        if let Some(imports) = self.imports {
            tracer.value(imports);
        }
    }
}

/// The calls of the asynchronous functions of a document that wait for their
/// task.
#[derive(Default)]
pub(crate) struct Jobs {
    list: BTreeMap<u64, Job>,
    next: u64,
}

impl Jobs {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        for job in self.list.values() {
            job.trace(tracer);
        }
    }
}

/// Puts a job on the event loop.
pub(super) fn queue(rt: &mut Runtime, job: Job) -> VmResult<()> {
    b::keep(rt, job.promise.into());
    rt.charge_host_growth(job.bytes.len())?;
    let jobs = &mut state_mut(rt)?.doc.wasm_jobs;
    jobs.next += 1;
    let id = jobs.next;
    jobs.list.insert(id, job);
    queue_task(rt, Task::WebAssembly(id))
}

/// The task of a job.
pub(crate) fn run_task(rt: &mut Runtime, id: u64) -> VmResult<()> {
    let Some(job) = state_mut(rt)?.doc.wasm_jobs.list.remove(&id) else {
        return Ok(());
    };
    let promise = job.promise;
    b::keep(rt, promise.into());
    if let Some(imports) = job.imports {
        b::keep(rt, imports);
    }
    match finish(rt, job) {
        Ok(value) => rt.resolve_pending_promise(promise, value),
        Err(failure) => {
            let reason = rt.value_of_error(failure)?;
            rt.reject_pending_promise(promise, reason)
        }
    }
}

fn finish(rt: &mut Runtime, job: Job) -> VmResult<Value> {
    let Job { realm, name, .. } = job;
    // Chromium names the function without the streaming in the second step.
    let second = "WebAssembly.instantiate()";
    let module = if job.response {
        compile_response(rt, realm, name, job.bytes)?
    } else {
        compile(rt, realm, name, job.bytes)?
    };
    let object = new_module(rt, realm, Arc::clone(&module), None)?;
    let Some(imports) = job.imports else {
        return Ok(object.into());
    };
    let instance = instantiate(rt, realm, second, &module, imports, None)?;
    let result = rt.new_plain_object(realm)?;
    b::keep(rt, result.into());
    for (name, value) in [("module", object), ("instance", instance)] {
        let key = rt.key_from_str(name)?;
        rt.create_data_property(result, key, value.into())?;
    }
    Ok(result.into())
}

/// The promise of an asynchronous function whose first steps are `start`; an
/// exception of them rejects it.
pub(super) fn promise_of(
    rt: &mut Runtime,
    realm: u32,
    start: impl FnOnce(&mut Runtime, Gc<Object>) -> VmResult<()>,
) -> VmResult<NativeReturn> {
    let promise = rt.new_pending_promise(realm)?;
    b::keep(rt, promise.into());
    if let Err(failure) = start(rt, promise) {
        let reason = rt.value_of_error(failure)?;
        rt.reject_pending_promise(promise, reason)?;
    }
    Ok(NativeReturn::Value(promise.into()))
}

/// `WebAssembly.compile(bytes)`.
pub(super) fn compile_async(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.compile()";
    let (source, realm) = (rt.arg(call, 0), call.realm());
    promise_of(rt, realm, |rt, promise| {
        let Some(bytes) = bytes_of(rt, source)? else {
            return Err(argument_error(NAME, "Argument 0 must be a buffer source"));
        };
        queue(
            rt,
            Job {
                promise,
                realm,
                name: NAME,
                imports: None,
                bytes,
                response: false,
            },
        )
    })
}

/// `WebAssembly.instantiate(bytes, imports)` and
/// `WebAssembly.instantiate(module, imports)`.
pub(super) fn instantiate_async(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.instantiate()";
    let (source, imports) = (rt.arg(call, 0), rt.arg(call, 1));
    let realm = call.realm();
    promise_of(rt, realm, |rt, promise| {
        if let Some(module) = module_of(rt, source) {
            // As Chromium, at once: the reads of the imports and the start
            // function run before the call returns.
            check_imports(NAME, imports)?;
            let instance = instantiate(rt, realm, NAME, &module, imports, None)?;
            return rt.resolve_pending_promise(promise, instance.into());
        }
        let Some(bytes) = bytes_of(rt, source)? else {
            return Err(argument_error(
                NAME,
                "Argument 0 must be a buffer source or a WebAssembly.Module object",
            ));
        };
        check_imports(NAME, imports)?;
        queue(
            rt,
            Job {
                promise,
                realm,
                name: NAME,
                imports: Some(imports),
                bytes,
                response: false,
            },
        )
    })
}
