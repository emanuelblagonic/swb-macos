//! `importScripts()` of a classic worker (HTML "import scripts into worker global scope",
//! <https://html.spec.whatwg.org/multipage/workers.html#importing-scripts-and-libraries>; ADR
//! 0057 sections 1 and 5). Measured in Chromium 148, `tools/probes/workers-network.json`:
//!
//! - All URLs are parsed before the first script loads: `SyntaxError`.
//! - Each script loads, runs and then the next one loads. A script that does not come, or that
//!   is no script, gives `NetworkError`; the ones before it have run.
//! - The worker's thread waits for each script ([`crate::EngineHost::import_script`]): no task, no
//!   timer and no microtask runs meanwhile, also not between two scripts.
//! - An exception of the script goes to the caller. The caller gets a `NetworkError` instead for a
//!   script of another origin ("muted errors"), also for its compile errors. Later errors of
//!   functions of such a script are `Script error.` for the `error` event of the worker, and
//!   whole for the `Worker` ([`crate::scripts::module_map::is_muted`]).
//! - The name of a script in error reports is the URL that was asked for, also after a redirect;
//!   whether it is muted depends on the URL of the response.
//! - A compile error has its place in the imported script ([`ImportErrors`]).

use std::any::Any;
use std::fmt;

use swb_js::{Gc, Object, Runtime, ScriptError, SourceLocation, Tracer, Value, VmError};

use crate::bindings::{self as b, Cx, Exception};
use crate::state::{engine_mut, state, state_mut};

/// A script of `importScripts()` from the engine.
pub struct ImportedScript {
    /// The resource timing of the response.
    pub timing: Option<Box<swb_net::Timing>>,
    /// The text.
    pub source: String,
    /// True if the script came from another origin: its errors are muted.
    pub muted: bool,
    /// What the engine counts for the text. Its drop gives that back.
    pub held: Box<dyn Any>,
}

impl fmt::Debug for ImportedScript {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImportedScript")
            .field("muted", &self.muted)
            .finish_non_exhaustive()
    }
}

/// The answer of [`crate::EngineHost::import_script`].
#[derive(Debug)]
pub enum ScriptImport {
    /// The script.
    Script(ImportedScript),
    /// It did not come, or is no script.
    Failed,
    /// The worker was told to end.
    Ended,
}

/// The place of the last compile error that `importScripts()` threw: the error object has the
/// place of the call.
#[derive(Debug, Default)]
pub(crate) struct ImportErrors(Option<(Gc<Object>, SourceLocation)>);

impl ImportErrors {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some((object, _)) = &self.0 {
            tracer.object(*object);
        }
    }

    /// The place of `value`, if it is the last compile error.
    pub(crate) fn place_of(&self, value: Value) -> Option<SourceLocation> {
        let (object, place) = self.0.as_ref()?;
        (value == Value::Object(*object)).then(|| place.clone())
    }
}

/// `importScripts(...urls)`.
pub(crate) fn import_scripts(cx: &mut Cx<'_>, urls: &[String]) -> b::Result<()> {
    if state(cx.rt)?
        .worker
        .as_ref()
        .is_some_and(|worker| worker.module)
    {
        return Err(Exception::type_error(
            "Module scripts don't support importScripts().",
        ));
    }
    let mut parsed = Vec::with_capacity(urls.len());
    for url in urls {
        parsed.push(engine_mut(cx.rt)?.parse_url(url).ok_or_else(|| {
            Exception::dom("SyntaxError", format!("The URL '{url}' is invalid."))
        })?);
    }
    for url in parsed {
        import_script(cx.rt, &url)?;
    }
    Ok(())
}

fn network_error(url: &str) -> Exception {
    Exception::dom(
        "NetworkError",
        format!("The script at '{url}' failed to load."),
    )
}

/// The resource timing entry of an import (`initiatorType` `other`, as
/// Chromium).
fn record_entry(
    rt: &mut Runtime,
    url: &str,
    start: f64,
    timing: Option<Box<swb_net::Timing>>,
) -> b::Result<()> {
    crate::performance::resource::record(
        rt,
        crate::ResourceLoad {
            name: url.to_owned(),
            initiator: "other",
            start,
            render_blocking: false,
            timing,
        },
    )?;
    Ok(())
}

/// Loads the script at `url` and runs it.
fn import_script(rt: &mut Runtime, url: &str) -> b::Result<()> {
    let script = crate::workers::script_of(rt, url)?;
    let start = state(rt)?.doc.clock.page_now();
    let ImportedScript {
        source,
        muted,
        held,
        timing: _,
    } = match engine_mut(rt)?.import_script(url, script) {
        ScriptImport::Script(mut script) => {
            record_entry(rt, url, start, script.timing.take())?;
            script
        }
        ScriptImport::Failed => {
            record_entry(rt, url, start, None)?;
            return Err(network_error(url));
        }
        ScriptImport::Ended => {
            crate::workers::check_ended(rt)?;
            return Err(network_error(url));
        }
    };
    let realm = crate::state::doc_realm(rt)?;
    let number = crate::scripts::module_map::script_number(rt, url, muted)?;
    let run = rt.eval_named_at(realm, &source, url, (0, 0), Some(number));
    let Err(error) = run else {
        return Ok(());
    };
    let thrown = match error {
        ScriptError::Terminated(termination) => VmError::Terminated(termination),
        ScriptError::Internal(error) => VmError::Internal(error),
        _ if muted => {
            rt.clear_throw_location();
            return Err(network_error(url));
        }
        ScriptError::Uncaught { .. } => VmError::Throw(rt.last_value()),
        ScriptError::Compile {
            kind,
            message,
            offset,
        } => {
            let (line, column) = Runtime::source_location(&source, offset);
            let message =
                format!("Failed to execute 'importScripts' on 'WorkerGlobalScope': {message}");
            let object = rt.new_error(kind, &message)?;
            let place = SourceLocation::new(url.to_owned(), line, column);
            if let Some(worker) = &mut state_mut(rt)?.worker {
                worker.import_errors = ImportErrors(Some((object, place)));
            }
            VmError::Throw(object.into())
        }
    };
    drop((source, held));
    Err(thrown.into())
}
