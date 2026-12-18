//! The root module of a module worker (HTML "run a worker" with a module script, "fetch a module
//! worker script graph",
//! <https://html.spec.whatwg.org/multipage/workers.html#run-a-worker>; ADR 0057 section 4 and 13).
//!
//! The engine fetched the root's text. Here it is parsed, put into the module map under its URL
//! (a module that imports the root gets the same record), and its graph loads like that of an
//! `import()`: the descendants come through [`crate::EngineHost::fetch_module_script`] and
//! the loop of the worker, which makes a task of each arrival ([`text_arrived`]). When the graph
//! is complete, a task links and evaluates the root, and the worker's port starts to deliver as
//! soon as the evaluation returns, also if a top-level `await` is still waiting (measured, case
//! `module-worker-timing` of `tools/probes/workers-graphs.json`).
//!
//! A module that does not fetch, parse, resolve or link gives the owner an `error` event without
//! details, and the worker ends (measured, case `module-worker-errors`). An exception of the
//! evaluation is an error of the worker as in a classic script, and the worker goes on.

use std::any::Any;
use std::fmt;

use swb_js::{Module, PromiseStatus, Runtime, ScriptError, Value, VmResult};

use super::module_map::{self, GraphOwner, Options, map_mut};
use super::{FetchedScript, modules};
use crate::event_loop::{Task, queue_task};
use crate::message_port::{WorkerReport, worker_ends};
use crate::runtime::task_error;
use crate::state::{engine_mut, state_mut};

/// The text of a module that the engine fetched for the worker, with what the engine counts for
/// it: dropped when the module is parsed.
pub(crate) struct ModuleText {
    script: Option<FetchedScript>,
    held: Box<dyn Any>,
}

impl ModuleText {
    pub(crate) fn new(script: Option<FetchedScript>, held: Box<dyn Any>) -> ModuleText {
        ModuleText { script, held }
    }
}

impl fmt::Debug for ModuleText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModuleText")
            .field("script", &self.script.as_ref().map(|s| &s.url))
            .finish_non_exhaustive()
    }
}

/// The worker cannot run: its owner gets an `error` event, and it ends.
fn fail(rt: &mut Runtime, why: &str) -> VmResult<()> {
    log::warn!(
        "the module worker {} does not run: {why}",
        engine_mut(rt)?.url()
    );
    worker_ends::report(rt, WorkerReport::Failed)?;
    if let Some(worker) = &mut state_mut(rt)?.worker {
        worker.close();
    }
    Ok(())
}

/// Parses the root `source` at `url` and starts to load its graph.
pub(crate) fn start(rt: &mut Runtime, source: &str, url: &str) -> VmResult<()> {
    if let Some(worker) = &mut state_mut(rt)?.worker {
        worker.module = true;
    }
    let options = Options::default();
    match module_map::parse_inline(rt, source, (url, (0, 0)), url, options)? {
        Ok(root) => {
            module_map::insert_root(rt, url, root)?;
            start_graph(rt, root)
        }
        Err(_) => fail(rt, "a syntax error"),
    }
}

/// Loads the graph of `root`: the link comes in a task when it is complete.
fn start_graph(rt: &mut Runtime, root: Module) -> VmResult<()> {
    let promise = rt.load_requested_modules(root)?;
    match rt.promise_settlement(promise) {
        Some((PromiseStatus::Fulfilled, _)) => graph_loaded(rt, root, None),
        Some((PromiseStatus::Rejected, error)) => graph_loaded(rt, root, Some(error)),
        _ => super::module_hooks::react_to_graph(rt, promise, GraphOwner::Worker, root),
    }
}

/// The load of the graph ended: the link runs in a task ([`Task::WorkerModuleReady`]).
pub(super) fn graph_loaded(rt: &mut Runtime, root: Module, error: Option<Value>) -> VmResult<()> {
    map_mut(rt)?.worker_graph = Some((root, error));
    queue_task(rt, Task::WorkerModuleReady)
}

/// [`Task::WorkerModuleReady`]: links and evaluates the root, or fails.
pub(crate) fn run_ready(rt: &mut Runtime) -> Result<(), ScriptError> {
    let Some((root, error)) = map_mut(rt).map_err(task_error)?.worker_graph.take() else {
        return Ok(());
    };
    if error.is_some() {
        return fail(rt, "a module of its graph did not load").map_err(task_error);
    }
    match rt.link(root) {
        Ok(()) => {}
        Err(ScriptError::Uncaught { .. }) => {
            return fail(rt, "its graph does not link").map_err(task_error);
        }
        Err(error) => return Err(error),
    }
    let name = engine_mut(rt).map_err(task_error)?.url();
    // The port starts when the evaluation returns, also if it is not over.
    let evaluated = modules::evaluate(rt, root, &name);
    worker_ends::start_inside(rt).map_err(task_error)?;
    evaluated
}

/// The text of the module fetch `id` arrived ([`Task::WorkerModuleText`]), or the fetch failed.
pub(crate) fn text_arrived(rt: &mut Runtime, id: u64) -> VmResult<()> {
    let Some(text) = state_mut(rt)?
        .worker
        .as_mut()
        .and_then(|worker| worker.module_texts.remove(&id))
    else {
        return Ok(());
    };
    let ModuleText { script, held } = text;
    let steps = module_map::fetched(rt, id, script);
    drop(held);
    // A worker has no script elements: nothing waits for the steps.
    steps.map(drop)
}
