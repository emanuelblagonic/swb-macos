//! `fetch()`, `Headers`, `Request` and `Response` (M8 feature 10a, ADR 0028
//! section 12; Fetch Standard, <https://fetch.spec.whatwg.org/>).
//!
//! - `headers`: the header list with its guards, sorted iteration.
//! - `body`: the state of a body (bytes, a stream or a body from the
//!   network), `extract` and the Body mixin methods; `consume`: the read of
//!   a whole body; `network`: the bodies that arrive in parts.
//! - `request`, `response`: the two classes and their constructors.
//! - this module: `fetch()` ([`fetch_impl`]), the table of calls in
//!   flight, the completion that the engine hands back
//!   ([`complete`], [`abort_fetch`]).
//!
//! # Data flow
//!
//! `fetch(input, init)` builds the request ([`request::build`]), checks the
//! scheme, hands a `swb_net::Request` to the engine
//! ([`crate::EngineHost::start_api_fetch`]) and returns a pending promise
//! that the table of calls keeps. The engine's loader fetches it (CORS,
//! credentials and redirects are in `net`, `swb_net::fetch_request`) and the
//! page's loop hands the result back as a task
//! ([`crate::ScriptRuntime::api_fetch_completed`]), which resolves the
//! promise with a `Response` or rejects it with `TypeError: Failed to fetch`
//! and logs Chromium's console message for a CORS failure. An abort of the
//! request's signal rejects the promise with the signal's reason and tells
//! the engine to drop the request ([`crate::EngineHost::cancel_api_fetch`]).
//!
//! In real time the request carries a [`swb_net::Incoming`] (M22 step 6,
//! ADR 0058 section 5): the engine delivers the response at its head, and
//! the body arrives in parts (`network.rs`). After the head an abort errors
//! the body's stream with an `AbortError`, rejects a read that waits and
//! stops the download ([`abort_body`]). In virtual time the response
//! arrives with its whole body, which the runtime shows in parts of 64 KiB,
//! one task each.
//!
//! # Deviations
//!
//! - A `ReadableStream` as the body of a `Request` or of `fetch()` is a
//!   `TypeError` (no request streams, ADR 0058 section 1).
//! - Only `http:`, `https:`, `data:` and `blob:` URLs are fetched.

pub(crate) mod body;
pub(crate) mod consume;
pub(crate) mod headers;
pub(crate) mod network;
pub(crate) mod request;
pub(crate) mod response;

use std::collections::HashMap;
use std::sync::{Arc, Weak};

pub(crate) use body::utf8_text;

use swb_js::{Gc, Object, Runtime, ThrowKind, Tracer, Value, VmResult};

use crate::bindings::{self as b, Cx, Exception};
use crate::generated::types::RequestInit;
use crate::performance::resource::ResourceLoad;
use crate::state::{engine_mut, state, state_mut};

/// A call of `fetch()` in flight.
#[derive(Debug)]
struct Pending {
    promise: Gc<Object>,
    /// The signal that aborts the call (the caller's, or a signal that
    /// never aborts).
    signal: Gc<Object>,
    /// The request URL, for an opaque-redirect response.
    url: String,
    /// True for a `HEAD` request (its response has no body).
    head: bool,
    /// The body, if the engine delivers the response at its head.
    incoming: PendingBody,
}

/// The body of a call in flight. A call that ends without its response (the
/// runtime goes, the call is aborted) cancels it, so that the thread drops
/// what it read.
#[derive(Debug)]
pub(crate) struct PendingBody(pub(crate) Option<Arc<swb_net::Incoming>>);

impl Drop for PendingBody {
    fn drop(&mut self) {
        if let Some(incoming) = self.0.take() {
            incoming.cancel();
        }
    }
}

/// The `fetch()` calls in flight, by the id that the engine knows.
#[derive(Debug, Default)]
pub(crate) struct Fetches {
    pending: HashMap<u64, Pending>,
    /// The `XMLHttpRequest` objects in flight, by request id (`xhr.rs`).
    pub(crate) xhrs: HashMap<u64, Gc<Object>>,
    /// The `EventSource` objects whose request is in flight: their places in the
    /// table of the runtime (`event_source.rs`) by request id.
    pub(crate) event_sources: HashMap<u64, u64>,
    /// The beacons in flight (`navigator.sendBeacon`): their sizes by id.
    pub(crate) beacons: HashMap<u64, usize>,
    /// The requests that did not go to the network (Blob URLs, refused
    /// requests), by id, until their task runs.
    local: HashMap<u64, Local>,
    /// The entries of `local` that hold a Blob (at most [`MAX_LOCAL_BLOBS`]).
    local_blobs: usize,
    /// True after the warning about [`MAX_LOCAL_BLOBS`].
    local_warned: bool,
    next_local: u64,
    /// The reads of whole bodies (`consume.rs`) that wait for a task, by id.
    pub(crate) reads: HashMap<u64, Gc<Object>>,
    pub(crate) next_read: u64,
    /// The requests to the network that have no resource timing entry yet:
    /// their names, initiators and start times, by id.
    started: HashMap<u64, ResourceLoad>,
}

/// A request that does not go to the network, until its task runs.
#[derive(Debug)]
enum Local {
    /// The result is known.
    Done(Result<swb_net::Response, swb_net::NetError>),
    /// A `GET` of a Blob URL: the handle of the Blob (a cheap clone; the
    /// bytes are copied into the response when the task runs, one request at
    /// a time) and its type.
    Blob {
        url: swb_net::Url,
        bytes: crate::file_api::BlobBytes,
        kind: String,
        integrity: Option<Arc<swb_net::Integrity>>,
    },
    /// The answer of the network to a request of a worker.
    Answer(Box<swb_net::Completion>),
}

/// What the loader found about a request besides its result.
#[derive(Debug, Default)]
pub(crate) struct NetFacts {
    pub(crate) timing: Option<Box<swb_net::Timing>>,
    /// The response is that of another request (a preload): no entry.
    pub(crate) followed: bool,
}

/// How long [`crate::EngineHost::fetch_and_wait`] waits: a worker in milliseconds of page
/// time, a document in what is left of the time of its task (a request of a document has
/// no timeout of its own).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wait {
    /// A worker's `timeout`, in milliseconds of page time.
    PageMillis(f64),
    /// A document: at most this long.
    Task(std::time::Duration),
}

/// The answer of [`crate::EngineHost::fetch_and_wait`].
#[derive(Debug)]
pub enum WaitedFetch {
    /// The response or the error.
    Answer(Box<swb_net::Completion>),
    /// The time was over first.
    TimedOut,
    /// The request was not allowed, or too many wait.
    Refused,
    /// The worker was told to end.
    Ended,
}

/// The most requests of Blob URLs that wait for their task. A request past
/// it fails like one that the engine refuses (a network error). The
/// requests of the network are bounded by the places and the queue of the
/// engine (ADR 0028 section 16).
const MAX_LOCAL_BLOBS: usize = 256;

impl Fetches {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        for pending in self.pending.values() {
            tracer.object(pending.promise);
            tracer.object(pending.signal);
        }
        for xhr in self.xhrs.values() {
            tracer.object(*xhr);
        }
        for read in self.reads.values() {
            tracer.object(*read);
        }
    }
}

pub(super) use crate::bindings::glue::{generic_data as generic, generic_data_mut as generic_mut};

/// `value` parsed against the document's base URL and serialized, or
/// `None` if it does not parse.
pub(crate) fn engine_parse_url(rt: &mut Runtime, value: &str) -> b::Result<Option<String>> {
    Ok(engine_mut(rt)?.parse_url(value))
}

/// A `TypeError: Failed to fetch` for a rejection.
fn network_error(rt: &mut Runtime) -> VmResult<Value> {
    Ok(rt
        .new_error(ThrowKind::TypeError, "Failed to fetch")?
        .into())
}

/// Rejects a new promise with `reason`.
fn rejected(rt: &mut Runtime, realm: u32, reason: Value) -> b::Result<Gc<Object>> {
    b::convert::rejected_promise(rt, realm, reason)
}

/// `fetch(input, init)` (Fetch "fetch method").
///
/// <https://fetch.spec.whatwg.org/#fetch-method>
fn fetch_impl(cx: &mut Cx<'_>, input: Value, init: RequestInit) -> b::Result<Gc<Object>> {
    let realm = cx.realm();
    let request = request::build(cx.rt, realm, input, init, false)?;
    if crate::abort::is_aborted(cx.rt, request.signal)? {
        let reason = crate::abort::reason_of(cx.rt, request.signal)?;
        return rejected(cx.rt, realm, reason);
    }
    let Some(mut net_request) = request::to_net_request(cx.rt, &request)? else {
        let error = network_error(cx.rt)?;
        return rejected(cx.rt, realm, error);
    };
    let scheme = net_request.url.scheme().to_owned();
    if !matches!(scheme.as_str(), "http" | "https" | "data" | "blob") {
        crate::runtime::report_line(
            cx.rt,
            "fetch",
            &format!(
                "Fetch API cannot load {}. URL scheme \"{scheme}\" is not supported.",
                request.url
            ),
        );
        let error = network_error(cx.rt)?;
        return rejected(cx.rt, realm, error);
    }
    let head = net_request.method == swb_net::Method::Head;
    let incoming = if scheme == "blob" {
        None
    } else {
        network::new_incoming(cx.rt)?
    };
    net_request.incoming.clone_from(&incoming);
    let promise = cx.rt.new_pending_promise(realm)?;
    let mut started = start_request(cx.rt, net_request, "fetch")?;
    if started.is_none() && scheme != "blob" && network::collection_due(cx.rt)? {
        // The budget may be full of the bodies of responses that no script
        // reaches (ADR 0058 section 5): one collection, then once more. What
        // this call holds stays.
        for object in [promise, request.signal, request.headers] {
            b::keep(cx.rt, object.into());
        }
        cx.rt.collect();
        // The refused request is gone: the same one again from the request's
        // data (a copy of the request for every call would copy its upload
        // body for a rare retry).
        if let Some(mut again) = request::to_net_request(cx.rt, &request)? {
            again.incoming.clone_from(&incoming);
            started = start_request(cx.rt, again, "fetch")?;
        }
    }
    let Some(id) = started else {
        // The engine warned, once for a queue that stays full.
        log::debug!("fetch({}) was refused", request.url);
        let error = network_error(cx.rt)?;
        cx.rt.reject_pending_promise(promise, error)?;
        return Ok(promise);
    };
    crate::abort::register_fetch(cx.rt, request.signal, id)?;
    state_mut(cx.rt)?.doc.fetches.pending.insert(
        id,
        Pending {
            promise,
            signal: request.signal,
            url: request.url,
            head,
            incoming: PendingBody(incoming),
        },
    );
    Ok(promise)
}

/// The result of a fetch of the engine: the final response with its kind,
/// or the error. `reservation` holds the bytes of a whole body in the
/// document's budget; a `fetch()` keeps it until the page has read them.
pub(crate) fn complete(
    rt: &mut Runtime,
    id: u64,
    result: Result<swb_net::Response, swb_net::NetError>,
    kind: swb_net::ResponseKind,
    reservation: Option<Arc<swb_net::Reservation>>,
    net: NetFacts,
) -> VmResult<()> {
    let load = take_load(rt, id, net)?;
    // A response that the page cannot read has no entry (measured in
    // Chromium 148: `fetch()` with `no-cors` to another origin), unlike an
    // opaque-redirect response, which has an entry without details.
    let load = load.filter(|_| kind != swb_net::ResponseKind::Opaque);
    // A streamed body makes its entry when it ends; the others now, before
    // any event or promise of the answer.
    let streams = state(rt)?
        .doc
        .fetches
        .pending
        .get(&id)
        .is_some_and(|pending| pending.incoming.0.is_some());
    let load = match load {
        Some(load) if streams && result.is_ok() => Some(load),
        load => {
            record(rt, load)?;
            None
        }
    };
    if let Some(size) = state_mut(rt)?.doc.fetches.beacons.remove(&id) {
        // A beacon has no handler; the quota returns.
        let state = state_mut(rt)?;
        state.doc.beacon_bytes = state.doc.beacon_bytes.saturating_sub(size);
        return Ok(());
    }
    if let Some(xhr) = state_mut(rt)?.doc.fetches.xhrs.remove(&id) {
        return crate::xhr::completed(rt, xhr, id, result);
    }
    if let Some(source) = state_mut(rt)?.doc.fetches.event_sources.remove(&id) {
        return crate::event_source::completed(rt, source, id, result, reservation);
    }
    if let Some(track) = state_mut(rt)?.doc.text_tracks.take_fetch(id) {
        return crate::text_tracks::fetch_completed(rt, track, result);
    }
    let Some(pending) = state_mut(rt)?.doc.fetches.pending.remove(&id) else {
        // Aborted before.
        return Ok(());
    };
    // Out of the table, the promise and the signal live as long as the
    // task's scope (the response is made before the promise settles).
    rt.heap_mut().record(pending.promise);
    rt.heap_mut().record(pending.signal);
    crate::abort::unregister_fetch(rt, pending.signal, id);
    let mut pending = pending;
    let incoming = pending.incoming.0.take();
    complete_fetch(rt, &pending, incoming, load, result, kind, reservation)
}

/// The resource entry to make of the request `id`, with what the loader
/// found; `None` if it has none.
fn take_load(rt: &mut Runtime, id: u64, net: NetFacts) -> VmResult<Option<ResourceLoad>> {
    let load = state_mut(rt)?.doc.fetches.started.remove(&id);
    Ok(load.filter(|_| !net.followed).map(|load| ResourceLoad {
        timing: net.timing,
        ..load
    }))
}

fn record(rt: &mut Runtime, load: Option<ResourceLoad>) -> VmResult<()> {
    match load {
        Some(load) => crate::performance::resource::record(rt, load),
        None => Ok(()),
    }
}

/// Drops the request `id` at the engine (an abort, a timeout or the end of
/// its object); its resource entry has the times only.
pub(crate) fn cancel_request(rt: &mut Runtime, id: u64) -> VmResult<()> {
    let load = take_load(rt, id, NetFacts::default())?;
    record(rt, load)?;
    if let Ok(host) = engine_mut(rt) {
        host.cancel_api_fetch(id);
    }
    Ok(())
}

/// The body of the response of `pending`: the parts that the network
/// writes, or a whole body shown in parts. `None` for a body that the page
/// cannot have (an opaque response, a null body status): its download stops.
fn body_of(
    rt: &mut Runtime,
    pending: &Pending,
    incoming: Option<Arc<swb_net::Incoming>>,
    load: Option<ResourceLoad>,
    response: &mut swb_net::Response,
    kind: swb_net::ResponseKind,
    reservation: Option<Arc<swb_net::Reservation>>,
) -> VmResult<Option<body::BodyState>> {
    if !response::has_body(kind) {
        if let Some(incoming) = &incoming {
            incoming.cancel();
        }
        record(rt, load)?;
        return Ok(None);
    }
    // A null body status and the response to `HEAD` have an empty body with
    // a stream (Chromium 148; the standard says null: case
    // `null-body-statuses` of `tools/probes/fetch-bodies.json`).
    let empty = pending.head || response::is_null_body_status(response.status);
    let reader = match incoming {
        Some(incoming) if !empty => network::open(rt, incoming, load)?,
        incoming => {
            if let Some(incoming) = &incoming {
                incoming.cancel();
            }
            record(rt, load)?;
            let bytes = std::mem::take(&mut response.body);
            let bytes = if empty { Vec::new() } else { bytes };
            network::open_staged(rt, bytes, reservation)?
        }
    };
    Ok(Some(body::BodyState::of_network(reader)))
}

fn complete_fetch(
    rt: &mut Runtime,
    pending: &Pending,
    incoming: Option<Arc<swb_net::Incoming>>,
    load: Option<ResourceLoad>,
    result: Result<swb_net::Response, swb_net::NetError>,
    kind: swb_net::ResponseKind,
    reservation: Option<Arc<swb_net::Reservation>>,
) -> VmResult<()> {
    match result {
        Ok(mut response) => {
            let body = body_of(
                rt,
                pending,
                incoming,
                load,
                &mut response,
                kind,
                reservation,
            )?;
            let has_body = body.is_some();
            let object =
                response::from_net(rt, 0, &response, kind, &pending.url, body, pending.signal);
            match object {
                Ok(object) => {
                    if has_body {
                        // An abort after the head errors the body.
                        crate::abort::register_body(rt, pending.signal, object)?;
                    }
                    rt.resolve_pending_promise(pending.promise, object.into())
                }
                Err(error) => {
                    // The response does not fit in the heap: the promise
                    // rejects (a pending promise would never settle).
                    log::warn!("fetch({}): {:?}", pending.url, exception_error(error));
                    let reason = network_error(rt)?;
                    rt.reject_pending_promise(pending.promise, reason)
                }
            }
        }
        Err(error) => {
            match error.console_message("fetch") {
                Some(message) => crate::runtime::report_line(rt, "fetch", &message),
                None if matches!(error, swb_net::NetError::OverBudget { .. }) => {
                    log::warn!("fetch({}) failed: {error}", pending.url);
                }
                None => log::debug!("fetch({}) failed: {error}", pending.url),
            }
            let reason = network_error(rt)?;
            rt.reject_pending_promise(pending.promise, reason)
        }
    }
}

/// The first id of the requests that do not go to the network.
const LOCAL_BASE: u64 = 1 << 62;

/// Starts `request`: a `blob:` URL is answered from the Blob URL store in
/// a task of its own, anything else goes to the engine. `None` if the
/// engine refused it or too many requests of Blob URLs wait.
pub(crate) fn start_request(
    rt: &mut Runtime,
    request: swb_net::Request,
    initiator: &'static str,
) -> VmResult<Option<u64>> {
    if request.url.scheme() != "blob" {
        let load = resource_load(rt, &request.url, initiator)?;
        let id = engine_mut(rt)?.start_api_fetch(request);
        if let Some(id) = id {
            state_mut(rt)?.doc.fetches.started.insert(id, load);
        }
        return Ok(id);
    }
    let entry = state(rt)?.blob_urls.get(request.url.as_str());
    let local = match entry {
        Some((bytes, kind)) if request.method == swb_net::Method::Get => Local::Blob {
            url: request.url,
            bytes,
            kind,
            integrity: request.integrity,
        },
        // A revoked or unknown URL, one of another origin, a method other than `GET`.
        _ => Local::Done(Err(swb_net::NetError::UnsupportedScheme("blob".to_owned()))),
    };
    if let Local::Blob { bytes, .. } = &local {
        let state = state_mut(rt)?;
        if state.doc.fetches.local_blobs >= MAX_LOCAL_BLOBS {
            if !state.doc.fetches.local_warned {
                state.doc.fetches.local_warned = true;
                log::warn!("too many requests of Blob URLs wait: {MAX_LOCAL_BLOBS}");
            }
            return Ok(None);
        }
        // The page may drop the Blob while the request waits.
        if !state.held_blobs.hold(bytes) {
            return Ok(None);
        }
    }
    Ok(Some(queue_local(rt, local)?))
}

/// The record of a request that starts now.
fn resource_load(
    rt: &Runtime,
    url: &swb_net::Url,
    initiator: &'static str,
) -> VmResult<ResourceLoad> {
    Ok(ResourceLoad {
        name: url.to_string(),
        initiator,
        start: state(rt)?.doc.clock.page_now(),
        render_blocking: false,
        timing: None,
    })
}

/// Queues the completion of a request that did not go to the network.
pub(crate) fn finish_locally(
    rt: &mut Runtime,
    result: Result<swb_net::Response, swb_net::NetError>,
) -> VmResult<u64> {
    queue_local(rt, Local::Done(result))
}

/// Queues the task in which the request gets the answer `completion` of the network: the loop
/// of a worker calls it, so the task has its place among the timers and the messages.
pub(crate) fn queue_answer(rt: &mut Runtime, completion: Box<swb_net::Completion>) -> VmResult<()> {
    queue_local_as(rt, completion.id, Local::Answer(completion))
}

fn queue_local(rt: &mut Runtime, local: Local) -> VmResult<u64> {
    let state = state_mut(rt)?;
    state.doc.fetches.next_local += 1;
    let id = LOCAL_BASE + state.doc.fetches.next_local;
    queue_local_as(rt, id, local)?;
    Ok(id)
}

fn queue_local_as(rt: &mut Runtime, id: u64, local: Local) -> VmResult<()> {
    let state = state_mut(rt)?;
    if matches!(local, Local::Blob { .. }) {
        state.doc.fetches.local_blobs += 1;
    }
    state.doc.fetches.local.insert(id, local);
    let due = state.doc.clock.page_now();
    state
        .event_loop
        .tasks
        .push(due, crate::event_loop::Task::LocalFetch(id));
    Ok(())
}

/// Runs `request` and waits for the answer: a synchronous `XMLHttpRequest`. `timeout` is in
/// milliseconds (a worker). A document waits no longer than its task may run. The Blob of a
/// Blob URL comes with the answer, which has a copy of its bytes: it is held
/// ([`crate::file_api::HeldBlobs`]), and the caller releases it when the copy is in the script
/// heap.
pub(crate) fn fetch_and_wait(
    rt: &mut Runtime,
    request: swb_net::Request,
    timeout: Option<f64>,
) -> VmResult<(WaitedFetch, Option<crate::file_api::BlobBytes>)> {
    if request.url.scheme() != "blob" {
        let wait = if crate::worker_global::is_worker(rt) {
            timeout.map(Wait::PageMillis)
        } else {
            rt.deadline()
                .map(|end| Wait::Task(end.saturating_duration_since(std::time::Instant::now())))
        };
        let load = resource_load(rt, &request.url, "xmlhttprequest")?;
        let answer = engine_mut(rt)?.fetch_and_wait(request, wait);
        if let WaitedFetch::Answer(completion) = &answer {
            let timing = completion.timing.clone();
            record(rt, Some(ResourceLoad { timing, ..load }))?;
        }
        return Ok((answer, None));
    }
    let entry = state(rt)?.blob_urls.get(request.url.as_str());
    let (result, held) = match entry {
        Some((bytes, kind)) if request.method == swb_net::Method::Get => {
            if !state_mut(rt)?.held_blobs.hold(&bytes) {
                return Ok((WaitedFetch::Refused, None));
            }
            (Ok(blob_response(request.url, &bytes, kind)), Some(bytes))
        }
        _ => {
            let error = swb_net::NetError::UnsupportedScheme("blob".to_owned());
            (Err(error), None)
        }
    };
    let answer = WaitedFetch::Answer(Box::new(swb_net::Completion {
        id: 0,
        client: swb_net::NO_CLIENT,
        result,
        kind: swb_net::ResponseKind::Basic,
        reservation: None,
        late: None,
        timing: None,
        followed: false,
        prepared: None,
    }));
    Ok((answer, held))
}

/// The response for a `blob:` request: the stored bytes with their type.
fn blob_response(
    url: swb_net::Url,
    bytes: &crate::file_api::BlobBytes,
    kind: String,
) -> swb_net::Response {
    let mut headers = swb_net::Headers::default();
    if !kind.is_empty() {
        headers.append("content-type", kind);
    }
    headers.append("content-length", bytes.len().to_string());
    swb_net::Response {
        url,
        status: 200,
        headers,
        body: bytes.to_vec(),
        redirected: false,
    }
}

/// The task of a request that did not go to the network.
pub(crate) fn local_completed(rt: &mut Runtime, id: u64) -> VmResult<()> {
    let state = state_mut(rt)?;
    let Some(local) = state.doc.fetches.local.remove(&id) else {
        return Ok(());
    };
    let result = match local {
        Local::Done(result) => result,
        Local::Answer(completion) => {
            let swb_net::Completion {
                result,
                kind,
                reservation,
                timing,
                followed,
                ..
            } = *completion;
            // A body of a `fetch()` keeps the reservation until it is read.
            let net = NetFacts { timing, followed };
            return complete(rt, id, result, kind, reservation, net);
        }
        Local::Blob {
            url,
            bytes,
            kind,
            integrity,
        } => {
            state.doc.fetches.local_blobs = state.doc.fetches.local_blobs.saturating_sub(1);
            // The copy happens here, one request at a time; its owner (an
            // XHR or a `Response`) charges it to the heap.
            let response = blob_response(url, &bytes, kind);
            state.held_blobs.release(&bytes);
            match integrity {
                Some(integrity) => integrity
                    .check(&response.url, swb_net::ResponseKind::Basic, &response.body)
                    .map(|()| response),
                None => Ok(response),
            }
        }
    };
    complete(
        rt,
        id,
        result,
        swb_net::ResponseKind::Basic,
        None,
        NetFacts::default(),
    )
}

/// A body from the network that a signal aborts after its response came
/// (M22 step 6): a weak hold on the response and on its body, so that a
/// signal that many `fetch()` calls share keeps none of their responses
/// alive. The handle of the response is not traced; once the collector
/// frees the response, the generation of the handle makes it stale.
#[derive(Debug)]
pub(crate) struct BodyLink {
    response: Gc<Object>,
    realm: u32,
    incoming: Weak<swb_net::Incoming>,
    /// The key of the body in the table of the runtime (`network.rs`).
    tag: u64,
}

impl BodyLink {
    /// The link of the body of `response`; `None` for a body that does not
    /// come from the network.
    pub(crate) fn new(rt: &mut Runtime, response: Gc<Object>) -> Option<BodyLink> {
        let realm = b::glue::realm_of(rt, response);
        let (incoming, tag) = response::body_parts(rt, response)?.network?;
        Some(BodyLink {
            response,
            realm,
            incoming: Arc::downgrade(&incoming),
            tag,
        })
    }

    /// True while an abort can change the body: it was not cancelled (a
    /// read to the end, `cancel()`, an abort and the collection of its last
    /// reader cancel it). A body that the page holds and has not read is
    /// live, also when all of it arrived, and so is one whose stream the
    /// page holds without the response.
    pub(crate) fn is_live(&self) -> bool {
        self.incoming
            .upgrade()
            .is_some_and(|incoming| !incoming.is_cancelled())
    }
}

/// The signal of a `fetch()` aborted after its response came (Fetch "abort
/// fetch", <https://fetch.spec.whatwg.org/#abort-fetch>, the steps for the
/// response's body): the download stops, the body's stream errors with an
/// `AbortError`, and a read that waits for the body rejects with one
/// (measured in M8: an `AbortError`, whatever the reason). A read that
/// starts later finds the signal aborted (`body.rs`).
pub(crate) fn abort_body(rt: &mut Runtime, link: &BodyLink) -> VmResult<()> {
    let realm = link.realm;
    if let Some(incoming) = link.incoming.upgrade() {
        incoming.cancel();
    }
    // Measured: the stream errors with "BodyStreamBuffer was aborted", a
    // read that waits rejects with "The user aborted a request."
    // (`tools/probes/fetch-bodies.json`, case `abort-states`). A stream
    // whose response is gone errors at its next read (its body is
    // cancelled), or now if a read waits.
    let stream = if rt.heap().is_live_object(link.response) {
        // The errors below allocate, and a collection must not free the
        // response and its stream meanwhile.
        b::keep(rt, link.response.into());
        response::body_parts(rt, link.response).and_then(|parts| parts.stream)
    } else {
        None
    };
    if let Some(stream) = stream
        && crate::streams::readable_stream::data(rt, stream)?.state
            == crate::streams::readable_stream::StreamState::Readable
    {
        let error = body::body_stream_aborted_error(rt, realm).map_err(Exception::into_vm_error)?;
        crate::streams::readable_stream::error(rt, stream, error)?;
    }
    for waiter in network::take_waiters(rt, link.tag)? {
        match waiter {
            network::Waiter::Read(read) => {
                let error =
                    body::fetch_aborted_error(rt, realm).map_err(Exception::into_vm_error)?;
                consume::abort(rt, read, error)?;
            }
            network::Waiter::Pull(controller) => {
                let error =
                    body::body_stream_aborted_error(rt, realm).map_err(Exception::into_vm_error)?;
                crate::streams::default_controller::error(rt, controller, error)?;
            }
        }
    }
    Ok(())
}

/// The signal of the call `id` aborted: rejects its promise with `reason`
/// and tells the engine to drop the request.
pub(crate) fn abort_fetch(rt: &mut Runtime, id: u64, reason: Value) -> VmResult<()> {
    let Some(pending) = state_mut(rt)?.doc.fetches.pending.remove(&id) else {
        return Ok(());
    };
    // The drop of `pending` cancels its body.
    cancel_request(rt, id)?;
    rt.reject_pending_promise(pending.promise, reason)
}

/// The error of a binding in a place that returns a `VmResult` (a task):
/// the engine's error passes, anything else becomes a `TypeError` with its
/// description.
pub(crate) fn exception_error(exception: Exception) -> swb_js::VmError {
    match exception {
        Exception::Js(error) => error,
        Exception::Type(message) => swb_js::VmError::type_error(message),
        other => swb_js::VmError::type_error(format!("{other:?}")),
    }
}

/// The `fetch` member of `Window` (`window.rs` calls it).
pub(crate) fn window_fetch(
    cx: &mut Cx<'_>,
    input: Value,
    init: RequestInit,
) -> b::Result<Gc<Object>> {
    fetch_impl(cx, input, init)
}
