//! The requests of a script's `fetch()` calls (M8 feature 10a, ADR 0028
//! section 12).
//!
//! A call comes from the script runtime
//! ([`swb_web::EngineHost::start_api_fetch`]) with a request that has no
//! initiator yet; the document gives it its origin and puts it into its
//! [`RequestQueue`], and the loader runs it (CORS, credentials and redirects
//! are in `net`). The calls of workers have a queue of their own
//! (`workers/network.rs`).
//!
//! - **Limits.** The document has a [`RequestQueue`] with the limits
//!   [`DOCUMENT_LIMITS`]: at most 8 run at once and at most 6 to one host
//!   (Chromium: six connections per host), 16,384 wait, and they hold at
//!   most 256 MiB. The requests run on their own pool of workers
//!   ([`swb_net::Loader::start_api`]), so the page's loads never wait for
//!   them. A request that does not fit fails at once; a response that grows
//!   past the budget fails while it is read. The bytes return when the
//!   response reaches the heap or is dropped (abort, navigation, stop).
//! - **Abort.** A cancelled call that waits is dropped from the queue. One
//!   that runs cannot be interrupted in its blocking read; the loader puts
//!   another thread in its place, the call gives up its place for the next
//!   request, and the bytes that the old thread still reads stay counted
//!   until it lets go. If the loader cannot replace the thread, the call
//!   keeps its place until the completion arrives.
//!
//! The results wait in [`ApiFetches::arrived`] for the page, which hands
//! them to the script runtime as tasks. These requests do not delay the
//! `load` event: they are not in [`crate::resources::Requests`].

use std::collections::HashMap;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use swb_net::{Late, NetError, Request, RequestId, Reservation, Response, ResponseKind, Timing};
use swb_web::WaitedFetch;

use super::DocumentState;
use crate::request_queue::{DOCUMENT_LIMITS, Next, RequestQueue, shown};

/// The one client of a document's queue.
const CLIENT: u64 = 0;

/// The result of a call: the id, the response or the error, the type of
/// the response, and the memory that the response holds until it is in the
/// script heap.
pub(crate) type ApiResult = (
    u64,
    Result<Response, NetError>,
    ResponseKind,
    Option<Arc<Reservation>>,
    Option<Box<Timing>>,
    bool,
);

/// A request in the loader.
#[derive(Debug)]
struct Running {
    /// The call, `None` once it was cancelled.
    call: Option<u64>,
    host: String,
    /// True while the request counts against the limits.
    has_place: bool,
}

/// The `fetch()` calls of a document.
#[derive(Debug)]
pub(crate) struct ApiFetches {
    /// The id of the last call.
    last_id: u64,
    /// The limits, and the requests that wait, by call.
    queue: RequestQueue<()>,
    /// The requests in the loader.
    running: HashMap<RequestId, Running>,
    /// The results that wait for the script runtime.
    arrived: Vec<ApiResult>,
}

impl Default for ApiFetches {
    fn default() -> Self {
        ApiFetches {
            last_id: 0,
            queue: RequestQueue::new(DOCUMENT_LIMITS),
            running: HashMap::new(),
            arrived: Vec::new(),
        }
    }
}

impl ApiFetches {
    /// True if a call waits for its result (running or queued, not
    /// cancelled).
    pub(crate) fn is_pending(&self) -> bool {
        self.queue.waiting() > 0 || self.running.values().any(|r| r.call.is_some())
    }

    /// The number of requests with a place (running and not given up).
    #[cfg(test)]
    pub(crate) fn places(&self) -> usize {
        self.queue.places()
    }

    /// The number of requests that wait.
    #[cfg(test)]
    pub(crate) fn queued(&self) -> usize {
        self.queue.waiting()
    }

    /// The bytes that the calls hold now.
    #[cfg(test)]
    pub(crate) fn used_bytes(&self) -> usize {
        self.queue.used_bytes()
    }
}

impl DocumentState {
    /// Starts the call of `request` or queues it; its id, or `None` if the
    /// document may not load the URL, the queue is full or the request does
    /// not fit in the memory budget.
    pub(crate) fn start_api_fetch(&mut self, mut request: Request) -> Option<u64> {
        if !self.sign_api_request(&mut request) {
            return None;
        }
        self.share_request_download(&mut request);
        let fetches = &mut self.api_fetches;
        let id = fetches.last_id + 1;
        let url = shown(&request.url);
        if let Err(refused) = fetches.queue.insert(CLIENT, id, false, request, ()) {
            refused.log(&url);
            return None;
        }
        fetches.last_id = id;
        self.start_queued_api_fetches();
        Some(id)
    }

    /// Gives `request` its initiator. False if the document may not make it.
    fn sign_api_request(&self, request: &mut Request) -> bool {
        if self.retired {
            // Measured: a `TypeError`, as a request that cannot start.
            return false;
        }
        // `fetch()` and `XMLHttpRequest` do not load `about:` URLs (measured).
        if !self.may_load(&request.url) || request.url.scheme() == "about" {
            log::warn!("not allowed to load {} from a script", request.url);
            return false;
        }
        self.request_initiator().sign(request);
        request.site_for_cookies.clone_from(&self.site_for_cookies);
        true
    }

    /// Runs `request` and waits for its answer, for at most `limit`: a synchronous
    /// `XMLHttpRequest` (ADR 0065). Nothing else of the page runs meanwhile, so the request
    /// takes no place in the queue, whose requests it would wait for: its answer comes past the
    /// loader's other completions, which stay for the page. The memory counts as that of the
    /// other calls.
    pub(crate) fn api_fetch_and_wait(
        &mut self,
        mut request: Request,
        limit: Duration,
    ) -> WaitedFetch {
        if !self.sign_api_request(&mut request) {
            return WaitedFetch::Refused;
        }
        let url = shown(&request.url);
        if let Err(refused) = self.api_fetches.queue.reserve(&mut request) {
            refused.log(&url);
            return WaitedFetch::Refused;
        }
        #[cfg(test)]
        self.load_log.push(format!("fetch {}", request.url));
        log::debug!("synchronous {} {}", request.method, request.url);
        let (sender, answer) = mpsc::channel();
        let handle = self.loader.handle(Arc::new(move |completion| {
            // The page does not wait any more: the answer goes.
            let _ = sender.send(completion);
        }));
        let id = handle.start(request);
        match answer.recv_timeout(limit) {
            // The delays of a simulated network are times of the page clock, which stands
            // still in a task.
            Ok(completion) if completion.late != Some(Late::Never) => {
                WaitedFetch::Answer(Box::new(completion))
            }
            _ => {
                log::warn!("the synchronous request to {url} has no answer after {limit:.1?}");
                handle.cancel(id);
                WaitedFetch::Refused
            }
        }
    }

    /// Starts waiting requests while places are free.
    fn start_queued_api_fetches(&mut self) {
        while let Some(next) = self.api_fetches.queue.next() {
            let Next {
                id, host, request, ..
            } = next;
            #[cfg(test)]
            self.load_log.push(format!("fetch {}", request.url));
            log::debug!("fetch() {} {}", request.method, request.url);
            let loader_id = self.loader.start_api_for(self.client, request);
            let running = Running {
                call: Some(id),
                host,
                has_place: true,
            };
            self.api_fetches.running.insert(loader_id, running);
        }
    }

    /// Drops the call `id`.
    pub(crate) fn cancel_api_fetch(&mut self, id: u64) {
        let fetches = &mut self.api_fetches;
        if fetches.queue.remove(CLIENT, id).is_some() {
            // The request and its reservation are gone.
            return;
        }
        let running = fetches
            .running
            .iter_mut()
            .find(|(_, running)| running.call == Some(id));
        let Some((loader_id, running)) = running else {
            return;
        };
        running.call = None;
        let loader_id = *loader_id;
        // A request that is in a worker's blocking read gives up its place
        // if the loader puts another thread in the worker's place.
        if self.loader.cancel(loader_id) {
            let fetches = &mut self.api_fetches;
            let host = fetches.running.get_mut(&loader_id).and_then(|running| {
                let had_place = std::mem::take(&mut running.has_place);
                had_place.then(|| running.host.clone())
            });
            if let Some(host) = host {
                fetches.queue.give_back(&host);
                self.start_queued_api_fetches();
            }
        }
    }

    /// True if the loader request `loader_id` is a call of `fetch()`.
    pub(crate) fn is_api_fetch(&self, loader_id: RequestId) -> bool {
        self.api_fetches.running.contains_key(&loader_id)
    }

    /// True if the loader request `loader_id` is a call that still waits for
    /// its result (not one that script cancelled: [`Self::cancel_api_fetch`]
    /// keeps the entry until the completion comes).
    pub(crate) fn is_awaited_api_fetch(&self, loader_id: RequestId) -> bool {
        self.api_fetches
            .running
            .get(&loader_id)
            .is_some_and(|running| running.call.is_some())
    }

    /// The loader's completion of the request `loader_id` of a call. The
    /// result of a cancelled call is dropped (with its memory); the next
    /// queued request starts.
    pub(crate) fn api_fetch_completed(
        &mut self,
        loader_id: RequestId,
        result: Result<Response, NetError>,
        kind: ResponseKind,
        reservation: Option<Arc<Reservation>>,
        timing: Option<Box<Timing>>,
        followed: bool,
    ) {
        let fetches = &mut self.api_fetches;
        let Some(running) = fetches.running.remove(&loader_id) else {
            return;
        };
        if running.has_place {
            fetches.queue.give_back(&running.host);
        }
        if let Some(id) = running.call {
            fetches
                .arrived
                .push((id, result, kind, reservation, timing, followed));
        }
        self.start_queued_api_fetches();
    }

    /// The results that wait for the runtime, in order of arrival.
    pub(crate) fn take_arrived_api_fetches(&mut self) -> Vec<ApiResult> {
        std::mem::take(&mut self.api_fetches.arrived)
    }

    /// Drops all calls (the document's scripts stop): the queue goes, the
    /// loader skips the requests that did not start, and the results of
    /// those in flight are ignored. The budget stays: the threads that still
    /// read a response hold their bytes until they let go.
    pub(crate) fn abandon_api_fetches(&mut self) {
        for loader_id in self.api_fetches.running.keys() {
            self.loader.cancel(*loader_id);
        }
        let fetches = &mut self.api_fetches;
        fetches.queue.clear();
        fetches.arrived.clear();
        // Completions of the old requests still arrive; they find no entry.
        fetches.running.clear();
    }

    /// True if a call waits for its result, or a module fetch of `import()`,
    /// or the event of a preload is to come (none delays the `load` event, but the page's loops wait for
    /// them).
    pub(crate) fn has_pending_api_fetches(&self) -> bool {
        self.api_fetches.is_pending()
            || self.script_fetches.has_quiet()
            || self.preloads.is_active()
    }
}
