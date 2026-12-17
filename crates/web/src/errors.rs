//! Error reports (HTML §8.1.4.6, "report an exception",
//! <https://html.spec.whatwg.org/multipage/webappapis.html#report-an-exception>,
//! and §8.1.4.7, "notify about rejected promises").
//!
//! An uncaught exception of a script, a timer, a listener or a microtask
//! fires a cancelable `ErrorEvent` named `error` at the window; only if no
//! listener canceled it, a console line `Uncaught Name: message` follows
//! (Chromium's text, which is also the event's `message`). While the window
//! is in error reporting mode (an `error` listener threw), the report goes
//! only to the console. A promise that was rejected without a handler fires
//! a cancelable `PromiseRejectionEvent` named `unhandledrejection`, and the
//! console line `Uncaught (in promise) ...` if no listener canceled it.
//!
//! The position (`filename`, `lineno`, `colno`) is where an error object
//! was created (the first frame of its stack, as Chromium reports it), else
//! where the value was thrown, else the place of a compile error. Lines and
//! columns of an inline script of the parser count from the start of the
//! document, as in Chromium (the script's start position goes to `js`
//! with its source, feature 5c).
//!
//! In a worker "the window" is the worker's global object, and the errors that
//! no listener canceled also go to the owner of the worker
//! (`worker_global.rs`); unhandled rejections do not (measured).

use swb_js::{Gc, Object, Runtime, ScriptError, SourceLocation, Value, VmError, VmResult};

use crate::events::Extra;
use crate::generated as g;
use crate::state::state_mut;
use crate::worker_global::WorkerError;

/// What ran when an error happened.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Site<'a> {
    /// The name in the log: a script URL, "a listener of 'click'".
    pub(crate) name: &'a str,
    /// The URL and the source text of a script, for the position of a
    /// compile error.
    pub(crate) script: Option<(&'a str, &'a str)>,
    /// Where the source text starts in its document (line and column from
    /// 0).
    pub(crate) start: (u32, u32),
    /// Text in front of the message of a compile error in the report (not
    /// in the error object): Chromium's report of a script from
    /// `document.write`.
    pub(crate) compile_prefix: &'a str,
}

impl Site<'static> {
    /// A microtask.
    pub(crate) const JOB: Site<'static> = Site {
        name: "a microtask",
        script: None,
        start: (0, 0),
        compile_prefix: "",
    };
    /// The function of a timer.
    pub(crate) const TIMER: Site<'static> = Site {
        name: "a timer",
        script: None,
        start: (0, 0),
        compile_prefix: "",
    };
}

impl<'a> Site<'a> {
    /// A classic script of `url` with its source text.
    pub(crate) fn script(url: &'a str, source: &'a str) -> Site<'a> {
        Site::script_at(url, source, (0, 0))
    }

    /// A classic script whose text starts at `start` (line and column from
    /// 0) in its document: an inline script of the parser.
    pub(crate) fn script_at(url: &'a str, source: &'a str, start: (u32, u32)) -> Site<'a> {
        Site {
            name: url,
            script: Some((url, source)),
            start,
            compile_prefix: "",
        }
    }

    /// Something that has a name but no source.
    pub(crate) fn named(name: &'a str) -> Site<'a> {
        Site {
            name,
            script: None,
            start: (0, 0),
            compile_prefix: "",
        }
    }
}

/// Reports an error of a run at `site`: an exception or a compile error is
/// reported as HTML "report an exception"; a termination or an engine error
/// is the task's to report (`runtime.rs`). A termination of an `error`
/// listener goes up.
pub(crate) fn report(rt: &mut Runtime, site: &Site<'_>, error: &ScriptError) -> VmResult<()> {
    report_with(rt, site, error, None)
}

/// [`report`]; a thrown value that is not an error object has the place
/// `unlocated` if given (else the place of the throw).
fn report_with(
    rt: &mut Runtime,
    site: &Site<'_>,
    error: &ScriptError,
    unlocated: Option<SourceLocation>,
) -> VmResult<()> {
    match error {
        ScriptError::Uncaught { .. } => {
            // Both are taken before the text is made: the serializer is a run.
            let value = rt.last_value();
            let location = rt
                .error_location(value)
                .or(unlocated)
                .or_else(|| rt.throw_location());
            crate::runtime::pin(rt, value);
            let message = format!("Uncaught {}", crate::runtime::thrown_text(rt, error));
            let result = report_exception(rt, site.name, value, &message, location);
            crate::runtime::unpin(rt);
            result
        }
        ScriptError::Compile {
            kind,
            message,
            offset,
        } => {
            let value = Value::Object(rt.new_error(*kind, message)?);
            crate::runtime::pin(rt, value);
            let message = format!("Uncaught {}: {}{message}", kind.name(), site.compile_prefix);
            let location = site.script.map(|(url, source)| {
                let (line, column) = Runtime::source_location(source, *offset);
                let (start_line, start_column) = site.start;
                SourceLocation::new(
                    url.to_owned(),
                    line.saturating_add(start_line),
                    if line == 1 {
                        column.saturating_add(start_column)
                    } else {
                        column
                    },
                )
            });
            let result = report_exception(rt, site.name, value, &message, location);
            crate::runtime::unpin(rt);
            result
        }
        ScriptError::Terminated(_) | ScriptError::Internal(_) => Ok(()),
    }
}

/// [`report`] of an exception of the callback `callback`: it goes to the window
/// of the function's realm (Web IDL "invoke a callback function"; measured:
/// `w.setTimeout(parentFn)` reports at the parent's window).
pub(crate) fn report_callback(
    rt: &mut Runtime,
    callback: Gc<Object>,
    site: &Site<'_>,
    error: &ScriptError,
) -> VmResult<()> {
    if !rt.host_flag() {
        return report(rt, site, error);
    }
    let key = crate::state::document_of_function(rt, callback)?;
    let entered = crate::state::switch_if_other(rt, key)?;
    let result = report(rt, site, error);
    crate::state::leave(rt, entered);
    result
}

/// [`report_callback`] for the exception of a constructor that the parser
/// runs: a thrown value that is not an error object (a primitive, a
/// `DOMException`) is reported at the document's URL, line 0, column 0
/// (measured in Chromium 148, cases `parser-sync-throw-*`).
pub(crate) fn report_parser_constructor(
    rt: &mut Runtime,
    callback: Gc<Object>,
    site: &Site<'_>,
    error: &ScriptError,
) -> VmResult<()> {
    let origin = SourceLocation::new(crate::scripts::document_url(rt), 0, 0);
    if !rt.host_flag() {
        return report_with(rt, site, error, Some(origin));
    }
    let key = crate::state::document_of_function(rt, callback)?;
    let entered = crate::state::switch_if_other(rt, key)?;
    let result = report_with(rt, site, error, Some(origin));
    crate::state::leave(rt, entered);
    result
}

/// The resize observer loop error (Resize Observer §3.4 "deliver resize
/// loop error notification"): an `ErrorEvent` at the window with this
/// message, no error object, the document's URL as the file and the
/// position 0:0 (measured in Chromium 148); a console line if no listener
/// canceled it.
pub(crate) fn report_resize_loop_error(rt: &mut Runtime) -> VmResult<()> {
    let message = "ResizeObserver loop completed with undelivered notifications.";
    let location = SourceLocation::new(crate::scripts::document_url(rt), 0, 0);
    report_exception(
        rt,
        "a resize observer",
        Value::Null,
        message,
        Some(location),
    )
}

/// Reports a thrown value that did not come from a run (`reportError`, the
/// lookup of a listener's `handleEvent`).
pub(crate) fn report_value(rt: &mut Runtime, value: Value) -> VmResult<()> {
    crate::runtime::pin(rt, value);
    let message = format!("Uncaught {}", crate::runtime::thrown_value_text(rt, value));
    let location = rt.error_location(value);
    let result = report_exception(rt, "reportError", value, &message, location);
    crate::runtime::unpin(rt);
    result
}

/// Reports an error object that the host made and did not throw, at the
/// place of the running script (the failures of custom element
/// constructors, ADR 0035 section 4). Chromium's message of a
/// `DOMException` reported this way is `Uncaught ` without the exception's
/// text (measured, case `create-element-failures`); the console line has the
/// text.
pub(crate) fn report_host_error(
    rt: &mut Runtime,
    value: Value,
    dom_exception: bool,
) -> VmResult<()> {
    let location = rt.script_location();
    report_host_error_at(rt, value, dom_exception, location)
}

/// [`report_host_error`] at `location`: the parser's failures of custom
/// element constructors have the document's URL and 0:0 (measured, case
/// `parser-sync-failures`).
pub(crate) fn report_host_error_at(
    rt: &mut Runtime,
    value: Value,
    dom_exception: bool,
    location: Option<SourceLocation>,
) -> VmResult<()> {
    crate::runtime::pin(rt, value);
    let text = format!("Uncaught {}", crate::runtime::thrown_value_text(rt, value));
    let message = if dom_exception { "Uncaught " } else { &text };
    let result = report_exception_with(
        rt,
        "a custom element constructor",
        value,
        (message, &text),
        location,
    );
    crate::runtime::unpin(rt);
    result
}

/// Reports a thrown value at `location` (the error of a module graph or of
/// a module's evaluation, `scripts/modules.rs`); `name` names it in the
/// log.
pub(crate) fn report_value_at(
    rt: &mut Runtime,
    name: &str,
    value: Value,
    location: SourceLocation,
) -> VmResult<()> {
    crate::runtime::pin(rt, value);
    let message = format!("Uncaught {}", crate::runtime::thrown_value_text(rt, value));
    let result = report_exception(rt, name, value, &message, Some(location));
    crate::runtime::unpin(rt);
    result
}

/// HTML "report an exception" with the extracted error information.
fn report_exception(
    rt: &mut Runtime,
    name: &str,
    value: Value,
    message: &str,
    location: Option<SourceLocation>,
) -> VmResult<()> {
    report_exception_with(rt, name, value, (message, message), location)
}

/// [`report_exception`] with the message of the event and the text of the
/// console line.
fn report_exception_with(
    rt: &mut Runtime,
    name: &str,
    value: Value,
    (message, console): (&str, &str),
    location: Option<SourceLocation>,
) -> VmResult<()> {
    let state = state_mut(rt)?;
    let imported = state
        .worker
        .as_ref()
        .and_then(|worker| worker.import_errors.place_of(value));
    let location = imported.or(location);
    let mut not_handled = true;
    // A worker's owner gets what the worker does not handle.
    let nested = state.doc.error_reporting;
    let for_owner = state
        .worker
        .is_some()
        .then(|| WorkerError::new(message, location.as_ref()));
    // A window whose frame is gone gets no event (measured, case
    // `errors-callbacks`: a function of a removed frame reports nowhere).
    if !state.doc.error_reporting && !state.doc.retired {
        state.doc.error_reporting = true;
        // Chromium runs the microtasks of `error` listeners after the
        // report (measured), not after each listener.
        let checkpoints = std::mem::replace(&mut state.event_loop.listener_checkpoints, false);
        let fired = fire_error_unless_muted(rt, message, location, value);
        let state = state_mut(rt)?;
        state.doc.error_reporting = false;
        state.event_loop.listener_checkpoints = checkpoints;
        not_handled = match fired {
            Ok(not_handled) => not_handled,
            Err(error) => {
                // The task ended in a listener (a time or heap limit, a
                // stop), so nothing handled the exception.
                if let (Some(report), Some(worker)) = (for_owner, &mut state.worker) {
                    let errors = worker.take_reports(Some(report));
                    crate::worker_global::report_errors(rt, errors)?;
                }
                return Err(error);
            }
        };
    }
    if let (Some(error), Some(worker)) = (for_owner, &mut state_mut(rt)?.worker) {
        if nested {
            worker.hold(error);
        } else {
            let errors = worker.take_reports(not_handled.then_some(error));
            crate::worker_global::report_errors(rt, errors)?;
        }
    } else if not_handled {
        crate::runtime::report_line(rt, name, console);
    }
    check_end(rt)
}

/// Ends the script that made the report if its time is over. The text of a thrown object
/// is made without its failures (`runtime::thrown_value_text`), also if a getter of the
/// object ran until the limit: a loop of `reportError()` with such an object would reach no
/// time check of its own.
fn check_end(rt: &mut Runtime) -> VmResult<()> {
    let late = || {
        rt.deadline()
            .is_some_and(|deadline| std::time::Instant::now() >= deadline)
    };
    if crate::runtime::is_ended(rt) || late() {
        rt.check_time()?;
    }
    Ok(())
}

/// Reports the exception `error` of a worker at the global of its owner, after its
/// `Worker` did not cancel it (HTML "report an exception" with "omit error"): the event
/// has the place in the worker's script and no error object.
pub(crate) fn report_worker_error(rt: &mut Runtime, error: &WorkerError) -> VmResult<()> {
    report_exception(
        rt,
        crate::runtime::short_url(&error.filename),
        Value::Null,
        &error.message,
        Some(error.location()),
    )
}

/// [`fire_error`]; in a worker the event has no details if the error is one of a script of
/// another origin (HTML "muted errors"), or of code that such a script made from a string. A
/// page's scripts of other origins are not muted yet.
fn fire_error_unless_muted(
    rt: &mut Runtime,
    message: &str,
    location: Option<SourceLocation>,
    error: Value,
) -> VmResult<bool> {
    if let Some(script) = location.as_ref().and_then(|place| place.script)
        && crate::worker_global::is_worker(rt)
        && crate::scripts::module_map::is_muted(rt, script)?
    {
        return fire_error(rt, "Script error.", None, Value::Null);
    }
    fire_error(rt, message, location, error)
}

/// Fires the `error` event at the window; false if a listener canceled it.
fn fire_error(
    rt: &mut Runtime,
    message: &str,
    location: Option<SourceLocation>,
    error: Value,
) -> VmResult<bool> {
    let location = location.unwrap_or(SourceLocation::new(String::new(), 0, 0));
    let extra = Extra::Error {
        message: message.to_owned(),
        filename: location.name,
        lineno: location.line,
        colno: location.column,
        error,
    };
    fire_at_window(rt, "error", g::ERROR_EVENT, extra)
}

/// Fires `unhandledrejection` for a promise; a console line if no listener
/// canceled it.
pub(crate) fn report_rejection(rt: &mut Runtime, promise: Value, reason: Value) -> VmResult<()> {
    let Value::Object(object) = promise else {
        return Ok(());
    };
    if crate::state::state(rt)?.doc.retired {
        // A window whose frame is gone gets no event (measured).
        return Ok(());
    }
    let extra = Extra::PromiseRejection {
        promise: object,
        reason,
    };
    let event_loop = &mut state_mut(rt)?.event_loop;
    // A task that the engine runs while no script runs: microtasks run
    // after each listener (HTML "clean up after running a callback").
    let checkpoints = std::mem::replace(&mut event_loop.listener_checkpoints, true);
    let fired = fire_at_window(rt, "unhandledrejection", g::PROMISE_REJECTION_EVENT, extra);
    state_mut(rt)?.event_loop.listener_checkpoints = checkpoints;
    if fired? {
        let text = format!(
            "Uncaught (in promise) {}",
            crate::runtime::thrown_value_text(rt, reason)
        );
        crate::runtime::report_line(rt, "a promise", &text);
    }
    check_end(rt)
}

/// Fires a trusted, cancelable event that does not bubble at the window;
/// false if a listener canceled it.
fn fire_at_window(
    rt: &mut Runtime,
    kind: &str,
    class: swb_js::ClassId,
    extra: Extra,
) -> VmResult<bool> {
    let result = crate::state::window_proxy(rt)
        .and_then(|window| crate::events::fire_at_object(rt, window, class, kind, true, extra));
    match result {
        Err(VmError::Throw(_) | VmError::Raise { .. }) => Ok(true),
        other => other,
    }
}
