//! The event loop of an agent (HTML §8.1.7,
//! <https://html.spec.whatwg.org/multipage/webappapis.html#event-loops>;
//! ADR 0028 section 7): the task queue, the microtask checkpoint, the
//! notification of rejected promises and the cleanup of finalization
//! registries. The timers are in `timers.rs`, the error reports in
//! `errors.rs`, and the runtime runs the tasks (`runtime.rs`). A task belongs
//! to a document: it runs with that document as the current one.
//!
//! The queue orders every task by its due time in page time and then by
//! the order of queuing. A timer is due when its timeout has passed; any
//! other task is due when it is queued. So a task that is queued at time
//! `t` runs after the timers that were due at `t` and were scheduled
//! before it, which is the order that Chromium shows (measured: the
//! `unhandledrejection` notification of a task runs after the `setTimeout(0)`
//! timers that the task scheduled, and before a `setTimeout(1)` timer).
//!
//! The microtask checkpoint runs the job queue to the end; an exception of
//! a job is reported and the next job runs. At its end the promises that
//! were rejected without a handler are noted, and one task fires
//! `unhandledrejection` for them (HTML "notify about rejected promises").
//! The checkpoint also runs after each listener of an event that the
//! engine fires while no script runs (HTML "clean up after running a
//! callback"); not for the `error` event of an exception report, where
//! Chromium runs the microtasks only after all listeners (measured).

use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use swb_dom::NodeId;

use swb_js::{Gc, Object, Runtime, ScriptError, Tracer, Value, VmError, VmResult};

use crate::generated::types::{BlobCallback, FunctionStringCallback};
use crate::state::{DocKey, state, state_mut};

/// A task of the event loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Task {
    /// A timer of `setTimeout` or `setInterval`: its id and its unique
    /// handle (the sequence number of its queue entry).
    Timer { id: i32, handle: u64 },
    /// Fire `unhandledrejection` for the noted promises.
    NotifyRejections,
    /// Give the entries that were queued to the `PerformanceObserver`
    /// objects (HTML "queue a `PerformanceObserver` task").
    PerformanceObservers,
    /// The resource timing buffer is full (Resource Timing "fire a buffer
    /// full event").
    PerformanceBufferFull,
    /// Give the queued entries to the `IntersectionObserver` objects (HTML
    /// "queue an intersection observer task").
    IntersectionObservers,
    /// The `timeout` of an idle callback is over: run it if it still
    /// waits (`requestIdleCallback`).
    IdleTimeout(u32),
    /// The WebGL context of the canvas was lost: fire `webglcontextlost`
    /// (WebGL 1 §5.15.2; `webgl/`).
    #[cfg(feature = "webgl")]
    WebGlContextLost(crate::webgl::Owner),
    /// The page canceled `webglcontextlost`: restore the context of the
    /// canvas and fire `webglcontextrestored` (WebGL 1 §5.15.3; `webgl/`).
    #[cfg(feature = "webgl")]
    WebGlContextRestore(crate::webgl::Owner),
    /// Settle a call that waits for its own task, such as `toBlob()`
    /// ([`run_waiting`]): its id in [`EventLoop::waiting`].
    Waiting(u64),
    /// Run the cleanup of a finalization registry.
    FinalizationCleanup,
    /// The time of an `AbortSignal.timeout()` signal is over (`abort.rs`).
    AbortTimeout(u64),
    /// The `timeout` of an `XMLHttpRequest` is over (`xhr.rs`): the request
    /// id.
    XhrTimeout(u64),
    /// A request that did not go to the network (a Blob URL, a refused
    /// request) completes (`fetch/mod.rs`): its id.
    LocalFetch(u64),
    /// A step of a read of a whole body (`text()`, `json()` and the others of
    /// the Body mixin, `fetch/consume.rs`): the id of the read.
    BodyRead(u64),
    /// The next part of a `fetch()` body arrived, or the virtual clock shows
    /// the next part of a staged body (the networking task source,
    /// `fetch/network.rs`): the tag of the body.
    BodyPart(u64),
    /// The next event of the databases (`indexed_db.rs`).
    IndexedDb,
    /// A call of `WebAssembly.compile()`, `instantiate()` or their streaming
    /// versions compiles or instantiates its module (`wasm/module.rs`).
    WebAssembly(u64),
    /// The next event of a `WebSocket` (`web_socket.rs`): its place in the table.
    Socket(u64),
    /// The next event of an `EventSource`, or the end of the time before its
    /// next connection (`event_source.rs`): its place in the table.
    EventSource { id: u64, reconnect: bool },
    /// A step of a `FileReader` read (`file_api/reader.rs`): `finish` false
    /// fires `loadstart`, true the rest.
    FileReader {
        id: u64,
        generation: u64,
        finish: bool,
    },
    /// Let the parser go on after a wait (`document_load.rs`).
    ParserResume,
    /// The HTML "focus fixup rule" after a task that read the layout: the
    /// focused element that the page no longer shows loses the focus
    /// (`html/focus.rs`, `ScriptRuntime::fix_up_focus`).
    FocusFixup,
    /// Fire the waiting `select` and `selectionchange` events of text
    /// controls.
    SelectionEvents,
    /// Fire `error` at a script element whose `src` is empty or not a URL
    /// (HTML "queue an element task").
    ScriptErrorEvent(NodeId),
    /// The fetch of a script element's script failed at once.
    ScriptFetchFailed(NodeId),
    /// The module fetch of a `link rel=modulepreload` ended: fire `load` or
    /// `error` (`error` true) at the element (`scripts/preload.rs`).
    LinkEvent {
        /// The `link` element.
        node: NodeId,
        /// True for `error`.
        error: bool,
    },
    /// The module script of an element is ready without a fetch: an inline
    /// module, or a URL that the module map already has (HTML "fetch an
    /// inline module script graph", "fetch a single module script").
    ModuleReady(NodeId),
    /// An `import()` of a module that the module map has gets its answer
    /// (the engine's token; `scripts/module_hooks.rs`).
    ModuleImport(u32),
    /// The text of a module that a worker fetched arrived: the module map's fetch (the id of
    /// [`crate::EngineHost::fetch_module_script`]) gets it.
    WorkerModuleText(u64),
    /// The graph of a module worker's root loaded: its link and evaluation.
    WorkerModuleReady,
    /// Run the script of a `javascript:` URL that a link or a form
    /// navigates to (HTML "navigate to a javascript: URL" queues a task).
    JavascriptUrl(String),
    /// Fire `hashchange` at the window after a navigation to a fragment
    /// (HTML "navigate to a fragment" queues a global task).
    HashChange {
        /// `oldURL`.
        old_url: String,
        /// `newURL`.
        new_url: String,
    },
    /// Deliver the first message that waits for the window of the task's document
    /// (the posted message task source, `messaging.rs`).
    Message,
    /// Deliver the next message of the `MessagePort` with this id (the posted
    /// message task source of a port, `message_port.rs`).
    PortMessage(u64),
    /// Fire the first `storage` event that waits for the window of the task's document
    /// (`storage_events.rs`).
    Storage,
    /// Fire `toggle` at a popover (HTML "queue a popover toggle event task",
    /// the DOM manipulation task source; `html/popover.rs`): the element and
    /// the serial of its toggle task.
    Toggle {
        /// The element.
        node: NodeId,
        /// The serial; a later change of the element replaces the task.
        serial: u64,
    },
    /// Fire `toggle` at a dialog (HTML "queue a dialog toggle event task",
    /// the DOM manipulation task source; `html/dialog.rs`).
    DialogToggle {
        /// The dialog.
        node: NodeId,
        /// The serial; a later change of the dialog replaces the task.
        serial: u64,
    },
    /// Fire `close` at a dialog (HTML "close the dialog", the user
    /// interaction task source; `html/dialog.rs`).
    DialogClose(NodeId),
    /// A task of the text tracks (`text_tracks.rs`): `addtrack`, `change`,
    /// `load` of a `track` element, the start of its fetch.
    TextTrack(crate::text_tracks::TrackTask),
}

impl Task {
    /// The node that the task names.
    fn node(&self) -> Option<NodeId> {
        match *self {
            Task::ScriptErrorEvent(node)
            | Task::ScriptFetchFailed(node)
            | Task::LinkEvent { node, .. }
            | Task::ModuleReady(node)
            | Task::Toggle { node, .. }
            | Task::DialogToggle { node, .. }
            | Task::DialogClose(node) => Some(node),
            Task::TextTrack(task) => task.node(),
            #[cfg(feature = "webgl")]
            Task::WebGlContextLost(owner) | Task::WebGlContextRestore(owner) => owner.node(),
            // Exhaustive: a new task with a node must be in the list above.
            Task::Timer { .. }
            | Task::NotifyRejections
            | Task::PerformanceObservers
            | Task::PerformanceBufferFull
            | Task::IntersectionObservers
            | Task::IdleTimeout(_)
            | Task::Waiting(_)
            | Task::FinalizationCleanup
            | Task::AbortTimeout(_)
            | Task::XhrTimeout(_)
            | Task::LocalFetch(_)
            | Task::BodyRead(_)
            | Task::BodyPart(_)
            | Task::IndexedDb
            | Task::WebAssembly(_)
            | Task::Socket(_)
            | Task::EventSource { .. }
            | Task::FileReader { .. }
            | Task::ParserResume
            | Task::FocusFixup
            | Task::SelectionEvents
            | Task::ModuleImport(_)
            | Task::WorkerModuleText(_)
            | Task::WorkerModuleReady
            | Task::JavascriptUrl(_)
            | Task::HashChange { .. }
            | Task::Message
            | Task::PortMessage(_)
            | Task::Storage => None,
        }
    }
}

/// A due time in page time (milliseconds), ordered as a number.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Due(pub(crate) f64);

impl PartialEq for Due {
    fn eq(&self, other: &Due) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Due {}

impl PartialOrd for Due {
    fn partial_cmp(&self, other: &Due) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Due {
    fn cmp(&self, other: &Due) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// The key of a task in the queue: the due time, then the sequence number.
pub(crate) type TaskKey = (Due, u64);

/// The tasks of an agent, by due time and order of queuing. Each task
/// belongs to the document that was the current one when it was queued.
#[derive(Debug, Default)]
pub(crate) struct TaskQueue {
    queue: BTreeMap<TaskKey, (DocKey, Task)>,
    /// The timers of scripts, apart from the other tasks: those can run without them.
    timers: BTreeMap<TaskKey, (DocKey, Task)>,
    /// True while the timers wait whatever their due times.
    timers_held: bool,
    /// The sequence counter, which the runtimes of a page share (ADR 0031
    /// section 6): tasks of different runtimes run in the order of queuing.
    next_seq: Rc<Cell<u64>>,
    /// The current document (the binding state keeps it up to date).
    document: DocKey,
}

impl TaskQueue {
    /// Sets the document of the tasks that are queued from now on.
    pub(crate) fn set_document(&mut self, document: DocKey) {
        self.document = document;
    }

    /// Shares the sequence counter of the page.
    pub(crate) fn set_counter(&mut self, counter: Rc<Cell<u64>>) {
        self.next_seq = counter;
    }

    /// The sequence number that the next task gets.
    pub(crate) fn next_seq(&self) -> u64 {
        self.next_seq.get()
    }

    /// Takes a sequence number from the counter of the page.
    pub(crate) fn take_seq(&mut self) -> u64 {
        let seq = self.next_seq.get();
        self.next_seq.set(seq + 1);
        seq
    }

    /// Queues `task` to run at page time `due`; returns its key.
    pub(crate) fn push(&mut self, due: f64, task: Task) -> TaskKey {
        let seq = self.take_seq();
        let key = (Due(due), seq);
        let document = self.document;
        self.queue_of(&task).insert(key, (document, task));
        key
    }

    fn queue_of(&mut self, task: &Task) -> &mut BTreeMap<TaskKey, (DocKey, Task)> {
        if matches!(task, Task::Timer { .. }) {
            &mut self.timers
        } else {
            &mut self.queue
        }
    }

    /// Lets the timers wait, or go on.
    pub(crate) fn hold_timers(&mut self, held: bool) {
        self.timers_held = held;
    }

    /// The key of the first task.
    fn first(&self) -> Option<TaskKey> {
        let task = self.queue.first_key_value().map(|(key, _)| *key);
        let timer = self.timers.first_key_value().map(|(key, _)| *key);
        match (task, timer.filter(|_| !self.timers_held)) {
            (Some(task), Some(timer)) => Some(task.min(timer)),
            (task, timer) => task.or(timer),
        }
    }

    /// Queues `task` at a place that [`TaskQueue::take_seq`] reserved earlier, with the due
    /// time `due` of then: the task goes before the tasks that were queued after the
    /// reservation (the focus fixup task: it runs before the timers that the task that
    /// caused it queued).
    pub(crate) fn push_reserved(&mut self, due: f64, seq: u64, task: Task) {
        self.push_for(self.document, due, seq, task);
    }

    /// Queues `task` of the document `document` at the place that the due time `due` and
    /// the number `seq` ([`TaskQueue::take_seq`]) give.
    pub(crate) fn push_for(&mut self, document: DocKey, due: f64, seq: u64, task: Task) -> TaskKey {
        let key = (Due(due), seq);
        self.queue_of(&task).insert(key, (document, task));
        key
    }

    /// The nodes of the document `document` that the waiting tasks name.
    pub(crate) fn nodes(&self, document: DocKey) -> impl Iterator<Item = NodeId> {
        self.queue
            .values()
            .filter(move |(key, _)| *key == document)
            .filter_map(|(_, task)| task.node())
    }

    /// Removes the task of `key` (a cleared timer).
    pub(crate) fn remove(&mut self, key: TaskKey) {
        if self.timers.remove(&key).is_none() {
            self.queue.remove(&key);
        }
    }

    /// The due time of the first task.
    pub(crate) fn next_due(&self) -> Option<f64> {
        self.first().map(|(due, _)| due.0)
    }

    /// The key of the first task: its due time and its sequence number.
    pub(crate) fn next_key(&self) -> Option<(f64, u64)> {
        self.first().map(|(due, seq)| (due.0, seq))
    }

    /// Takes the first task if it is due at `now` and comes before `before`
    /// (the first task of another runtime), with its document.
    pub(crate) fn pop_due(
        &mut self,
        now: f64,
        before: Option<(f64, u64)>,
    ) -> Option<(DocKey, Task)> {
        let key @ (due, seq) = self.first()?;
        if due.0 > now {
            return None;
        }
        if let Some((other_due, other_seq)) = before
            && (due, seq) > (Due(other_due), other_seq)
        {
            return None;
        }
        self.timers.remove(&key).or_else(|| self.queue.remove(&key))
    }
}

/// The state of the event loop in the binding state.
#[derive(Debug, Default)]
pub(crate) struct EventLoop {
    pub(crate) tasks: TaskQueue,
    /// The timer nesting level of the running task: the level of a timer
    /// task while it and its microtasks run (Chromium keeps it in the
    /// microtasks; measured), 0 for other tasks.
    pub(crate) nesting: u32,
    /// HTML "performing a microtask checkpoint".
    pub(crate) performing_checkpoint: bool,
    /// True while the engine dispatches an event: a checkpoint runs after
    /// each listener.
    pub(crate) listener_checkpoints: bool,
    /// HTML "about-to-be-notified rejected promises list".
    pub(crate) about_to_notify: Vec<(Value, u32)>,
    /// True while a [`Task::NotifyRejections`] waits in the queue.
    pub(crate) notify_queued: bool,
    /// True while a [`Task::FinalizationCleanup`] waits in the queue.
    pub(crate) cleanup_queued: bool,
    /// True while a [`Task::FocusFixup`] waits in the queue.
    pub(crate) focus_fixup_queued: bool,
    /// The promises of evaluations that wait for their settlement.
    pub(crate) evaluations: Vec<(u64, Value)>,
    pub(crate) next_evaluation: u64,
    /// The calls that wait for their task, with the results that they give.
    waiting: HashMap<u64, (Waiting, Value)>,
    next_waiting: u64,
}

/// What a call settles with its result in a later task.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Waiting {
    /// The callback of `toBlob()`.
    Blob(BlobCallback),
    /// The callback of `DataTransferItem.getAsString()`.
    Text(FunctionStringCallback),
    /// The pending promise of `convertToBlob()`.
    Promise(Gc<Object>),
}

impl Waiting {
    /// The object that the call holds.
    fn object(self) -> Gc<Object> {
        match self {
            Waiting::Blob(callback) => callback.0,
            Waiting::Text(callback) => callback.0,
            Waiting::Promise(promise) => promise,
        }
    }
}

/// Queues the task that settles `waiting` with `result`, due at `due` (page time).
pub(crate) fn queue_waiting(
    rt: &mut Runtime,
    due: f64,
    waiting: Waiting,
    result: Value,
) -> VmResult<()> {
    let event_loop = &mut state_mut(rt)?.event_loop;
    let id = event_loop.next_waiting;
    event_loop.next_waiting += 1;
    event_loop.waiting.insert(id, (waiting, result));
    event_loop.tasks.push(due, Task::Waiting(id));
    Ok(())
}

/// The task of [`queue_waiting`]: calls the callback with the result, or resolves the
/// promise. An exception is reported.
pub(crate) fn run_waiting(rt: &mut Runtime, id: u64) -> Result<(), ScriptError> {
    let Ok(state) = state_mut(rt) else {
        return Ok(());
    };
    let Some((waiting, result)) = state.event_loop.waiting.remove(&id) else {
        return Ok(());
    };
    crate::bindings::keep(rt, Value::Object(waiting.object()));
    crate::bindings::keep(rt, result);
    let (callback, name) = match waiting {
        Waiting::Blob(callback) => (callback.0, "a toBlob callback"),
        Waiting::Text(callback) => (callback.0, "a getAsString callback"),
        Waiting::Promise(promise) => {
            return rt
                .resolve_pending_promise(promise, result)
                .map_err(crate::runtime::task_error);
        }
    };
    match rt.call_function(Value::Object(callback), Value::Undefined, &[result]) {
        Ok(_) => Ok(()),
        Err(error @ (ScriptError::Terminated(_) | ScriptError::Internal(_))) => Err(error),
        Err(error) => {
            let site = crate::errors::Site::named(name);
            crate::errors::report_callback(rt, callback, &site, &error)
                .map_err(crate::runtime::task_error)
        }
    }
}

impl EventLoop {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        for (value, _) in &self.about_to_notify {
            tracer.value(*value);
        }
        for (_, value) in &self.evaluations {
            tracer.value(*value);
        }
        for (waiting, result) in self.waiting.values() {
            tracer.object(waiting.object());
            tracer.value(*result);
        }
    }
}

/// The page time now, from the document's clock.
pub(crate) fn page_now(rt: &Runtime) -> f64 {
    state(rt).map_or(0.0, |s| s.doc.clock.page_now())
}

/// Queues a task that is due now.
pub(crate) fn queue_task(rt: &mut Runtime, task: Task) -> VmResult<()> {
    let now = page_now(rt);
    state_mut(rt)?.event_loop.tasks.push(now, task);
    Ok(())
}

/// HTML "perform a microtask checkpoint": runs the jobs to the end,
/// reports their exceptions, and notes the rejected promises without a
/// handler. Does nothing while script runs (a nested checkpoint) or while
/// a checkpoint runs. A termination drops the remaining jobs and is
/// returned.
pub(crate) fn microtask_checkpoint(rt: &mut Runtime) -> Result<(), ScriptError> {
    if rt.stack_depths().0 > 0 {
        return Ok(());
    }
    let Ok(state) = state_mut(rt) else {
        return Ok(());
    };
    if state.event_loop.performing_checkpoint {
        return Ok(());
    }
    state.event_loop.performing_checkpoint = true;
    // Records that the engine queued while no script ran (the parser).
    let result = match crate::mutation_observer::after_call(rt) {
        Ok(()) => run_jobs(rt),
        Err(error) => {
            // As in `run_jobs`: the queued jobs (also the mutation observer
            // microtask that `after_call` queued before the time check)
            // would run in the next task without its time.
            rt.clear_jobs();
            jobs_cleared(rt);
            Err(crate::runtime::task_error(error))
        }
    };
    if let Ok(state) = state_mut(rt) {
        state.event_loop.performing_checkpoint = false;
    }
    // The WebGL records of the task go to the GPU process (ADR 0060
    // section 3: one flush per task).
    #[cfg(feature = "webgl")]
    crate::webgl::end_of_task(rt);
    crate::indexed_db::clean_up(rt);
    result?;
    note_rejections(rt).map_err(crate::runtime::task_error)
}

/// The job queue was cleared (a termination): the microtasks of the mutation
/// observers and of the backup element queue are gone.
fn jobs_cleared(rt: &mut Runtime) {
    crate::mutation_observer::jobs_cleared(rt);
    crate::custom_elements::reactions::jobs_cleared(rt);
}

/// Runs the jobs until the queue is empty; reports each exception.
fn run_jobs(rt: &mut Runtime) -> Result<(), ScriptError> {
    loop {
        match rt.run_jobs() {
            Ok(()) => return Ok(()),
            Err(error @ (ScriptError::Terminated(_) | ScriptError::Internal(_))) => {
                // The jobs that are left would run in the next task without
                // its time.
                rt.clear_jobs();
                jobs_cleared(rt);
                return Err(error);
            }
            Err(error) => {
                if let Err(error) = report_job_error(rt, &error) {
                    rt.clear_jobs();
                    jobs_cleared(rt);
                    return Err(crate::runtime::task_error(error));
                }
            }
        }
    }
}

/// Reports the exception of a microtask at the window of its function.
fn report_job_error(rt: &mut Runtime, error: &ScriptError) -> VmResult<()> {
    let entered = match rt.take_failed_job_realm() {
        Some(realm) => crate::state::enter_realm(rt, realm)?,
        None => crate::state::NO_SWITCH,
    };
    let result = crate::errors::report(rt, &crate::errors::Site::JOB, error);
    crate::state::leave(rt, entered);
    result
}

/// The end of a checkpoint: notes the promises that the tracker reported
/// and queues the task that notifies about them.
fn note_rejections(rt: &mut Runtime) -> VmResult<()> {
    let rejected = rt.take_unhandled_rejections_by_realm();
    if rejected.is_empty() {
        return Ok(());
    }
    let now = page_now(rt);
    let event_loop = &mut state_mut(rt)?.event_loop;
    event_loop.about_to_notify.extend(rejected);
    if !event_loop.notify_queued {
        event_loop.notify_queued = true;
        event_loop.tasks.push(now, Task::NotifyRejections);
    }
    Ok(())
}

/// The checkpoint after a listener that the engine called (HTML "clean up
/// after running a callback"): only while the engine dispatches and no
/// script runs. A termination goes up.
pub(crate) fn after_listener(rt: &mut Runtime) -> VmResult<()> {
    if !state(rt)?.event_loop.listener_checkpoints {
        return Ok(());
    }
    match microtask_checkpoint(rt) {
        Err(ScriptError::Terminated(termination)) => Err(VmError::Terminated(termination)),
        Err(ScriptError::Internal(error)) => Err(VmError::Internal(error)),
        _ => Ok(()),
    }
}

/// Queues a cleanup task if a finalization registry waits for one (HTML
/// `HostEnqueueFinalizationRegistryCleanupJob`: a task on the JavaScript
/// engine task source).
pub(crate) fn queue_finalization_cleanup(rt: &mut Runtime) -> VmResult<()> {
    if rt.pending_finalization_cleanups() == 0 || state(rt)?.event_loop.cleanup_queued {
        return Ok(());
    }
    state_mut(rt)?.event_loop.cleanup_queued = true;
    queue_task(rt, Task::FinalizationCleanup)
}

/// Puts the rejected promises of each window together, in the order of their
/// rejection (HTML has one list per window; measured, case
/// `errors-promises-grouped`). The windows come in the order of their first
/// rejection; their order in Chromium varies from run to run.
fn group_by_window(list: &mut [(Value, u32)]) {
    let mut rank: HashMap<u32, usize> = HashMap::new();
    for &(_, realm) in list.iter() {
        let next = rank.len();
        rank.entry(realm).or_insert(next);
    }
    list.sort_by_key(|(_, realm)| rank.get(realm).copied());
}

/// Runs the task that notifies about rejected promises: an
/// `unhandledrejection` event per promise that still has no handler, and a
/// console line if no listener canceled it.
pub(crate) fn notify_rejections(rt: &mut Runtime) -> VmResult<()> {
    let event_loop = &mut state_mut(rt)?.event_loop;
    event_loop.notify_queued = false;
    let mut list = std::mem::take(&mut event_loop.about_to_notify);
    if rt.host_flag() {
        group_by_window(&mut list);
    }
    // The list is no longer traced: keep the promises in the task's scope.
    for &(promise, _) in &list {
        crate::bindings::keep(rt, promise);
    }
    for (promise, realm) in list {
        if rt.promise_is_handled(promise) != Some(false) {
            continue;
        }
        let reason = rt
            .promise_settlement(promise)
            .map_or(Value::Undefined, |(_, reason)| reason);
        let entered = crate::state::enter_realm(rt, realm)?;
        let result = crate::errors::report_rejection(rt, promise, reason);
        crate::state::leave(rt, entered);
        result?;
    }
    Ok(())
}
