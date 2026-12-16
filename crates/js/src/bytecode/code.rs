//! The code objects (ADR 0026 section 4): [`FunctionCode`], the compiled
//! code of one function, the stub part of a function that compiles at its
//! first call ([`LazyCode`], ADR 0054), and [`CodeObject`], the heap form
//! that the collector traces.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use swb_js_syntax::CaptureSource;
use swb_js_text::String16;

use super::{
    CodeKind, Constant, EvalInfo, GlobalDecl, Handler, Insn, PrivateKind, PrivateNameSpec,
    PrivateNames, RegExpLiteral, Source, TemplatePart, ThisMode,
};
use crate::heap::{Gc, Generic, GenericData, HandleMap, Tracer};
use crate::object::{Object, SiteCache};
use crate::string::{JsString, PropertyKey};
use crate::value::Value;

/// The compiled code of one function (or of a script), shared by all its
/// closures and by all realms of a runtime. Immutable after the compile.
#[derive(Debug)]
pub(crate) struct FunctionCode {
    pub(crate) insns: Box<[Insn]>,
    pub(crate) constants: Box<[Constant]>,
    /// The keys of the property sites. Each named access, global access
    /// and object literal has its own site.
    pub(crate) sites: Box<[PropertyKey]>,
    /// The inline cache entries of the sites, one per site; allocated at
    /// the first fill (most functions of a page never run).
    pub(crate) caches: OnceCell<Box<[Cell<SiteCache>]>>,
    /// Where a closure of this code gets each captured cell.
    pub(crate) captures: Box<[CaptureSource]>,
    /// The global declarations (scripts only).
    pub(crate) globals: Box<[GlobalDecl]>,
    /// The size of the register window.
    pub(crate) register_count: u32,
    /// The number of elements of the parameter list: the registers that
    /// receive the arguments.
    pub(crate) param_count: u32,
    /// The `length` of the function: the elements before the first one
    /// with a default value or the rest parameter (§15.1.5
    /// `ExpectedArgumentCount`).
    pub(crate) length: u32,
    pub(crate) kind: CodeKind,
    pub(crate) this_mode: ThisMode,
    pub(crate) strict: bool,
    /// The instruction ranges `[start, end)` of sloppy code that are
    /// strict mode code: the class definitions in it (§11.2.2: all parts
    /// of a class are strict, also the heritage and computed keys that
    /// the enclosing code evaluates). Sorted and disjoint.
    pub(crate) strict_ranges: Box<[(u32, u32)]>,
    /// Whether the frame keeps the arguments beyond the declared
    /// parameters: the code creates an `arguments` object or has a rest
    /// parameter.
    pub(crate) keeps_extra_args: bool,
    /// The name of the function (the empty string for anonymous ones).
    pub(crate) name: Gc<JsString>,
    /// The name that stack traces show for a function without a name:
    /// the dotted path of the member that it is assigned to (`a.b.c = function () {}`),
    /// as Chromium infers it; the empty string if there is none.
    pub(crate) debug_name: Gc<JsString>,
    /// (first instruction, source offset), sorted by instruction.
    pub(crate) lines: Box<[(u32, u32)]>,
    /// The exception handlers.
    pub(crate) handlers: Box<[Handler]>,
    /// (instruction, constant index of the callee text) for the messages
    /// of `Call` and `New` ("f is not a function"), sorted.
    pub(crate) call_names: Box<[(u32, u32)]>,
    /// The source text of the script (shared by all its functions) and the
    /// range of this function in it (code units; for messages and
    /// `Function.prototype.toString`).
    pub(crate) source: Rc<Source>,
    pub(crate) span: (u32, u32),
    /// The scope description of a function with a direct `eval`.
    pub(crate) eval: Option<Box<EvalInfo>>,
    /// A stub (ADR 0054): the function compiles at its first call; the
    /// instructions and tables above are empty, the body is in here once
    /// it exists. `None` for compiled code.
    pub(crate) lazy: Option<Box<LazyCode>>,
}

/// The part of a stub (ADR 0054 section 2) that the compile at the first
/// call needs, and the code that it made.
#[derive(Debug)]
pub(crate) struct LazyCode {
    /// Where and how the function's text parses again.
    pub(crate) function: swb_js_syntax::LazyFunction,
    /// One entry per capture, in the order of the capture list.
    pub(crate) outer: Box<[OuterEntry]>,
    /// The compiled code, after the first call.
    pub(crate) body: OnceCell<Rc<FunctionCode>>,
}

/// A captured binding of a stub ([`LazyCode::outer`]).
#[derive(Debug)]
pub(crate) struct OuterEntry {
    /// The binding's name (an atom).
    pub(crate) name: Gc<JsString>,
    /// Its kind.
    pub(crate) kind: swb_js_syntax::BindingKind,
    /// Whether a load in the function checks the temporal dead zone.
    pub(crate) tdz: bool,
    /// A private environment: the private names that the function uses
    /// (atoms, with `#`), with their index in the environment and kind.
    pub(crate) private: Box<[(Gc<JsString>, u32, PrivateKind)]>,
}

impl LazyCode {
    /// The bytes that the stub part owns, with the body.
    fn heap_size(&self) -> usize {
        size_of::<LazyCode>()
            + self
                .outer
                .iter()
                .map(|entry| {
                    size_of::<OuterEntry>()
                        + entry.private.len() * size_of::<(Gc<JsString>, u32, PrivateKind)>()
                })
                .sum::<usize>()
            + self
                .body
                .get()
                .map_or(0, |body| size_of::<FunctionCode>() + body.heap_size())
    }

    fn trace(&self, tracer: &mut Tracer<'_>) {
        for entry in &self.outer {
            tracer.string(entry.name);
            for &(name, _, _) in &entry.private {
                tracer.string(name);
            }
        }
        if let Some(body) = self.body.get() {
            trace_code(body, tracer);
        }
    }
}

impl FunctionCode {
    /// The code to run: the body of a stub that was compiled, else this
    /// code (a stub that was not compiled yet, or compiled code).
    pub(crate) fn current(self: &Rc<Self>) -> Rc<FunctionCode> {
        match self.lazy.as_ref().and_then(|lazy| lazy.body.get()) {
            Some(body) => Rc::clone(body),
            None => Rc::clone(self),
        }
    }

    /// Whether the instruction at `pc` is strict mode code.
    pub(crate) fn strict_at(&self, pc: usize) -> bool {
        if self.strict || self.strict_ranges.is_empty() {
            return self.strict;
        }
        let after = self
            .strict_ranges
            .partition_point(|&(start, _)| start as usize <= pc);
        after
            .checked_sub(1)
            .and_then(|i| self.strict_ranges.get(i))
            .is_some_and(|&(_, end)| pc < end as usize)
    }

    /// The source text of the function (the part of the script that
    /// `span` names), lossy for lone surrogates.
    pub(crate) fn source_text(&self) -> Option<String16> {
        let (start, end) = self.span;
        self.source.text.slice(start as usize, end as usize)
    }

    /// The bytes that the code owns outside its own record.
    pub(crate) fn heap_size(&self) -> usize {
        let template_parts: usize = self
            .constants
            .iter()
            .map(|constant| match constant {
                Constant::Template(parts) => parts.len() * size_of::<TemplatePart>(),
                Constant::PrivateNames(names) => {
                    size_of::<PrivateNames>() + names.names.len() * size_of::<PrivateNameSpec>()
                }
                Constant::RegExp(literal) => {
                    size_of::<RegExpLiteral>()
                        + literal
                            .program
                            .borrow()
                            .as_ref()
                            .map_or(0, crate::object::program_share)
                }
                _ => 0,
            })
            .sum();
        self.insns.len() * size_of::<Insn>()
            + self.constants.len() * size_of::<Constant>()
            + template_parts
            + self.sites.len() * size_of::<PropertyKey>()
            + self
                .caches
                .get()
                .map_or(0, |caches| caches.len() * size_of::<Cell<SiteCache>>())
            + self.captures.len() * size_of::<CaptureSource>()
            + self.globals.len() * size_of::<GlobalDecl>()
            + self.lines.len() * 8
            + self.handlers.len() * size_of::<Handler>()
            + self.call_names.len() * 8
            // Only the script's code (or the function of a `Function`
            // call or of an event handler) owns the source text for the
            // heap limit, with its real size; the functions share it.
            + if self.is_dynamic() || matches!(self.kind, CodeKind::Script | CodeKind::Eval) {
                self.source.text.byte_size()
            } else {
                0
            }
            + self.eval.as_ref().map_or(0, |info| info.heap_size())
            + self.lazy.as_ref().map_or(0, |lazy| lazy.heap_size())
    }

    /// Whether this is the function that a `Function` constructor call
    /// made (`CreateDynamicFunction`, §20.2.1.1.1; its source is
    /// `(function anonymous(...`, so it starts at offset 1). It owns its
    /// source for the heap limit (the script around it is garbage once the
    /// function exists), and stack traces do not show its name `anonymous`
    /// (V8).
    pub(crate) fn is_dynamic(&self) -> bool {
        self.source.dynamic_function && self.span.0 == 1
    }

    /// The source offset of the instruction at `pc`.
    pub(crate) fn source_offset(&self, pc: usize) -> Option<u32> {
        let pc = pc as u32;
        let index = self.lines.partition_point(|&(start, _)| start <= pc);
        index
            .checked_sub(1)
            .and_then(|i| self.lines.get(i))
            .map(|&(_, offset)| offset)
    }

    /// The innermost handler whose range contains `pc`.
    pub(crate) fn handler_at(&self, pc: usize) -> Option<Handler> {
        let pc = u32::try_from(pc).ok()?;
        // The ranges that start at or before `pc`; the last one that
        // still contains it is the innermost.
        let candidates = self.handlers.partition_point(|h| h.start <= pc);
        self.handlers
            .get(..candidates)?
            .iter()
            .rev()
            .find(|h| pc < h.end)
            .copied()
    }

    /// The constant with the callee text of the call at `pc`.
    pub(crate) fn call_name(&self, pc: usize) -> Option<Value> {
        let pc = pc as u32;
        let index = self
            .call_names
            .binary_search_by_key(&pc, |&(at, _)| at)
            .ok()?;
        let (_, constant) = *self.call_names.get(index)?;
        match self.constants.get(constant as usize)? {
            Constant::Value(value) => Some(*value),
            Constant::Function(..)
            | Constant::Template(_)
            | Constant::PrivateNames(_)
            | Constant::RegExp(_) => None,
        }
    }

    /// The cache entry of a site (`Empty` before the first fill).
    #[inline]
    pub(crate) fn cache(&self, site: u32) -> SiteCache {
        self.caches
            .get()
            .and_then(|caches| caches.get(site as usize))
            .map_or(SiteCache::Empty, Cell::get)
    }

    /// Stores the cache entry of a site; allocates the table at the first
    /// fill and returns its bytes then (the caller charges them), else 0.
    /// Without memory for the table nothing is stored.
    pub(crate) fn fill_cache(&self, site: u32, entry: SiteCache) -> usize {
        let mut allocated = 0;
        let caches = if let Some(caches) = self.caches.get() {
            caches
        } else {
            let mut table = Vec::new();
            if table.try_reserve_exact(self.sites.len()).is_err() {
                return 0;
            }
            table.resize(self.sites.len(), Cell::new(SiteCache::Empty));
            allocated = table.len() * size_of::<Cell<SiteCache>>();
            self.caches.get_or_init(|| table.into_boxed_slice())
        };
        if let Some(cell) = caches.get(site as usize) {
            cell.set(entry);
        }
        allocated
    }

    /// The string constant at `index`.
    pub(crate) fn string(&self, index: u32) -> Option<Gc<JsString>> {
        match self.constants.get(index as usize)? {
            Constant::Value(Value::String(string)) => Some(*string),
            _ => None,
        }
    }
}

/// The heap form of a code object: a generic heap thing that traces the
/// constants of its code. It also holds the template objects of the
/// code's tagged templates (§13.2.8.4: one per site and realm), so they
/// live as long as the code.
pub(crate) struct CodeObject {
    pub(crate) code: Rc<FunctionCode>,
    /// The template objects by (constant index, realm).
    pub(crate) templates: RefCell<HandleMap<(u32, u32), Gc<Object>>>,
    /// The Script or Module Record of the code (set after the compile).
    pub(crate) referrer: Cell<ScriptOrModule>,
}

/// `[[ScriptOrModule]]` of the functions made from a code object, and the
/// `ScriptOrModule` of the execution contexts that run it (ECMA-262 §9.4.1,
/// §10.2.3 `OrdinaryFunctionCreate`; ADR 0034 section 4). All code objects
/// of one compile share it, so it is a field of the code object and not of
/// each function object: module code refers to its module record, the
/// code of a classic script to a Script Record (only its host-defined
/// number: nothing else of a Script Record is used), eval code and the
/// functions of a `Function` constructor to the active script or module of
/// their caller; code without one (`None`) is skipped by
/// `GetActiveScriptOrModule`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ScriptOrModule {
    /// null.
    #[default]
    None,
    /// A classic script with the host's number.
    Script(u32),
    /// A module record.
    Module(Gc<Generic>),
}

impl CodeObject {
    /// The code object of compiled code, without template objects and
    /// without a script or module.
    pub(crate) fn new(code: Rc<FunctionCode>) -> Self {
        CodeObject {
            code,
            templates: RefCell::new(HandleMap::default()),
            referrer: Cell::new(ScriptOrModule::None),
        }
    }
}

/// Traces what a function's code refers to: its constants, site keys and
/// names, its scope description, and the stub part with the body
/// (ADR 0054).
fn trace_code(code: &FunctionCode, tracer: &mut Tracer<'_>) {
    for constant in &code.constants {
        match constant {
            Constant::Value(value) => tracer.value(*value),
            Constant::Function(child, _) => tracer.generic(*child),
            Constant::Template(parts) => {
                for part in parts {
                    if let Some(cooked) = part.cooked {
                        tracer.string(cooked);
                    }
                    tracer.string(part.raw);
                }
            }
            Constant::PrivateNames(names) => {
                tracer.string(names.class_name);
                for name in &names.names {
                    tracer.string(name.description);
                }
            }
            Constant::RegExp(literal) => tracer.string(literal.source),
        }
    }
    for key in &code.sites {
        tracer.key(*key);
    }
    tracer.string(code.name);
    tracer.string(code.debug_name);
    if let Some(info) = &code.eval {
        info.trace(tracer);
    }
    if let Some(lazy) = &code.lazy {
        lazy.trace(tracer);
    }
}

impl GenericData for CodeObject {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let ScriptOrModule::Module(module) = self.referrer.get() {
            tracer.generic(module);
        }
        trace_code(&self.code, tracer);
        for &object in self.templates.borrow().values() {
            tracer.object(object);
        }
    }

    fn heap_size(&self) -> usize {
        size_of::<FunctionCode>()
            + self.code.heap_size()
            + self.templates.borrow().capacity() * TEMPLATE_ENTRY_BYTES
    }
}

/// The bytes of one entry of [`CodeObject::templates`] (key, value and
/// the hash table's control byte, rounded up).
pub(crate) const TEMPLATE_ENTRY_BYTES: usize = 24;
