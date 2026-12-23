//! The embedding API (ADR 0026 section 12): a runtime with its realms,
//! script evaluation, native functions, and the reports of errors.
//!
//! A [`Runtime`] owns the heap, the VM state (value stack, frames,
//! realms) and the recursion budget. It is not `Send`. Every thread that
//! runs it needs a stack of at least 8 MiB (ADR 0026 section 9).
//!
//! Values that the API returns are handles: a returned result stays alive
//! until the next call that runs script code; a native function's values
//! stay alive until it returns (they are recorded in its handle scope).
//!
//! Limits (ADR 0026 section 9): the host sets a deadline per task
//! ([`Runtime::set_deadline`]) and can ask from any thread to end the
//! running script ([`Runtime::termination_handle`]); both end the script
//! with [`ScriptError::Terminated`]. After a termination the runtime is
//! usable: the frames, the value stack, the handle scopes and the no-GC
//! regions of the ended run are gone, a generator that was running is
//! closed, and suspended generators can resume in a later run.
//!
//! Output: `console.log` writes its lines to the console sink of the
//! host ([`Runtime::set_console`]); without one, the lines are dropped.
//!
//! Jobs (ADR 0026 section 12): promise jobs wait in the runtime's queue
//! until the host runs them with [`Runtime::run_jobs`] (the HTML microtask
//! checkpoint; the shell after each script). After a drain, the host takes
//! the promises that were rejected without a handler
//! ([`Runtime::take_unhandled_rejections`]). The end of a drain is also
//! where `ClearKeptObjects` runs (§9.11; HTML performs it at the end of a
//! microtask checkpoint). The cleanup jobs of finalization registries
//! (`HostEnqueueFinalizationRegistryCleanupJob`, §9.5.6) wait in the heap
//! until the host runs each as a task of its own
//! ([`Runtime::run_finalization_cleanup`]).

use std::borrow::Cow;
use std::fmt;
use std::rc::Rc;

use swb_js_syntax::ParseError;
use swb_js_text::{RecursionBudget, Str16, String16};

use crate::bytecode::FunctionCode;
use crate::compiler::{CompileError, CompileMode, CompileStats, compile_script};
use crate::error::{Error, InternalError, Termination, ThrowKind};
use crate::heap::{Gc, GcStats, Generic, Heap, HeapConfig};
use crate::object::{GetResult, Object};
use crate::string::PropertyKey;
use crate::value::Value;
use crate::vm::{
    Atoms, DEFAULT_FRAME_LIMIT, DEFAULT_STACK_LIMIT, Frame, NativeFn, REENTRY_WEIGHT, ReturnTo,
    STACK_OVERFLOW, Symbols, TIME_CHECK_INTERVAL, TerminationHandle, Vm, VmError, VmResult,
};

/// The largest value stack: frame records keep stack positions in 32 bits.
pub const MAX_STACK_LIMIT: usize = 1 << 30;

/// The limits and options of a runtime.
#[derive(Clone, Copy, Debug)]
pub struct RuntimeConfig {
    /// The heap limits and the collection policy (and the stress mode).
    pub heap: HeapConfig,
    /// The most frame records (script call depth).
    pub frame_limit: usize,
    /// The most values in the value stack (clamped to `MAX_STACK_LIMIT`,
    /// so that register positions fit the 32-bit fields of a frame).
    pub stack_limit: usize,
    /// The shared recursion budget (ADR 0026 section 9).
    pub recursion_budget: RecursionBudget,
    /// Whether the functions of scripts and modules that can wait compile
    /// at their first call (ADR 0054); false compiles every function with
    /// its script.
    pub lazy_functions: bool,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        RuntimeConfig {
            heap: HeapConfig::default(),
            frame_limit: DEFAULT_FRAME_LIMIT,
            stack_limit: DEFAULT_STACK_LIMIT,
            recursion_budget: RecursionBudget::DEFAULT,
            lazy_functions: true,
        }
    }
}

/// The result of [`Runtime::lazy_check`].
#[derive(Clone, Debug, PartialEq)]
pub struct LazyCheck {
    /// The stubs that the compile with stubs made, directly or in the
    /// bodies of stubs (all compiled by the check).
    pub stubs: usize,
    /// The bytes of the code of the compile at once.
    pub eager_bytes: usize,
    /// The bytes of the code of the compile with stubs, before any call.
    pub lazy_bytes: usize,
    /// The time of the compiles of all stubs.
    pub stub_seconds: f64,
    /// The first difference of the code, if any (an engine bug).
    pub difference: Option<String>,
}

/// A position in the source of a script ([`Runtime::error_location`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceLocation {
    /// The name of the script (a URL; empty for an unnamed one and for
    /// code from a string).
    pub name: String,
    /// The line, from 1.
    pub line: u32,
    /// The column in code units, from 1.
    pub column: u32,
    /// The host's number of the classic script ([`Runtime::eval_named_at`]) that the code is
    /// from; for code from a string (`eval`, `Function`), of the script that made it.
    pub script: Option<u32>,
}

impl SourceLocation {
    /// A position that the host names itself, of no script.
    pub fn new(name: String, line: u32, column: u32) -> SourceLocation {
        SourceLocation {
            name,
            line,
            column,
            script: None,
        }
    }

    fn of(code: &FunctionCode, offset: u32) -> SourceLocation {
        let location = code.source.location(offset);
        // The name of eval code says where it comes from, for stack traces.
        let name = match code.source.origin {
            Some(_) => String::new(),
            None => code.source.name.to_string(),
        };
        SourceLocation {
            name,
            line: location.line,
            column: location.column,
            script: code.source.script.get(),
        }
    }
}

/// Why a script did not complete normally.
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptError {
    /// The source did not compile (an early error, a resource limit of
    /// the front end or the compiler, or a construct outside the subset).
    Compile {
        /// `SyntaxError` or `RangeError`.
        kind: ThrowKind,
        /// The message.
        message: String,
        /// The code-unit offset of the error.
        offset: u32,
    },
    /// An exception that no handler caught. The thrown value stays alive
    /// until the next run ([`Runtime::last_value`]).
    Uncaught {
        /// The `name` of an error object (empty for other values).
        name: String,
        /// The `message` of an error object, or the text of another value.
        message: String,
        /// The source offset (code units) of the instruction that threw,
        /// in the innermost script frame.
        offset: Option<u32>,
    },
    /// The script was ended: the heap limit, the time limit or a request
    /// of the host. No handler and no `finally` block ran.
    Terminated(Termination),
    /// An engine bug ended the script (logged).
    Internal(InternalError),
}

/// The goal symbol of the source that a run compiles (§16): a classic
/// script or a module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Goal {
    Script,
    Module,
}

impl ScriptError {
    /// True for a compile error of a construct that the engine does not
    /// support (a `SyntaxError` "not supported yet (construct)"), as
    /// opposed to an early error of the source text.
    pub fn is_unsupported(&self) -> bool {
        matches!(self, ScriptError::Compile { message, .. }
            if message.starts_with(swb_js_syntax::messages::NOT_SUPPORTED))
    }
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScriptError::Compile { kind, message, .. } => write!(f, "{}: {message}", kind.name()),
            ScriptError::Uncaught { name, message, .. } if name.is_empty() => {
                write!(f, "Uncaught {message}")
            }
            ScriptError::Uncaught { name, message, .. } => {
                write!(f, "Uncaught {name}: {message}")
            }
            ScriptError::Terminated(termination) => write!(f, "terminated: {termination}"),
            ScriptError::Internal(error) => write!(f, "internal error: {error}"),
        }
    }
}

impl std::error::Error for ScriptError {}

impl From<ParseError> for ScriptError {
    fn from(error: ParseError) -> Self {
        ScriptError::Compile {
            kind: error.kind.into(),
            message: error.message.into_owned(),
            offset: error.offset,
        }
    }
}

/// The receiver of console lines: the level of the method (`log`,
/// `info`, ...) and the line.
pub type ConsoleSink = Box<dyn FnMut(ConsoleLevel, &str)>;

/// The method of `console` that wrote a line (WHATWG Console Standard,
/// the log levels of the "Logger" calls).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleLevel {
    /// `console.log`.
    Log,
    /// `console.info`.
    Info,
    /// `console.warn`.
    Warn,
    /// `console.error`.
    Error,
    /// `console.debug`.
    Debug,
}

impl ConsoleLevel {
    /// The name of the method.
    pub fn name(self) -> &'static str {
        match self {
            ConsoleLevel::Log => "log",
            ConsoleLevel::Info => "info",
            ConsoleLevel::Warn => "warn",
            ConsoleLevel::Error => "error",
            ConsoleLevel::Debug => "debug",
        }
    }
}

/// A JavaScript runtime: one heap, one value stack, realms.
pub struct Runtime {
    pub(crate) heap: Heap,
    pub(crate) vm: Vm,
    pub(crate) budget: RecursionBudget,
    console: Option<ConsoleSink>,
    /// The groups, counters and timers of `console`.
    pub(crate) console_state: crate::builtins::console::ConsoleState,
    /// Compile `import()` and `import.meta` although no module hooks are
    /// set (the check of [`Runtime::lazy_check`], which runs nothing).
    force_imports: bool,
}

/// The lengths of the VM's stacks and regions before a host run, to
/// restore after a run that ended abruptly.
pub(crate) struct RunStart {
    frames: usize,
    stack: usize,
    scopes: usize,
    no_gc: u32,
    joins: usize,
}

impl Runtime {
    /// A runtime with one realm (index 0).
    pub fn new(config: RuntimeConfig) -> Result<Runtime, ScriptError> {
        let mut heap = Heap::new(config.heap);
        let atoms = make_atoms(&mut heap).map_err(|e| finish_error(VmError::from(e)))?;
        let symbols = Symbols::new(&mut heap).map_err(|e| finish_error(VmError::from(e)))?;
        let vm = Vm {
            stack: Vec::new(),
            frames: Vec::new(),
            loops: Vec::new(),
            realms: Vec::new(),
            atoms,
            symbols,
            frame_limit: config.frame_limit,
            stack_limit: config.stack_limit.min(MAX_STACK_LIMIT),
            last_value: Value::Undefined,
            error_offset: None,
            countdown: std::cell::Cell::new(TIME_CHECK_INTERVAL),
            work: std::sync::Arc::default(),
            limits: Box::default(),
            termination: TerminationHandle::default(),
            join_stack: Vec::new(),
            random: crate::vm::random::RandomSource::new(),
            time: crate::date::TimeHost::default(),
            split_cache: vec![None; crate::vm::SPLIT_CACHE_ENTRIES].into_boxed_slice(),
            regexp_matcher: None,
            array_pattern: None,
            plain_array: None,
            closure_shapes: None,
            jobs: crate::vm::jobs::JobQueue::default(),
            modules: Box::default(),
            host: crate::host::Host::default(),
            base_realm: 0,
            first_frame_realm: None,
            rejecting_handler_realm: None,
            failed_job_realm: None,
            native_caller: None,
            terminating: None,
            lazy_functions: config.lazy_functions,
            collator_cache: None,
        };
        let mut runtime = Runtime {
            heap,
            vm,
            budget: config.recursion_budget,
            console: None,
            console_state: crate::builtins::console::ConsoleState::default(),
            force_imports: false,
        };
        runtime.create_realm().map_err(finish_error)?;
        Ok(runtime)
    }

    /// The heap (statistics, the stress mode, direct access in tests).
    pub fn heap(&self) -> &Heap {
        &self.heap
    }

    /// Runs a full collection with the VM's roots.
    pub fn collect(&mut self) -> GcStats {
        self.heap.collect(&self.vm)
    }

    /// A safepoint of the heap with the VM's roots: collects if a
    /// collection is due and fails with the heap-limit termination if the
    /// heap stays above 90 % of the limit. For a host that charges memory
    /// outside the scripts' run (the bytes of a response) and has no
    /// interpreter safepoint to follow.
    pub fn safepoint(&mut self) -> VmResult<bool> {
        Ok(self.heap.safepoint(&self.vm)?)
    }

    /// The last result or uncaught exception value of a run.
    pub fn last_value(&self) -> Value {
        self.vm.last_value
    }

    /// The remaining recursion budget (in approximate stack bytes).
    pub fn recursion_budget(&self) -> RecursionBudget {
        self.budget
    }

    /// Sets the heap limit of the runtime in bytes (ADR 0028 section 16:
    /// the JavaScript heap of a document). The host can change it between
    /// tasks; a heap above the new limit ends the next script that reaches
    /// a safepoint with [`Termination::HeapLimit`].
    pub fn set_heap_limit(&mut self, limit: usize) {
        self.heap.set_limit(limit);
    }

    /// Sets the receiver of the lines of `console.log`, `info`, `warn`,
    /// `error` and `debug` (one call per line, without the line end).
    pub fn set_console(&mut self, sink: ConsoleSink) {
        self.console = Some(sink);
    }

    /// Sets the local time zone of `Date`. Without a call, the zone is the
    /// system zone (ADR 0027).
    pub fn set_time_zone(&mut self, zone: crate::date::TimeZone) {
        self.vm.time.set_zone(zone);
    }

    /// Sets the clock of `Date.now()` and `new Date()`: milliseconds since
    /// the epoch. Without a call, the clock is the system clock.
    pub fn set_clock(&mut self, clock: crate::date::Clock) {
        self.vm.time.set_clock(clock);
    }

    /// Makes the runtime count its work in `meter`: the steps of the time
    /// countdown that it used up (about 12 to 200 ns each, see
    /// `TIME_CHECK_INTERVAL`), added at every time check, so the count is
    /// exact to one interval. It depends only on the scripts and their
    /// input, not on the speed of the machine. Several runtimes can share
    /// one meter. The host uses it for a virtual clock that moves with the
    /// work of the scripts (ADR 0028 section 7).
    pub fn set_work_meter(&mut self, meter: std::sync::Arc<std::sync::atomic::AtomicU64>) {
        self.vm.work = meter;
    }

    /// Writes a line to the console sink.
    pub(crate) fn console_line(&mut self, level: ConsoleLevel, line: &str) {
        if let Some(sink) = self.console.as_mut() {
            sink(level, line);
        }
    }

    /// Sets the deadline of the following runs: a script that is still
    /// running at the deadline ends with [`Termination::TimeLimit`]
    /// (checked every few thousand steps, see `TIME_CHECK_INTERVAL`).
    /// `None` removes it.
    pub fn set_deadline(&mut self, deadline: Option<std::time::Instant>) {
        self.vm.limits.deadline = deadline;
    }

    /// The deadline of the runs.
    pub fn deadline(&self) -> Option<std::time::Instant> {
        self.vm.limits.deadline
    }

    /// A handle that another thread can use to end the running script
    /// ([`Termination::HostRequest`]).
    pub fn termination_handle(&self) -> TerminationHandle {
        self.vm.termination.clone()
    }

    /// Whether the host asked for the end of every run
    /// ([`TerminationHandle::terminate_always`]).
    #[inline]
    pub fn ends_always(&self) -> bool {
        self.vm.termination.is_final()
    }

    /// Makes `handle` the termination handle of the runtime, so that a
    /// request can be made before the runtime exists. The handles of
    /// [`Runtime::termination_handle`] from before the call have no effect
    /// any more.
    pub fn set_termination_handle(&mut self, handle: TerminationHandle) {
        self.vm.termination = handle;
    }

    /// Calls `gate` at each time check (every `TIME_CHECK_INTERVAL` steps of
    /// a script, so at the same places in each run), after the work is added to
    /// the meter and before the check for a request or the deadline. The gate may
    /// block the thread: no collection runs then, and a native of the host that
    /// charges steps must hold no lock. The host uses it to run the threads of several
    /// runtimes one at a time in virtual time (ADR 0057 section 10). `None`
    /// removes it; without a gate the check costs one comparison more.
    pub fn set_time_gate(&mut self, gate: Option<Box<dyn Fn()>>) {
        self.vm.limits.gate = gate;
    }

    /// The number of frame records and of values in the value stack (for
    /// diagnostics and tests: both are 0 between host runs).
    pub fn stack_depths(&self) -> (usize, usize) {
        (self.vm.frames.len(), self.vm.stack.len())
    }

    /// The lengths of the VM's stacks before a host run. The outermost
    /// run (no frames) starts a new task: a termination that a native
    /// requested in the last one is over.
    pub(crate) fn run_start(&mut self) -> RunStart {
        if self.vm.frames.is_empty() {
            self.vm.terminating = None;
        }
        RunStart {
            frames: self.vm.frames.len(),
            stack: self.vm.stack.len(),
            scopes: self.heap.scope_depth(),
            no_gc: self.heap.no_gc_depth(),
            joins: self.vm.join_stack.len(),
        }
    }

    /// Restores the state before a host run after an abrupt end. The
    /// interpreter already removed its frames; this is the safety net for
    /// paths that left early (generators of removed frames complete).
    pub(crate) fn restore_run_start(&mut self, start: &RunStart) {
        self.unwind(start.frames);
        self.vm.stack.truncate(start.stack);
        self.heap.close_scopes_to(start.scopes);
        self.heap.restore_no_gc_depth(start.no_gc);
        self.vm.join_stack.truncate(start.joins);
    }

    /// Compiles and runs a classic script in realm 0. Returns its
    /// completion value (§16.1.6, with the `UpdateEmpty` rules of the
    /// statements).
    ///
    /// Like [`Runtime::call`], a nested use (from a native function)
    /// charges the shared recursion budget; too deep a nesting is a
    /// `RangeError`.
    pub fn eval(&mut self, source: &str) -> Result<Value, ScriptError> {
        self.eval_named(source, "")
    }

    /// Like [`Runtime::eval`], with the name of the script (a file name
    /// or URL) that stack traces show. An empty name shows as
    /// `<anonymous>`.
    pub fn eval_named(&mut self, source: &str, name: &str) -> Result<Value, ScriptError> {
        self.eval_named_at(0, source, name, (0, 0), None)
    }

    /// Like [`Runtime::eval_named`], in the realm `realm`, for a script
    /// whose text starts at `start` (line and column from 0, the column in
    /// code units) in the document that holds it: positions in stack traces
    /// and [`SourceLocation`]s count from the start of the document (an
    /// inline script of an HTML page). The column applies to the first line
    /// only.
    ///
    /// `host_defined` is the host's number of the script's Script Record
    /// (`[[HostDefined]]`, ADR 0034 section 4): an `import()` in the script
    /// (and in its functions) asks the host's loader with
    /// [`Referrer::Script`](crate::Referrer::Script) of that number. With
    /// `None` the code has no Script Record: the referrer is that of the
    /// code that runs it, or the realm.
    pub fn eval_named_at(
        &mut self,
        realm: u32,
        source: &str,
        name: &str,
        start: (u32, u32),
        host_defined: Option<u32>,
    ) -> Result<Value, ScriptError> {
        if self.budget.enter(REENTRY_WEIGHT).is_err() {
            return self.finish(Err(VmError::range_error(STACK_OVERFLOW)));
        }
        let text = String16::from(source);
        let referrer = match host_defined {
            Some(number) => crate::bytecode::ScriptOrModule::Script(number),
            None => crate::bytecode::ScriptOrModule::None,
        };
        let result = self.eval_text(realm, text.as_str16(), (name, start), referrer);
        self.budget.leave(REENTRY_WEIGHT);
        result
    }

    fn eval_text(
        &mut self,
        realm: u32,
        source: Str16<'_>,
        (name, position): (&str, (u32, u32)),
        referrer: crate::bytecode::ScriptOrModule,
    ) -> Result<Value, ScriptError> {
        self.vm.error_offset = None;
        let start = self.run_start();
        let (code, compiled) = self.compile(source, name, position, Goal::Script)?;
        // Nothing allocates before the run roots the code.
        self.set_script_or_module(code, referrer)
            .map_err(finish_error)?;
        let result = self.run_script(code, compiled, realm, None);
        if result.is_err() {
            self.restore_run_start(&start);
        }
        self.finish(result)
    }

    /// Parses and compiles a script or a module; the code object is not
    /// rooted, so the caller runs it before anything can collect.
    fn compile(
        &mut self,
        source: Str16<'_>,
        name: &str,
        start: (u32, u32),
        goal: Goal,
    ) -> Result<(Gc<Generic>, Rc<FunctionCode>), ScriptError> {
        self.parse_and_compile(source, name, start, goal)
            .map(|(_, code, compiled)| (code, compiled))
    }

    /// [`Runtime::compile`] that also returns the parsed script (the
    /// records of a module).
    pub(crate) fn parse_and_compile(
        &mut self,
        source: Str16<'_>,
        name: &str,
        start: (u32, u32),
        goal: Goal,
    ) -> Result<(swb_js_syntax::Script, Gc<Generic>, Rc<FunctionCode>), ScriptError> {
        let started = std::time::Instant::now();
        let script = match goal {
            Goal::Script => swb_js_syntax::parse_script(source, &mut self.budget)?,
            Goal::Module => swb_js_syntax::parse_module(source, &mut self.budget)?,
        };
        let parsed = started.elapsed();
        // The compile data counts against the heap limit while it exists
        // (ADR 0026 section 3).
        let size = script.ast.heap_size() + script.scopes.heap_size();
        self.heap
            .reserve(size, &self.vm)
            .map_err(|e| finish_error(e.into()))?;
        let imports = self.force_imports || self.vm.modules.has_hooks();
        let result = compile_script(
            &mut self.heap,
            &script,
            (source, name, start),
            &mut self.budget,
            CompileMode {
                imports,
                lazy: self.vm.lazy_functions,
            },
        )
        .map_err(compile_error);
        // The time of each script, for the measurements of the load time
        // (docs/performance.md, "BBC with hydration").
        if log::log_enabled!(log::Level::Debug) {
            // The name of a script from a `data:` URL can be long.
            let shown: String = name.chars().take(120).collect();
            log::debug!(
                "compiled {shown}: {} {} units, parse {parsed:.1?}, parse and compile {:.1?}",
                if matches!(source, Str16::Latin1(_)) {
                    "8-bit"
                } else {
                    "16-bit"
                },
                source.len(),
                started.elapsed(),
            );
        }
        result.map(|(code, compiled)| (script, code, compiled))
    }

    /// Compiles a script and returns the statistics of its code (for
    /// measurements); nothing runs. Every function compiles with the
    /// script (ADR 0054 section 5).
    pub fn compile_stats(&mut self, source: &str) -> Result<CompileStats, ScriptError> {
        let text = String16::from(source);
        let (_, compiled) = self.compile_eagerly(text.as_str16(), Goal::Script)?;
        Ok(CompileStats::of(&compiled))
    }

    /// Compiles a script and returns a listing of the bytecode of all its
    /// functions (for tests and debugging); nothing runs. Every function
    /// compiles with the script.
    pub fn disassemble(&mut self, source: &str) -> Result<String, ScriptError> {
        let text = String16::from(source);
        let (_, compiled) = self.compile_eagerly(text.as_str16(), Goal::Script)?;
        Ok(crate::bytecode::disassemble(&compiled, &self.heap))
    }

    /// Compiles a script (or with `module` a module) at once and with
    /// stubs, compiles all the stubs as their first calls would, and
    /// compares the code (ADR 0054; for `swb-js bench-compile
    /// --check-lazy`); nothing runs.
    pub fn lazy_check(&mut self, source: &str, module: bool) -> Result<LazyCheck, ScriptError> {
        // `import()` and `import.meta` compile, so that the bundles that use
        // them are compared too.
        let before = std::mem::replace(&mut self.force_imports, true);
        let result = self.lazy_check_inner(source, module);
        self.force_imports = before;
        result
    }

    fn lazy_check_inner(&mut self, source: &str, module: bool) -> Result<LazyCheck, ScriptError> {
        let text = String16::from(source);
        let goal = if module { Goal::Module } else { Goal::Script };
        let (_, eager) = self.compile_eagerly(text.as_str16(), goal)?;
        let expected = crate::compiler::lazy_check::fingerprint(&self.heap, &eager);
        let eager_bytes = CompileStats::of(&eager).bytes;
        drop(eager);
        let lazy = std::mem::replace(&mut self.vm.lazy_functions, true);
        let result = self.compile(text.as_str16(), "", (0, 0), goal);
        self.vm.lazy_functions = lazy;
        let (_, code) = result?;
        let lazy_bytes = CompileStats::of(&code).bytes;
        let started = std::time::Instant::now();
        let stubs =
            crate::compiler::lazy_check::compile_all_stubs(&mut self.heap, &mut self.budget, &code)
                .map_err(compile_error)?;
        let stub_seconds = started.elapsed().as_secs_f64();
        let actual = crate::compiler::lazy_check::fingerprint(&self.heap, &code);
        Ok(LazyCheck {
            stubs,
            eager_bytes,
            lazy_bytes,
            stub_seconds,
            difference: crate::compiler::lazy_check::first_difference(&expected, &actual),
        })
    }

    /// [`Runtime::compile`] of an unnamed script or module with every
    /// function.
    fn compile_eagerly(
        &mut self,
        text: Str16<'_>,
        goal: Goal,
    ) -> Result<(Gc<Generic>, Rc<FunctionCode>), ScriptError> {
        let lazy = std::mem::replace(&mut self.vm.lazy_functions, false);
        let result = self.compile(text, "", (0, 0), goal);
        self.vm.lazy_functions = lazy;
        result
    }

    /// Runs the code of a script in a realm: a frame whose result goes to
    /// the host. `this` is the value of `this` (the realm's global this
    /// value for `None`).
    fn run_script(
        &mut self,
        code: Gc<Generic>,
        compiled: Rc<FunctionCode>,
        realm: u32,
        this: Option<Value>,
    ) -> VmResult<Value> {
        let global_this = self.global_this(realm)?;
        let restore_top = self.vm.stack.len();
        let registers = compiled.register_count as usize;
        if self.vm.frames.len() >= self.vm.frame_limit
            || restore_top + 2 + registers > self.vm.stack_limit
        {
            return Err(VmError::range_error(STACK_OVERFLOW));
        }
        let window = self.push_window(Value::Undefined, global_this.into(), &[])?;
        self.vm.stack.resize(window + registers, Value::Undefined);
        self.vm.frames.push(Frame {
            function: None,
            code,
            compiled,
            pc: 0,
            base: window as u32,
            restore_top: restore_top as u32,
            this: this.unwrap_or_else(|| global_this.into()),
            new_target: Value::Undefined,
            argc: 0,
            extra_args: Vec::new(),
            ret: ReturnTo::Host,
            construct: false,
            generator: None,
            realm,
        });
        self.run_frames()
    }

    /// Calls a function from the host (a re-entry, see [`Runtime::call`]).
    pub fn call_function(
        &mut self,
        callee: Value,
        this: Value,
        args: &[Value],
    ) -> Result<Value, ScriptError> {
        self.vm.error_offset = None;
        let start = self.run_start();
        let scope = self.heap.open_scope();
        let result = self.call(callee, this, args);
        if result.is_err() {
            self.restore_run_start(&start);
        } else if let Err(error) = self.heap.close_scope(scope) {
            return Err(finish_error(error.into()));
        }
        self.finish(result)
    }

    /// `Construct(callee, args)` from the host, as [`Runtime::call_function`]
    /// calls: an exception comes back as a [`ScriptError`] with the thrown
    /// value as [`Runtime::last_value`], so that the host can report it
    /// (the constructor of a custom element, ADR 0035 section 4).
    pub fn construct_function(
        &mut self,
        callee: Value,
        args: &[Value],
    ) -> Result<Value, ScriptError> {
        self.vm.error_offset = None;
        let start = self.run_start();
        let scope = self.heap.open_scope();
        let result = self.construct(callee, args);
        if result.is_err() {
            self.restore_run_start(&start);
        } else if let Err(error) = self.heap.close_scope(scope) {
            return Err(finish_error(error.into()));
        }
        self.finish(result)
    }

    /// Turns the result of a run into the API's result and keeps the value
    /// alive until the next run.
    pub(crate) fn finish(&mut self, result: VmResult<Value>) -> Result<Value, ScriptError> {
        let mut dropped = None;
        if self.vm.frames.is_empty() {
            dropped = self.vm.terminating.take();
        }
        match result {
            Ok(value) => {
                self.vm.last_value = value;
                // A native requested a termination and script code dropped
                // the error: the task still ends as terminated.
                match dropped {
                    Some(reason) => Err(ScriptError::Terminated(reason)),
                    None => Ok(value),
                }
            }
            Err(VmError::Throw(value)) => {
                self.vm.last_value = value;
                let (name, message) = self.describe_exception(value);
                Err(ScriptError::Uncaught {
                    name,
                    message,
                    offset: self.vm.error_offset.as_ref().map(|site| site.0),
                })
            }
            Err(VmError::Raise { kind, message }) => {
                // The host can inspect the error object as the last value.
                self.vm.last_value = match self.error_object(kind, &message) {
                    Ok(object) => object.into(),
                    Err(error) => return Err(finish_error(error)),
                };
                Err(ScriptError::Uncaught {
                    name: kind.name().to_owned(),
                    message: message.into_owned(),
                    offset: self.vm.error_offset.as_ref().map(|site| site.0),
                })
            }
            Err(error) => {
                self.vm.last_value = Value::Undefined;
                Err(finish_error(error))
            }
        }
    }

    /// The `name` and `message` of a thrown value, read without running
    /// script code (getters are not called).
    fn describe_exception(&self, value: Value) -> (String, String) {
        let Value::Object(object) = value else {
            return (String::new(), self.value_text(value));
        };
        let read = |key| match self.heap.get(object, PropertyKey::String(key), value) {
            Ok(GetResult::Value(Value::String(text))) => Some(self.name_text(text)),
            _ => None,
        };
        match read(self.vm.atoms.message) {
            Some(message) => {
                let name = read(self.vm.atoms.name).unwrap_or_else(|| "Error".to_owned());
                (name, message)
            }
            None => (String::new(), self.describe_value(value)),
        }
    }

    /// Installs a native function as a property of the global object of
    /// realm 0.
    pub fn define_global_function(
        &mut self,
        name: &str,
        length: u32,
        func: NativeFn,
    ) -> Result<(), ScriptError> {
        self.scoped(|rt| {
            let function = rt.new_native_function(0, name, length, func)?;
            let global = rt.global_object(0)?;
            rt.define_native(global, name, function.into(), false)
        })
        .map_err(finish_error)
    }

    /// Creates a plain object with native methods and installs it as a
    /// property of the global object of realm 0 (for host objects such as
    /// the `$262` of test262).
    pub fn define_global_object(
        &mut self,
        name: &str,
        functions: &[(&str, u32, NativeFn)],
    ) -> Result<(), ScriptError> {
        self.scoped(|rt| {
            let proto = rt.intrinsic(0, crate::vm::Intrinsic::ObjectPrototype)?;
            let object = rt.heap.new_object(Some(proto))?;
            rt.heap.record(object);
            for &(fname, length, func) in functions {
                let function = rt.new_native_function(0, fname, length, func)?;
                rt.define_native(object, fname, function.into(), true)?;
            }
            let global = rt.global_object(0)?;
            rt.define_native(global, name, object.into(), false)
        })
        .map_err(finish_error)
    }

    /// Defines a data property of a host object: writable and
    /// configurable, and enumerable if `enumerable`.
    fn define_native(
        &mut self,
        target: Gc<Object>,
        name: &str,
        value: Value,
        enumerable: bool,
    ) -> VmResult<()> {
        let key = self.heap.key_from_str(name)?;
        self.define(target, key, value, true, enumerable, true)
    }

    /// The `name` of the `constructor` of a value (both read as data
    /// properties along the prototype chain; no script code runs), or an
    /// empty string. test262 compares the constructors of thrown values.
    pub fn constructor_name(&self, value: Value) -> String {
        match value {
            Value::Object(object) => self.chain_constructor_name(object).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// Records the thrown value of `error` in the open handle scope, so it
    /// survives a collection (no-op for other errors).
    ///
    /// A thrown value is not rooted while it propagates as a Rust `Err`.
    /// Every Rust site that holds a thrown value across a safepoint (a
    /// call into script code, an allocation that can collect) must call
    /// this first: `IteratorClose` after an error, and later for-of,
    /// destructuring, the Map and Set constructors and promise jobs.
    pub(crate) fn hold_error(&mut self, error: &VmError) {
        if let VmError::Throw(value) = error {
            self.heap.record(*value);
        }
    }

    /// `ToString` of a value as Rust text (lossy for unpaired surrogates).
    /// Can run script code (`toString`, `valueOf`).
    pub fn to_rust_string(&mut self, value: Value) -> VmResult<String> {
        self.scoped(|rt| {
            let string = rt.to_string(value)?;
            Ok(rt.name_text(string))
        })
    }

    /// The text of a value without running script code (for tests and
    /// diagnostics): primitives as `ToString` gives them, objects as
    /// `#<Object>`.
    pub fn display(&self, value: Value) -> String {
        self.value_text(value)
    }

    /// The text of a thrown value or a rejection reason without running
    /// script code: `Name: message` for an object with a `message` data
    /// property (the `name` found as a data property, else `Error`), the
    /// text of other values as [`Runtime::display`] gives it, then a line
    /// `    at ...` for each frame that an error object captured (the
    /// lines of its `stack`).
    pub fn error_report(&self, value: Value) -> String {
        let (name, message) = self.describe_exception(value);
        let mut text = if name.is_empty() {
            message
        } else if message.is_empty() {
            name
        } else {
            format!("{name}: {message}")
        };
        if let Value::Object(object) = value
            && let Ok(crate::object::ObjectKind::Error(Some(data))) =
                self.heap.object(object).map(|o| &o.kind)
        {
            // After the first read of `stack`, the frames are gone and
            // its text (header included) is what Chromium's console shows.
            if let Value::String(stack) = data.stack {
                return self.heap.string_lossy(stack, usize::MAX);
            }
            for frame in &data.frames {
                text.push_str("\n    at ");
                text.push_str(&self.frame_line(frame));
            }
        }
        text
    }

    // --- Jobs (ADR 0026 section 12) ---

    /// Runs the jobs of the queue in order until it is empty (the
    /// microtask checkpoint of HTML calls it; the `swb-js` shell after each
    /// script). Jobs that the running jobs enqueue run too. Does nothing
    /// while script code is running (a native function that calls it).
    ///
    /// Each job is a step of the time countdown and runs under the
    /// deadline. An error ends the run: an exception that no promise took
    /// (a capability function of a subclass that throws) is
    /// [`ScriptError::Uncaught`], and the remaining jobs stay in the queue
    /// for the next call; a termination ends it as
    /// [`ScriptError::Terminated`] (never a rejection): the job that was
    /// running is gone, the others stay in the queue until the host runs
    /// them or drops them ([`Runtime::clear_jobs`]).
    pub fn run_jobs(&mut self) -> Result<(), ScriptError> {
        if !self.vm.frames.is_empty() {
            return Ok(());
        }
        while self.vm.jobs.len() > 0 {
            if let Err(error) = self.tick() {
                return self.finish(Err(error)).map(|_| ());
            }
            self.vm.error_offset = None;
            let start = self.run_start();
            let scope = self.heap.open_scope();
            let Some((job, realm)) = self.next_job() else {
                break;
            };
            match self.run_job(job, realm) {
                Ok(()) if self.vm.terminating.is_some() => {
                    // The job dropped a native's termination.
                    self.restore_run_start(&start);
                    return self.finish(Ok(Value::Undefined)).map(|_| ());
                }
                Ok(()) => self
                    .heap
                    .close_scope(scope)
                    .map_err(|e| finish_error(e.into()))?,
                Err(error) => {
                    self.restore_run_start(&start);
                    return self.finish(Err(error)).map(|_| ());
                }
            }
            // A safepoint between two jobs: a loop of jobs that run no
            // script code still collects.
            self.heap
                .safepoint(&self.vm)
                .map_err(|e| finish_error(e.into()))?;
        }
        // The synchronous run of script ends here: `ClearKeptObjects`
        // (§9.11), as HTML performs it at the end of a microtask checkpoint.
        self.heap.clear_kept_objects();
        Ok(())
    }

    /// `ClearKeptObjects` (§9.11): the targets of the `WeakRef`s made or
    /// read since the last call can die at the next collection.
    /// [`Runtime::run_jobs`] calls it when the queue is empty; a host that
    /// ends a synchronous run of script in another way calls it then, also
    /// after a script or a job that threw.
    pub fn clear_kept_objects(&mut self) {
        self.heap.clear_kept_objects();
    }

    /// The number of finalization registries whose cleanup job waits
    /// (`HostEnqueueFinalizationRegistryCleanupJob`, §9.5.6). The host
    /// runs each with [`Runtime::run_finalization_cleanup`] as a task (HTML
    /// queues a global task on the JavaScript engine task source), and then
    /// runs the promise jobs.
    pub fn pending_finalization_cleanups(&self) -> usize {
        self.heap.pending_cleanups()
    }

    /// Runs the next cleanup job: `CleanupFinalizationRegistry` (§9.13)
    /// calls the registry's callback with the held value of each cell whose
    /// target died, in the order the collector found them. Returns whether
    /// a job ran. An exception in a callback ends the job and is returned
    /// as [`ScriptError::Uncaught`] (the host reports it); the cells that
    /// still wait get a new job. Does nothing while script code is running.
    pub fn run_finalization_cleanup(&mut self) -> Result<bool, ScriptError> {
        if !self.vm.frames.is_empty() {
            return Ok(false);
        }
        let Some(registry) = self.heap.take_cleanup() else {
            return Ok(false);
        };
        self.vm.error_offset = None;
        let start = self.run_start();
        let scope = self.heap.open_scope();
        self.heap.record(registry);
        match self.cleanup_registry(registry) {
            Ok(()) if self.vm.terminating.is_some() => {
                self.restore_run_start(&start);
                self.finish(Ok(Value::Undefined)).map(|_| true)
            }
            Ok(()) => {
                self.heap
                    .close_scope(scope)
                    .map_err(|e| finish_error(e.into()))?;
                Ok(true)
            }
            Err(error) => {
                if let Err(internal) = self.heap.requeue_cleanup(registry) {
                    log::warn!("a finalization registry was not queued again: {internal}");
                }
                self.restore_run_start(&start);
                self.finish(Err(error)).map(|_| true)
            }
        }
    }

    /// `CleanupFinalizationRegistry` (§9.13): one call per pending cell,
    /// each in a handle scope of its own and a step of the time countdown.
    fn cleanup_registry(&mut self, registry: Gc<Object>) -> VmResult<()> {
        let callback = self
            .heap
            .registry(registry)?
            .map_or(Value::Undefined, |registry| registry.callback);
        loop {
            self.tick()?;
            let more = self.with_scope(|rt| {
                let Some(held) = rt.heap.registry_take_pending(registry)? else {
                    return Ok(false);
                };
                rt.heap.record(held);
                rt.call(callback, Value::Undefined, &[held])?;
                Ok(true)
            })?;
            if !more {
                return Ok(());
            }
        }
    }

    /// The number of jobs in the queue.
    pub fn pending_jobs(&self) -> usize {
        self.vm.jobs.len()
    }

    /// Drops the jobs of the queue (for a host that stops running the
    /// scripts of a document, for example after a termination).
    pub fn clear_jobs(&mut self) {
        self.drop_jobs();
    }

    /// The promises that were rejected while no handler was attached and
    /// still have none (`HostPromiseRejectionTracker`, §27.2.1.9), in the
    /// order of their rejection; the tracker's list starts again empty.
    /// Call it after [`Runtime::run_jobs`]. The promises stay alive until
    /// the next call.
    pub fn take_unhandled_rejections(&mut self) -> Vec<Value> {
        self.take_rejections()
            .into_iter()
            .map(Value::Object)
            .collect()
    }

    /// [`Runtime::take_unhandled_rejections`] with the realm of each rejection:
    /// the realm of the promise, or the realm of the handler that threw when a
    /// reaction job rejects a promise of `%Promise%`. These give Chromium's
    /// window of `unhandledrejection` (measured, ADR 0031 "Done (feature
    /// 12b2)").
    pub fn take_unhandled_rejections_by_realm(&mut self) -> Vec<(Value, u32)> {
        self.take_rejections_by_realm()
            .into_iter()
            .map(|(promise, realm)| (Value::Object(promise), realm))
            .collect()
    }

    /// The realm of the function of the last job whose exception no promise
    /// took ([`Runtime::run_jobs`]), once: the host reports the exception to the
    /// window of that function.
    pub fn take_failed_job_realm(&mut self) -> Option<u32> {
        self.vm.failed_job_realm.take()
    }

    /// Enqueues a job that calls `callback` with no arguments (HTML
    /// `queueMicrotask`; the host checks that it is callable). It runs at
    /// the next [`Runtime::run_jobs`], in order with the promise jobs; an
    /// exception of the callback ends that run as
    /// [`ScriptError::Uncaught`], and the host reports it.
    pub fn queue_microtask(&mut self, callback: Value) {
        self.enqueue_callback_job(callback);
    }

    /// Creates a native function object in `realm` with `length` parameters.
    /// The host can pass it to [`Runtime::queue_microtask`] (the mutation
    /// observer microtask of DOM §4.3.1) or a script reads it as a property
    /// (the functions of cross-origin objects, HTML §7.2.3.5). The result is
    /// recorded in the current handle scope: the host keeps it in its state
    /// (traced) to use it again. `func` can be a native of a generated binding,
    /// so the function behaves as that member does, in the realm `realm`.
    pub fn new_host_method(
        &mut self,
        realm: u32,
        name: &str,
        length: u32,
        func: NativeFn,
    ) -> VmResult<Gc<Object>> {
        self.new_native_function(realm, name, length, func)
    }

    /// `[[PromiseIsHandled]]` of a promise: whether it has (or had) a
    /// handler; `None` for a value that is not a promise. HTML checks it
    /// before it fires `unhandledrejection`.
    pub fn promise_is_handled(&self, value: Value) -> Option<bool> {
        let Value::Object(object) = value else {
            return None;
        };
        match &self.heap.object(object).ok()?.kind {
            crate::object::ObjectKind::Promise(state) => Some(state.is_handled),
            _ => None,
        }
    }

    /// Where an error object was created, for the host's error reports
    /// (HTML "extract error information"; V8 reports this place): the
    /// innermost script frame of its stack, while its frames are still
    /// captured (until a script reads `stack`). `None` for other values.
    pub fn error_location(&self, value: Value) -> Option<SourceLocation> {
        let Value::Object(object) = value else {
            return None;
        };
        match &self.heap.object(object).ok()?.kind {
            crate::object::ObjectKind::Error(Some(data)) => {
                let frame = data.frames.first()?;
                Some(SourceLocation::of(&frame.compiled, frame.offset?))
            }
            _ => None,
        }
    }

    /// Where the exception of the last run that ended with an uncaught
    /// exception was thrown: the instruction in the innermost script frame
    /// (as [`ScriptError::Uncaught`]'s offset), with its script.
    pub fn throw_location(&self) -> Option<SourceLocation> {
        let (offset, code) = self.vm.error_offset.as_deref()?;
        Some(SourceLocation::of(code, *offset))
    }

    /// Forgets [`Runtime::throw_location`]: a native function that dropped the
    /// exception of a nested run and throws another one calls it, so that the new
    /// one has the place of the call.
    pub fn clear_throw_location(&mut self) {
        self.vm.error_offset = None;
    }

    /// The place in the innermost running script: the call site of the
    /// running native function (the host reports an error that it made
    /// there without throwing it, ADR 0035 section 4).
    pub fn script_location(&self) -> Option<SourceLocation> {
        let frame = self.vm.frames.last()?;
        let offset = crate::vm::frame_offset(frame)?;
        Some(SourceLocation::of(&frame.compiled, offset))
    }

    /// The line and column (both from 1) of a code-unit offset in a
    /// script's source text (for the host's reports of compile errors).
    pub fn source_location(source: &str, offset: u32) -> (u32, u32) {
        let text = String16::from(source);
        let location = swb_js_syntax::LineIndex::new(text.as_str16()).location(offset);
        (location.line, location.column)
    }

    /// The state and the result of a promise (`undefined` while pending);
    /// `None` for a value that is not a promise.
    pub fn promise_settlement(&self, value: Value) -> Option<(crate::vm::PromiseStatus, Value)> {
        let Value::Object(object) = value else {
            return None;
        };
        match &self.heap.object(object).ok()?.kind {
            crate::object::ObjectKind::Promise(state) => Some((state.status, state.result)),
            _ => None,
        }
    }

    /// Attaches a host reaction to a promise (the "react to a
    /// promise" of Web IDL): when it settles, a job calls `func` with `data`, the
    /// kind of the settlement and the value. `data` stays alive with the
    /// promise. Returns false (and attaches nothing) for a value that is
    /// not a promise. An exception from `func` reaches the host from
    /// [`Runtime::run_jobs`].
    pub fn react_to_promise(
        &mut self,
        promise: Value,
        func: crate::vm::ContinuationFn,
        data: Value,
    ) -> Result<bool, ScriptError> {
        let promise = match self.as_promise(promise) {
            Ok(Some(promise)) => promise,
            Ok(None) => return Ok(false),
            Err(error) => return Err(finish_error(error)),
        };
        self.then_internal(promise, func, data)
            .map_err(finish_error)?;
        Ok(true)
    }
}

/// Creates the atoms of the VM.
fn make_atoms(heap: &mut Heap) -> Result<Atoms, Error> {
    let mut atom = |text: &str| heap.intern_str(text);
    Ok(Atoms {
        prototype: atom("prototype")?,
        constructor: atom("constructor")?,
        name: atom("name")?,
        message: atom("message")?,
        stack: atom("stack")?,
        stack_trace_limit: atom("stackTraceLimit")?,
        value: atom("value")?,
        done: atom("done")?,
        callee: atom("callee")?,
        value_of: atom("valueOf")?,
        to_string: atom("toString")?,
        empty: atom("")?,
        undefined: atom("undefined")?,
        null: atom("null")?,
        object: atom("object")?,
        boolean: atom("boolean")?,
        number: atom("number")?,
        string: atom("string")?,
        symbol: atom("symbol")?,
        bigint: atom("bigint")?,
        function: atom("function")?,
        true_: atom("true")?,
        false_: atom("false")?,
        default: atom("default")?,
        next: atom("next")?,
        return_: atom("return")?,
        throw_: atom("throw")?,
        raw: atom("raw")?,
        then: atom("then")?,
        last_index: atom("lastIndex")?,
        index: atom("index")?,
        input: atom("input")?,
        groups: atom("groups")?,
        flags: atom("flags")?,
        source: atom("source")?,
        exec: atom("exec")?,
        traps: {
            let mut traps = Vec::with_capacity(crate::vm::proxy::TRAP_COUNT);
            for trap in crate::vm::proxy::Trap::ALL {
                traps.push(atom(trap.name())?);
            }
            traps
                .try_into()
                .map_err(|_| Error::invariant("the trap names are not complete"))?
        },
    })
}

/// The API error of an abrupt completion other than a thrown value.
pub(crate) fn finish_error(error: VmError) -> ScriptError {
    match error {
        VmError::Throw(_) => ScriptError::Uncaught {
            name: String::new(),
            message: "(exception)".to_owned(),
            offset: None,
        },
        VmError::Raise { kind, message } => ScriptError::Uncaught {
            name: kind.name().to_owned(),
            message: message.into_owned(),
            offset: None,
        },
        VmError::Terminated(termination) => ScriptError::Terminated(termination),
        VmError::Internal(internal) => {
            log::warn!("JavaScript engine internal error: {internal}");
            ScriptError::Internal(internal)
        }
    }
}

/// The API error of a failed compile.
pub(crate) fn compile_error(error: CompileError) -> ScriptError {
    match error {
        CompileError::Script {
            kind,
            message,
            offset,
        } => ScriptError::Compile {
            kind,
            message: match message {
                Cow::Borrowed(text) => text.to_owned(),
                Cow::Owned(text) => text,
            },
            offset,
        },
        CompileError::Heap(error) => finish_error(error.into()),
    }
}
