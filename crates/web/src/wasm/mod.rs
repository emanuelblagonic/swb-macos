//! The JavaScript API of WebAssembly
//! (<https://webassembly.github.io/spec/js-api/>) and its Web API
//! (<https://webassembly.github.io/spec/web-api/>), in windows and workers.
//! The decoder, the validator and the interpreter are in the crate
//! `swb-wasm`; ADR 0070 describes both.
//!
//! - [`agent`]: the store of the runtime, the collector, the memories.
//! - [`values`]: the conversions of values, and the exported functions.
//! - [`calls`]: the calls in both directions.
//! - [`module`]: `Module`, and the asynchronous functions.
//! - [`instance`]: the imports, `Instance` and its exports.
//! - [`objects`]: `Memory`, `Table`, `Global`, `Tag` and `Exception`.
//! - [`streaming`]: `compileStreaming()` and `instantiateStreaming()`.
//!
//! The interfaces are written by hand, not generated from Web IDL: the
//! namespace, the checks of the arguments and the messages are those of the
//! JavaScript engine in Chromium, not of its bindings. The messages were
//! measured in Chrome 159 (ADR 0070 section 6).
//!
//! The namespace and its interfaces are made at the first use of
//! `WebAssembly` in a realm (ADR 0028 section 5, "Lazy interfaces notes").

mod agent;
mod calls;
mod instance;
mod module;
mod objects;
mod streaming;
#[cfg(test)]
mod tests;
mod values;

use std::rc::Rc;

use swb_js::{
    Attributes, ClassId, ClassSpec, Gc, LazyHooks, NativeCall, NativeFn, Object, Runtime, Tracer,
    Value, VmError, VmResult,
};

use crate::generated as g;
use crate::state::{WebState, state, state_mut};

pub(crate) use module::{Jobs, module_of, new_module, run_task};

/// The number of the lazy global property `WebAssembly`. The numbers of the
/// generated table are its indexes; the engine has `u32::MAX`.
const LAZY_GLOBAL: u32 = u32::MAX - 1;

/// The host classes of the API.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Module,
    Instance,
    Table,
    Memory,
    Global,
    Tag,
    Exception,
    /// The internal object that an exported function carries.
    Function,
    CompileError,
    LinkError,
    RuntimeError,
}

impl Kind {
    const ALL: [Kind; 11] = [
        Kind::Module,
        Kind::Instance,
        Kind::Table,
        Kind::Memory,
        Kind::Global,
        Kind::Tag,
        Kind::Exception,
        Kind::Function,
        Kind::CompileError,
        Kind::LinkError,
        Kind::RuntimeError,
    ];

    fn name(self) -> &'static str {
        match self {
            Kind::Module => "Module",
            Kind::Instance => "Instance",
            Kind::Memory => "Memory",
            Kind::Table => "Table",
            Kind::Global => "Global",
            Kind::Tag => "Tag",
            Kind::Exception => "Exception",
            Kind::Function => "Function",
            Kind::CompileError => "CompileError",
            Kind::LinkError => "LinkError",
            Kind::RuntimeError => "RuntimeError",
        }
    }

    fn is_error(self) -> bool {
        matches!(
            self,
            Kind::CompileError | Kind::LinkError | Kind::RuntimeError
        )
    }
}

/// The numbers of the classes in the runtime.
#[derive(Clone, Copy, Debug)]
struct Classes([ClassId; Kind::ALL.len()]);

impl Classes {
    #[inline]
    fn of(&self, kind: Kind) -> ClassId {
        self.0[kind as usize]
    }

    fn kind(&self, class: ClassId) -> Option<Kind> {
        Kind::ALL.into_iter().find(|&kind| self.of(kind) == class)
    }
}

/// What the API keeps in the state of the runtime.
#[derive(Default)]
pub(crate) struct WasmState {
    classes: Option<Classes>,
    /// The store, from the first use on.
    agent: Option<Rc<agent::Agent>>,
    /// The budget of the memories and tables, shared with other runtimes of
    /// the page.
    pub(crate) budget: crate::page_budget::WasmBudget,
}

impl WasmState {
    /// Marks what WebAssembly code holds.
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(agent) = &self.agent {
            agent.trace_roots(tracer);
        }
    }
}

/// Registers the classes (once for a runtime, after its host state is set).
pub(crate) fn define_classes(rt: &mut Runtime) -> VmResult<()> {
    let first = rt.define_class(ClassSpec::new(Kind::Module.name()))?;
    let mut classes = [first; Kind::ALL.len()];
    for (class, kind) in classes.iter_mut().zip(Kind::ALL).skip(1) {
        *class = rt.define_class(ClassSpec::new(kind.name()))?;
    }
    state_mut(rt)?.wasm.classes = Some(Classes(classes));
    Ok(())
}

#[inline]
fn classes(rt: &Runtime) -> VmResult<Classes> {
    state(rt)?
        .wasm
        .classes
        .ok_or(VmError::invariant("the classes of WebAssembly are missing"))
}

// --- The namespace ---

/// Defines the global `WebAssembly` of `realm`, after the generated
/// interfaces. The object is made at its first use.
pub(crate) fn install(rt: &mut Runtime, realm: u32) -> VmResult<()> {
    rt.set_lazy_hooks(LazyHooks {
        interface: lazy_interface,
        global: lazy_global,
    });
    rt.define_lazy_global(realm, "WebAssembly", LAZY_GLOBAL)
}

fn lazy_interface(rt: &mut Runtime, realm: u32, class: ClassId) -> VmResult<()> {
    match classes(rt)?.kind(class) {
        Some(kind) => create_interface(rt, realm, class, kind),
        None => g::create_interface::<WebState>(rt, realm, class),
    }
}

fn lazy_global(rt: &mut Runtime, realm: u32, id: u32) -> VmResult<Value> {
    if id == LAZY_GLOBAL {
        return Ok(create_namespace(rt, realm)?.into());
    }
    g::global_value::<WebState>(rt, realm, id)
}

/// The attributes of `@@toStringTag`.
const TAG: Attributes = Attributes {
    writable: false,
    enumerable: false,
    configurable: true,
};

fn define_tag(rt: &mut Runtime, object: Gc<Object>, text: &str) -> VmResult<()> {
    let tag = rt.string_value(text)?;
    let key = rt.to_string_tag_key();
    rt.define_value_with_key(object, key, tag, TAG)
}

/// The object `WebAssembly` (JS API §5).
fn create_namespace(rt: &mut Runtime, realm: u32) -> VmResult<Gc<Object>> {
    let object = rt.new_plain_object(realm)?;
    rt.heap_mut().record(object);
    let method = |rt: &mut Runtime, name: &str, func: NativeFn| {
        rt.define_method(realm, object, name, 1, func, Attributes::MEMBER)
            .map(drop)
    };
    method(rt, "compile", module::compile_async)?;
    method(rt, "validate", module::validate)?;
    method(rt, "instantiate", module::instantiate_async)?;
    let classes = classes(rt)?;
    for kind in Kind::ALL {
        if kind == Kind::Function {
            continue;
        }
        if kind == Kind::Exception {
            let tag = objects::js_tag(rt, realm)?;
            rt.define_value(object, "JSTag", tag, Attributes::HIDDEN)?;
        }
        let interface = rt.interface_or_create(realm, classes.of(kind))?;
        rt.define_value(
            object,
            kind.name(),
            interface.object.into(),
            Attributes::HIDDEN,
        )?;
    }
    method(rt, "compileStreaming", streaming::compile)?;
    method(rt, "instantiateStreaming", streaming::instantiate)?;
    define_tag(rt, object, "WebAssembly")?;
    Ok(object)
}

/// A member of a prototype.
enum Member {
    /// A method with its `length`.
    Method(u32, NativeFn),
    /// An accessor: the getter and the setter.
    Accessor(NativeFn, Option<NativeFn>),
}

/// The members of the prototype of a class, in the order of Chromium.
fn members(kind: Kind) -> &'static [(&'static str, Member)] {
    use Member::{Accessor, Method};
    match kind {
        Kind::Instance => &[("exports", Accessor(instance::exports, None))],
        Kind::Memory => &[
            ("grow", Method(1, objects::memory_grow)),
            ("buffer", Accessor(objects::memory_buffer, None)),
        ],
        Kind::Table => &[
            ("length", Accessor(objects::table_length, None)),
            ("grow", Method(1, objects::table_grow)),
            ("set", Method(1, objects::table_set)),
            ("get", Method(1, objects::table_get)),
        ],
        Kind::Global => &[
            ("valueOf", Method(0, objects::global_value_of)),
            (
                "value",
                Accessor(objects::global_value, Some(objects::set_global_value)),
            ),
        ],
        Kind::Exception => &[
            ("getArg", Method(2, objects::exception_argument)),
            ("is", Method(1, objects::exception_is)),
            ("stack", Accessor(objects::exception_stack, None)),
        ],
        _ => &[],
    }
}

/// Makes the constructor and the prototype of a class.
fn create_interface(rt: &mut Runtime, realm: u32, class: ClassId, kind: Kind) -> VmResult<()> {
    if kind.is_error() {
        rt.define_error_class(realm, class)?;
        return Ok(());
    }
    let interface = rt.begin_interface(realm, class)?;
    let proto = interface.prototype;
    let (length, construct): (u32, NativeFn) = match kind {
        Kind::Module => (1, module::construct),
        Kind::Instance => (1, instance::construct),
        Kind::Memory => (1, objects::memory),
        Kind::Table => (1, objects::table),
        Kind::Global => (1, objects::global),
        Kind::Tag => (1, objects::tag),
        Kind::Exception => (2, objects::exception),
        _ => return Ok(()),
    };
    // The function of the engine for interfaces rejects a call without
    // `new` with the message of Web IDL: a function of our own.
    let object = rt.define_constructor(realm, proto, kind.name(), length, construct)?;
    rt.heap_mut().record(object);
    rt.replace_interface_object(realm, class, object)?;
    rt.define_value(proto, "constructor", object.into(), Attributes::HIDDEN)?;
    for &(name, ref member) in members(kind) {
        match *member {
            Member::Method(length, func) => {
                rt.define_method(realm, proto, name, length, func, Attributes::MEMBER)?;
            }
            Member::Accessor(get, set) => {
                rt.define_accessor(realm, proto, name, (Some(get), set), Attributes::MEMBER)?;
            }
        }
    }
    if kind == Kind::Module {
        let functions: [(&str, NativeFn); 3] = [
            ("imports", module::imports),
            ("exports", module::exports),
            ("customSections", module::custom_sections),
        ];
        for (name, func) in functions {
            let length = if name == "customSections" { 2 } else { 1 };
            rt.define_method(realm, object, name, length, func, Attributes::MEMBER)?;
        }
    }
    define_tag(rt, proto, &format!("WebAssembly.{}", kind.name()))
}

/// Whether `class` is one of the API: a class of the JavaScript engine in
/// Chromium, not of its bindings (its errors name the object `#<Memory>`).
pub(crate) fn is_class(rt: &Runtime, class: ClassId) -> bool {
    classes(rt).is_ok_and(|classes| classes.kind(class).is_some())
}

// --- Errors and arguments ---

/// The classes of errors of the API (JS API §5.11).
#[derive(Clone, Copy)]
enum ErrorClass {
    Compile,
    Link,
    Runtime,
}

/// An error of a class in `realm`.
fn error(rt: &mut Runtime, realm: u32, class: ErrorClass, message: &str) -> VmError {
    let kind = match class {
        ErrorClass::Compile => Kind::CompileError,
        ErrorClass::Link => Kind::LinkError,
        ErrorClass::Runtime => Kind::RuntimeError,
    };
    let made = classes(rt)
        .and_then(|classes| rt.interface_or_create(realm, classes.of(kind)))
        .and_then(|interface| rt.new_error_with_prototype(interface.prototype, message));
    match made {
        Ok(object) => VmError::Throw(object.into()),
        Err(failure) => failure,
    }
}

/// The `TypeError` of a wrong argument of the function `name`.
fn argument_error(name: &str, text: &str) -> VmError {
    VmError::type_error(format!("{name}: {text}"))
}

/// The prototype for the object that the constructor of `kind` makes; an
/// error for a call without `new`.
fn constructor_object(rt: &mut Runtime, call: &NativeCall, kind: Kind) -> VmResult<Gc<Object>> {
    if call.new_target().is_undefined() {
        let name = kind.name();
        return Err(argument_error(
            &format!("WebAssembly.{name}()"),
            &format!("WebAssembly.{name} must be invoked with 'new'"),
        ));
    }
    let class = classes(rt)?.of(kind);
    rt.prototype_from_new_target(call, class)
}
