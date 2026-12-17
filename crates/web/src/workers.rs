//! The `Worker` object (HTML,
//! <https://html.spec.whatwg.org/multipage/workers.html#dedicated-workers-and-the-worker-interface>;
//! ADR 0057 sections 4 and 6 to 8).
//!
//! The constructor checks its arguments, makes the pair of ports between the owner and the
//! worker (`message_port/worker_ends.rs`) and gives the engine a [`WorkerStart`]: plain data
//! for another thread. The engine answers with a [`WorkerHandle`], which ends the worker.
//! The `Worker` is the object of the owner's end, so the messages and the reports of the
//! worker are tasks of that port. The bytes of a Blob URL are taken in the constructor: a
//! URL that is revoked right after it still works (measured).
//!
//! **The end.** `terminate()` ends the worker and closes the port, with what waits in it.
//! After it, after `close()` in the worker, and after a script that did not come,
//! `postMessage()` still serializes the message and detaches the transfer list (measured,
//! case `post-after-the-end` of `tools/probes/workers-thread.json`). [`OwnedWorkers`] has the
//! workers of the runtime: they end with the document that made them, when the scripts of
//! the runtime stop, and with the runtime. A `Worker` that the collector frees only lets its
//! worker go ([`WorkerHandle::release`]); `Role::is_root` says which ones it may free.
//!
//! **The stand-in.** A host that starts no worker (virtual time until step 3.4 of M22, a
//! worker until step 3.5, a runtime without an engine) gets a `Worker` that checks its
//! arguments and then does nothing: the script does not run, a message is serialized and
//! goes nowhere, and no event fires. The first one of a document is logged as a warning,
//! because the page expects a script to run. The ports in its messages stay open, as with a
//! worker that does not use them.
//!
//! Checks of the constructor (measured, probe case `worker-stand-in` in
//! `tools/probes/web-osm-gaps.json`): the URL is parsed against the document
//! base URL (`SyntaxError`: "'URL' is not a valid URL."), and its origin must
//! be the document's, except for a `data:` URL (`SecurityError`: "Script at
//! 'URL' cannot be accessed from origin 'ORIGIN'."; a `blob:` URL has the
//! origin of its inner URL, and one of an opaque origin must be in the store of
//! the agent). `SharedWorker` does not exist in swb: Craigslist
//! then takes its path for browsers without it.

use std::cell::RefCell;
use std::fmt;
use std::sync::{Arc, Weak};

use swb_js::{Gc, Object, Runtime, SourceLocation, Value, VmError, VmResult};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::clock::ClockSeed;
use crate::events::{Extra, TargetData, fire_at_object};
use crate::file_api::{BlobBytes, BlobUrlStore, MAX_HELD_BYTES};
use crate::generated as g;
use crate::generated::types::{
    RequestCredentials, StructuredSerializeOptions, WorkerOptions, WorkerType,
};
use crate::message_port::{OwnedRecord, PortState, WorkerPort, WorkerReport, worker_ends};
use crate::page_budget::{ByteCount, take};
use crate::runtime::{PageShared, short_url};
use crate::state::{WebState, engine, engine_mut, state, state_mut};

// ----- What crosses to the engine and to the thread of the worker -----

/// The engine's side of a worker, for its `Worker` object. No call waits for the thread of
/// the worker.
pub trait WorkerHandle: Send + Sync + fmt::Debug {
    /// Ends the worker: its running task stops at the next time check, and no other starts.
    fn terminate(&self);

    /// No script can reach the `Worker` any more: the worker ends when it is idle. The
    /// collector calls it.
    fn release(&self);

    /// True after [`WorkerHandle::terminate`], and after the worker ended in another way.
    fn ended(&self) -> bool;
}

/// Where the script of a worker comes from.
#[derive(Debug)]
pub enum WorkerScript {
    /// A `blob:` URL: its bytes; `None` for a URL that is not in the store.
    Blob(Option<Arc<HeldBlob>>),
    /// Another URL: the engine fetches it.
    Url,
}

/// The bytes of a Blob that new workers keep alive until they have their script, also after
/// the page revoked the URL. They count in a budget of the page's workers, once for all
/// workers of one Blob that start together.
#[derive(Debug)]
pub struct HeldBlob {
    bytes: BlobBytes,
    kind: String,
    charge: u64,
    count: ByteCount,
}

impl HeldBlob {
    /// True if it holds these bytes of this type.
    fn is(&self, bytes: &BlobBytes, kind: &str) -> bool {
        self.kind == kind && self.bytes.same_pieces(bytes)
    }

    /// `None` if the budget is full.
    fn new(bytes: BlobBytes, kind: String, count: &ByteCount) -> Option<HeldBlob> {
        let charge = bytes.backing_len();
        take(count, charge, MAX_HELD_BYTES).then(|| HeldBlob {
            bytes,
            kind,
            charge,
            count: Arc::clone(count),
        })
    }

    /// The number of bytes.
    pub fn len(&self) -> usize {
        usize::try_from(self.bytes.len()).unwrap_or(usize::MAX)
    }

    /// True if it has no bytes.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The bytes, copied.
    pub fn to_vec(&self) -> Vec<u8> {
        self.bytes.to_vec()
    }

    /// The type of the Blob.
    pub fn content_type(&self) -> &str {
        &self.kind
    }
}

impl Drop for HeldBlob {
    fn drop(&mut self) {
        self.count
            .fetch_sub(self.charge, std::sync::atomic::Ordering::Relaxed);
    }
}

/// What a new worker shares with the page that made it.
#[derive(Clone, Debug)]
pub struct WorkerSurroundings {
    /// What all runtimes of the page share.
    pub(crate) page: PageShared,
    /// The Blob URLs of the agent that made the worker, with the origin of the worker.
    pub(crate) blob_urls: BlobUrlStore,
    /// The number of the owner's frame, for the console.
    pub(crate) frame: u32,
    /// The URL of the worker, for the console.
    pub(crate) url: Arc<str>,
}

/// A new worker ([`crate::EngineHost::start_worker`]): plain data that can go to another
/// thread.
#[derive(Debug)]
pub struct WorkerStart {
    /// The URL of the script, parsed and allowed for the document.
    pub url: String,
    /// Where the script comes from.
    pub script: WorkerScript,
    /// True for `type: "module"`.
    pub module: bool,
    /// `name`.
    pub name: String,
    /// `credentials`, which a module script is fetched with.
    pub credentials: swb_net::CredentialsMode,
    /// The clock of the owner.
    pub clock: ClockSeed,
    /// What the worker shares with its page.
    pub surroundings: WorkerSurroundings,
    /// The worker's end of the pair of ports.
    pub port: WorkerPort,
}

// ----- The workers of a runtime -----

/// The workers that the documents of a runtime made and that run, each with the realm of
/// its document. Its drop ends them.
#[derive(Debug, Default)]
pub(crate) struct OwnedWorkers {
    workers: RefCell<Vec<(u32, Arc<dyn WorkerHandle>)>>,
    /// The scripts of the workers that have not started yet.
    scripts: RefCell<Vec<Weak<HeldBlob>>>,
}

impl OwnedWorkers {
    /// The held bytes of a Blob for a new worker; `None` if the budget `count` is full.
    fn hold(&self, bytes: BlobBytes, kind: String, count: &ByteCount) -> Option<Arc<HeldBlob>> {
        let mut scripts = self.scripts.borrow_mut();
        scripts.retain(|script| script.strong_count() > 0);
        let known = scripts
            .iter()
            .filter_map(Weak::upgrade)
            .find(|script| script.is(&bytes, &kind));
        if known.is_some() {
            return known;
        }
        let held = Arc::new(HeldBlob::new(bytes, kind, count)?);
        scripts.push(Arc::downgrade(&held));
        Some(held)
    }

    fn add(&self, realm: u32, handle: Arc<dyn WorkerHandle>) {
        let mut workers = self.workers.borrow_mut();
        workers.retain(|(_, handle)| !handle.ended());
        workers.push((realm, handle));
    }

    /// The window of `realm` lost its document: its workers end.
    pub(crate) fn end_realm(&self, realm: u32) {
        self.workers.borrow_mut().retain(|(r, handle)| {
            if *r == realm {
                handle.terminate();
            }
            *r != realm
        });
    }

    /// The scripts of the runtime stopped: all its workers end.
    pub(crate) fn end_all(&self) {
        for (_, handle) in self.workers.borrow_mut().drain(..) {
            handle.terminate();
        }
    }
}

impl Drop for OwnedWorkers {
    fn drop(&mut self) {
        self.end_all();
    }
}

// ----- The object -----

/// The state of a `Worker` object, in the data of its event target.
pub(crate) enum WorkerObject {
    /// The owner's end of the pair of ports, and the worker.
    Running {
        port: PortState,
        handle: Arc<dyn WorkerHandle>,
    },
    /// Nothing runs. The ports that its messages carried.
    StandIn { ports: Vec<OwnedRecord> },
}

impl fmt::Debug for WorkerObject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WorkerObject::Running { .. } => "Running",
            WorkerObject::StandIn { .. } => "StandIn",
        })
    }
}

impl Drop for WorkerObject {
    fn drop(&mut self) {
        if let WorkerObject::Running { handle, .. } = self {
            handle.release();
        }
    }
}

/// The data of the `Worker` `this`.
fn worker_of(rt: &mut Runtime, this: Platform) -> b::Result<&mut WorkerObject> {
    b::glue::generic_data_mut::<TargetData>(rt, this)?
        .worker
        .as_deref_mut()
        .ok_or_else(b::glue::illegal_invocation)
}

/// `postMessage()` (HTML "dom-worker-postmessage").
fn post_message(
    cx: &mut Cx<'_>,
    this: Platform,
    message: Value,
    transfer: &[Gc<Object>],
) -> b::Result<()> {
    let record = crate::structured::serialize_for_transfer(cx.rt, message, transfer, None)?;
    let ports = crate::message_port::ports_of(cx.rt)?;
    if let WorkerObject::Running { port, .. } = worker_of(cx.rt, this)? {
        let id = port.id();
        return crate::message_port::send(cx.rt, &ports, id, record, transfer);
    }
    crate::structured::detach_transfer(cx.rt, transfer)?;
    if !record.ports().is_empty() {
        let record = OwnedRecord::new(ports.hub(), record.only_ports());
        if let WorkerObject::StandIn { ports } = worker_of(cx.rt, this)? {
            ports.push(record);
        }
    }
    Ok(())
}

/// Fires `error` at the `Worker` `object` for what its worker reported. An exception that
/// no listener cancels goes on to the global object, with no console line in between; the
/// failure of the script does not (measured, case `error-reaches-the-window`).
pub(crate) fn fire_report(
    rt: &mut Runtime,
    object: Gc<Object>,
    report: WorkerReport,
) -> VmResult<()> {
    let WorkerReport::Error(error) = report else {
        return fire_at_object(rt, object, g::EVENT, "error", true, Extra::None).map(drop);
    };
    let SourceLocation { name, line, column } = error.location();
    let extra = Extra::Error {
        message: error.message.clone(),
        filename: name,
        lineno: line,
        colno: column,
        error: Value::Null,
    };
    if fire_at_object(rt, object, g::ERROR_EVENT, "error", true, extra)? {
        crate::errors::report_worker_error(rt, &error)?;
    }
    Ok(())
}

/// The script of a new worker at `url`.
fn script_of(rt: &Runtime, url: &str) -> VmResult<WorkerScript> {
    if !url.starts_with("blob:") {
        return Ok(WorkerScript::Url);
    }
    let state = state(rt)?;
    let Some((bytes, kind)) = state.blob_urls.get(url) else {
        return Ok(WorkerScript::Blob(None));
    };
    let held = state.workers.hold(bytes, kind, state.page.worker_blobs());
    if held.is_none() {
        log::warn!(
            "new Worker({}): the scripts of the page's new workers hold {MAX_HELD_BYTES} bytes; the worker does not run",
            short_url(url)
        );
    }
    Ok(WorkerScript::Blob(held))
}

/// Starts the worker of the `Worker` object `data`: its end of the pair of ports.
fn start(
    cx: &mut Cx<'_>,
    url: String,
    options: WorkerOptions,
) -> b::Result<Option<(u64, Arc<dyn WorkerHandle>)>> {
    let ports = crate::message_port::ports_of(cx.rt)?;
    let script = script_of(cx.rt, &url)?;
    let page = state(cx.rt)?.page.clone();
    let (id, port) = worker_ends::new_pair(cx, &ports, page.worker_messages())?;
    let state = state(cx.rt)?;
    let start = WorkerStart {
        script,
        module: matches!(options.type_, WorkerType::Module),
        name: options.name,
        credentials: match options.credentials {
            RequestCredentials::Omit => swb_net::CredentialsMode::Omit,
            RequestCredentials::SameOrigin => swb_net::CredentialsMode::SameOrigin,
            RequestCredentials::Include => swb_net::CredentialsMode::Include,
        },
        clock: state.doc.clock.page.seed(),
        surroundings: WorkerSurroundings {
            page,
            // The worker of a `data:` URL has an opaque origin of its own.
            blob_urls: if url.starts_with("data:") {
                state.blob_urls.with_own_origin()
            } else {
                state.blob_urls.clone()
            },
            frame: state.console_frame.get(),
            url: Arc::from(url.as_str()),
        },
        port,
        url,
    };
    let handle = engine_mut(cx.rt)?.start_worker(start);
    if handle.is_none() {
        worker_ends::close_outside(&ports, id);
    }
    Ok(handle.map(|handle| (id, handle)))
}

/// Logs that `new Worker(url)` runs nothing: a warning for the first one of a document.
fn note_stand_in(rt: &mut Runtime, url: &str) -> VmResult<()> {
    let warned = &mut state_mut(rt)?.doc.warned_no_workers;
    if std::mem::replace(warned, true) {
        log::debug!("new Worker({}): a stand-in", short_url(url));
    } else {
        log::warn!(
            "new Worker({}): no workers here; the script does not run and the worker never answers",
            short_url(url)
        );
    }
    Ok(())
}

impl g::worker::WorkerImpl for WebState {
    /// <https://html.spec.whatwg.org/multipage/workers.html#dom-worker>
    fn constructor(
        cx: &mut Cx<'_>,
        script_url: String,
        options: WorkerOptions,
    ) -> b::Result<Gc<Object>> {
        let Some(resolved) = engine_mut(cx.rt)?.parse_url(&script_url) else {
            return Err(Exception::dom(
                "SyntaxError",
                format!("'{script_url}' is not a valid URL."),
            ));
        };
        let origin = engine(cx.rt)?.origin_text();
        if !may_load(&resolved, &origin) && !is_own_blob(cx.rt, &resolved, &origin)? {
            return Err(Exception::security(format!(
                "Script at '{resolved}' cannot be accessed from origin '{origin}'."
            )));
        }
        // The object first: after the start nothing can fail.
        let mut data = TargetData::default();
        data.worker = Some(Box::new(WorkerObject::StandIn { ports: Vec::new() }));
        let data = cx.rt.alloc_host_data(data)?;
        let object = cx.new_instance::<WebState>(data)?;
        let started = if engine(cx.rt)?.starts_workers() {
            start(cx, resolved.clone(), options)?
        } else {
            None
        };
        match started {
            Some((id, handle)) => bind(cx, object, id, handle)?,
            None => note_stand_in(cx.rt, &resolved)?,
        }
        Ok(object)
    }

    fn terminate(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        let ports = crate::message_port::ports_of(cx.rt)?;
        if let WorkerObject::Running { port, handle } = worker_of(cx.rt, this)? {
            handle.terminate();
            worker_ends::close_outside(&ports, port.id());
        }
        Ok(())
    }

    fn post_message_1(
        cx: &mut Cx<'_>,
        this: Platform,
        message: Value,
        transfer: Vec<Gc<Object>>,
    ) -> b::Result<()> {
        post_message(cx, this, message, &transfer)
    }

    fn post_message_2(
        cx: &mut Cx<'_>,
        this: Platform,
        message: Value,
        options: StructuredSerializeOptions,
    ) -> b::Result<()> {
        post_message(cx, this, message, &options.transfer)
    }
}

/// The `Worker` `object` gets its worker `handle` and the end `id` of their ports.
fn bind(
    cx: &mut Cx<'_>,
    object: Gc<Object>,
    id: u64,
    handle: Arc<dyn WorkerHandle>,
) -> b::Result<()> {
    let realm = cx.realm();
    let ports = crate::message_port::ports_of(cx.rt)?;
    state(cx.rt)?.workers.add(realm, Arc::clone(&handle));
    let Some((_, swb_js::HostData::Generic(data))) = cx.rt.host_object(object.into()) else {
        return Err(VmError::type_error("a Worker without data").into());
    };
    worker_ends::bind_outside(&ports, id, (object, realm), data, Arc::clone(&handle));
    let data = cx.rt.heap_mut().generic_mut::<TargetData>(data);
    data.map_err(VmError::from)?.worker = Some(Box::new(WorkerObject::Running {
        port: PortState::new(id, &ports),
        handle,
    }));
    Ok(())
}

/// True if `url` is a Blob URL of a document of the opaque origin `origin` (`file:`, a
/// sandbox): the store of its agent has it (measured, case
/// `blob-worker-of-an-opaque-origin` of `tools/probes/workers-thread.json`). Not for a
/// stand-in, which keeps its answers until it goes.
fn is_own_blob(rt: &Runtime, url: &str, origin: &str) -> VmResult<bool> {
    Ok(origin == "null"
        && url.starts_with("blob:null/")
        && engine(rt)?.starts_workers()
        && state(rt)?.blob_urls.get(url).is_some())
}

/// True if a document of `origin` (serialized; `"null"` for an opaque one)
/// may make a worker of the script at `url` (serialized): the same origin,
/// or a `data:` URL.
fn may_load(url: &str, origin: &str) -> bool {
    let Ok(url) = url::Url::parse(url) else {
        return false;
    };
    if url.scheme() == "data" {
        return true;
    }
    let script_origin = url.origin().ascii_serialization();
    script_origin != "null" && script_origin == origin
}

#[cfg(test)]
mod tests {
    use super::may_load;

    #[test]
    fn the_script_must_have_the_origin_of_the_document() {
        let origin = "http://127.0.0.1:8000";
        assert!(may_load("http://127.0.0.1:8000/w.js", origin));
        assert!(may_load("blob:http://127.0.0.1:8000/1234", origin));
        assert!(may_load("data:text/javascript,1", origin));
        assert!(!may_load("http://127.0.0.1:8001/w.js", origin));
        assert!(!may_load("https://127.0.0.1:8000/w.js", origin));
        assert!(!may_load("blob:http://example.com/1234", origin));
        assert!(!may_load("javascript:1", origin));
        assert!(!may_load("about:blank", origin));
        assert!(!may_load("file:///w.js", origin));
        // An opaque origin has no script of its own origin.
        assert!(!may_load("file:///w.js", "null"));
        assert!(!may_load("http://127.0.0.1:8000/w.js", "null"));
        assert!(may_load("data:text/javascript,1", "null"));
    }
}
