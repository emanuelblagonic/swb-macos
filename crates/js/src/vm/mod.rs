//! The interpreter (ADR 0026 section 5, memo 1.1 to 1.3).
//!
//! A runtime has one value stack and one vector of frame records
//! ([`Vm`]). A frame is a window of registers in the value stack; its
//! record holds handles and indices only (the function, the code, the
//! program counter, the base of the window, `this`, `new.target`). A
//! script-to-script call pushes a frame record and continues the same
//! loop ([`interp`]); a return pops it. There is no Rust recursion for
//! such calls, so the frame limit (not the Rust stack) bounds the depth.
//!
//! Native functions run as Rust calls with their arguments in a window of
//! the value stack and a handle scope open. A native function can return a
//! request to call a function (a deferred call) or to resume a generator;
//! the loop runs it as a script-to-script call. A native function that
//! needs a result of script code in the middle of its work re-enters the
//! interpreter through Rust recursion and charges the shared recursion
//! budget ([`call`]).
//!
//! The VM is the root source of the heap: the value stack, the frame
//! records, the realms with their intrinsics and global lexical bindings,
//! the job queue and the rejection tracker (`jobs.rs`), and the value
//! that the host reads last. Suspended generator frames are
//! traced through their generator objects, and so are the frames of
//! async functions that wait at an `await` (`async_function.rs`) and of
//! async generators with their queues of requests (`async_generator.rs`).
//!
//! Exceptions (ADR 0026 section 5): an instruction that fails leaves the
//! loop with the error; [`Runtime::run_frames`] searches the handler
//! tables of the frames from the top down and continues at the handler,
//! or pops the frames and returns the error to its Rust caller (a native
//! function on the way gets it as the result of its call). A termination
//! skips every handler.
//!
//! Time (ADR 0026 section 9): a countdown at backward jumps, function
//! entries, generator resumptions and in long built-in loops; at zero the
//! time check compares the clock with the host's deadline and reads the
//! termination request of the host.

mod array_pattern;
mod async_function;
pub(crate) mod async_generator;
pub(crate) mod async_iteration;
pub(crate) mod bigint;
mod call;
pub(crate) mod class;
pub(crate) mod convert;
mod create_function;
mod destructure;
pub(crate) mod env;
mod eval;
mod for_in;
mod function;
pub(crate) mod generator;
mod global;
mod inline_cache;
pub(crate) mod internal;
mod interp;
pub(crate) mod iter;
pub(crate) mod jobs;
mod lazy;
mod literal;
pub(crate) mod messages;
pub(crate) mod native_loop;
pub(crate) mod number;
mod plain_array;
pub(crate) mod private;
pub(crate) mod promise;
mod property;
pub(crate) mod proxy;
pub(crate) mod random;
mod realm;
mod stack;
pub(crate) mod stack_text;
mod symbols;
pub(crate) mod time;
pub(crate) mod typed_array;
pub(crate) mod window_proxy;

use std::borrow::Cow;
use std::rc::Rc;

pub(crate) use create_function::DynamicKind;
pub(crate) use env::EnvRecord;
pub(crate) use eval::{PARSE_BYTES_PER_UNIT, eval_function};
pub(crate) use function::{BoundFunction, Closure, LoopState, NativeFunction, ResumeMode};
pub use function::{NativeCall, NativeFn, NativeReturn, Resume};
pub(crate) use generator::GeneratorState;
pub(crate) use generator::{
    next as generator_next, return_ as generator_return, throw as generator_throw,
};
pub(crate) use iter::IteratorRecord;
pub(crate) use private::PrivateEnvironment;
pub(crate) use promise::{ContinuationFn, PromiseState};
pub use promise::{PromiseStatus, ReactionKind};
pub(crate) use property::{Lookup, SetOutcome};
pub(crate) use realm::{Intrinsic, Realm, TYPED_ARRAY_TYPES, error_prototype};
pub(crate) use stack::{ErrorData, StackFrame, frame_offset};
pub(crate) use stack::{capture_stack_trace, stack_getter, stack_setter};
pub(crate) use symbols::{Symbols, WELL_KNOWN, WellKnown};
pub(crate) use time::TIME_CHECK_INTERVAL;
pub use time::TerminationHandle;

use crate::bytecode::{FunctionCode, Reg};
use crate::error::{Error, InternalError, Termination, ThrowKind};
use crate::heap::{Gc, Generic, RootSource, Tracer};
use crate::object::Object;
use crate::runtime::Runtime;
use crate::string::JsString;
use crate::value::Value;

/// The default limit of the frame vector (ADR 0026 section 9).
pub const DEFAULT_FRAME_LIMIT: usize = 10_000;

/// The default limit of the value stack, in values (64 MiB).
pub const DEFAULT_STACK_LIMIT: usize = 1 << 22;

/// The recursion budget weight of one native re-entry into the
/// interpreter: the Rust frames of the native call, the re-entry and the
/// interpreter loop. Measured: 6,688 bytes per level in a debug build
/// (`opt-level = 1`), 3,664 in a release build; a margin of 1.5. With the
/// default budget (4 MiB), about 400 re-entries nest.
pub(crate) const REENTRY_WEIGHT: u32 = 10 * 1024;

/// The message of the `RangeError` for too deep recursion.
pub(crate) use swb_js_syntax::messages::STACK_OVERFLOW;

/// Where the result of a frame goes when the frame returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReturnTo {
    /// A register of the calling frame.
    Register(Reg),
    /// Nowhere (a setter call).
    Discard,
    /// Back to the Rust caller of the interpreter loop.
    Host,
    /// To the top native loop (`native_loop.rs`), whose next step runs.
    Native,
    /// A step of `for`-`of` over a generator with the built-in `next`
    /// (`Insn::IteratorCall`): a `yield` puts its value into the register
    /// `dst` and `false` into the record's state register `state`, without
    /// the result object; a return leaves the state `true` (done); any
    /// other result is a result object for the general check (the state
    /// becomes `ITERATOR_PENDING`).
    IterValue { dst: Reg, state: Reg },
}

/// A frame record (ADR 0026 section 5).
#[derive(Debug)]
pub(crate) struct Frame {
    /// The function; `None` for the code of a script.
    pub(crate) function: Option<Gc<Object>>,
    /// The code object, which keeps the code's constants alive.
    pub(crate) code: Gc<Generic>,
    /// The code itself (shared with the code object).
    pub(crate) compiled: Rc<FunctionCode>,
    /// The next instruction (written back before calls and errors).
    pub(crate) pc: u32,
    /// The first register of the window in the value stack.
    pub(crate) base: u32,
    /// The length of the value stack after the frame returns.
    pub(crate) restore_top: u32,
    /// The `this` value after `OrdinaryCallBindThis`.
    pub(crate) this: Value,
    /// `new.target`.
    pub(crate) new_target: Value,
    /// The number of arguments that the caller passed.
    pub(crate) argc: u32,
    /// The arguments beyond the declared parameters, kept only when the
    /// code uses `arguments`.
    pub(crate) extra_args: Vec<Value>,
    /// Where the result goes.
    pub(crate) ret: ReturnTo,
    /// Whether the frame runs a `[[Construct]]`: a result that is not an
    /// object is replaced by `this`.
    pub(crate) construct: bool,
    /// The generator object whose frame this is.
    pub(crate) generator: Option<Gc<Object>>,
    /// The realm of the function.
    pub(crate) realm: u32,
}

impl Frame {
    /// Reports the frame's handles (not its registers, which are in the
    /// value stack or in a generator's saved window).
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(function) = self.function {
            tracer.object(function);
        }
        tracer.generic(self.code);
        tracer.value(self.this);
        tracer.value(self.new_target);
        for value in &self.extra_args {
            tracer.value(*value);
        }
        if let Some(generator) = self.generator {
            tracer.object(generator);
        }
    }
}

/// An abrupt completion inside the VM.
#[derive(Clone, Debug, PartialEq)]
pub enum VmError {
    /// A thrown JavaScript value. It is not rooted while it propagates;
    /// nothing on the way to its handler (or to the host) collects.
    Throw(Value),
    /// An error object of this kind to create in the current realm when a
    /// handler (or the host) needs it.
    Raise {
        /// The constructor.
        kind: ThrowKind,
        /// The message.
        message: Cow<'static, str>,
    },
    /// The script ends without running any handler (ADR 0026 section 5).
    Terminated(Termination),
    /// An engine bug; the script ends and the host logs it.
    Internal(InternalError),
}

/// The result type of the VM.
pub type VmResult<T> = Result<T, VmError>;

impl VmError {
    /// A `TypeError` with a message.
    pub fn type_error(message: impl Into<Cow<'static, str>>) -> Self {
        VmError::Raise {
            kind: ThrowKind::TypeError,
            message: message.into(),
        }
    }

    /// A `ReferenceError` with a message.
    pub fn reference_error(message: impl Into<Cow<'static, str>>) -> Self {
        VmError::Raise {
            kind: ThrowKind::ReferenceError,
            message: message.into(),
        }
    }

    /// A `SyntaxError` with a message.
    pub fn syntax_error(message: impl Into<Cow<'static, str>>) -> Self {
        VmError::Raise {
            kind: ThrowKind::SyntaxError,
            message: message.into(),
        }
    }

    /// A `RangeError` with a message.
    pub fn range_error(message: impl Into<Cow<'static, str>>) -> Self {
        VmError::Raise {
            kind: ThrowKind::RangeError,
            message: message.into(),
        }
    }

    /// A broken internal invariant.
    pub fn invariant(message: &'static str) -> Self {
        VmError::Internal(InternalError::Invariant(message))
    }
}

impl From<Error> for VmError {
    fn from(error: Error) -> Self {
        match error {
            Error::Internal(internal) => VmError::Internal(internal),
            Error::Terminated(termination) => VmError::Terminated(termination),
            Error::Throw { kind, message } => VmError::Raise {
                kind,
                message: Cow::Borrowed(message),
            },
        }
    }
}

impl From<Termination> for VmError {
    fn from(termination: Termination) -> Self {
        VmError::Terminated(termination)
    }
}

/// Atoms that the VM uses; created with the runtime and always alive.
pub(crate) struct Atoms {
    pub(crate) prototype: Gc<JsString>,
    pub(crate) constructor: Gc<JsString>,
    pub(crate) name: Gc<JsString>,
    pub(crate) message: Gc<JsString>,
    pub(crate) stack: Gc<JsString>,
    pub(crate) stack_trace_limit: Gc<JsString>,
    pub(crate) value: Gc<JsString>,
    pub(crate) done: Gc<JsString>,
    pub(crate) callee: Gc<JsString>,
    pub(crate) value_of: Gc<JsString>,
    pub(crate) to_string: Gc<JsString>,
    pub(crate) empty: Gc<JsString>,
    pub(crate) undefined: Gc<JsString>,
    pub(crate) null: Gc<JsString>,
    pub(crate) object: Gc<JsString>,
    pub(crate) boolean: Gc<JsString>,
    pub(crate) number: Gc<JsString>,
    pub(crate) string: Gc<JsString>,
    pub(crate) symbol: Gc<JsString>,
    pub(crate) bigint: Gc<JsString>,
    pub(crate) function: Gc<JsString>,
    pub(crate) true_: Gc<JsString>,
    pub(crate) false_: Gc<JsString>,
    pub(crate) default: Gc<JsString>,
    pub(crate) next: Gc<JsString>,
    pub(crate) return_: Gc<JsString>,
    pub(crate) throw_: Gc<JsString>,
    pub(crate) raw: Gc<JsString>,
    pub(crate) then: Gc<JsString>,
    pub(crate) last_index: Gc<JsString>,
    pub(crate) index: Gc<JsString>,
    pub(crate) input: Gc<JsString>,
    pub(crate) groups: Gc<JsString>,
    pub(crate) flags: Gc<JsString>,
    pub(crate) source: Gc<JsString>,
    pub(crate) exec: Gc<JsString>,
    /// The names of the traps of a proxy handler, by [`proxy::Trap`].
    pub(crate) traps: [Gc<JsString>; proxy::TRAP_COUNT],
}

impl Atoms {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        for atom in [
            self.prototype,
            self.constructor,
            self.name,
            self.message,
            self.stack,
            self.stack_trace_limit,
            self.value,
            self.done,
            self.callee,
            self.value_of,
            self.to_string,
            self.empty,
            self.undefined,
            self.null,
            self.object,
            self.boolean,
            self.number,
            self.string,
            self.symbol,
            self.bigint,
            self.function,
            self.true_,
            self.false_,
            self.default,
            self.next,
            self.return_,
            self.throw_,
            self.raw,
            self.then,
            self.last_index,
            self.index,
            self.input,
            self.groups,
            self.flags,
            self.source,
            self.exec,
        ] {
            tracer.string(atom);
        }
        for &atom in &self.traps {
            tracer.string(atom);
        }
    }
}

/// The number of entries of [`Vm::split_cache`].
pub(crate) const SPLIT_CACHE_ENTRIES: usize = 256;

/// A recent `split`: the subject and separator strings (by handle;
/// strings are immutable) and the limit; from the second `split` of the
/// same strings on, an internal array of the pieces, which the next
/// `split` of them copies (`builtins/string_replace.rs`).
#[derive(Clone, Copy)]
pub(crate) struct SplitCache {
    pub(crate) subject: Gc<JsString>,
    pub(crate) separator: Gc<JsString>,
    pub(crate) limit: usize,
    pub(crate) pieces: Option<Gc<Object>>,
}

/// The VM state outside the heap: the roots of the collector.
pub(crate) struct Vm {
    /// The value stack: the register windows of all frames.
    pub(crate) stack: Vec<Value>,
    /// The frame records, innermost last.
    pub(crate) frames: Vec<Frame>,
    /// The native loops that wait for a call (`native_loop.rs`),
    /// innermost last.
    pub(crate) loops: Vec<native_loop::LoopRecord>,
    /// The realms (ADR 0026 section 12).
    pub(crate) realms: Vec<Realm>,
    pub(crate) atoms: Atoms,
    /// The well-known symbols and the symbol registry.
    pub(crate) symbols: Symbols,
    /// The most frame records.
    pub(crate) frame_limit: usize,
    /// The most values in the value stack.
    pub(crate) stack_limit: usize,
    /// The last result or uncaught exception that the host received; it
    /// stays alive until the next one.
    pub(crate) last_value: Value,
    /// Where the current uncaught error was thrown: the source offset and
    /// the code of the frame. Boxed, so that the field keeps the size of
    /// an `Option<u32>` (a bigger `Vm` made an allocation benchmark 45 %
    /// slower).
    pub(crate) error_offset: Option<Box<(u32, Rc<FunctionCode>)>>,
    /// The countdown to the next time check. A `Cell`, so that work done
    /// behind a shared borrow (the text of a message) is charged too
    /// ([`Vm::charge_deferred`]).
    pub(crate) countdown: std::cell::Cell<u32>,
    /// The steps of the countdown that the VM has used up, added at each
    /// time check (`vm/time.rs`); the host can share it to count the work of
    /// the scripts ([`crate::Runtime::set_work_meter`]).
    pub(crate) work: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// The deadline and the hook of the time check (set by the host).
    pub(crate) limits: Box<time::TimeLimits>,
    /// The termination request of the host (another thread can set it).
    pub(crate) termination: TerminationHandle,
    /// The arrays that `Array.prototype.join` is joining (V8's cycle
    /// detection: a nested join of one of them gives the empty string).
    pub(crate) join_stack: Vec<Gc<Object>>,
    /// The generator of `Math.random`.
    pub(crate) random: random::RandomSource,
    /// The clock and the time zone of `Date` (ADR 0027).
    pub(crate) time: crate::date::TimeHost,
    /// Recent calls of `String.prototype.split` with a string separator,
    /// [`SPLIT_CACHE_ENTRIES`] entries by the slot of the subject
    /// (`builtins/string_replace.rs`).
    pub(crate) split_cache: Box<[Option<SplitCache>]>,
    /// The job queue and the rejection tracker (`jobs.rs`).
    pub(crate) jobs: jobs::JobQueue,
    /// The module hooks, the graph loads and the pending load requests
    /// (`module/load.rs`).
    pub(crate) modules: Box<crate::module::ModuleTable>,
    /// The state of the last regular expression match, whose vectors the
    /// next match reuses (`builtins/regexp_exec.rs`).
    pub(crate) regexp_matcher: Option<swb_js_regexp::Matcher>,
    /// What the last array pattern found out about plain arrays
    /// (`array_pattern.rs`).
    pub(crate) array_pattern: Option<array_pattern::ArrayPatternCache>,
    /// What the last walk found out about plain arrays for
    /// `ArraySpeciesCreate` and `concat` (`plain_array.rs`).
    pub(crate) plain_array: Option<plain_array::PlainArrayCache>,
    /// The shapes of the last ordinary function (`function.rs`).
    pub(crate) closure_shapes: Option<function::ClosureShapes>,
    /// The host classes and the host state (`host/mod.rs`); the host
    /// state is a root.
    pub(crate) host: crate::host::Host,
    /// The realm of the running code when no frame exists: 0, or the realm
    /// of a native function that the host called.
    pub(crate) base_realm: u32,
    /// While a native function of another realm than its caller runs: the
    /// number of frames at the call and the caller's realm
    /// ([`Runtime::caller_realm`]).
    pub(crate) native_caller: Option<(usize, u32)>,
    /// The realm of the first frame while a native of another realm, called
    /// from that frame, has the frame's realm ([`Runtime::entry_realm`]).
    pub(crate) first_frame_realm: Option<u32>,
    /// While a reaction job rejects its derived promise after its handler
    /// threw: the handler's realm ([`Runtime::take_unhandled_rejections_by_realm`]).
    pub(crate) rejecting_handler_realm: Option<u32>,
    /// The realm of the function of the last job whose exception no promise
    /// took ([`Runtime::take_failed_job_realm`]).
    pub(crate) failed_job_realm: Option<u32>,
    /// A termination that a native function requested
    /// ([`Runtime::terminate`]): every time check repeats it until the
    /// host's outermost run ends, so that no handler that dropped the error
    /// keeps the task running.
    pub(crate) terminating: Option<Termination>,
    /// Whether the functions of scripts and modules compile at their first
    /// call (ADR 0054; [`crate::RuntimeConfig::lazy_functions`]).
    pub(crate) lazy_functions: bool,
    /// The collator of the last `localeCompare` with arguments
    /// (`builtins/intl_collator.rs`).
    pub(crate) collator_cache: Option<Box<crate::intl::collator::CollatorCache>>,
}

impl RootSource for Vm {
    fn trace_roots(&self, tracer: &mut Tracer<'_>) {
        for value in &self.stack {
            tracer.value(*value);
        }
        for frame in &self.frames {
            frame.trace(tracer);
        }
        for realm in &self.realms {
            realm.trace(tracer);
        }
        self.atoms.trace(tracer);
        self.symbols.trace(tracer);
        tracer.value(self.last_value);
        for object in &self.join_stack {
            tracer.object(*object);
        }
        for cache in self.split_cache.iter().flatten() {
            tracer.string(cache.subject);
            tracer.string(cache.separator);
            if let Some(pieces) = cache.pieces {
                tracer.object(pieces);
            }
        }
        self.jobs.trace(tracer);
        self.modules.trace(tracer);
        self.host.trace(tracer);
    }

    fn has_late_roots(&self) -> bool {
        self.host.has_late_roots()
    }

    fn trace_late(&self, tracer: &mut Tracer<'_>) -> bool {
        self.host.trace_late(tracer)
    }

    fn extra_bytes(&self) -> usize {
        self.jobs.bytes() + self.modules.bytes()
    }
}

impl Runtime {
    /// Runs `f` inside a new handle scope (the slow paths of the
    /// instructions and the natives, which can run script code and
    /// collect). The scope closes when `f` succeeds; after an error the
    /// unwinder closes it.
    #[inline]
    pub(crate) fn with_scope<T>(
        &mut self,
        f: impl FnOnce(&mut Runtime) -> VmResult<T>,
    ) -> VmResult<T> {
        let scope = self.heap.open_scope();
        let result = f(self);
        if result.is_ok() {
            self.heap.close_scope(scope)?;
        }
        result
    }

    /// Like [`Runtime::with_scope`], but the scope closes after an error
    /// too, for callers that nothing unwinds (the embedding API).
    pub(crate) fn scoped<T>(&mut self, f: impl FnOnce(&mut Runtime) -> VmResult<T>) -> VmResult<T> {
        let scope = self.heap.open_scope();
        let result = f(self);
        let closed = self.heap.close_scope(scope);
        let value = result?;
        closed?;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The record sizes that `docs/performance.md` assumes; a change
    /// shows up here first.
    #[test]
    fn record_sizes() {
        assert_eq!(size_of::<Frame>(), 128);
        assert_eq!(size_of::<FunctionCode>(), 224);
        assert_eq!(size_of::<crate::bytecode::Constant>(), 24);
        assert_eq!(size_of::<GeneratorState>(), 176);
        assert_eq!(size_of::<Closure>(), 48);
        assert_eq!(size_of::<PromiseState>(), 88);
        assert_eq!(size_of::<promise::Reaction>(), 64);
        assert_eq!(size_of::<jobs::QueuedJob>(), 72);
        // A value has an 8-byte tag (`value.rs`); a root must still fit
        // in 16 bytes (`heap/roots.rs`).
        assert_eq!(size_of::<crate::heap::Root>(), 16);
        assert_eq!(size_of::<crate::object::Property>(), 40);
    }
}
