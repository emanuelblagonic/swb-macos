//! The script runtime of an agent (ADR 0028 section 2, ADR 0031 section 5):
//! a `js::Runtime` with the bindings, a realm with a `Window` for each of its
//! documents, the console buffer, and the runs of tasks (ADR 0028 section 7).
//! The methods below act on the current document, the first one unless the
//! host selects another ([`ScriptRuntime::with_document`]).
//!
//! The engine creates one when it commits a document with JavaScript on
//! and drops it with the document. For each task it lends the document
//! state ([`ScriptRuntime::lend`]), runs scripts or due tasks of the event
//! loop ([`ScriptRuntime::run_due_tasks`]), and takes the state back
//! ([`ScriptRuntime::take_back`]). The runtime of a worker
//! ([`ScriptRuntime::for_worker`], ADR 0057) has one realm with the global
//! object of a worker and runs its tasks the same way. A task has a time limit
//! ([`TASK_TIME_LIMIT`]) and ends with a microtask checkpoint. The
//! document runs no more scripts after three tasks that reach the time
//! limit, one that reaches the heap limit (then the engine drops the
//! runtime), or when its long tasks used the budget of the document
//! ([`SCRIPT_BUDGET`]; ADR 0028 sections 7 and 16).

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use swb_dom::NodeId;

use swb_js::{
    ConsoleLevel, Runtime, RuntimeConfig, ScriptError, TerminationHandle, Value, VmError,
};

use crate::bindings::RealmTraits;
use crate::clock::{DocumentClock, PageClock};
use crate::errors::Site;
use crate::event_loop::{Task, queue_task};
use crate::events::{DispatchTarget, TrustedEvent};
use crate::file_api::{BlobUrlStore, HeldBlobs, UrlGlobal};
use crate::generated as g;
use crate::host::{EngineHost, FrameHost};
use crate::html::popover::ToggleKind;
use crate::long_tasks::{LongTaskTime, TIMEOUT_MEMORY};
use crate::message_port::{MessageBudget, PortMail, Ports, Post, WorkerReport};
use crate::message_port::{WorkerPort, worker_ends};
use crate::page_budget::PageBudgets;
use crate::state::{DocState, WebState, state_mut};

mod console;
mod documents;
mod evaluate;
mod rendering;
mod shared;

pub use console::ConsoleMessage;
pub(crate) use console::{ConsoleBuffer, short_url};
pub use evaluate::EVALUATION_TIMEOUT;
use evaluate::SERIALIZER;
pub use shared::{AgentShared, PageShared, WorkerShared};

/// The time limit of a task (ADR 0028 section 16).
pub const TASK_TIME_LIMIT: Duration = Duration::from_secs(5);

/// The heap limit of a document's runtime (ADR 0028 section 16; 512 MiB
/// since M20 step 3a, from 256 MiB).
pub const HEAP_LIMIT: usize = 512 << 20;

/// The real time that the long tasks (of 50 ms or more) of a document may
/// take in total; then the document runs no more scripts (ADR 0028
/// section 16).
pub const SCRIPT_BUDGET: Duration = Duration::from_secs(30);

/// The number of tasks that may reach the time limit before the document
/// runs no more scripts (ADR 0028 section 7).
const MAX_TIMEOUTS: u32 = 3;

/// The page time that each task takes in virtual time, in milliseconds.
/// Without it, a chain of tasks that are due at once (an
/// `unhandledrejection` listener that rejects a new promise) keeps virtual
/// time still, and a wait for page time never ends.
const VIRTUAL_TASK_TIME: f64 = 0.01;

/// The result of [`ScriptRuntime::evaluate`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Evaluation {
    /// The JSON text of the value.
    Value(String),
    /// The error: `Name: message` of a thrown error or a rejected promise.
    Error(String),
}

/// How [`ScriptRuntime::evaluate`] writes numbers that JSON lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JsonForm {
    /// `NaN`, `Infinity`, `-Infinity` and `-0.0` as these tokens (the
    /// `--eval` contract of docs/testing.md).
    Probe,
    /// Valid JSON: those numbers become `null` and `0`, as in
    /// `JSON.stringify`, and lone surrogates in strings become U+FFFD.
    Strict,
}

/// The frame id of the `WindowProxy` of a runtime's first document.
const TOP_FRAME: u32 = 0;

/// Makes the `Window` of the realm `realm`: its interfaces, its named
/// properties object and its global object.
pub(crate) fn init_window(rt: &mut Runtime, realm: u32, secure: bool) -> Result<(), VmError> {
    let Some(window_properties) = crate::state::state(rt)?.window_properties else {
        return Err(VmError::type_error("the class WindowProperties is missing"));
    };
    g::create_interfaces::<WebState>(rt, realm, RealmTraits::WINDOW.with_secure(secure))?;
    crate::window::install(rt, realm, window_properties)?;
    crate::cssom::install_css_namespace(rt, realm)?;
    crate::wasm::install(rt, realm)?;
    g::init_window::<WebState>(rt, realm, crate::state::NOT_A_NODE)
}

/// The global object of a new runtime's first realm.
#[derive(Clone, Copy)]
enum FirstGlobal<'a> {
    /// The `Window` of a document of this frame, in a secure context or not.
    Window { frame: u32, secure: bool },
    /// The `DedicatedWorkerGlobalScope` of a worker with this name; `secure` is the owner's
    /// secure context flag.
    Worker { name: &'a str, secure: bool },
}

/// The key of a document in a runtime (ADR 0031 section 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocumentKey(u32);

impl DocumentKey {
    /// The runtime's first document.
    pub const FIRST: DocumentKey = DocumentKey(0);

    /// The key of the binding state.
    pub(crate) fn of(key: u32) -> DocumentKey {
        DocumentKey(key)
    }

    /// The number of the binding state.
    pub(crate) fn raw(self) -> u32 {
        self.0
    }
}

/// What a new runtime gets from its page.
struct Surroundings {
    shared: AgentShared,
    /// How the mails of other runtimes reach it.
    post: Post,
    /// The Blob URLs of its agent.
    blob_urls: BlobUrlStore,
    /// The budgets that it shares with others; `None` for one with a count of its own.
    budgets: Option<PageBudgets>,
    /// For the runtime of a worker on a thread of its own.
    thread: Option<ThreadParts>,
}

/// What the runtime of a worker on a thread of its own has besides.
struct ThreadParts {
    /// The frame of the owner and the URL of the worker, for the console.
    frame: u32,
    url: Arc<str>,
    stop: TerminationHandle,
    /// Whether the owner is a secure context, which the worker is too (HTML "run a worker",
    /// the Secure Contexts "is a secure context" of a worker global).
    secure: bool,
    /// The key of the `BroadcastChannel`s.
    broadcast_key: Arc<str>,
}

impl Surroundings {
    /// For a runtime on the page's thread whose first document belongs to `frame`. The top
    /// level's runtime keeps its own count of the bytes (ADR 0031 section 11).
    fn of_page(shared: &AgentShared, frame: u32) -> Surroundings {
        let budgets = (frame != TOP_FRAME).then(|| shared.page.frames.clone());
        Surroundings {
            shared: shared.clone(),
            post: Post::Page(Rc::clone(&shared.mail)),
            blob_urls: budgets.as_ref().map_or_else(BlobUrlStore::default, |b| {
                BlobUrlStore::in_page(&b.blob_urls)
            }),
            budgets,
            thread: None,
        }
    }

    /// For a worker on a thread of its own. Its tasks have a counter of their own.
    fn of_worker(shared: WorkerShared) -> Surroundings {
        let WorkerShared {
            surroundings,
            mailbox,
            stop,
        } = shared;
        Surroundings {
            post: Post::Thread(mailbox),
            blob_urls: surroundings.blob_urls,
            budgets: Some(surroundings.page.workers.clone()),
            thread: Some(ThreadParts {
                frame: surroundings.frame,
                url: surroundings.url,
                stop,
                secure: surroundings.secure,
                broadcast_key: surroundings.broadcast_key,
            }),
            shared: AgentShared {
                page: surroundings.page,
                ..AgentShared::default()
            },
        }
    }
}

/// The script runtime of an agent: its documents share one heap (ADR 0031
/// section 5). A runtime starts with one document.
pub struct ScriptRuntime {
    pub(crate) rt: Runtime,
    /// What this runtime shares with the other runtimes of its page.
    shared: AgentShared,
    /// The message ports of the runtime (shared with the binding state).
    ports: Rc<Ports>,
    /// The page clock (shared with the binding state).
    clock: PageClock,
    /// The time limit of a task; `None` without one (a worker, ADR 0057 section 9),
    /// and then the budget of long tasks does not count either.
    time_limit: Option<Duration>,
    /// The tasks that reached the time limit.
    timeouts: u32,
    /// When the last of them ended.
    last_timeout: Option<Instant>,
    /// True when the document runs no more scripts.
    stopped: bool,
    /// True after a task reached the heap limit: the runtime cannot
    /// recover, and the engine drops it.
    failed: bool,
    /// The real time of the document's long tasks so far.
    long_task_time: LongTaskTime,
    /// True for a runtime of a page other than its top level's.
    of_frames: bool,
    /// The most real time that long tasks may take per document.
    script_budget: Duration,
    /// True while an animation frame callback runs as a task: a rendering update follows it, so
    /// the page yields to the event loop and to the frame, and the task does not count as a long
    /// task (ADR 0028 section 16, "The budget of long tasks", the amendment of 2026-12-09).
    in_animation_frame: bool,
}

impl Drop for ScriptRuntime {
    /// The page or the worker goes: the servers get the close code of a page that has gone,
    /// not that of an object that the collector frees.
    fn drop(&mut self) {
        self.end_connections();
    }
}

/// The result of [`ScriptRuntime::start_evaluation`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvaluationStart {
    /// The value or the error.
    Done(Evaluation),
    /// A promise that has not settled yet: ask again with
    /// [`ScriptRuntime::poll_evaluation`] after the event loop ran.
    Pending(EvaluationId),
}

/// An evaluation that waits for its promise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvaluationId(u64);

/// The termination of a task that does not start because the document's
/// scripts were stopped.
const STOPPED: ScriptError = ScriptError::Terminated(swb_js::Termination::Native(
    "the scripts of the document were stopped",
));

impl ScriptRuntime {
    /// A runtime with the bindings and the limits of ADR 0028 section 16,
    /// on the page clock `clock`.
    pub fn new(clock: PageClock) -> Result<ScriptRuntime, ScriptError> {
        let mut config = RuntimeConfig::default();
        config.heap.limit = HEAP_LIMIT;
        ScriptRuntime::with_config(config, clock)
    }

    /// A runtime with the bindings and another configuration (tests use
    /// the GC stress mode). Its first document is a secure context.
    pub fn with_config(
        config: RuntimeConfig,
        clock: PageClock,
    ) -> Result<ScriptRuntime, ScriptError> {
        let global = FirstGlobal::Window {
            frame: TOP_FRAME,
            secure: true,
        };
        let around = Surroundings::of_page(&AgentShared::default(), TOP_FRAME);
        ScriptRuntime::build(config, clock, global, around)
    }

    /// [`ScriptRuntime::new`] for a first document that is not a secure context when `secure`
    /// is false: `isSecureContext` is false, and the interfaces and members with
    /// `[SecureContext]` are absent. The engine gives the flag from the URL of the document
    /// ([`swb_net::is_potentially_trustworthy`]).
    pub fn new_in_context(clock: PageClock, secure: bool) -> Result<ScriptRuntime, ScriptError> {
        let mut config = RuntimeConfig::default();
        config.heap.limit = HEAP_LIMIT;
        let global = FirstGlobal::Window {
            frame: TOP_FRAME,
            secure,
        };
        let around = Surroundings::of_page(&AgentShared::default(), TOP_FRAME);
        ScriptRuntime::build(config, clock, global, around)
    }

    /// The runtime of another origin of a page: its first document belongs to
    /// the frame `frame` (below 2^29), and it shares `shared` with the other
    /// runtimes of the page (ADR 0031 section 5). The page lends it no
    /// document: a task borrows them from the frame registry.
    pub fn for_frame(
        clock: PageClock,
        frame: u32,
        shared: &AgentShared,
        secure: bool,
    ) -> Result<ScriptRuntime, ScriptError> {
        let mut config = RuntimeConfig::default();
        config.heap.limit = HEAP_LIMIT;
        let around = Surroundings::of_page(shared, frame);
        let mut runtime =
            ScriptRuntime::build(config, clock, FirstGlobal::Window { frame, secure }, around)?;
        runtime.of_frames = true;
        Ok(runtime)
    }

    /// The runtime of a dedicated worker named `name` (ADR 0057 section 3):
    /// its one realm has a `DedicatedWorkerGlobalScope` as its global object,
    /// and its document, which the caller lends
    /// ([`ScriptRuntime::lend`]), has the URL of the script and no nodes. A task has no
    /// time limit. It shares nothing with a page and has no owner.
    pub fn for_worker(clock: PageClock, name: &str) -> Result<ScriptRuntime, ScriptError> {
        let around = Surroundings::of_page(&AgentShared::default(), TOP_FRAME);
        ScriptRuntime::build_worker(clock, name, around)
    }

    /// [`ScriptRuntime::for_worker`] for a worker of a page, with what it shares with the
    /// page. Called on the thread of the worker, with a clock from a [`crate::ClockSeed`].
    /// Its end of the pair of ports with its owner comes with
    /// [`ScriptRuntime::adopt_worker_port`].
    pub fn for_worker_of_page(
        clock: PageClock,
        name: &str,
        shared: WorkerShared,
    ) -> Result<ScriptRuntime, ScriptError> {
        ScriptRuntime::build_worker(clock, name, Surroundings::of_worker(shared))
    }

    fn build_worker(
        clock: PageClock,
        name: &str,
        around: Surroundings,
    ) -> Result<ScriptRuntime, ScriptError> {
        let mut config = RuntimeConfig::default();
        config.heap.limit = HEAP_LIMIT;
        let secure = around.thread.as_ref().is_none_or(|t| t.secure);
        let global = FirstGlobal::Worker { name, secure };
        let mut runtime = ScriptRuntime::build(config, clock, global, around)?;
        runtime.time_limit = None;
        Ok(runtime)
    }

    /// The worker gets its end of the pair of ports: `postMessage()` and the errors that it
    /// does not handle go through it. Before the script runs.
    pub fn adopt_worker_port(&mut self, port: WorkerPort) -> Result<(), ScriptError> {
        worker_ends::adopt_inside(&mut self.rt, port).map_err(|e| internal(&e))
    }

    /// Starts a module worker: the root module `source` (its text, fetched at `url`) is parsed
    /// and its graph loads through the loop of the worker; the worker's port starts when the
    /// evaluation returns ([`crate::scripts::worker_module`]). A root that does not parse gives
    /// the owner an `error` event.
    pub fn start_module_worker(&mut self, source: &str, url: &str) -> Result<(), ScriptError> {
        self.task("a module worker", |rt| {
            crate::scripts::worker_module::start(rt, source, url).map_err(task_error)
        })
    }

    /// The loop of a worker has the text of the module fetch `id` (`None`: it failed), which
    /// [`crate::EngineHost::fetch_module_script`] started: a task gives it to the module map.
    /// `held` is what the engine counts for the text; it is dropped with it.
    pub fn receive_module(
        &mut self,
        id: u64,
        script: Option<crate::FetchedScript>,
        held: Box<dyn Any>,
    ) {
        if self.ended() {
            return;
        }
        let text = crate::scripts::worker_module::ModuleText::new(script, held);
        let queued = match state_mut(&mut self.rt) {
            Ok(state) => state.worker.as_mut().map(|worker| {
                worker.module_texts.insert(id, text);
            }),
            Err(_) => None,
        };
        if queued.is_some()
            && let Err(error) = queue_task(&mut self.rt, Task::WorkerModuleText(id))
        {
            log::warn!("cannot queue a module of a worker: {error:?}");
        }
    }

    /// The worker's end starts to deliver the messages of the owner, also those that wait:
    /// after the script ran.
    pub fn start_worker_port(&mut self) {
        if let Err(error) = worker_ends::start_inside(&mut self.rt) {
            log::warn!("cannot start the port of a worker: {error:?}");
        }
    }

    /// Calls `gate` at each time check of the scripts, which is every 10,000 steps, at the
    /// same places in each run ([`swb_js::Runtime::set_time_gate`]). It may block the thread
    /// of the worker: no native holds a lock at a time check (ADR 0057 section 5).
    pub fn set_time_gate(&mut self, gate: Box<dyn Fn()>) {
        self.rt.set_time_gate(Some(gate));
    }

    /// True if something outside the runtime can still wake a script, or a script can
    /// reach something outside: an open `MessagePort` or `BroadcastChannel`, a `WebSocket` or
    /// an `EventSource` that is not closed.
    pub fn has_open_port(&self) -> bool {
        self.ports.has_open_port()
            || crate::state::state(&self.rt).is_ok_and(|app| {
                !app.sockets.is_empty() || !app.event_sources.is_empty() || app.idb.is_connected()
            })
    }

    fn build(
        config: RuntimeConfig,
        clock: PageClock,
        global: FirstGlobal<'_>,
        around: Surroundings,
    ) -> Result<ScriptRuntime, ScriptError> {
        let frame = match &global {
            FirstGlobal::Window { frame, .. } => *frame,
            FirstGlobal::Worker { .. } => around.thread.as_ref().map_or(TOP_FRAME, |t| t.frame),
        };
        let mut rt = Runtime::new(config)?;
        let document_clock = DocumentClock::new(clock.clone());
        let setup = |rt: &mut Runtime| -> Result<(), VmError> {
            g::define_classes::<WebState>(rt)?;
            rt.set_host_data(WebState::default());
            crate::window::define_class(rt)?;
            crate::adopted::define_class(rt)?;
            crate::streams::define_class(rt)?;
            crate::wasm::define_classes(rt)?;
            crate::window_proxy::install_hooks(rt);
            match global {
                FirstGlobal::Window { frame, secure } => {
                    init_window(rt, 0, secure)?;
                    crate::state::add_document(rt, 0, frame, document_clock).map(drop)
                }
                FirstGlobal::Worker { name, secure } => {
                    crate::worker_global::install(rt, document_clock, name, secure)
                }
            }
        };
        setup(&mut rt).map_err(|e| internal(&e))?;
        // Before the first compile: the compiler accepts `import()` and
        // `import.meta` only in a runtime with module hooks (ADR 0034,
        // "3a-3 implementation notes").
        crate::scripts::install_module_hooks(&mut rt);
        let wall = clock.clone();
        rt.set_clock(Box::new(move || wall.wall_now()));
        // In virtual time the work of the scripts moves the page time on
        // (`PageClock::now`, ADR 0028 section 7).
        rt.set_work_meter(clock.work_meter());
        if let Some(zone) = clock.time_zone() {
            rt.set_time_zone(zone);
        }
        let serializer = rt.eval_named(SERIALIZER, "swb:serializer")?;
        state_mut(&mut rt)
            .map_err(|e| internal(&e))?
            .pinned
            .push(serializer);
        let state = state_mut(&mut rt).map_err(|e| internal(&e))?;
        let Surroundings {
            shared,
            post,
            blob_urls,
            budgets,
            thread,
        } = around;
        state.console = Arc::clone(&shared.page.console);
        state.page = shared.page.clone();
        state
            .event_loop
            .tasks
            .set_counter(Rc::clone(&shared.task_counter));
        state.blob_urls = blob_urls;
        let mut messages = MessageBudget::default();
        if let Some(budgets) = &budgets {
            messages = MessageBudget::in_page(&budgets.messages);
            state.held_blobs = HeldBlobs::in_page(&budgets.held_blobs);
            state.mutation.join_page(&budgets.mutation_records);
            state.wasm.budget = budgets.wasm.clone();
        }
        let hub = Arc::clone(&shared.page.port_hub);
        let ports = Rc::new(Ports::new(hub, messages, post));
        state.ports = Rc::clone(&ports);
        state.console_frame.set(frame);
        let console = Arc::clone(&state.console);
        let frame = Rc::clone(&state.console_frame);
        let mut worker = None;
        if let Some(thread) = thread {
            if let Some(budgets) = &budgets {
                state.doc.timers.join_page(budgets);
            }
            state.doc.broadcast_key = Some(thread.broadcast_key);
            worker = Some(thread.url);
            state.console_worker.clone_from(&worker);
            rt.set_termination_handle(thread.stop);
        }
        rt.set_console(Box::new(move |level, line| {
            console.log_console(worker.as_deref(), level, line);
            console.push(frame.get(), worker.as_ref(), level, line);
        }));
        Ok(ScriptRuntime {
            rt,
            shared,
            ports,
            clock,
            time_limit: Some(TASK_TIME_LIMIT),
            timeouts: 0,
            last_timeout: None,
            stopped: false,
            failed: false,
            long_task_time: LongTaskTime::new(0.0),
            of_frames: false,
            script_budget: SCRIPT_BUDGET,
            in_animation_frame: false,
        })
    }

    /// Sets the time limit of a task (tests use a short one).
    pub fn set_time_limit(&mut self, limit: Duration) {
        self.time_limit = Some(limit);
    }

    /// Gives the runtime's WebGL contexts their GPU process: `sink` (the
    /// page's channel of its `GpuHost`, or a [`crate::Recorder`] in tests),
    /// and `host`, the memory and context counts of all pages of that host
    /// (ADR 0060 sections 3 and 6). Without a sink `getContext('webgl2')`
    /// returns `null`.
    #[cfg(feature = "webgl")]
    pub fn set_webgl_sink(
        &mut self,
        sink: Rc<std::cell::RefCell<dyn crate::GpuSink>>,
        host: Arc<crate::HostBudget>,
    ) {
        crate::webgl::set_sink(&mut self.rt, sink, host);
    }

    /// Between tasks: applies what the GPU process reported to the
    /// runtime's WebGL contexts (losses, driver errors, rejected programs;
    /// ADR 0060 sections 3 and 5) and queues the `webglcontextlost` tasks.
    /// Only for a runtime with a sink of its own (tests): on a channel that
    /// several runtimes share, it would take the other runtimes' events;
    /// the engine uses [`ScriptRuntime::webgl_events`] instead.
    #[cfg(feature = "webgl")]
    pub fn poll_webgl(&mut self) {
        crate::webgl::poll(&mut self.rt);
    }

    /// Between tasks: applies the events of the page's GPU channel that
    /// concern the runtime's WebGL contexts, for a channel that several
    /// runtimes share (the engine polls it once; [`ScriptRuntime::poll_webgl`]
    /// polls the runtime's own sink).
    #[cfg(feature = "webgl")]
    pub fn webgl_events(&mut self, events: &[swb_gpu_ipc::Event]) {
        crate::webgl::handle_events(&mut self.rt, events);
    }

    /// Loses every WebGL context of the runtime as a killed GPU process
    /// would: `webglcontextlost` follows in a task, and a page that cancels
    /// it gets its contexts back (ADR 0060 section 5; for tests).
    #[cfg(feature = "webgl")]
    pub fn lose_webgl_contexts(&mut self) {
        crate::webgl::lose_all(&mut self.rt);
    }

    /// Sets the heap limit in bytes (tests use a small one).
    pub fn set_heap_limit(&mut self, limit: usize) {
        self.rt.set_heap_limit(limit);
    }

    /// Sets the budget of the document's long tasks (tests use a short
    /// one).
    pub fn set_script_budget(&mut self, budget: Duration) {
        self.script_budget = budget;
    }

    /// Lets the time of the long tasks fall by `part` seconds in each second, and forgets a task
    /// that reached the time limit after a minute, so that only a page that keeps the browser
    /// busy uses up the budget. By default nothing falls. For a new runtime.
    pub fn set_long_task_refill(&mut self, part: f64) {
        self.long_task_time = LongTaskTime::new(part);
    }

    /// What this runtime shares with the other runtimes of its page.
    pub fn shared(&self) -> AgentShared {
        self.shared.clone()
    }

    /// The Blob URLs of the agent, for a worker that one of its documents makes
    /// ([`WorkerShared`]).
    pub fn blob_urls(&self) -> BlobUrlStore {
        crate::state::state(&self.rt)
            .map_or_else(|_| BlobUrlStore::default(), |s| s.blob_urls.clone())
    }

    /// The global object of the document `key` ends: its Blob URLs go. For the end of a
    /// worker; the page keeps the URLs of its documents as long as the runtime.
    pub fn remove_blob_urls_of(&self, key: DocumentKey) {
        self.blob_urls().remove_global(UrlGlobal {
            runtime: self.ports.tag(),
            document: key.raw(),
        });
    }

    /// The real time of the long tasks of the runtime so far.
    pub fn long_task_time(&self) -> Duration {
        self.long_task_time.get()
    }

    /// Stops the scripts of the runtime: the long tasks of the page used its
    /// budget (ADR 0031 section 11).
    pub fn stop_scripts(&mut self) {
        if !self.stopped {
            self.stop();
        }
    }

    /// True if the document runs no more scripts: three tasks reached the
    /// time limit, one reached the heap limit, or the long tasks used the
    /// document's budget.
    pub fn stopped(&self) -> bool {
        self.stopped
    }

    /// True after a task reached the heap limit: the runtime cannot
    /// recover, and the engine drops it (ADR 0028 section 7). The DOM
    /// stays as it is.
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// True after the worker of the runtime called `close()`: the task that
    /// called it went to its end, and no other task runs. The owner then ends
    /// the worker. False for a page.
    pub fn worker_closing(&self) -> bool {
        crate::worker_global::is_closing(&self.rt)
    }

    /// True if no task runs any more: the scripts are stopped, the worker
    /// closes, or its thread was told to end ([`WorkerShared::stop`]).
    pub(crate) fn ended(&self) -> bool {
        self.stopped || self.worker_closing() || is_ended(&self.rt)
    }

    /// The page clock.
    pub fn clock(&self) -> &PageClock {
        &self.clock
    }

    /// Runs `f` with the document `key` as the current one: the scripts,
    /// events and tasks that it starts belong to that document. An unknown
    /// key gives `None`.
    pub fn with_document<R>(
        &mut self,
        key: DocumentKey,
        f: impl FnOnce(&mut ScriptRuntime) -> R,
    ) -> Option<R> {
        let entered = crate::state::switch_if_other(&mut self.rt, key.0).ok()?;
        crate::state::ensure_current_lent(&mut self.rt);
        let result = f(self);
        crate::state::leave(&mut self.rt, entered);
        Some(result)
    }

    /// Lends the state of the runtime's first document for a task. A runtime
    /// with several documents lends each with [`ScriptRuntime::lend_document`]
    /// (ADR 0031 section 5).
    pub fn lend(&mut self, host: Box<dyn EngineHost>) {
        self.lend_document(DocumentKey::FIRST, host);
    }

    /// Takes the lent state of the first document back.
    pub fn take_back(&mut self) -> Option<Box<dyn EngineHost>> {
        self.take_back_document(DocumentKey::FIRST)
    }

    /// Lends the state of the document `key` for a task.
    pub fn lend_document(&mut self, key: DocumentKey, mut host: Box<dyn EngineHost>) {
        let Ok(state) = state_mut(&mut self.rt) else {
            return;
        };
        state.blob_urls.end_of_task();
        host.use_blob_urls(&state.blob_urls);
        if let Some(doc) = crate::state::document_mut(state, key.0) {
            doc.host = Some(host);
            doc.note_storage_key();
        }
    }

    /// Takes the lent state of the document `key` back.
    pub fn take_back_document(&mut self, key: DocumentKey) -> Option<Box<dyn EngineHost>> {
        let state = state_mut(&mut self.rt).ok()?;
        crate::state::document_mut(state, key.0)?.host.take()
    }

    /// Runs a classic script as a task: the script, then a microtask
    /// checkpoint, under the time limit. Errors (also those of promise jobs)
    /// are reported: an `error` event at the window, and a console line if
    /// no listener canceled it; the first error is returned.
    pub fn run_classic_script(&mut self, source: &str, name: &str) -> Result<(), ScriptError> {
        self.task(name, |rt| {
            let realm = crate::state::doc_realm(rt).map_err(task_error)?;
            let result = rt
                .eval_named_at(realm, source, name, (0, 0), None)
                .map(|_| ());
            if let Err(error) = &result {
                report_error(rt, &Site::script(name, source), error)?;
            }
            result
        })
    }

    /// Fires a trusted event at a node of the lent document or at the window
    /// as a task (DOM "fire an event"; ADR 0028 section 11): the dispatch
    /// under the time limit, a microtask checkpoint after each listener
    /// (HTML "clean up after running a callback") and after the task.
    /// Exceptions of listeners are reported and the dispatch goes on.
    /// Returns false if a listener canceled the event; an error if the
    /// document's scripts are stopped or the task ended (a termination,
    /// which counts like one of a script).
    pub fn dispatch_event(
        &mut self,
        target: DispatchTarget,
        event: &TrustedEvent,
    ) -> Result<bool, ScriptError> {
        let name = format!("the event '{}'", event.kind);
        self.task(&name, |rt| {
            let result = with_listener_checkpoints(rt, |rt| {
                crate::events::dispatch_trusted(rt, target, event).map_err(task_error)
            });
            if let Err(error @ ScriptError::Uncaught { .. }) = &result {
                // An exception of the bindings outside any listener.
                report_line(rt, &name, &error.to_string());
            }
            result
        })
    }

    /// True if a listener of `kind` on the path from `node` to the window is
    /// not passive (a `wheel` listener that can cancel the scroll). Chromium
    /// scrolls before it dispatches a `wheel` event for which this is false.
    /// No listener runs.
    pub fn has_blocking_listener(&mut self, node: NodeId, kind: &str) -> bool {
        if self.stopped {
            return false;
        }
        crate::events::node_has_blocking_listener(&mut self.rt, node, kind).unwrap_or(true)
    }

    /// The listeners of the current document that can cancel a `wheel` event.
    pub fn blocking_wheel_listeners(&self) -> crate::WheelListeners {
        crate::events::blocking_wheel_listeners(&self.rt).unwrap_or_default()
    }

    /// The number of [`ScriptRuntime::blocking_wheel_listeners`] now
    /// ([`crate::WheelListeners::serial`]).
    pub fn wheel_serial(&self) -> u64 {
        crate::events::wheel_serial(&self.rt).unwrap_or_default()
    }

    /// The events of a navigation within the document that the page carried
    /// out (HTML "navigate to a fragment" and "update document for history
    /// step application"): `popstate` with the state of the entry that
    /// became current, now, then, if the fragment changed (`hash_change`
    /// has the old and the new URL), `hashchange` as a task.
    pub fn same_document_navigation(
        &mut self,
        state: Option<Rc<crate::Serialized>>,
        hash_change: Option<(String, String)>,
    ) -> Result<(), ScriptError> {
        self.task("a navigation within the document", |rt| {
            crate::location::navigated_within_document(rt, state, hash_change).map_err(task_error)
        })
    }

    /// The user's focus change (a click, Tab): `new` gets the focus, or
    /// with `None` the focus goes away, with the events of the focusing
    /// steps (`change` of an edited control, `blur`, `focusout`, `focus`,
    /// `focusin`; feature 6d2). A task.
    pub fn user_focus(&mut self, new: Option<NodeId>, visible: bool) -> Result<(), ScriptError> {
        self.task("a focus change", |rt| {
            crate::html::focus::user_focus(rt, new, visible).map_err(task_error)
        })
    }

    /// A pointer button went down on `node` (HTML "light dismiss open
    /// popovers" and "light dismiss open dialogs"): notes the topmost
    /// clicked popover and the nearest clicked dialog. `outside_modal`: the
    /// press is on an open modal dialog outside its border box (its
    /// backdrop). No script runs.
    pub fn light_dismiss_down(
        &mut self,
        node: NodeId,
        outside_modal: bool,
    ) -> Result<(), ScriptError> {
        self.task("light dismiss", |rt| {
            crate::html::popover::light_dismiss_down(rt, node, outside_modal).map_err(task_error)
        })
    }

    /// A pointer button went up on `node`: hides the auto and hint popovers
    /// that the press and the release left outside, with their `beforetoggle`
    /// and `toggle` events (before the listeners of `pointerup`), and
    /// requests the close of a topmost dialog with `closedby=any` that they
    /// left outside. A task.
    pub fn light_dismiss_up(
        &mut self,
        node: NodeId,
        outside_modal: bool,
    ) -> Result<(), ScriptError> {
        self.task("light dismiss", |rt| {
            crate::html::popover::light_dismiss_up(rt, node, outside_modal).map_err(task_error)
        })
    }

    /// HTML "process close watchers", the default action of Escape: closes
    /// what the newest close watchers close (a popover hides, a dialog fires
    /// `cancel` and closes, with events).
    /// Returns whether a watcher was processed. A task.
    pub fn process_close_watchers(&mut self) -> Result<bool, ScriptError> {
        self.task("a close request", |rt| {
            crate::html::popover::process_close_watchers(rt).map_err(task_error)
        })
    }

    /// `blur` (`gained` false) or `focus` at the window: the user's focus
    /// left the page after its last element, or came back (feature 6d2).
    pub fn window_focus(&mut self, gained: bool) -> Result<(), ScriptError> {
        self.task("a focus change", |rt| {
            crate::html::focus::window_focus(rt, gained).map_err(task_error)
        })
    }

    /// The user's selection in the focused text control `node` changed (a
    /// key, a click, a drag): `select` now if `select` (the new selection
    /// is not empty), `selectionchange` in a task (feature 9b2). A task.
    pub fn user_selection(&mut self, node: NodeId, select: bool) -> Result<(), ScriptError> {
        self.task("a selection event", |rt| {
            crate::html::selection_events::user_changed(rt, node, select).map_err(task_error)
        })
    }

    /// The user's gesture changed the selection of the document (M10
    /// sub-feature 9b-2): `selectionchange` at the document in a task,
    /// unless one waits. A task.
    pub fn document_selection_changed(&mut self) -> Result<(), ScriptError> {
        self.task("a selection change", |rt| {
            crate::html::selection_events::document_changed(rt).map_err(task_error)
        })
    }

    /// An edit of the user in editable content (ADR 0073), with its events
    /// (`beforeinput`, `textInput`, `input`). False if nothing is editable at
    /// the selection. A task.
    pub fn user_edit(&mut self, edit: &crate::UserEdit) -> Result<bool, ScriptError> {
        self.task("an edit", |rt| {
            crate::editing::user::user_edit(rt, edit).map_err(task_error)
        })
    }

    /// A step of a composition in editable content, with its events. False if
    /// nothing is editable at the selection. A task.
    pub fn user_composition(&mut self, step: &crate::CompositionStep) -> Result<bool, ScriptError> {
        self.task("a composition", |rt| {
            crate::editing::user::compose(rt, step).map_err(task_error)
        })
    }

    /// The `ClipboardEvent` of a gesture of the user, with the strings that
    /// it shows. Returns false if a listener canceled it, and the strings
    /// that the listeners left. A task.
    pub fn user_clipboard(
        &mut self,
        action: crate::ClipboardAction,
        items: crate::TransferItems,
    ) -> Result<(bool, crate::TransferItems), ScriptError> {
        self.task("a clipboard event", |rt| {
            crate::editing::user::user_clipboard(rt, action, items).map_err(task_error)
        })
    }

    /// Fires `change` at the text control `node` if its user's edit is not
    /// committed (Enter in a field, before the implicit submission). A task.
    pub fn commit_change(&mut self, node: NodeId) -> Result<(), ScriptError> {
        self.task("a change event", |rt| {
            crate::html::focus::commit_change(rt, node).map_err(task_error)
        })
    }

    /// Fires `input` and `change` at the select `node` whose selected
    /// option the user changed with a key. A task.
    pub fn select_changed(&mut self, node: NodeId) -> Result<(), ScriptError> {
        self.value_events(node, &["input", "change"])
    }

    /// Fires `kinds` (`input`, `change`) at the control `node` whose value the user
    /// changed. A task.
    pub fn value_events(
        &mut self,
        node: NodeId,
        kinds: &[&'static str],
    ) -> Result<(), ScriptError> {
        self.task("a change event", |rt| {
            crate::html::activation::fire_value_events(rt, node, kinds).map_err(task_error)
        })
    }

    /// Fires `kinds` at the file input `node` (`input` and `change`, or `cancel`) after
    /// the user closed the panel for files. A task.
    pub fn files_chosen(
        &mut self,
        node: NodeId,
        kinds: &[&'static str],
    ) -> Result<(), ScriptError> {
        self.task("a file event", |rt| {
            crate::html::activation::files_chosen(rt, node, kinds).map_err(task_error)
        })
    }

    /// The synthetic `click` of a key at `node` (trusted, as Chromium
    /// makes it): Enter on a button or link, Space on release, Enter in a
    /// text field for the default button. The activation behavior follows
    /// the dispatch. A task.
    pub fn simulated_click(&mut self, node: NodeId) -> Result<(), ScriptError> {
        self.task("a click", |rt| {
            crate::html::activation::simulated_click(rt, node).map_err(task_error)
        })
    }

    /// The implicit submission of `form` (Enter in a field of a form
    /// without a submit button): HTML "submit" with the validation and the
    /// `submit` event. A task.
    pub fn implicit_submit(&mut self, form: NodeId) -> Result<(), ScriptError> {
        self.task("a form submission", |rt| {
            crate::html::activation::implicit_submit(rt, form).map_err(task_error)
        })
    }

    /// Runs the tasks that are due at the page time now, in their order,
    /// until none is due or `budget` of real time has passed (checked
    /// between tasks). In virtual time each task moves the clock by
    /// [`VIRTUAL_TASK_TIME`]. Returns the number of tasks that ran. A
    /// stopped document runs none. It also returns after a task that made
    /// the load event due ([`ScriptRuntime::load_event_due`]), so that the
    /// engine fires `load` before the next task when nothing delays it.
    pub fn run_due_tasks(&mut self, budget: Duration) -> usize {
        self.run_due_tasks_before(budget, None)
    }

    /// [`ScriptRuntime::run_due_tasks`] up to the task `before` of another
    /// runtime of the page, a due time and a sequence number
    /// ([`ScriptRuntime::next_task_key`]; ADR 0031 section 6).
    pub fn run_due_tasks_before(&mut self, budget: Duration, before: Option<(f64, u64)>) -> usize {
        let started = Instant::now();
        let mut ran = 0;
        let load_due = self.load_event_due();
        if let Ok(state) = state_mut(&mut self.rt) {
            state.frame_load_due = false;
        }
        while !self.ended() {
            let now = self.clock.now();
            let task = state_mut(&mut self.rt)
                .ok()
                .and_then(|s| s.event_loop.tasks.pop_due(now, before));
            let Some((document, task)) = task else {
                break;
            };
            // A task of a document that left its frame does not run, and
            // does not count. A task of a window goes with the window.
            let document = crate::state::state(&self.rt)
                .ok()
                .and_then(|s| crate::state::task_document(s, document));
            let Some(document) = document else {
                if let Task::BodyPart(tag) = task {
                    // The body's entry waits for this task: it goes with it.
                    crate::fetch::network::forget(&mut self.rt, tag);
                } else if task == Task::IndexedDb
                    && let Err(error) = crate::indexed_db::forget_task(&mut self.rt)
                {
                    log::warn!("cannot drop an event of a database: {error:?}");
                }
                continue;
            };
            // Errors are reported. A task runs in its document.
            self.with_document(DocumentKey(document), |runtime| runtime.run_task(task));
            self.clock.advance_to(now + VIRTUAL_TASK_TIME);
            ran += 1;
            let frame_load =
                state_mut(&mut self.rt).is_ok_and(|s| std::mem::take(&mut s.frame_load_due));
            // A message for another runtime has an earlier number than the next task of
            // this one: the page hands it over first.
            if self.ports.page_has_mail()
                || started.elapsed() >= budget
                || frame_load
                || (!load_due && self.load_event_due())
            {
                break;
            }
        }
        ran
    }

    /// The tag of this runtime in [`crate::Mail`] and [`PortMail`].
    pub fn mail_tag(&self) -> u32 {
        self.ports.tag()
    }

    /// The page hands `mail` to this runtime, between tasks: for the document `document`
    /// if it is a window message. A stopped runtime runs no task, so the mail goes: its
    /// bytes go back and the ports in it close.
    pub fn receive_mail(&mut self, document: Option<DocumentKey>, mail: crate::Mail) {
        if self.stopped {
            return;
        }
        let document = document.map(DocumentKey::raw);
        if let Err(error) = crate::messaging::receive(&mut self.rt, document, mail) {
            log::warn!("cannot queue a message of another runtime: {error:?}");
        }
    }

    /// A message of another page for the document `document` (ADR 0171), between tasks.
    pub fn receive_window_message(&mut self, document: DocumentKey, message: crate::WindowMessage) {
        if self.stopped {
            return;
        }
        let result = crate::messaging::receive_from_window(&mut self.rt, document.raw(), message);
        if let Err(error) = result {
            log::warn!("cannot queue a message of another page: {error:?}");
        }
    }

    /// The loop of this runtime hands it a mail of another thread, between tasks. A stopped
    /// runtime, and a worker that closes, run no task, so the mail goes.
    pub fn receive_port_mail(&mut self, mail: PortMail) {
        if self.ended() {
            return;
        }
        if let Err(error) = crate::message_port::receive_mail_of_thread(&mut self.rt, mail) {
            log::warn!("cannot queue a message of another thread: {error:?}");
        }
    }

    /// The page time (milliseconds) of the next task, or `None` if no task
    /// waits or the document's scripts are stopped.
    pub fn next_task_time(&self) -> Option<f64> {
        if self.ended() {
            return None;
        }
        crate::state::state(&self.rt)
            .ok()?
            .event_loop
            .tasks
            .next_due()
    }

    /// The due time and the sequence number of the next task, or `None` if no
    /// task waits or the scripts are stopped.
    pub fn next_task_key(&self) -> Option<(f64, u64)> {
        if self.ended() {
            return None;
        }
        crate::state::state(&self.rt)
            .ok()?
            .event_loop
            .tasks
            .next_key()
    }

    /// Lets the timers of the scripts wait whatever their due times, or go on: the page
    /// runs its other tasks between two turns of the timers.
    pub fn hold_timers(&mut self, held: bool) {
        if let Ok(state) = state_mut(&mut self.rt) {
            state.event_loop.tasks.hold_timers(held);
        }
    }

    /// The number of active timers.
    pub fn active_timers(&self) -> usize {
        crate::state::state(&self.rt).map_or(0, |s| s.doc.timers.len())
    }

    #[allow(clippy::too_many_lines, reason = "one arm for each kind of task")]
    fn run_task(&mut self, task: Task) -> Result<(), ScriptError> {
        match task {
            Task::Timer { id, handle } => {
                self.task("a timer", |rt| crate::timers::run_timer(rt, id, handle))
            }
            Task::NotifyRejections => self.task("unhandled rejections", |rt| {
                crate::event_loop::notify_rejections(rt).map_err(task_error)
            }),
            Task::PerformanceObservers => self.task("performance observers", |rt| {
                crate::performance_observer::deliver(rt)
            }),
            Task::PerformanceBufferFull => self.task("resourcetimingbufferfull", |rt| {
                crate::performance::resource::fire_buffer_full(rt).map_err(task_error)
            }),
            Task::IntersectionObservers => self.task("intersection observers", |rt| {
                crate::intersection_observer::deliver(rt)
            }),
            #[cfg(feature = "webgl")]
            Task::WebGlContextLost(owner) => self.task("the event 'webglcontextlost'", |rt| {
                crate::webgl::fire_context_lost(rt, owner).map_err(task_error)
            }),
            #[cfg(feature = "webgl")]
            Task::WebGlContextRestore(owner) => self.task("the restore of a WebGL context", |rt| {
                crate::webgl::restore_context(rt, owner).map_err(task_error)
            }),
            Task::CanvasBlob(id) => self.task("a toBlob callback", |rt| {
                with_listener_checkpoints(rt, |rt| crate::canvas_blob::run_blob(rt, id))
            }),
            Task::IdleTimeout(handle) => self.task("an idle callback", |rt| {
                crate::idle_callbacks::run(rt, handle, None)
            }),
            Task::ParserResume => {
                self.resume_parser();
                Ok(())
            }
            Task::FocusFixup => self.focus_fixup_task(),
            Task::SelectionEvents => self.task("selection events", |rt| {
                with_listener_checkpoints(rt, crate::html::selection_events::deliver)
            }),
            Task::ScriptErrorEvent(node) => self.task("a script element", |rt| {
                crate::scripts::fire_at_element(rt, node, "error").map_err(task_error)
            }),
            Task::LinkEvent { node, error } => self.task("a link element", |rt| {
                crate::scripts::fire_link_event(rt, node, error).map_err(task_error)
            }),
            Task::ScriptFetchFailed(node) => {
                self.script_fetched(node, None);
                Ok(())
            }
            Task::ModuleReady(node) => {
                self.module_ready(node);
                Ok(())
            }
            Task::ModuleImport(token) => self.module_import(token),
            Task::WorkerModuleText(id) => self.task("a module of a worker", |rt| {
                crate::scripts::worker_module::text_arrived(rt, id).map_err(task_error)
            }),
            Task::WorkerModuleReady => self.task("a module worker", |rt| {
                crate::scripts::worker_module::run_ready(rt)
            }),
            Task::JavascriptUrl(source) => self.task("a javascript: URL", |rt| {
                crate::html::activation::run_javascript_url(rt, &source).map_err(task_error)
            }),
            Task::HashChange { old_url, new_url } => self.task("the event 'hashchange'", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::location::fire_hash_change(rt, old_url, new_url).map_err(task_error)
                })
            }),
            Task::Message => self.task("the event 'message'", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::messaging::deliver(rt).map_err(task_error)
                })
            }),
            Task::Storage => self.storage_event_task(),
            Task::Toggle { node, serial } => self.task("the event 'toggle'", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::html::popover::toggle_task(rt, ToggleKind::Popover, node, serial)
                        .map_err(task_error)
                })
            }),
            Task::DialogToggle { node, serial } => self.task("the event 'toggle'", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::html::popover::toggle_task(rt, ToggleKind::Dialog, node, serial)
                        .map_err(task_error)
                })
            }),
            Task::DialogClose(node) => self.task("the event 'close'", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::html::dialog::close_task(rt, node).map_err(task_error)
                })
            }),
            Task::PortMessage(id) => self.task("the event 'message'", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::message_port::deliver(rt, id).map_err(task_error)
                })
            }),
            Task::TextTrack(task) => self.task("a text track", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::text_tracks::run_task(rt, task).map_err(task_error)
                })
            }),
            Task::XhrTimeout(id) => self.task("an XMLHttpRequest timeout", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::xhr::timeout_fired(rt, id).map_err(task_error)
                })
            }),
            Task::LocalFetch(id) => self.task("a local fetch", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::fetch::local_completed(rt, id).map_err(task_error)
                })
            }),
            Task::BodyPart(tag) => self.task("a part of a body", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::fetch::network::run_task(rt, tag).map_err(task_error)
                })
            }),
            Task::BodyRead(id) => self.task("a body read", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::fetch::consume::run_task(rt, id).map_err(task_error)
                })
            }),
            Task::WebAssembly(id) => self.task("a WebAssembly module", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::wasm::run_task(rt, id).map_err(task_error)
                })
            }),
            Task::Socket(id) => self.task("an event of a WebSocket", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::web_socket::run_task(rt, id).map_err(task_error)
                })
            }),
            Task::IndexedDb => self.task("an event of a database", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::indexed_db::run_task(rt).map_err(task_error)
                })
            }),
            Task::EventSource { id, reconnect } => self.task("an EventSource", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::event_source::run_task(rt, id, reconnect).map_err(task_error)
                })
            }),
            Task::FileReader {
                id,
                generation,
                finish,
            } => self.task("a FileReader", |rt| {
                with_listener_checkpoints(rt, |rt| {
                    crate::file_api::reader_task(rt, id, generation, finish).map_err(task_error)
                })
            }),
            Task::AbortTimeout(id) => self.task("AbortSignal.timeout()", |rt| {
                crate::abort::timeout_fired(rt, id).map_err(task_error)
            }),
            Task::FinalizationCleanup => self.task("a finalization registry", |rt| {
                if let Ok(state) = state_mut(rt) {
                    state.event_loop.cleanup_queued = false;
                }
                match rt.run_finalization_cleanup() {
                    Ok(_) => Ok(()),
                    Err(error) => {
                        report_error(rt, &Site::named("a finalization registry"), &error)?;
                        Err(error)
                    }
                }
            }),
        }
    }

    /// The console messages of all runtimes of the page so far (at most the last
    /// 1,000).
    pub fn console_messages(&self) -> Vec<ConsoleMessage> {
        self.shared.console_messages()
    }

    /// The bytes that the heap uses (for tests and measurements).
    pub fn heap_size(&self) -> usize {
        self.rt.heap().heap_size()
    }

    /// The number of live message ports of this runtime: those that were
    /// made and not closed or collected (for tests and measurements).
    pub fn live_message_ports(&self) -> usize {
        self.ports.live()
    }

    /// The number of messages that this runtime sent and that wait in the queues of the
    /// ports and of `window.postMessage()` (for tests and measurements).
    pub fn waiting_messages(&self) -> usize {
        self.ports.waiting()
    }

    /// The bytes of the messages that this runtime sent and that wait (for tests and
    /// measurements).
    pub fn waiting_message_bytes(&self) -> u64 {
        self.ports.waiting_bytes()
    }

    /// Runs a full collection (for tests).
    pub fn collect(&mut self) {
        self.rt.collect();
        // A collection can make finalization cleanups due.
        let _ = crate::event_loop::queue_finalization_cleanup(&mut self.rt);
    }

    /// Runs `body` as a task (HTML "run a task"): the deadline (the time
    /// limit, or less when the document's budget is almost used), a handle
    /// scope, the body, the microtask checkpoint, the cleanup tasks of
    /// finalization registries, and the stop rules. `name` names the task
    /// in the log. The body reports its own errors; a termination counts.
    pub(crate) fn task<R>(
        &mut self,
        name: &str,
        body: impl FnOnce(&mut Runtime) -> Result<R, ScriptError>,
    ) -> Result<R, ScriptError> {
        if self.ended() {
            return Err(STOPPED);
        }
        self.ports.start_task();
        if let Ok(host) = crate::state::engine_mut(&mut self.rt) {
            host.begin_task();
        }
        // The place in the queue of the focus fixup task that this task may cause: before
        // the tasks that it queues (Chromium posts it at the layout, before a timer that
        // the task makes after it).
        let fixup_seq =
            state_mut(&mut self.rt).map_or(0, |state| state.event_loop.tasks.take_seq());
        let fixup_due = self.clock.now();
        let started = Instant::now();
        let collections = self.rt.heap().stats().collections;
        // An animation frame callback is not bound by the budget: only by the time limit.
        let deadline = self.time_limit.and_then(|limit| {
            let limit = if self.in_animation_frame {
                limit
            } else {
                let remaining =
                    self.script_budget.saturating_sub(self.long_task_time.get()) + LONG_TASK;
                limit.min(remaining)
            };
            started.checked_add(limit)
        });
        self.rt.set_deadline(deadline);
        let scope = self.rt.heap_mut().open_scope();
        let result = body(&mut self.rt);
        let body_done = started.elapsed();
        if let Err(error @ (ScriptError::Terminated(_) | ScriptError::Internal(_))) = &result {
            self.note_end_of_run(name, error);
        }
        if is_ended(&self.rt) {
            self.rt.clear_jobs();
        } else if let Err(error) = crate::event_loop::microtask_checkpoint(&mut self.rt) {
            self.note_end_of_run(name, &error);
        }
        let microtasks_done = started.elapsed();
        if let Err(error) = self.rt.heap_mut().close_scope(scope) {
            log::warn!("the handle scope of a task was not the last one: {error:?}");
        }
        self.collect_between_tasks();
        crate::indexed_db::close_collected(&mut self.rt);
        if let Ok(state) = state_mut(&mut self.rt) {
            state.event_loop.nesting = 0;
        }
        if let Err(error) = crate::event_loop::queue_finalization_cleanup(&mut self.rt) {
            log::warn!("cannot queue a finalization cleanup: {error:?}");
        }
        self.rt.set_deadline(None);
        // Another runtime can send messages that take long to deserialize: they do not use
        // up the budget of this one.
        let messages =
            state_mut(&mut self.rt).map_or(Duration::ZERO, |state| state.message_cost.take_time());
        let elapsed = started.elapsed().saturating_sub(messages);
        // The cost of each task, for the measurements of the player (the
        // log target `task-time`, docs/testing.md "The videojs.org player"):
        // `debug` for the tasks of 1 ms and more, `trace` for all.
        let level = if elapsed >= TASK_TIME_LOG {
            log::Level::Debug
        } else {
            log::Level::Trace
        };
        log::log!(target: "task-time", level, "{name}: {:.3} ms", elapsed.as_secs_f64() * 1e3);
        if level == log::Level::Debug {
            // Where a long task spent it: the body, the microtask checkpoint, the rest
            // (the collection between tasks, the cleanup tasks). `elapsed` excludes the message
            // cost, the body and microtask times include it: with messages in the task the
            // parts can add up to more than `elapsed`, and the rest saturates at 0.
            log::debug!(
                target: "task-time",
                "  the body {:.3} ms, the microtasks {:.3} ms, the rest {:.3} ms",
                body_done.as_secs_f64() * 1e3,
                microtasks_done.saturating_sub(body_done).as_secs_f64() * 1e3,
                elapsed.saturating_sub(microtasks_done).as_secs_f64() * 1e3
            );
        }
        let stats = self.rt.heap().stats();
        if stats.collections != collections {
            log::debug!(
                target: "task-time",
                "  the task collected garbage {} time(s), the last pause {:.2} ms, live {} KiB",
                stats.collections - collections,
                stats.last_pause.as_secs_f64() * 1e3,
                stats.live_bytes >> 10
            );
        }
        self.count_time(elapsed);
        self.fix_up_focus(fixup_due, fixup_seq);
        result
    }

    /// The HTML "focus fixup rule" after a task that read the layout
    /// ([`EngineHost::focus_fixup_due`]): queues a task of its own
    /// ([`Task::FocusFixup`]), as Chromium does (measured: the next timer
    /// task sees the focus gone, also a timer that the causing task made after
    /// the layout; an input event that is already on its way comes first). The
    /// task goes to the place that the causing task reserved at its start
    /// (`due` and `seq`). Not for a stopped document, and one task waits at
    /// most.
    fn fix_up_focus(&mut self, due: f64, seq: u64) {
        if self.stopped {
            return;
        }
        let queued = crate::state::state(&self.rt).is_ok_and(|s| s.event_loop.focus_fixup_queued);
        if queued || !crate::state::engine_mut(&mut self.rt).is_ok_and(EngineHost::focus_fixup_due)
        {
            return;
        }
        if let Ok(state) = state_mut(&mut self.rt) {
            state.event_loop.focus_fixup_queued = true;
            state
                .event_loop
                .tasks
                .push_reserved(due, seq, Task::FocusFixup);
        }
    }

    /// The task [`Task::FocusFixup`]: the focused element is checked again
    /// against the layout of now, and loses the focus (`blur` and `focusout`,
    /// no `relatedTarget`) if the page no longer shows it.
    fn focus_fixup_task(&mut self) -> Result<(), ScriptError> {
        if let Ok(state) = state_mut(&mut self.rt) {
            state.event_loop.focus_fixup_queued = false;
        }
        self.task("the focus fixup", |rt| {
            if crate::state::engine_mut(rt).is_ok_and(EngineHost::focus_lost_now) {
                crate::html::focus::user_focus(rt, None, false).map_err(task_error)?;
            }
            Ok(())
        })
    }

    /// The safepoint at the end of a task, when no handle scope is open:
    /// memory that a task charged without running a script (the bytes of a
    /// response, `Heap::generic_resized`) would otherwise stay until the
    /// next script reaches a safepoint, and a page whose requests have no
    /// listeners would never collect. A heap that stays over the limit
    /// stops the document's scripts, as a safepoint in a script does.
    fn collect_between_tasks(&mut self) {
        let heap = self.rt.heap();
        if heap.scope_depth() > 0 || !heap.gc_due() {
            return;
        }
        let started = Instant::now();
        if let Err(error) = self.rt.safepoint() {
            let error = task_error(error);
            report_line(&self.rt, "the heap", &error.to_string());
            self.count_termination(&error);
        }
        log::debug!(
            target: "task-time",
            "garbage collection after a task: {:.2} ms, heap {} KiB",
            started.elapsed().as_secs_f64() * 1e3,
            self.rt.heap().heap_size() >> 10
        );
    }

    /// A limit or an error of the engine ended a run of the task `name`. The end that the
    /// owner of a worker asked for writes nothing.
    fn note_end_of_run(&mut self, name: &str, error: &ScriptError) {
        if !is_ended(&self.rt) {
            report_line(&self.rt, name, &error.to_string());
            self.count_termination(error);
        }
    }

    /// Adds the time of a long task to the document's total; stops the
    /// document's scripts when the total reaches the budget.
    fn count_time(&mut self, elapsed: Duration) {
        // An animation can keep the thread busy as long as each frame is short. A callback that
        // takes longer than a task may by default counts, where a window allows it more time.
        let least = if self.in_animation_frame {
            TASK_TIME_LIMIT
        } else {
            LONG_TASK
        };
        if elapsed < least || self.time_limit.is_none() {
            return;
        }
        self.long_task_time.add(elapsed);
        self.shared.add_long_task(elapsed, self.of_frames);
        let total = self.long_task_time.get();
        if total >= self.script_budget && !self.stopped {
            log::warn!(
                "the scripts of the document stop: its long tasks ran for {:.1} s (the budget is {} s)",
                total.as_secs_f64(),
                self.script_budget.as_secs_f64()
            );
            self.stop();
        }
    }

    /// Counts a task that reached a limit; stops the document's scripts
    /// after the third time limit or the first heap limit.
    fn count_termination(&mut self, error: &ScriptError) {
        use swb_js::Termination;
        match error {
            ScriptError::Terminated(Termination::TimeLimit) => {
                let now = Instant::now();
                let old = self.last_timeout.replace(now);
                // The time of the task itself does not count.
                let memory = self.time_limit.unwrap_or_default() + TIMEOUT_MEMORY;
                if self.long_task_time.falls()
                    && old.is_some_and(|old| now.duration_since(old) > memory)
                {
                    self.timeouts = 0;
                }
                self.timeouts += 1;
            }
            ScriptError::Terminated(Termination::HeapLimit | Termination::OutOfMemory) => {
                self.timeouts = MAX_TIMEOUTS;
                self.failed = true;
                // The owner of a worker gets an `error` event (ADR 0057 section 8),
                // before the end closes the port.
                if let Err(error) = worker_ends::report(&mut self.rt, WorkerReport::Failed) {
                    log::warn!("cannot report the end of a worker: {error:?}");
                }
            }
            _ => return,
        }
        if self.timeouts >= MAX_TIMEOUTS && !self.stopped {
            log::warn!("the scripts of the document stop after a task reached a limit ({error})");
            self.stop();
        }
    }

    /// Closes the connections of the `WebSocket` and `EventSource` objects.
    fn end_connections(&mut self) {
        crate::web_socket::end(&mut self.rt, None);
        crate::event_source::end(&mut self.rt, None);
        crate::indexed_db::end_all(&mut self.rt);
    }

    /// Stops the document's scripts: no task, job or callback runs again. So what waits
    /// for a task goes, with the bytes that it holds in the budget of other runtimes.
    fn stop(&mut self) {
        self.stopped = true;
        self.rt.clear_jobs();
        self.end_connections();
        if let Ok(state) = state_mut(&mut self.rt) {
            state.mutation.close();
            state.custom.close();
            state.doc.messages = crate::messaging::Messages::default();
            for doc in state.docs.iter_mut().flatten() {
                doc.messages = crate::messaging::Messages::default();
            }
            state.ports.close_all();
            state.workers.end_all();
        }
    }
}

/// True if the host asked for the end of all runs: the worker of the runtime is
/// terminated.
pub(crate) fn is_ended(rt: &Runtime) -> bool {
    rt.ends_always()
}

/// The time of a task from which it counts against the document's budget
/// (the threshold of a long task in the Long Tasks API).
const LONG_TASK: Duration = Duration::from_millis(50);

/// The time from which a task is logged at level `debug` (below it: `trace`)
/// with the target `task-time`.
const TASK_TIME_LOG: Duration = Duration::from_millis(1);

/// The longest that the `storage` events of a document hold up the commit that replaces
/// it, apart from the listener that runs when the time ends.
const MAX_STORAGE_FLUSH: Duration = Duration::from_millis(100);

/// Runs `body` with the microtask checkpoints after each listener on (the
/// dispatch of an event of the engine), and off again afterwards.
pub(crate) fn with_listener_checkpoints<R>(
    rt: &mut Runtime,
    body: impl FnOnce(&mut Runtime) -> R,
) -> R {
    set_listener_checkpoints(rt, true);
    let result = body(rt);
    set_listener_checkpoints(rt, false);
    result
}

/// Turns the per-listener checkpoints of an engine dispatch on or off.
fn set_listener_checkpoints(rt: &mut Runtime, on: bool) {
    if let Ok(state) = state_mut(rt) {
        state.event_loop.listener_checkpoints = on;
    }
}

/// Reports an error of a run (see [`crate::errors::report`]); a
/// termination of the report goes up as the task's error.
fn report_error(rt: &mut Runtime, site: &Site<'_>, error: &ScriptError) -> Result<(), ScriptError> {
    crate::errors::report(rt, site, error).map_err(task_error)
}

/// Writes an error line to the log and the console buffer.
pub(crate) fn report_line(rt: &Runtime, name: &str, text: &str) {
    let Some(state) = rt.host_data::<WebState>() else {
        log::warn!(target: "console", "{name}: {text}");
        return;
    };
    state
        .console
        .log_line(log::Level::Warn, &format!("{name}: {text}"));
    state.console.push(
        state.console_frame.get(),
        state.console_worker.as_ref(),
        ConsoleLevel::Error,
        text,
    );
}

/// The text of a script error, `Name: message`. The engine reads the
/// `name` and `message` of a thrown object without calling getters; when it
/// found no `message` (a `DOMException`, whose `name` and `message` are
/// accessors), the serializer reads them, under the time limit of the
/// task. Call it before the next run replaces the last value.
pub(crate) fn thrown_text(rt: &mut Runtime, error: &ScriptError) -> String {
    if let ScriptError::Uncaught { name, .. } = error
        && name.is_empty()
        && let value @ Value::Object(_) = rt.last_value()
    {
        return thrown_value_text(rt, value);
    }
    error_text_of(error)
}

/// The text of a thrown value: `Name: message` of an object with a
/// `message` (read by the serializer), else the value as a string.
pub(crate) fn thrown_value_text(rt: &mut Runtime, value: Value) -> String {
    if !matches!(value, Value::Object(_)) {
        return rt.display(value);
    }
    pin(rt, value);
    let text = serialize(rt, value, JsonForm::Strict, true);
    unpin(rt);
    text.unwrap_or_else(|_| rt.display(value))
}

/// Calls the serializer (the first pinned value).
fn serialize(
    rt: &mut Runtime,
    value: Value,
    form: JsonForm,
    is_error: bool,
) -> Result<String, ScriptError> {
    let serializer = rt
        .host_data::<WebState>()
        .and_then(|s| s.pinned.first().copied())
        .unwrap_or(Value::Undefined);
    let strict = Value::Bool(form == JsonForm::Strict);
    let text = rt.call_function(
        serializer,
        Value::Undefined,
        &[value, strict, Value::Bool(is_error)],
    )?;
    rt.to_rust_string(text).map_err(|e| internal(&e))
}

/// Holds a value across runs (until [`unpin`]).
pub(crate) fn pin(rt: &mut Runtime, value: Value) {
    if let Ok(state) = state_mut(rt) {
        state.pinned.push(value);
    }
}

/// Drops the last pinned value (never the serializer).
pub(crate) fn unpin(rt: &mut Runtime) {
    if let Ok(state) = state_mut(rt)
        && state.pinned.len() > 1
    {
        state.pinned.pop();
    }
}

/// The API error of a task that a host call ended (the engine's event
/// dispatch): a termination, an engine error, or an exception of the
/// bindings outside any listener.
pub(crate) fn task_error(error: VmError) -> ScriptError {
    match error {
        VmError::Terminated(termination) => ScriptError::Terminated(termination),
        VmError::Internal(error) => ScriptError::Internal(error),
        VmError::Raise { kind, message } => ScriptError::Uncaught {
            name: kind.name().to_owned(),
            message: message.into_owned(),
            offset: None,
        },
        VmError::Throw(_) => ScriptError::Uncaught {
            name: String::new(),
            message: "(exception)".to_owned(),
            offset: None,
        },
    }
}

/// The text of a script error for an evaluation (`Name: message`).
fn error_text_of(error: &ScriptError) -> String {
    match error {
        ScriptError::Uncaught { name, message, .. } if name.is_empty() => message.clone(),
        ScriptError::Uncaught { name, message, .. } => format!("{name}: {message}"),
        other => other.to_string(),
    }
}

/// An error of the host's own calls into the runtime (the setup of the
/// bindings, the text of a value): an engine bug or a resource limit,
/// logged with its details.
fn internal(error: &VmError) -> ScriptError {
    log::warn!("the script runtime failed: {error:?}");
    ScriptError::Internal(swb_js::InternalError::Invariant(
        "a call of the host into the runtime failed",
    ))
}
