//! The script of a classic worker (HTML "fetch a classic worker script",
//! <https://html.spec.whatwg.org/multipage/webappapis.html#fetch-a-classic-worker-script>),
//! and the places of the workers' requests at the network.
//!
//! - *Responses.* The request has the mode `same-origin`, so a redirect to another origin is
//!   a network error. An error status, a type that no script may have (`image/*`, `audio/*`,
//!   `video/*`, `text/csv`) and a type that is not JavaScript under `nosniff` fail. Other
//!   types run, as in Chromium (measured, case `script-responses` of
//!   `tools/probes/workers-thread.json`; HTML asks for a JavaScript type).
//! - *Encoding.* A byte order mark, else the charset of the type (of the response, the Blob
//!   or the `data:` URL), else UTF-8 (measured, the cases `script-responses`,
//!   `blob-url-workers` and `data-url-workers`; HTML says UTF-8 always).
//! - *Places.* The requests of all workers of a page use the pool of threads for the calls of
//!   scripts, at most [`MAX_REQUESTS`] at a time, so that workers that wait for a silent
//!   server do not stop the `fetch()` calls of the page (ADR 0057 section 5). What their
//!   requests and responses hold counts in one budget.
//! - *Memory.* The copy of the bytes and the decoded text count in the share of the heaps
//!   ([`HeapUse::hold`]) until the script ran: 128 workers of one Blob of 64 MiB would hold
//!   16 GiB else. A script that does not fit fails.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use swb_net::{
    API_WORKERS, ByteBudget, Completion, ContentType, CredentialsMode, Destination, Loader,
    LoaderHandle, Request, RequestId, RequestMode, Reservation, Url,
};
use swb_web::{PageClock, WorkerScript};

use super::control::{Control, Mail};
use super::{HeapUse, Origin, WorkerOrigin};
use crate::document::{API_BUDGET, decode_script, script_type_is_refused};

/// The most requests of a page's workers that run at once.
const MAX_REQUESTS: usize = API_WORKERS / 2;

/// The script of a worker, and the URL of its response.
pub(super) struct Script {
    pub(super) source: String,
    pub(super) url: Url,
    /// The origin of the worker.
    pub(super) origin: Origin,
}

/// Makes room for the text of a script of `bytes` bytes and a copy of them. The text can be
/// longer than that ([`decode`] corrects it).
fn make_room(heap: &mut HeapUse, bytes: usize) -> Option<()> {
    let fits = heap.hold(bytes.saturating_mul(2));
    if !fits {
        log::warn!("the script of a worker failed: the workers of the page hold too much memory");
    }
    fits.then_some(())
}

/// The text of a script. `None` if it does not fit.
fn decode(
    heap: &mut HeapUse,
    content_type: Option<&ContentType>,
    body: impl AsRef<[u8]>,
) -> Option<String> {
    make_room(heap, body.as_ref().len())?;
    let charset = content_type.and_then(|c| c.charset.as_deref());
    let source = decode_script(body.as_ref(), charset, encoding_rs::UTF_8);
    drop(body);
    if !heap.hold(source.len()) {
        log::warn!("the script of a worker failed: its text is too long");
        return None;
    }
    Some(source)
}

/// Gets the script of a worker, on its thread; it waits for the network. `None` if there is
/// none, or if the worker was told to end. `heap` holds the text.
pub(super) fn load(
    control: &Control,
    clock: &PageClock,
    url: Url,
    script: WorkerScript,
    owner: WorkerOrigin,
    network: Option<Network>,
    heap: &mut HeapUse,
) -> Option<Script> {
    match script {
        WorkerScript::Blob(blob) => {
            let blob = blob?;
            make_room(heap, blob.len())?;
            let content_type = ContentType::parse(blob.content_type());
            Some(Script {
                source: decode(heap, content_type.as_ref(), blob.to_vec())?,
                url,
                origin: owner.origin,
            })
        }
        WorkerScript::Url if url.scheme() == "data" => {
            make_room(heap, url.as_str().len())?;
            let Some((content_type, body)) = swb_net::decode_data_url(&url) else {
                log::warn!("the script of a worker failed: the data: URL is not valid");
                return None;
            };
            Some(Script {
                source: decode(heap, Some(&content_type), body)?,
                url,
                origin: Origin::new_opaque(),
            })
        }
        WorkerScript::Url => {
            let network = network?;
            let completion = network.fetch(control, clock, &url, &owner)?;
            let response = match completion.result {
                Ok(response) => response,
                Err(error) => {
                    log::warn!("the script {url} of a worker failed: {error}");
                    return None;
                }
            };
            if !response.is_success() {
                log::warn!(
                    "the script {} of a worker failed: HTTP {}",
                    response.url,
                    response.status
                );
                return None;
            }
            if script_type_is_refused(&response, false) {
                return None;
            }
            Some(Script {
                source: decode(heap, response.content_type().as_ref(), response.body)?,
                url: response.url,
                origin: owner.origin,
            })
        }
    }
}

// ----- The places -----

/// What starts a request when it has its place.
type Start = Box<dyn FnOnce(RequestPlace) + Send>;

struct Places {
    running: usize,
    /// The requests that wait, each with its worker.
    waiting: VecDeque<(Arc<Control>, Start)>,
}

/// The requests of all workers of a page.
pub(super) struct WorkerRequests {
    budget: Arc<ByteBudget>,
    places: Mutex<Places>,
}

impl WorkerRequests {
    pub(super) fn new() -> Arc<WorkerRequests> {
        Arc::new(WorkerRequests {
            budget: ByteBudget::new(API_BUDGET),
            places: Mutex::new(Places {
                running: 0,
                waiting: VecDeque::new(),
            }),
        })
    }

    fn places(&self) -> MutexGuard<'_, Places> {
        self.places.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Calls `start` when there is a place: now, or later on the thread that gives one back.
    fn run(self: &Arc<Self>, control: &Arc<Control>, start: Start) {
        {
            let mut places = self.places();
            if places.running >= MAX_REQUESTS {
                places.waiting.push_back((Arc::clone(control), start));
                return;
            }
            places.running += 1;
        }
        start(RequestPlace(Arc::clone(self)));
    }

    /// A request gave its place back: the next one that a worker still waits for gets it.
    fn next(self: &Arc<Self>) {
        let mut gone = Vec::new();
        let start = {
            let mut places = self.places();
            loop {
                match places.waiting.pop_front() {
                    Some(waiting) if waiting.0.stopped() => gone.push(waiting),
                    Some((_, start)) => break Some(start),
                    None => {
                        places.running -= 1;
                        break None;
                    }
                }
            }
        };
        // What they hold goes without the lock.
        drop(gone);
        if let Some(start) = start {
            start(RequestPlace(Arc::clone(self)));
        }
    }
}

/// A place among the requests that run. Its drop gives it back.
struct RequestPlace(Arc<WorkerRequests>);

impl Drop for RequestPlace {
    fn drop(&mut self) {
        self.0.next();
    }
}

/// The request of a worker that runs.
#[derive(Default)]
struct Running {
    place: Option<RequestPlace>,
    id: Option<RequestId>,
}

/// The way of one worker to the network. Its drop cancels the request that runs.
pub(super) struct Network {
    requests: Arc<WorkerRequests>,
    control: Arc<Control>,
    loader: Arc<LoaderHandle>,
    running: Arc<Mutex<Running>>,
}

fn lock(running: &Mutex<Running>) -> MutexGuard<'_, Running> {
    running.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Network {
    /// For the worker of `control`; its responses come as [`Mail::Response`].
    pub(super) fn new(
        requests: &Arc<WorkerRequests>,
        control: &Arc<Control>,
        loader: &Loader,
    ) -> Network {
        let running: Arc<Mutex<Running>> = Arc::default();
        let sink = {
            let (control, running) = (Arc::clone(control), Arc::clone(&running));
            move |completion: Completion| {
                let done = std::mem::take(&mut *lock(&running));
                // The place goes back without the lock: another request starts.
                drop(done);
                control.push(Mail::Response(Box::new(completion)));
            }
        };
        Network {
            requests: Arc::clone(requests),
            control: Arc::clone(control),
            loader: Arc::new(loader.handle(Arc::new(sink))),
            running,
        }
    }

    /// Fetches the script at `url` and waits for it. `None` if the worker was told to end,
    /// or if the budget is full.
    fn fetch(
        &self,
        control: &Control,
        clock: &PageClock,
        url: &Url,
        owner: &WorkerOrigin,
    ) -> Option<Completion> {
        let mut request = Request::get(url.clone(), Destination::Worker);
        request.mode = RequestMode::SameOrigin;
        request.credentials = CredentialsMode::SameOrigin;
        request.initiator = Some(owner.origin.clone());
        request.site_for_cookies.clone_from(&owner.site_for_cookies);
        let Some(reservation) = Reservation::new(&self.requests.budget, url.as_str().len() + 256)
        else {
            log::warn!("the script {url} of a worker failed: the requests hold too much memory");
            return None;
        };
        request.reservation = Some(reservation);
        let (loader, running) = (Arc::clone(&self.loader), Arc::clone(&self.running));
        self.requests.run(
            &self.control,
            Box::new(move |place| {
                lock(&running).place = Some(place);
                // The answer can come before this call returns: then no request runs.
                let id = loader.start(request);
                let mut running = lock(&running);
                if running.place.is_some() {
                    running.id = Some(id);
                }
            }),
        );
        loop {
            // The wait first: in virtual time an answer that is there already comes at the same
            // place as a later one.
            control.wait_for_network(clock);
            if control.stopped() {
                return None;
            }
            for mail in control.take() {
                // No port of the worker has a home yet, so nothing else comes.
                if let Mail::Response(completion) = mail {
                    return Some(*completion);
                }
            }
        }
    }
}

impl Drop for Network {
    fn drop(&mut self) {
        let id = lock(&self.running).id.take();
        // If another thread takes the place of the one that reads, the place here is free
        // too, and else with the answer.
        if id.is_some_and(|id| self.loader.cancel(id)) {
            let place = lock(&self.running).place.take();
            drop(place);
        }
    }
}
