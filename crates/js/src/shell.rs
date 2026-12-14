//! The runtime of the `swb-js` shell: options, the host functions
//! (`print`, `$262`), the module loader (`loader.rs`), and the report of
//! the errors of a run.

pub(crate) mod loader;

use std::cell::RefCell;
use std::fmt::Write as _;
use std::io::Write;
use std::rc::Rc;
use std::time::{Duration, Instant};

use swb_js::{
    ClassSpec, HeapConfig, HostData, NativeCall, NativeReturn, Runtime, RuntimeConfig, ScriptError,
    Termination, TimeZone, Value, VmError, VmResult,
};
use swb_js_syntax::LineIndex;
use swb_js_text::String16;

/// The stack size of the threads that run scripts (ADR 0026 section 9).
pub(crate) const STACK_SIZE: usize = 8 << 20;

/// The limits and modes of a runtime.
#[derive(Clone, Debug, Default)]
pub(crate) struct Options {
    /// The heap limit in bytes (the engine default if `None`).
    pub(crate) heap_limit: Option<usize>,
    /// The GC stress mode (`HeapConfig::stress`).
    pub(crate) stress: bool,
    /// Every function compiles with its script
    /// (`RuntimeConfig::lazy_functions` false, ADR 0054).
    pub(crate) eager: bool,
    /// The time limit of each run.
    pub(crate) time_limit: Option<Duration>,
    /// The local time zone of `Date` (the system zone if `None`).
    pub(crate) time_zone: Option<TimeZone>,
    /// A fixed clock for `Date.now()`, in milliseconds since the epoch
    /// (the system clock if `None`).
    pub(crate) now: Option<f64>,
}

/// Where `print` and `console.log` write.
pub(crate) type Output = Rc<RefCell<dyn Write>>;

/// The host data of a runtime: the output of `print`.
struct Host {
    out: Output,
    /// The scripts and modules of the runs (`loader.rs`).
    modules: loader::ModuleMap,
}

impl swb_js::HostState for Host {
    fn trace(&self, tracer: &mut swb_js::Tracer<'_>) {
        self.modules.trace(tracer);
    }
}

/// Creates a runtime with `print`, `console.log` and `$262`.
pub(crate) fn new_runtime(options: &Options, out: Output) -> Result<Runtime, ScriptError> {
    let mut heap = HeapConfig {
        stress: options.stress,
        ..HeapConfig::default()
    };
    if let Some(limit) = options.heap_limit {
        heap.limit = limit;
    }
    let config = RuntimeConfig {
        heap,
        lazy_functions: !options.eager,
        ..RuntimeConfig::default()
    };
    let mut rt = Runtime::new(config)?;
    if let Some(zone) = &options.time_zone {
        rt.set_time_zone(zone.clone());
    }
    if let Some(now) = options.now {
        rt.set_clock(Box::new(move || now));
    }
    let sink = Rc::clone(&out);
    // A failed write (a closed pipe, a full disk) ends the run as a
    // termination by host request (exit code 3): `print` returns it at once;
    // `console.log` cannot fail, so it asks for the termination, which takes
    // effect at the next time check.
    let handle = rt.termination_handle();
    rt.set_console(Box::new(move |_level, line| {
        if writeln!(sink.borrow_mut(), "{line}").is_err() {
            handle.terminate();
        }
    }));
    rt.set_host_data(Host {
        out,
        modules: loader::ModuleMap::default(),
    });
    rt.set_module_hooks(swb_js::ModuleHooks {
        load_imported_module: loader::load,
        import_meta_properties: Some(loader::import_meta),
    });
    rt.define_global_function("print", 1, print)?;
    rt.define_global_object(
        "$262",
        &[
            ("evalScript", 1, eval_script),
            ("gc", 0, gc),
            ("detachArrayBuffer", 1, detach_array_buffer),
        ],
    )?;
    // `$262.global`: the global object. (`createRealm` and `agent` do not
    // exist.)
    rt.eval("$262.global = this;")?;
    define_html_dda(&mut rt)?;
    Ok(rt)
}

/// `$262.IsHTMLDDA`: an object with `[[IsHTMLDDA]]` (ECMA-262 Annex B.3.6),
/// as test262's INTERPRETING.md describes it.
fn define_html_dda(rt: &mut Runtime) -> Result<(), ScriptError> {
    let failed = |error: VmError| ScriptError::Uncaught {
        name: "Error".to_owned(),
        message: format!("$262.IsHTMLDDA: {error:?}"),
        offset: None,
    };
    let class = rt
        .define_class(ClassSpec::new("IsHTMLDDA").html_dda(html_dda_call))
        .map_err(failed)?;
    let (Value::Object(host), Value::Object(proto)) =
        (rt.eval("$262")?, rt.eval("Object.prototype")?)
    else {
        return Err(failed(VmError::invariant("$262 or Object.prototype")));
    };
    // No collection runs between the creation and the definition.
    let object = rt
        .new_host_object_with_proto(0, Some(proto), class, HostData::Word(0))
        .map_err(failed)?;
    let key = rt.key_from_str("IsHTMLDDA").map_err(failed)?;
    rt.create_data_property(host, key, Value::Object(object))
        .map_err(failed)
}

/// The `[[Call]]` of `$262.IsHTMLDDA`: `null` for no argument or for `""`
/// (the only calls that the tests make), otherwise `undefined`.
fn html_dda_call(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let empty = match call.argc() {
        0 => true,
        _ => match rt.arg(call, 0) {
            Value::String(_) => rt.to_rust_string(rt.arg(call, 0))?.is_empty(),
            _ => false,
        },
    };
    Ok(NativeReturn::Value(if empty {
        Value::Null
    } else {
        Value::Undefined
    }))
}

/// `print(...)`: `ToString` of each argument, joined by spaces.
fn print(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let mut parts = Vec::new();
    for i in 0..call.argc() {
        let value = rt.arg(call, i);
        parts.push(rt.to_rust_string(value)?);
    }
    if let Some(host) = rt.host_data_mut::<Host>()
        && writeln!(host.out.borrow_mut(), "{}", parts.join(" ")).is_err()
    {
        return Err(VmError::Terminated(Termination::HostRequest));
    }
    Ok(NativeReturn::Value(Value::Undefined))
}

/// `$262.gc()`: a full collection.
#[allow(clippy::unnecessary_wraps)] // The signature of native functions.
fn gc(rt: &mut Runtime, _: &NativeCall) -> VmResult<NativeReturn> {
    rt.collect();
    Ok(NativeReturn::Value(Value::Undefined))
}

/// `$262.detachArrayBuffer(buffer)`: `DetachArrayBuffer` (test262's
/// INTERPRETING.md).
fn detach_array_buffer(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    rt.detach_array_buffer(rt.arg(call, 0))?;
    Ok(NativeReturn::Value(Value::Undefined))
}

/// `$262.evalScript(source)`: runs a script in the global scope. A compile
/// error becomes a thrown `SyntaxError`.
fn eval_script(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let source = rt.arg(call, 0);
    let source = rt.to_rust_string(source)?;
    match rt.eval(&source) {
        Ok(value) => Ok(NativeReturn::Value(value)),
        Err(ScriptError::Uncaught { .. }) => Err(VmError::Throw(rt.last_value())),
        Err(ScriptError::Compile { kind, message, .. }) => Err(VmError::Raise {
            kind,
            message: message.into(),
        }),
        Err(ScriptError::Terminated(termination)) => Err(VmError::Terminated(termination)),
        Err(ScriptError::Internal(error)) => Err(VmError::Internal(error)),
    }
}

/// Runs a script and then the jobs that it enqueued (the promise jobs,
/// ADR 0026 section 12), then the cleanup jobs of the finalization
/// registries, each as a task followed by the promise jobs it enqueued,
/// all under the time limit of the options. `name` is the script name that
/// stack traces show. The unhandled rejections stay in the runtime's
/// tracker ([`unhandled_rejections`]). An exception in a promise job or a
/// cleanup callback ends the run like an uncaught exception of the script.
/// With `file` (the script's file and the directory that its imports may
/// not leave), `import()` in the script loads files relative to the
/// script's file (`loader.rs`).
pub(crate) fn run(
    rt: &mut Runtime,
    options: &Options,
    (source, name): (&str, &str),
    file: Option<(&std::path::Path, &std::path::Path)>,
) -> Result<Value, ScriptError> {
    rt.set_deadline(options.time_limit.map(|limit| Instant::now() + limit));
    let number = file.and_then(|(path, root)| loader::register_script(rt, path, root));
    let value = rt.eval_named_at(0, source, name, (0, 0), number)?;
    rt.run_jobs()?;
    while rt.run_finalization_cleanup()? {
        rt.run_jobs()?;
    }
    Ok(value)
}

/// Runs the file `path` (its text `source`) as a module under the time
/// limit of the options; its imports stay in the file's directory
/// (`loader.rs`).
pub(crate) fn run_module(
    rt: &mut Runtime,
    options: &Options,
    path: &str,
    source: &str,
) -> Result<(), loader::ModuleFailure> {
    let path = std::path::Path::new(path);
    let root = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => std::path::Path::new("."),
    };
    match run_module_in(rt, options, root, path, source) {
        // A promise that never settles ends the run without a report.
        Err(loader::ModuleFailure::Pending) => Ok(()),
        other => other,
    }
}

/// [`run_module`] with the directory that the imports may not leave.
pub(crate) fn run_module_in(
    rt: &mut Runtime,
    options: &Options,
    root: &std::path::Path,
    path: &std::path::Path,
    source: &str,
) -> Result<(), loader::ModuleFailure> {
    rt.set_deadline(options.time_limit.map(|limit| Instant::now() + limit));
    loader::run_module(rt, root, path, source)
}

/// The reports of the promises that were rejected without a handler and
/// still have none, in Chromium's console form: `Uncaught (in promise)
/// Error: message` and the lines of the error's stack, or `Uncaught (in
/// promise) 42` for other values.
pub(crate) fn unhandled_rejections(rt: &mut Runtime) -> Vec<String> {
    rt.take_unhandled_rejections()
        .into_iter()
        .map(|promise| {
            let reason = rt
                .promise_settlement(promise)
                .map_or(Value::Undefined, |(_, reason)| reason);
            truncate(format!("Uncaught (in promise) {}", rt.error_report(reason)))
        })
        .collect()
}

/// The text of an error as the shell prints it: `Uncaught TypeError:
/// message` (or the compile error, or the termination), and the position
/// `    at FILE:LINE:COLUMN` when the error has one.
pub(crate) fn describe_error(error: &ScriptError, name: &str, source: &str) -> String {
    let offset = match error {
        ScriptError::Compile { offset, .. } => Some(*offset),
        ScriptError::Uncaught { offset, .. } => *offset,
        _ => None,
    };
    let mut text = truncate(error.to_string());
    if let Some(offset) = offset {
        let text16 = String16::from(source);
        let location = LineIndex::new(text16.as_str16()).location(offset);
        let _ = write!(
            text,
            "\n    at {name}:{}:{}",
            location.line, location.column
        );
    }
    text
}

/// The longest error text the shell prints, in characters.
const MAX_MESSAGE_CHARS: usize = 1000;

/// Cuts a long message at [`MAX_MESSAGE_CHARS`] characters and adds `...`.
fn truncate(text: String) -> String {
    match text.char_indices().nth(MAX_MESSAGE_CHARS) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text,
    }
}

/// The exit code of an error: 1 uncaught, 2 compile error, 3 termination
/// (an internal error counts as 1).
pub(crate) fn exit_code(error: &ScriptError) -> u8 {
    match error {
        ScriptError::Compile { .. } => 2,
        ScriptError::Terminated(_) => 3,
        ScriptError::Uncaught { .. } | ScriptError::Internal(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_messages_are_truncated() {
        let text = truncate("é".repeat(5000));
        assert_eq!(text.chars().count(), MAX_MESSAGE_CHARS + 3);
        assert!(text.ends_with("..."));
        assert_eq!(truncate("short".to_owned()), "short");
        let exact = "x".repeat(MAX_MESSAGE_CHARS);
        assert_eq!(truncate(exact.clone()), exact);
    }

    #[test]
    fn thrown_primitives_have_no_empty_name() {
        let error = ScriptError::Uncaught {
            name: String::new(),
            message: "Test262: boom".into(),
            offset: None,
        };
        assert_eq!(describe_error(&error, "t.js", ""), "Uncaught Test262: boom");
    }

    struct Broken;

    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn failed_output_terminates_the_run() {
        let out: Output = Rc::new(RefCell::new(Broken));
        let mut rt = new_runtime(&Options::default(), out).expect("runtime");
        let error = rt.eval("for (;;) print(1);").expect_err("ends");
        assert_eq!(error, ScriptError::Terminated(Termination::HostRequest));
        let error = rt.eval("for (;;) console.log(1);").expect_err("ends");
        assert_eq!(error, ScriptError::Terminated(Termination::HostRequest));
    }
}
