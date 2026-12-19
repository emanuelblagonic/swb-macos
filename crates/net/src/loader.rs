//! [`Loader`]: runs fetches on worker threads.
//!
//! Requests go to the workers through a channel. Each worker takes one
//! request at a time, fetches it with [`fetch_request`], and sends the
//! result back through a second channel. The owner of the [`Loader`] (the
//! engine) polls that channel.
//!
//! There are two pools of workers with a queue each. [`Loader::start`] runs
//! the page's own loads (documents, images, scripts, style sheets, fonts)
//! on the first pool. [`Loader::start_api`] runs the requests of a script's
//! API calls (`fetch()`) on the second, which has [`API_WORKERS`] threads
//! and starts when the first such request arrives: a server that never
//! answers can hold the threads of the second pool for the length of the
//! request timeout, and the page's loads must not wait for them (M8 feature
//! 10a).
//!
//! [`Loader::cancel_all`] cancels the requests that are queued: each job
//! carries the loader's generation number at the time it was queued, and
//! workers drop jobs from an older generation without fetching them.
//!
//! The loader keeps one entry per request that it started and whose
//! worker has not finished it (`JobState`); the entry is removed when the
//! worker takes the job and drops it, or sends the completion, so the table
//! is as large as the number of requests in progress.
//!
//! *Clients* (ADR 0031 section 3): the page has one loader for all its
//! documents. Each document gets a client number ([`Loader::new_client`]);
//! a request started with [`Loader::start_for`] carries it, and so does its
//! [`Completion`], so that the page hands the completion to the document of
//! the client. [`Loader::cancel_client`] cancels the queued requests of one
//! client (a frame that is removed or navigates).
//!
//! *Bodies in parts* (M22 step 6, ADR 0058 section 5): a request with an
//! [`Incoming`] ([`Request::incoming`]) is fetched with
//! [`Fetcher::fetch_stream`]; its completion is the head of the response, and
//! the worker then writes the body into the `Incoming` until it ends. It
//! keeps its place in the pool meanwhile, as for a whole body. When the body
//! goes to stream mode (the page's first read of `body`), the `Incoming`'s
//! stream hook gives the worker's place to another thread at once
//! ([`JobState::Streaming`], at most [`MAX_STREAMING_BODIES`]), also while
//! the worker is in a blocking read; the worker then waits for the page when
//! the buffer is full. A cancel of the body while the worker is in a
//! blocking read detaches the worker as [`Loader::cancel`] does; a streaming
//! worker gives back its place among the streaming bodies
//! ([`JobState::CancelledStream`], at most [`MAX_DETACHED_STREAMS`]).
//!
//! *Handles* (ADR 0057 section 5): a script that runs on another thread (a
//! worker) starts its requests through a [`LoaderHandle`]
//! ([`Loader::handle`]), so that a long task of the page does not stop them.
//! It uses the second pool, the fetcher and the cookie jar of the loader, and
//! its completions go to a function of its own ([`CompletionSink`]) and never
//! to the loader's channel. The page does not see its requests: they have ids
//! of their own range, count in no number of the loader that the page reads
//! for its clock, and [`Loader::cancel_all`] does not touch them. A handle
//! holds no end of the queue: when the loader goes, the threads stop, the
//! requests of handles that wait fail, and a later request fails at once.

use std::collections::HashMap;
use std::io::Read;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use std::thread;
use std::time::Duration;

use log::{error, warn};

use crate::budget::{ByteBudget, Reservation};
use crate::cookies::CookieJar;
use crate::cors::{PreflightCache, ResponseKind};
use crate::cors_fetch::{fetch_request, fetch_request_with};
use crate::error::NetError;
use crate::fetch::Fetcher;
use crate::incoming::{BodyEnd, BodyWake, Incoming, Pushed};
use crate::media::{self, MediaOptions, MediaPool, MediaResource, PAGE_BUDGET_BYTES};
use crate::request::Request;
use crate::response::Response;
use crate::slow::{Claim, Late};

/// Identifies a request started with [`Loader::start`]. Ids start at 1 and
/// are unique for one loader.
pub type RequestId = u64;

/// Identifies a client of a loader: a document whose requests the loader
/// runs ([`Loader::new_client`]). [`NO_CLIENT`] is the client of the
/// requests started with [`Loader::start`].
pub type ClientId = u64;

/// The client of requests that name none.
pub const NO_CLIENT: ClientId = 0;

/// The client of the completions that [`Loader::waker`] queues: a wake-up
/// of the loop that waits for completions, not the answer to a request.
pub const WAKE_CLIENT: ClientId = ClientId::MAX;

/// The first id of the requests of [`LoaderHandle`]s. The page brackets its
/// own requests by their ids ([`Loader::next_request_id`]), so those of other
/// threads must not come between. Below 2^62, where the local requests of the
/// script bindings start.
const FIRST_HANDLE_ID: RequestId = 1 << 61;

/// The size of the reads of a body that arrives in parts.
const BODY_PART: usize = 64 << 10;

/// The number of worker threads for the requests of [`Loader::start_api`].
pub const API_WORKERS: usize = 8;

/// The most threads that run a cancelled request to its end while a new
/// thread takes their place ([`Loader::cancel`]). Each ends when its
/// request ends, after the request timeout at the latest.
const MAX_DETACHED_WORKERS: usize = 16;

/// The most bodies in stream mode at once (ADR 0058 section 5): each waits
/// for its page on a thread of its own, which no longer counts as one of the
/// pool's places. A body past the limit stays in collect mode.
pub(crate) const MAX_STREAMING_BODIES: usize = 32;

/// The most threads of cancelled streaming bodies that may still sit in a
/// blocking read ([`JobState::CancelledStream`]): each ends when its server
/// sends or closes. Past the limit a cancelled body keeps its place among the
/// [`MAX_STREAMING_BODIES`] until then.
const MAX_DETACHED_STREAMS: usize = MAX_STREAMING_BODIES;

/// The result of a request started with [`Loader::start`].
#[derive(Debug)]
pub struct Completion {
    /// The id that [`Loader::start`] returned.
    pub id: RequestId,
    /// The client that started the request ([`NO_CLIENT`] for
    /// [`Loader::start`]).
    pub client: ClientId,
    /// The final response after redirects, or the error. For a request with
    /// [`Request::exposed_to_script`] it is the filtered response of
    /// `kind`.
    pub result: Result<Response, NetError>,
    /// The kind of the response (`Response.type` of `fetch()`). `Basic`
    /// for an error.
    pub kind: ResponseKind,
    /// The memory that the response body of a request with a
    /// [`Request::reservation`] holds; the receiver drops it when the body
    /// has moved elsewhere. `None` for an error.
    pub reservation: Option<Arc<Reservation>>,
    /// Set when a slow replay rule made the answer late (M15 step 6b,
    /// [`crate::slow`]): the owner holds the completion for this long
    /// after it started the request, on its own clock. The loader does not
    /// wait: the completion is queued as soon as the fetch ends. `None`
    /// for an error and for a request that no rule delays.
    pub late: Option<Late>,
}

impl Completion {
    fn failed(id: RequestId, client: ClientId, error: NetError) -> Self {
        Completion {
            id,
            client,
            result: Err(error),
            kind: ResponseKind::Basic,
            reservation: None,
            late: None,
        }
    }
}

/// A callback that a worker calls after it queues a completion.
type Notify = Arc<dyn Fn() + Send + Sync>;

/// Where the completions of a [`LoaderHandle`] go. The network threads call
/// it, several at the same time, so it must not block. A panic in it is a bug;
/// it loses that completion and ends no network thread.
pub type CompletionSink = Arc<dyn Fn(Completion) + Send + Sync>;

/// The owner of a request: where its completion goes.
enum Owner {
    /// The owner of the loader.
    Loader,
    Handle(Arc<HandleState>),
}

/// What a handle and its requests share.
struct HandleState {
    /// The client of its requests.
    client: ClientId,
    sink: CompletionSink,
    /// The requests that were started and whose completion the sink does not
    /// have yet.
    unsent: AtomicUsize,
}

/// The pool that runs a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PoolKind {
    Page,
    Api,
}

struct Job {
    id: RequestId,
    client: ClientId,
    owner: Owner,
    /// The value of [`Shared::generation`] when the job was queued.
    generation: u64,
    request: Request,
    /// The slow replay rule that made the request late, if one did.
    claim: Option<Claim>,
}

/// Where a started request is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobState {
    /// In the queue of a pool.
    Queued,
    /// In the queue; [`Loader::cancel`] was called.
    Cancelled,
    /// A worker of the pool fetches it.
    Running(PoolKind),
    /// A worker fetches it; [`Loader::cancel`] was called and another
    /// thread took the worker's place. The worker ends after this request.
    Detached,
    /// A worker reads a body in stream mode ([`crate::Incoming`]) and may
    /// wait for the page; another thread took its place. The worker ends
    /// after this request.
    Streaming,
    /// A [`JobState::Streaming`] body was cancelled; its worker may still be
    /// in a blocking read and no longer counts among the streaming bodies.
    /// The worker ends after this request.
    CancelledStream,
}

/// What the loader, its handles and its workers share. Each lock is held for
/// one look or change of its table, and no code takes a second one under it,
/// calls a fetcher, a sink or `notify`, or waits; only an idle worker waits for
/// a job under the lock of its pool's receiver, which nobody else takes.
struct Shared {
    /// The fetcher of the workers.
    fetcher: Arc<dyn Fetcher>,
    page: Pool,
    api: Pool,
    /// Starts the threads of `api` with its first request. A `Once`, so that a
    /// second thread waits until they run.
    api_start: Once,
    next_id: AtomicU64,
    /// The next id of a request of a handle.
    next_handle_id: AtomicU64,
    next_client: AtomicU64,
    /// The numbers of the threads that were started after the first ones.
    spawned: AtomicUsize,
    completions: Sender<Completion>,
    notify: Notify,
    /// Incremented by [`Loader::cancel_all`].
    generation: AtomicU64,
    shutdown: AtomicBool,
    states: Mutex<HashMap<RequestId, JobState>>,
    /// The client of each request in `states` that has one (not
    /// [`NO_CLIENT`]); removed with the state.
    clients: Mutex<HashMap<RequestId, ClientId>>,
    preflights: PreflightCache,
    /// The workers in state [`JobState::Detached`].
    detached: AtomicUsize,
    /// The workers in state [`JobState::Streaming`].
    streaming: AtomicUsize,
    /// The workers in state [`JobState::CancelledStream`].
    detached_streams: AtomicUsize,
    /// A wake-up completion of [`Loader::waker`] is queued and not read yet
    /// (a flood of wake-ups queues one).
    wake_pending: AtomicBool,
    /// The requests that were started and whose completion is not in the
    /// completion channel yet ([`Loader::unsent_requests`]).
    unsent: AtomicUsize,
    /// Incremented by every call of [`Loader::cancel`],
    /// [`Loader::cancel_client`] and [`Loader::cancel_all`]
    /// ([`Loader::cancellations`]).
    cancellations: AtomicU64,
}

impl Shared {
    fn states(&self) -> MutexGuard<'_, HashMap<RequestId, JobState>> {
        self.states.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn clients(&self) -> MutexGuard<'_, HashMap<RequestId, ClientId>> {
        self.clients.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn pool(&self, kind: PoolKind) -> &Pool {
        match kind {
            PoolKind::Page => &self.page,
            PoolKind::Api => &self.api,
        }
    }

    /// The thread pool for API requests, with its threads.
    fn api_pool(self: &Arc<Self>) -> &Pool {
        self.api_start.call_once(|| {
            for index in 0..API_WORKERS {
                self.api.spawn_worker(self, index);
            }
        });
        &self.api
    }

    /// Queues `request` of `owner` in `pool`, with a new id.
    fn enqueue(&self, pool: &Pool, client: ClientId, owner: Owner, request: Request) -> RequestId {
        let ids = match &owner {
            Owner::Loader => &self.next_id,
            Owner::Handle(_) => &self.next_handle_id,
        };
        let id = ids.fetch_add(1, Ordering::Relaxed);
        self.enqueue_as(id, pool, client, owner, request);
        id
    }

    /// [`Shared::enqueue`] with the id `id`, which no request had before.
    fn enqueue_as(
        &self,
        id: RequestId,
        pool: &Pool,
        client: ClientId,
        owner: Owner,
        request: Request,
    ) {
        let unsent = match &owner {
            Owner::Loader => &self.unsent,
            Owner::Handle(handle) => &handle.unsent,
        };
        unsent.fetch_add(1, Ordering::Relaxed);
        // The slow replay rules count the request here, on the caller's
        // thread, so that `after` follows the order of the requests.
        let claim = self
            .fetcher
            .slow_rules()
            .and_then(|rules| rules.claim(&request.url));
        self.states().insert(id, JobState::Queued);
        if client != NO_CLIENT {
            self.clients().insert(id, client);
        }
        let job = Job {
            id,
            client,
            owner,
            generation: self.generation.load(Ordering::Relaxed),
            request,
            claim,
        };
        if let Err(job) = pool.send(job) {
            let error = if self.shutdown.load(Ordering::Relaxed) {
                NetError::Aborted
            } else {
                // No worker could start.
                warn!("no network worker thread is running");
                NetError::Internal("no network worker thread is running".to_string())
            };
            let _ = self.finish(id);
            self.complete_request(&job.owner, Completion::failed(id, client, error));
        }
    }

    /// Cancels the request `id`: see [`Loader::cancel`].
    fn cancel(self: &Arc<Self>, id: RequestId) -> bool {
        let kind = {
            let mut states = self.states();
            match states.get(&id).copied() {
                Some(JobState::Queued) => {
                    states.insert(id, JobState::Cancelled);
                    return false;
                }
                Some(JobState::Running(kind)) => {
                    if !self.may_detach() {
                        return false;
                    }
                    states.insert(id, JobState::Detached);
                    kind
                }
                Some(JobState::Streaming) => {
                    // The worker left the pool already, but it may sit in a
                    // blocking read until the server sends or closes: its
                    // place among the streaming bodies goes now.
                    if !take_place(&self.detached_streams, MAX_DETACHED_STREAMS) {
                        return false;
                    }
                    states.insert(id, JobState::CancelledStream);
                    self.streaming.fetch_sub(1, Ordering::Relaxed);
                    return true;
                }
                _ => return false,
            }
        };
        let index = self.spawned.fetch_add(1, Ordering::Relaxed);
        if self.pool(kind).spawn_worker(self, 1000 + index) {
            return true;
        }
        // No thread for the replacement: the worker stays.
        let mut states = self.states();
        if states.get(&id) == Some(&JobState::Detached) {
            states.insert(id, JobState::Running(kind));
            self.detached.fetch_sub(1, Ordering::Relaxed);
        }
        false
    }

    /// Takes a place among the [`MAX_DETACHED_WORKERS`], in one step: several
    /// threads can cancel.
    fn may_detach(&self) -> bool {
        take_place(&self.detached, MAX_DETACHED_WORKERS)
    }

    /// The requests of `client` that no worker has finished.
    fn requests_of(&self, client: ClientId) -> Vec<RequestId> {
        self.clients()
            .iter()
            .filter(|&(_, &c)| c == client)
            .map(|(&id, _)| id)
            .collect()
    }

    /// A handle with `sink`: see [`Loader::handle`].
    fn handle(self: &Arc<Self>, sink: CompletionSink) -> LoaderHandle {
        LoaderHandle {
            shared: Arc::clone(self),
            state: Arc::new(HandleState {
                client: self.next_client.fetch_add(1, Ordering::Relaxed),
                sink,
                unsent: AtomicUsize::new(0),
            }),
        }
    }

    /// Removes the entry of `id`; its state.
    fn finish(&self, id: RequestId) -> Option<JobState> {
        self.clients().remove(&id);
        self.states().remove(&id)
    }

    /// The body of `id` went to stream mode (the stream hook of its
    /// `Incoming`, on the page's thread, or its worker at a full buffer): the
    /// worker may wait for the page, so another thread takes its place.
    /// False if [`MAX_STREAMING_BODIES`] stream already, the request was
    /// cancelled or finished, or no thread can start; the body then stays in
    /// collect mode.
    fn make_streaming(self: &Arc<Self>, id: RequestId) -> bool {
        let kind = {
            let mut states = self.states();
            match states.get(&id).copied() {
                Some(JobState::Streaming) => return true,
                Some(JobState::Running(kind)) => {
                    if !take_place(&self.streaming, MAX_STREAMING_BODIES) {
                        return false;
                    }
                    states.insert(id, JobState::Streaming);
                    kind
                }
                _ => return false,
            }
        };
        let index = self.spawned.fetch_add(1, Ordering::Relaxed);
        if self.pool(kind).spawn_worker(self, 1000 + index) {
            return true;
        }
        let mut states = self.states();
        if states.get(&id) == Some(&JobState::Streaming) {
            states.insert(id, JobState::Running(kind));
            self.streaming.fetch_sub(1, Ordering::Relaxed);
        }
        false
    }

    /// Queues a wake-up completion ([`Loader::waker`]), unless one is queued
    /// and unread: the owner looks at all that changed when it reads it.
    fn wake(&self) {
        if self.wake_pending.swap(true, Ordering::AcqRel) {
            return;
        }
        self.complete(Completion::failed(
            0,
            WAKE_CLIENT,
            NetError::Internal("wake".into()),
        ));
    }

    /// Sends a completion to the loader's owner, if it is still there.
    fn complete(&self, completion: Completion) {
        if self.completions.send(completion).is_ok() {
            (self.notify)();
        }
    }

    /// Gives the completion of a started request to its owner: it is there
    /// afterwards, and no longer counts as unsent.
    fn complete_request(&self, owner: &Owner, completion: Completion) {
        match owner {
            Owner::Loader => {
                self.complete(completion);
                self.unsent.fetch_sub(1, Ordering::Release);
            }
            Owner::Handle(handle) => {
                // As for a fetcher: a panic must not end the worker, and the
                // request must not count for ever.
                let id = completion.id;
                let sent = panic::catch_unwind(AssertUnwindSafe(|| (handle.sink)(completion)));
                if sent.is_err() {
                    warn!("the receiver of the completion of request {id} panicked");
                }
                handle.unsent.fetch_sub(1, Ordering::Release);
            }
        }
    }
}

/// Takes one of `max` places counted by `count`, in one step: several
/// threads can take them. False if all are taken.
fn take_place(count: &AtomicUsize, max: usize) -> bool {
    count
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n < max).then_some(n + 1)
        })
        .is_ok()
}

/// The queue of one pool.
struct Pool {
    kind: PoolKind,
    /// The only sender. `None` after the loader went: the workers take what is
    /// in the queue and end.
    jobs: Mutex<Option<Sender<Job>>>,
    receiver: Mutex<Receiver<Job>>,
    /// The threads that started. The pool keeps the receiver, so a send
    /// succeeds without workers; a pool where no thread could start fails
    /// its requests instead (workers stop only at shutdown or after a
    /// replacement took their place).
    started: AtomicUsize,
}

impl Pool {
    fn new(kind: PoolKind) -> Self {
        let (sender, receiver) = mpsc::channel();
        Pool {
            kind,
            jobs: Mutex::new(Some(sender)),
            receiver: Mutex::new(receiver),
            started: AtomicUsize::new(0),
        }
    }

    /// Queues `job`; gives it back if no worker will take it.
    fn send(&self, job: Job) -> Result<(), Box<Job>> {
        if self.started.load(Ordering::Relaxed) == 0 {
            return Err(Box::new(job));
        }
        match &*self.jobs.lock().unwrap_or_else(PoisonError::into_inner) {
            Some(jobs) => jobs.send(job).map_err(|error| Box::new(error.0)),
            None => Err(Box::new(job)),
        }
    }

    /// The loader goes: no more jobs. The workers that wait for one wake up.
    fn close(&self) {
        *self.jobs.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Starts one worker thread.
    fn spawn_worker(&self, shared: &Arc<Shared>, index: usize) -> bool {
        let worker = Worker {
            shared: Arc::clone(shared),
            kind: self.kind,
        };
        let name = match self.kind {
            PoolKind::Page => format!("swb-net-{index}"),
            PoolKind::Api => format!("swb-net-api-{index}"),
        };
        match thread::Builder::new()
            .name(name)
            .spawn(move || worker.run())
        {
            Ok(_) => {
                self.started.fetch_add(1, Ordering::Relaxed);
                true
            }
            Err(error) => {
                error!("cannot start network worker thread: {error}");
                false
            }
        }
    }
}

/// Loads resources on a pool of worker threads.
///
/// Dropping the loader stops the workers. Idle workers stop at once. A
/// worker that is in a fetch stops when the fetch ends; the loader does not
/// wait for it. Requests that have not started are dropped.
pub struct Loader {
    shared: Arc<Shared>,
    completions: Receiver<Completion>,
    /// The threads of the media byte source (at most 16), apart from the
    /// two pools above (M14 feature 4).
    media_pool: Arc<MediaPool>,
    /// The memory that the media resources of the page share.
    media_budget: Arc<ByteBudget>,
    /// See [`Loader::body_wake`].
    body_wake: Arc<BodyWake>,
}

impl Loader {
    /// Starts `workers` threads (at least one) that fetch with `fetcher`.
    ///
    /// `notify` is called from a worker thread after each completion is
    /// queued. The GUI uses it to wake its event loop.
    pub fn new(
        fetcher: Arc<dyn Fetcher>,
        workers: usize,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let (completion_sender, completions) = mpsc::channel();
        let shared = Arc::new(Shared {
            fetcher,
            page: Pool::new(PoolKind::Page),
            api: Pool::new(PoolKind::Api),
            api_start: Once::new(),
            next_id: AtomicU64::new(1),
            next_handle_id: AtomicU64::new(FIRST_HANDLE_ID),
            next_client: AtomicU64::new(NO_CLIENT + 1),
            spawned: AtomicUsize::new(0),
            completions: completion_sender,
            notify,
            generation: AtomicU64::new(0),
            shutdown: AtomicBool::new(false),
            states: Mutex::new(HashMap::new()),
            clients: Mutex::new(HashMap::new()),
            preflights: PreflightCache::new(),
            detached: AtomicUsize::new(0),
            streaming: AtomicUsize::new(0),
            detached_streams: AtomicUsize::new(0),
            wake_pending: AtomicBool::new(false),
            unsent: AtomicUsize::new(0),
            cancellations: AtomicU64::new(0),
        });
        for index in 0..workers.max(1) {
            shared.page.spawn_worker(&shared, index);
        }
        // Weak: a body that a thread still holds must not keep the loader's
        // state alive.
        let weak = Arc::downgrade(&shared);
        let body_wake = BodyWake::new(Arc::new(move || {
            if let Some(shared) = weak.upgrade() {
                Shared::wake(&shared);
            }
        }));
        Loader {
            shared,
            completions,
            media_pool: MediaPool::new(),
            media_budget: ByteBudget::new(PAGE_BUDGET_BYTES),
            body_wake,
        }
    }

    /// The id that the next started request gets. Ids grow with each
    /// request, so the requests that started between two calls are those
    /// with an id from the first result up to, not including, the second.
    /// The requests of a [`LoaderHandle`] are not among them.
    pub fn next_request_id(&self) -> RequestId {
        self.shared.next_id.load(Ordering::Relaxed)
    }

    /// A new client number; never [`NO_CLIENT`] and never one returned
    /// before.
    pub fn new_client(&self) -> ClientId {
        self.shared.next_client.fetch_add(1, Ordering::Relaxed)
    }

    /// A handle for the requests of another thread, whose completions go to
    /// `sink` (module comment, "Handles").
    pub fn handle(&self, sink: CompletionSink) -> LoaderHandle {
        self.shared.handle(sink)
    }

    /// Queues `request` and returns its id. A worker fetches it and follows
    /// redirects. The result arrives as a [`Completion`] with this id.
    pub fn start(&self, request: Request) -> RequestId {
        self.start_for(NO_CLIENT, request)
    }

    /// [`Loader::start`] for `client`: the completion carries it, and
    /// [`Loader::cancel_client`] cancels the request.
    pub fn start_for(&self, client: ClientId, request: Request) -> RequestId {
        self.shared
            .enqueue(&self.shared.page, client, Owner::Loader, request)
    }

    /// Like [`Loader::start`], on the pool of the script's API calls
    /// ([`API_WORKERS`] threads, apart from the page's loads).
    pub fn start_api(&self, request: Request) -> RequestId {
        self.start_api_for(NO_CLIENT, request)
    }

    /// [`Loader::start_api`] for `client` (see [`Loader::start_for`]).
    pub fn start_api_for(&self, client: ClientId, request: Request) -> RequestId {
        self.shared
            .enqueue(self.shared.api_pool(), client, Owner::Loader, request)
    }

    /// Cancels the requests of `client` that no worker has started: they
    /// complete with [`NetError::Aborted`] without a fetch. Requests in
    /// progress run to the end; their completions carry the client, and
    /// the caller ignores them. Returns the number of requests cancelled.
    pub fn cancel_client(&self, client: ClientId) -> usize {
        self.shared.cancellations.fetch_add(1, Ordering::Relaxed);
        if client == NO_CLIENT {
            return 0;
        }
        let ids = self.shared.requests_of(client);
        let mut states = self.shared.states();
        let mut cancelled = 0;
        for id in ids {
            if let Some(state) = states.get_mut(&id)
                && *state == JobState::Queued
            {
                *state = JobState::Cancelled;
                cancelled += 1;
            }
        }
        cancelled
    }

    /// Cancels all requests started so far. Requests that no worker has
    /// started yet are dropped without a completion. Requests that are in
    /// progress run to the end and their completions still arrive; the
    /// caller must ignore their ids. Requests started after this call are
    /// not affected.
    pub fn cancel_all(&self) {
        self.shared.cancellations.fetch_add(1, Ordering::Relaxed);
        self.shared.generation.fetch_add(1, Ordering::Relaxed);
    }

    /// The number of calls of [`Loader::cancel`], [`Loader::cancel_client`]
    /// and [`Loader::cancel_all`] so far (whatever they cancelled). An owner
    /// that keeps state for its requests (the page's late completions of a
    /// slow replay) compares it with its last reading to find out that it
    /// may have to drop some.
    pub fn cancellations(&self) -> u64 {
        self.shared.cancellations.load(Ordering::Relaxed)
    }

    /// Cancels the request `id`. A request that no worker has started
    /// completes with [`NetError::Aborted`] without a fetch. One that is in
    /// progress runs to the end (the worker cannot interrupt the blocking
    /// read) and its completion arrives as usual: the caller ignores it.
    ///
    /// Returns true if the request is in progress and another thread took
    /// its worker's place, so that the caller may count the request as gone
    /// (at most [`MAX_DETACHED_WORKERS`] such threads exist at a time).
    /// Cancelling a request that has finished does nothing. The table of
    /// requests holds at most one entry per request that a worker has not
    /// finished.
    pub fn cancel(&self, id: RequestId) -> bool {
        self.shared.cancellations.fetch_add(1, Ordering::Relaxed);
        self.shared.cancel(id)
    }

    /// The number of requests that the loader keeps an entry for (started
    /// and not finished by a worker), with those of its handles.
    pub fn tracked_requests(&self) -> usize {
        self.shared.states().len()
    }

    /// The number of started requests whose completion is not in the
    /// completion channel yet (queued, or being fetched). When it is 0,
    /// every completion that the owner still waits for is in the channel
    /// ([`Loader::try_recv`] returns it): read it before the channel, and
    /// nothing arrives while the owner waits (M15 step 6b: the page jumps
    /// its virtual clock to the time of a late completion).
    pub fn unsent_requests(&self) -> usize {
        self.shared.unsent.load(Ordering::Acquire)
    }

    /// Returns the next completion if one is ready. Does not block.
    pub fn try_recv(&self) -> Option<Completion> {
        self.read(self.completions.try_recv().ok())
    }

    /// Waits up to `timeout` for the next completion.
    pub fn recv_timeout(&self, timeout: Duration) -> Option<Completion> {
        self.read(self.completions.recv_timeout(timeout).ok())
    }

    /// Notes that the owner read a completion: a wake-up can queue again.
    fn read(&self, completion: Option<Completion>) -> Option<Completion> {
        if completion.as_ref().is_some_and(|c| c.client == WAKE_CLIENT) {
            self.shared.wake_pending.store(false, Ordering::Release);
        }
        completion
    }

    /// Returns the cookie jar of the fetcher, if it has one.
    pub fn cookie_jar(&self) -> Option<&CookieJar> {
        self.shared.fetcher.cookie_jar()
    }

    /// Opens `request` as a media resource with the default limits
    /// ([`MediaOptions::default`]): see the [`media`](crate::media) module.
    /// The request carries the cookies, referrer, CORS mode and credentials
    /// of the element. The resource opens in the background; its calls
    /// block until the first response is there.
    pub fn open_media(&self, request: Request) -> MediaResource {
        self.open_media_with(request, MediaOptions::default())
    }

    /// [`Loader::open_media`] with other limits.
    pub fn open_media_with(&self, request: Request, options: MediaOptions) -> MediaResource {
        media::open(
            request,
            &self.shared.fetcher,
            &self.media_pool,
            &self.media_budget,
            options,
        )
    }

    /// A callback that wakes whoever waits for this loader's completions
    /// ([`Loader::recv_timeout`], the loader's `notify`), from any thread.
    /// It queues a completion that no request owns (`id` 0, `client`
    /// [`WAKE_CLIENT`]), which the owner ignores; while one is queued and
    /// unread, further wake-ups queue nothing. The media elements use it as
    /// the notify of their pipelines (M14 feature 6a).
    pub fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        let shared = Arc::clone(&self.shared);
        Arc::new(move || Shared::wake(&shared))
    }

    /// The wake-up of the bodies of `fetch()` that the loader's own runtimes
    /// read (M22 step 6, [`crate::Incoming`]): it wakes the owner as
    /// [`Loader::waker`] does. One per loader; the owner asks
    /// [`BodyWake::take`] in its loop.
    pub fn body_wake(&self) -> &Arc<BodyWake> {
        &self.body_wake
    }

    /// The budget that all media resources of this loader share (512 MiB,
    /// [`PAGE_BUDGET_BYTES`]).
    pub fn media_budget(&self) -> &Arc<ByteBudget> {
        &self.media_budget
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::Relaxed);
        // Workers that wait for a job get an error from `recv` and stop, also
        // when handles are left.
        self.shared.page.close();
        self.shared.api.close();
    }
}

/// The way of another thread to a [`Loader`]: see the module comment,
/// "Handles". Its drop cancels its requests.
pub struct LoaderHandle {
    shared: Arc<Shared>,
    state: Arc<HandleState>,
}

impl LoaderHandle {
    /// Starts `request` on the pool for API requests, as
    /// [`Loader::start_api`]. The completion goes to the sink of the handle,
    /// also when the loader has gone ([`NetError::Aborted`]); the sink can get
    /// it before this call returns.
    pub fn start(&self, request: Request) -> RequestId {
        let id = self.reserve_id();
        self.start_as(id, request);
        id
    }

    /// An id for a request that [`LoaderHandle::start_as`] starts later, on any thread. Each
    /// is larger than the ones before.
    pub fn reserve_id(&self) -> RequestId {
        self.shared.next_handle_id.fetch_add(1, Ordering::Relaxed)
    }

    /// [`LoaderHandle::start`] with an id of [`LoaderHandle::reserve_id`], so that the sink
    /// knows the request before it can get the completion. Each id starts once.
    pub fn start_as(&self, id: RequestId, request: Request) {
        let owner = Owner::Handle(Arc::clone(&self.state));
        // After the end of the loader no threads start for a request that
        // they would not take.
        let pool = if self.shared.shutdown.load(Ordering::Relaxed) {
            &self.shared.api
        } else {
            self.shared.api_pool()
        };
        self.shared
            .enqueue_as(id, pool, self.state.client, owner, request);
    }

    /// Cancels the request `id` of this handle, as [`Loader::cancel`] does. A
    /// request of another handle or of the loader stays.
    pub fn cancel(&self, id: RequestId) -> bool {
        let own = self.shared.clients().get(&id) == Some(&self.state.client);
        own && self.shared.cancel(id)
    }

    /// [`LoaderHandle::cancel`] for each request of this handle.
    pub fn cancel_all(&self) {
        for id in self.shared.requests_of(self.state.client) {
            self.shared.cancel(id);
        }
    }

    /// The client of the completions of this handle.
    pub fn client(&self) -> ClientId {
        self.state.client
    }

    /// The requests of this handle whose completion the sink does not have
    /// yet.
    pub fn unsent_requests(&self) -> usize {
        self.state.unsent.load(Ordering::Acquire)
    }

    /// The cookie jar of the fetcher, if it has one.
    pub fn cookie_jar(&self) -> Option<&CookieJar> {
        self.shared.fetcher.cookie_jar()
    }

    /// Another handle of the same loader, for a thread that this one starts.
    #[must_use]
    pub fn sibling(&self, sink: CompletionSink) -> LoaderHandle {
        self.shared.handle(sink)
    }
}

impl Drop for LoaderHandle {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

struct Worker {
    shared: Arc<Shared>,
    kind: PoolKind,
}

impl Worker {
    /// Marks the start of the job `id`; false if it was cancelled before.
    fn begin(&self, id: RequestId) -> bool {
        let mut states = self.shared.states();
        if states.get(&id) == Some(&JobState::Cancelled) {
            return false;
        }
        states.insert(id, JobState::Running(self.kind));
        true
    }

    /// The job `id` ends; true if its thread ends with it (another thread
    /// took its place).
    fn end_job(&self, id: RequestId) -> bool {
        let state = self.shared.finish(id);
        self.leaves(state)
    }

    /// True if a worker whose job ended in `state` ends: another thread
    /// took its place.
    fn leaves(&self, state: Option<JobState>) -> bool {
        match state {
            Some(JobState::Detached) => {
                // `Loader::cancel` started another thread for this one.
                self.shared.detached.fetch_sub(1, Ordering::Relaxed);
                true
            }
            Some(JobState::Streaming) => {
                self.shared.streaming.fetch_sub(1, Ordering::Relaxed);
                true
            }
            Some(JobState::CancelledStream) => {
                self.shared.detached_streams.fetch_sub(1, Ordering::Relaxed);
                true
            }
            _ => false,
        }
    }

    /// Fetches `request`, whose body arrives in parts (M22 step 6): the
    /// completion is the head, and the body goes into `incoming` until it
    /// ends, fails or is cancelled. The body of an opaque response is not
    /// read (the page cannot read it, so no byte of it waits in a buffer).
    fn stream(
        &self,
        id: RequestId,
        client: ClientId,
        owner: &Owner,
        request: Request,
        claim: Option<Claim>,
        incoming: &Arc<Incoming>,
    ) {
        let reservation = request.reservation.clone();
        let fetcher = self.shared.fetcher.as_ref();
        let fetched = panic::catch_unwind(AssertUnwindSafe(|| {
            fetch_request_with(fetcher, request, &self.shared.preflights, &|request| {
                fetcher
                    .fetch_stream(request)
                    .map(|streamed| (streamed.head, streamed.body))
            })
        }))
        .unwrap_or_else(|_| Err(NetError::Internal("fetcher panicked".to_string())));
        let (fetched, body) = match fetched {
            Ok(fetched) => fetched,
            Err(error) => {
                let completion = Completion::failed(id, client, error);
                self.shared.complete_request(owner, completion);
                return;
            }
        };
        if let Some(reservation) = &reservation {
            reservation.release_request();
        }
        let opaque = matches!(
            fetched.kind,
            ResponseKind::Opaque | ResponseKind::OpaqueRedirect
        );
        let shared = Arc::clone(&self.shared);
        let on_cancel = Box::new(move || {
            // A thread in a blocking read gives its place to another one.
            shared.cancel(id);
        });
        // The page's first read of `body`: the thread leaves the pool at
        // once, also while it is in a blocking read (a body that trickles
        // must not hold a place).
        let weak = Arc::downgrade(&self.shared);
        let on_stream = Box::new(move || {
            weak.upgrade()
                .is_some_and(|shared| shared.make_streaming(id))
        });
        let reads = !opaque && incoming.begin(reservation, on_cancel, on_stream);
        let completion = Completion {
            id,
            client,
            late: claim.and_then(|claim| claim.lateness(0)),
            result: Ok(fetched.response),
            kind: fetched.kind,
            reservation: None,
        };
        self.shared.complete_request(owner, completion);
        if !reads {
            incoming.finish(BodyEnd::Complete);
            return;
        }
        // As for a fetcher: a panic of the reader (the transport, a decoder)
        // must not end the worker with the job and the body left open.
        let read = panic::catch_unwind(AssertUnwindSafe(|| self.read_body(id, body, incoming)));
        if read.is_err() {
            warn!("the reader of the body of request {id} panicked");
            incoming.finish(BodyEnd::Failed("the body reader panicked".to_string()));
        }
        incoming.release_thread();
    }

    /// Reads `body` into `incoming` in parts of up to 64 KiB.
    fn read_body(&self, id: RequestId, mut body: Box<dyn Read + Send>, incoming: &Incoming) {
        let mut buffer = vec![0; BODY_PART];
        loop {
            let part = match body.read(&mut buffer) {
                Ok(0) => {
                    incoming.finish(BodyEnd::Complete);
                    return;
                }
                Ok(n) => buffer.get(..n).unwrap_or_default().to_vec(),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    incoming.finish(BodyEnd::Failed(error.to_string()));
                    return;
                }
            };
            match incoming.push(part) {
                Pushed::Go => {}
                Pushed::Stop => return,
                Pushed::Full => {
                    // The stream hook made the job `Streaming` already (this
                    // call then only confirms it), or it runs right now.
                    if !self.shared.make_streaming(id) {
                        incoming.pin_collect();
                    } else if !incoming.wait_for_room() {
                        return;
                    }
                }
            }
        }
    }

    /// Fetches `request`; the response keeps its [`Reservation`].
    fn fetch(
        &self,
        id: RequestId,
        client: ClientId,
        request: Request,
        claim: Option<Claim>,
    ) -> Completion {
        let reservation = request.reservation.clone();
        // A panic in a fetcher is a bug, but it must not leave the request
        // without a completion or kill the worker.
        let fetched = panic::catch_unwind(AssertUnwindSafe(|| {
            fetch_request(
                self.shared.fetcher.as_ref(),
                request,
                &self.shared.preflights,
            )
        }))
        .unwrap_or_else(|_| Err(NetError::Internal("fetcher panicked".to_string())));
        let fetched = fetched.and_then(|fetched| {
            // The request is gone; the response is what the request holds
            // now (a fetcher that does not count while it reads, like the
            // replay, is checked here).
            if let Some(reservation) = &reservation {
                reservation.release_request();
                if !reservation.set_response(fetched.response.body.len()) {
                    return Err(NetError::OverBudget {
                        limit: reservation.limit(),
                    });
                }
            }
            Ok(fetched)
        });
        match fetched {
            Ok(fetched) => Completion {
                id,
                client,
                late: claim.and_then(|claim| claim.lateness(fetched.response.body.len())),
                result: Ok(fetched.response),
                kind: fetched.kind,
                reservation,
            },
            Err(error) => Completion::failed(id, client, error),
        }
    }

    fn run(self) {
        loop {
            let job = self
                .shared
                .pool(self.kind)
                .receiver
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .recv();
            let Ok(Job {
                id,
                client,
                owner,
                generation,
                request,
                claim,
            }) = job
            else {
                return;
            };
            if self.shared.shutdown.load(Ordering::Relaxed) {
                // Nobody waits for the loader's own requests; those of the
                // handles fail. The queue ends after the last one.
                let _ = self.shared.finish(id);
                if matches!(owner, Owner::Handle(_)) {
                    let completion = Completion::failed(id, client, NetError::Aborted);
                    self.shared.complete_request(&owner, completion);
                }
                continue;
            }
            if matches!(owner, Owner::Loader)
                && generation != self.shared.generation.load(Ordering::Relaxed)
            {
                // Cancelled by `Loader::cancel_all` before it started.
                let _ = self.shared.finish(id);
                self.shared.unsent.fetch_sub(1, Ordering::Release);
                continue;
            }
            let started = self.begin(id);
            if started && let Some(incoming) = request.incoming.clone() {
                // The body arrives in parts: the head is the completion.
                self.stream(id, client, &owner, request, claim, &incoming);
                if self.end_job(id) {
                    return;
                }
                continue;
            }
            let completion = if started {
                self.fetch(id, client, request, claim)
            } else {
                // Cancelled by `Loader::cancel` or `Loader::cancel_client`
                // before it started.
                Completion::failed(id, client, NetError::Aborted)
            };
            let state = self.shared.finish(id);
            self.shared.complete_request(&owner, completion);
            if self.leaves(state) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::time::Instant;

    use url::Url;

    use super::*;
    use crate::headers::Headers;
    use crate::request::Destination;

    /// Answers every request with status 200 and the URL path as the body.
    /// `/panic` panics, `/block` waits until `release` gets a message.
    struct EchoFetcher {
        release: Mutex<Receiver<()>>,
    }

    impl Fetcher for EchoFetcher {
        fn fetch(&self, request: &Request) -> Result<Response, NetError> {
            match request.url.path() {
                "/panic" => panic!("test panic"),
                "/block" => {
                    let _ = self.release.lock().unwrap().recv();
                }
                _ => {}
            }
            Ok(Response {
                url: request.url.clone(),
                status: 200,
                headers: Headers::new(),
                body: request.url.path().as_bytes().to_vec(),
                redirected: false,
            })
        }
    }

    /// Returns a fetcher and the sender that releases `/block` requests.
    fn echo() -> (Arc<EchoFetcher>, Sender<()>) {
        let (sender, receiver) = mpsc::channel();
        let fetcher = EchoFetcher {
            release: Mutex::new(receiver),
        };
        (Arc::new(fetcher), sender)
    }

    fn request(path: &str) -> Request {
        Request::get(
            Url::parse("https://a.test/").unwrap().join(path).unwrap(),
            Destination::Other,
        )
    }

    fn no_notify() -> Notify {
        Arc::new(|| {})
    }

    /// M14 feature 6a: the waker of the media elements queues a completion
    /// that no request owns, and one is enough while it is unread.
    #[test]
    fn a_flood_of_wakeups_queues_one_completion_and_the_next_one_after_the_read() {
        let (fetcher, _release) = echo();
        let notifications = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&notifications);
        let notify: Notify = Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        });
        let loader = Loader::new(fetcher, 1, notify);
        let waker = loader.waker();
        for _ in 0..1000 {
            waker();
        }
        assert_eq!(notifications.load(Ordering::Relaxed), 1);
        let wake = loader.try_recv().expect("a wake-up completion");
        assert_eq!((wake.id, wake.client), (0, WAKE_CLIENT));
        assert!(loader.try_recv().is_none(), "one completion only");
        // After the read the next wake-up queues again.
        waker();
        assert_eq!(notifications.load(Ordering::Relaxed), 2);
        assert!(loader.try_recv().is_some());
        // A request completes beside the wake-ups.
        let id = loader.start(request("/x"));
        waker();
        let mut clients = Vec::new();
        for _ in 0..2 {
            clients.push(loader.recv_timeout(Duration::from_secs(10)).unwrap());
        }
        assert!(clients.iter().any(|c| c.id == id));
        assert!(clients.iter().any(|c| c.client == WAKE_CLIENT));
    }

    #[test]
    fn several_requests_complete() {
        let (fetcher, _release) = echo();
        let (notified, notifications) = mpsc::channel();
        let notify: Notify = Arc::new(move || {
            let _ = notified.send(());
        });
        let loader = Loader::new(fetcher, 3, notify);
        let mut expected = HashSet::new();
        for i in 0..10 {
            let id = loader.start(request(&format!("/{i}")));
            expected.insert((id, format!("/{i}")));
        }
        let mut seen = HashSet::new();
        for _ in 0..10 {
            let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
            let body = String::from_utf8(completion.result.unwrap().body).unwrap();
            seen.insert((completion.id, body));
        }
        assert_eq!(seen, expected);
        let ids: HashSet<RequestId> = seen.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, (1..=10).collect());
        // One notification per completion.
        for _ in 0..10 {
            notifications.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        assert!(loader.try_recv().is_none());
    }

    #[test]
    fn try_recv_and_recv_timeout_without_completions() {
        let (fetcher, release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        assert!(loader.try_recv().is_none());
        let id = loader.start(request("/block"));
        let start = Instant::now();
        assert!(loader.recv_timeout(Duration::from_millis(50)).is_none());
        assert!(start.elapsed() >= Duration::from_millis(50));
        assert!(loader.try_recv().is_none());
        release.send(()).unwrap();
        let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(completion.id, id);
    }

    #[test]
    fn try_recv_returns_ready_completion() {
        let (fetcher, _release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        let id = loader.start(request("/x"));
        let deadline = Instant::now() + Duration::from_secs(10);
        let completion = loop {
            if let Some(completion) = loader.try_recv() {
                break completion;
            }
            assert!(Instant::now() < deadline, "no completion");
            thread::yield_now();
        };
        assert_eq!(completion.id, id);
    }

    #[test]
    fn panic_in_fetcher_becomes_an_error() {
        let (fetcher, _release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        let id = loader.start(request("/panic"));
        let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(completion.id, id);
        assert!(matches!(completion.result, Err(NetError::Internal(_))));
        // The worker still runs.
        loader.start(request("/after"));
        let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(completion.result.unwrap().body, b"/after");
    }

    #[test]
    fn drop_does_not_wait_for_running_fetches() {
        let (fetcher, release) = echo();
        let loader = Loader::new(fetcher.clone(), 2, no_notify());
        loader.start(request("/block"));
        loader.start(request("/block"));
        loader.start(request("/queued"));
        let start = Instant::now();
        drop(loader);
        assert!(start.elapsed() < Duration::from_secs(1));
        // Release the blocked fetches; the workers then stop.
        release.send(()).unwrap();
        release.send(()).unwrap();
        // The workers hold the last references to the fetcher besides this
        // one; wait until they have stopped.
        let deadline = Instant::now() + Duration::from_secs(10);
        while Arc::strong_count(&fetcher) > 1 {
            assert!(Instant::now() < deadline, "workers did not stop");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn cancel_all_drops_queued_requests() {
        let (fetcher, release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        // The only worker is either in this fetch or about to start it.
        loader.start(request("/block"));
        let queued = [loader.start(request("/q1")), loader.start(request("/q2"))];
        loader.cancel_all();
        let after = loader.start(request("/after"));
        release.send(()).unwrap();
        // Requests started after the cancellation run; queued requests
        // never complete.
        let mut seen = Vec::new();
        while !seen.contains(&after) {
            let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
            seen.push(completion.id);
        }
        assert!(loader.recv_timeout(Duration::from_millis(50)).is_none());
        assert!(seen.iter().all(|id| !queued.contains(id)), "{seen:?}");
    }

    #[test]
    fn cancel_aborts_a_queued_request_with_a_completion() {
        let (fetcher, release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        let blocked = loader.start(request("/block"));
        let queued = loader.start(request("/q1"));
        let kept = loader.start(request("/q2"));
        loader.cancel(queued);
        release.send(()).unwrap();
        let mut results = HashMap::new();
        while results.len() < 3 {
            let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
            results.insert(completion.id, completion.result);
        }
        assert!(results[&blocked].is_ok());
        assert!(matches!(results[&queued], Err(NetError::Aborted)));
        assert!(results[&kept].is_ok());
    }

    /// Waits until `condition` holds.
    fn wait_for(what: &str, condition: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !condition() {
            assert!(Instant::now() < deadline, "timeout: {what}");
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn running(loader: &Loader, id: RequestId) -> bool {
        matches!(
            loader.shared.states().get(&id),
            Some(JobState::Running(_) | JobState::Detached)
        )
    }

    #[test]
    fn cancel_after_the_completion_keeps_no_entry() {
        // Review fix 5: the worker had passed the point where it looked at
        // the cancelled set, so the id stayed in it.
        let (fetcher, _release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        let id = loader.start(request("/x"));
        let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(completion.id, id);
        assert!(!loader.cancel(id));
        assert_eq!(loader.tracked_requests(), 0);
    }

    #[test]
    fn cancel_after_cancel_all_keeps_no_entry() {
        // Review fix 5: `abandon_api_fetches` cancels the ids of jobs that
        // `cancel_all` dropped already or will drop.
        let (fetcher, release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        let blocked = loader.start(request("/block"));
        wait_for("running", || running(&loader, blocked));
        let queued: Vec<RequestId> = (0..5)
            .map(|i| loader.start(request(&format!("/q{i}"))))
            .collect();
        loader.cancel_all();
        for id in &queued {
            loader.cancel(*id);
        }
        release.send(()).unwrap();
        wait_for("the dropped jobs", || loader.tracked_requests() == 0);
        // Their ids are gone, so a late cancel adds nothing.
        for id in &queued {
            loader.cancel(*id);
        }
        assert_eq!(loader.tracked_requests(), 0);
    }

    #[test]
    fn a_cancelled_running_request_gets_a_new_thread() {
        let (fetcher, release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        let hung = loader.start_api(request("/block"));
        wait_for("running", || running(&loader, hung));
        assert!(loader.cancel(hung));
        // The only worker of the pool is blocked, a new one answers.
        let after = loader.start_api(request("/after"));
        let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(completion.id, after);
        release.send(()).unwrap();
        let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(completion.id, hung);
        wait_for("the detached worker ended", || {
            loader.shared.detached.load(Ordering::Relaxed) == 0
        });
        assert_eq!(loader.tracked_requests(), 0);
    }

    #[test]
    fn hung_api_requests_do_not_hold_the_page_loads() {
        // Review fix 3: six requests that never answer took the six
        // workers of the page.
        let (fetcher, release) = echo();
        let loader = Loader::new(fetcher, 2, no_notify());
        for _ in 0..API_WORKERS {
            loader.start_api(request("/block"));
        }
        let page = loader.start(request("/page"));
        let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(completion.id, page);
        for _ in 0..API_WORKERS {
            release.send(()).unwrap();
        }
    }

    #[test]
    fn hung_page_loads_do_not_hold_the_api_requests() {
        let (fetcher, release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        loader.start(request("/block"));
        let api = loader.start_api(request("/api"));
        let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(completion.id, api);
        release.send(()).unwrap();
    }

    #[test]
    fn a_response_over_the_budget_fails_and_the_bytes_return() {
        use crate::budget::ByteBudget;
        let (fetcher, _release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        let budget = ByteBudget::new(10);
        let mut fits = request("/abcdefgh");
        fits.reservation = Reservation::new(&budget, 5);
        assert!(fits.reservation.is_some());
        let id = loader.start_api(fits);
        let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(completion.id, id);
        assert!(completion.result.is_ok());
        // The request's bytes went back, the response's stay.
        assert_eq!(budget.used(), 9);
        drop(completion);
        assert_eq!(budget.used(), 0);
        let mut over = request("/abcdefghijk");
        over.reservation = Reservation::new(&budget, 5);
        loader.start_api(over);
        let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(
            completion.result,
            Err(NetError::OverBudget { limit: 10 })
        ));
        drop(completion);
        wait_for("the bytes went back", || budget.used() == 0);
    }

    #[test]
    fn completions_carry_their_client_and_cancel_client_cancels_queued_ones() {
        let (fetcher, release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        let (a, b) = (loader.new_client(), loader.new_client());
        assert!(a != NO_CLIENT && b != NO_CLIENT && a != b);
        // The only worker blocks on the first request of `a`; the others
        // wait in the queue.
        let running = loader.start_for(a, request("/block"));
        wait_for("running", || self::running(&loader, running));
        let queued_a = loader.start_for(a, request("/a"));
        let queued_b = loader.start_for(b, request("/b"));
        assert_eq!(loader.cancel_client(a), 1);
        assert_eq!(loader.cancel_client(NO_CLIENT), 0);
        release.send(()).unwrap();
        let mut seen = HashMap::new();
        for _ in 0..3 {
            let c = loader.recv_timeout(Duration::from_secs(10)).unwrap();
            seen.insert(c.id, (c.client, c.result.is_ok()));
        }
        // The running request ends normally, the queued one of `a` is
        // aborted, the one of `b` runs.
        assert_eq!(seen[&running], (a, true));
        assert_eq!(seen[&queued_a], (a, false));
        assert_eq!(seen[&queued_b], (b, true));
        wait_for("the table is empty", || loader.tracked_requests() == 0);
        assert!(loader.shared.clients().is_empty());
    }

    /// A sink that sends to a channel.
    fn channel_sink() -> (CompletionSink, Receiver<Completion>) {
        let (sender, receiver) = mpsc::channel();
        let sink: CompletionSink = Arc::new(move |completion| {
            let _ = sender.send(completion);
        });
        (sink, receiver)
    }

    const WAIT: Duration = Duration::from_secs(10);

    #[test]
    fn the_types_for_other_threads_can_go_there() {
        fn shared<T: Send + Sync>() {}
        shared::<LoaderHandle>();
        shared::<Completion>();
        shared::<CompletionSink>();
    }

    #[test]
    fn a_handle_on_another_thread_gets_its_completions_and_the_page_does_not() {
        let (fetcher, _release) = echo();
        let notified = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&notified);
        let notify: Notify = Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        let loader = Loader::new(fetcher, 1, notify);
        let first = loader.next_request_id();
        thread::scope(|scope| {
            // Two handles, the second one made by the first one's thread.
            let (sink, done) = channel_sink();
            let handle = loader.handle(sink);
            scope.spawn(move || {
                let (sink, other_done) = channel_sink();
                let other = handle.sibling(sink);
                assert_ne!(handle.client(), other.client());
                let pairs = [(handle, done), (other, other_done)];
                for (handle, done) in &pairs {
                    let mut expected: HashSet<RequestId> = (0..10)
                        .map(|i| handle.start(request(&format!("/{i}"))))
                        .collect();
                    while !expected.is_empty() {
                        let completion = done.recv_timeout(WAIT).unwrap();
                        assert!(expected.remove(&completion.id));
                        assert_eq!(completion.client, handle.client());
                        assert!(completion.result.is_ok());
                    }
                    wait_for("nothing is unsent", || handle.unsent_requests() == 0);
                }
            });
        });
        // The page's numbers do not know the requests.
        assert_eq!(loader.next_request_id(), first);
        assert_eq!((loader.unsent_requests(), loader.cancellations()), (0, 0));
        assert!(loader.try_recv().is_none());
        assert_eq!(notified.load(Ordering::Relaxed), 0);
        assert_eq!(loader.tracked_requests(), 0);
    }

    /// More panics than the pool has threads: each would end one without the guard.
    #[test]
    fn a_sink_that_panics_ends_no_worker() {
        let (fetcher, _release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        let bad = loader.handle(Arc::new(|_| panic!("test panic")));
        for _ in 0..API_WORKERS + 2 {
            bad.start(request("/bad"));
        }
        wait_for("nothing is unsent", || bad.unsent_requests() == 0);
        let (sink, done) = channel_sink();
        let good = loader.handle(sink);
        let id = good.start(request("/good"));
        let completion = done.recv_timeout(WAIT).unwrap();
        assert_eq!(completion.id, id);
        assert!(completion.result.is_ok());
    }

    /// Many threads make the first API request at the same time: each waits for the
    /// threads of the pool, and none fails.
    #[test]
    fn the_first_requests_of_many_handles_wait_for_the_pool() {
        let (fetcher, _release) = echo();
        let start = std::sync::Barrier::new(16);
        let loader = Loader::new(fetcher, 1, no_notify());
        thread::scope(|scope| {
            for _ in 0..16 {
                let (sink, done) = channel_sink();
                let (handle, start) = (loader.handle(sink), &start);
                scope.spawn(move || {
                    start.wait();
                    handle.start(request("/x"));
                    assert!(done.recv_timeout(WAIT).unwrap().result.is_ok());
                });
            }
        });
        assert_eq!(
            loader.shared.api.started.load(Ordering::Relaxed),
            API_WORKERS
        );
    }

    /// A handle cancels its own requests only, the running ones too, and the page's
    /// `cancel_all` (a navigation) leaves them.
    #[test]
    fn a_handle_cancels_its_own_requests() {
        let (fetcher, release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        let (sink, done) = channel_sink();
        let handle = loader.handle(sink);
        let (other_sink, other_done) = channel_sink();
        let other = loader.handle(other_sink);
        let blocked: Vec<RequestId> = (0..API_WORKERS)
            .map(|_| other.start(request("/block")))
            .collect();
        wait_for("all threads are busy", || {
            blocked.iter().all(|&id| running(&loader, id))
        });
        let (first, second) = (handle.start(request("/1")), handle.start(request("/2")));
        let page = loader.start_api(request("/page"));
        // Not its own: nothing happens.
        assert!(!handle.cancel(page) && !handle.cancel(blocked[0]));
        assert!(!handle.cancel(first));
        loader.cancel_client(handle.client() + 1000);
        loader.cancel_all();
        // A cancelled running request gives its place to a new thread, which takes the
        // requests that wait.
        assert!(other.cancel(blocked[0]));
        let results: HashMap<_, _> = (0..2)
            .map(|_| done.recv_timeout(WAIT).unwrap())
            .map(|c| (c.id, c.result))
            .collect();
        assert!(matches!(results[&first], Err(NetError::Aborted)));
        assert!(results[&second].is_ok());
        wait_for("the page's request is dropped", || {
            loader.unsent_requests() == 0
        });
        assert!(loader.try_recv().is_none());
        // The drop of a handle cancels the rest: the pool has its threads again.
        drop(other);
        handle.start(request("/3"));
        assert!(done.recv_timeout(WAIT).unwrap().result.is_ok());
        for _ in 0..API_WORKERS {
            release.send(()).unwrap();
        }
        for _ in 0..API_WORKERS {
            assert!(other_done.recv_timeout(WAIT).is_ok());
        }
        wait_for("no entry is left", || loader.tracked_requests() == 0);
    }

    /// The sink of a request that was started with a reserved id gets that id, in whatever
    /// order the ids start.
    #[test]
    fn a_request_starts_with_its_reserved_id() {
        let (fetcher, _release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        let (sender, receiver) = mpsc::channel();
        let sender = Mutex::new(sender);
        let handle = loader.handle(Arc::new(move |completion| {
            sender.lock().unwrap().send(completion).unwrap();
        }));
        let first = handle.reserve_id();
        let second = handle.start(request("/2"));
        assert!(first < second);
        handle.start_as(first, request("/1"));
        let mut paths = HashMap::new();
        for _ in 0..2 {
            let completion = receiver.recv_timeout(Duration::from_secs(10)).unwrap();
            paths.insert(completion.id, completion.result.unwrap().body);
        }
        assert_eq!(paths[&first], b"/1");
        assert_eq!(paths[&second], b"/2");
    }

    /// The loader goes first: its threads end although the handle is there, the request
    /// that runs completes, those that wait fail, and so does a later one.
    #[test]
    fn a_handle_that_outlives_the_loader_keeps_no_thread() {
        let (fetcher, release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        let (sink, done) = channel_sink();
        let handle = loader.handle(sink);
        let blocked: Vec<RequestId> = (0..API_WORKERS)
            .map(|_| handle.start(request("/block")))
            .collect();
        wait_for("all threads are busy", || {
            blocked.iter().all(|&id| running(&loader, id))
        });
        let waiting = handle.start(request("/waits"));
        let shared = Arc::downgrade(&loader.shared);
        drop(loader);
        let after = handle.start(request("/after"));
        let failed = done.recv_timeout(WAIT).unwrap();
        assert_eq!(failed.id, after);
        assert!(matches!(failed.result, Err(NetError::Aborted)));
        for _ in 0..API_WORKERS {
            release.send(()).unwrap();
        }
        for _ in 0..=API_WORKERS {
            let completion = done.recv_timeout(WAIT).unwrap();
            match completion.result {
                Ok(_) => assert!(blocked.contains(&completion.id)),
                Err(error) => {
                    assert_eq!(completion.id, waiting);
                    assert!(matches!(error, NetError::Aborted));
                }
            }
        }
        // Each thread of the pools holds the shared state: only the handle's is left.
        wait_for("the threads end", || shared.strong_count() == 1);
        assert_eq!(handle.unsent_requests(), 0);
        drop(handle);
        assert_eq!(shared.strong_count(), 0);
        // A handle whose first request comes after the end starts no thread.
        let (fetcher, _release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        let (sink, done) = channel_sink();
        let handle = loader.handle(sink);
        drop(loader);
        handle.start(request("/x"));
        assert!(done.try_recv().unwrap().result.is_err());
        assert_eq!(handle.shared.api.started.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn zero_workers_means_one() {
        let (fetcher, _release) = echo();
        let loader = Loader::new(fetcher, 0, no_notify());
        loader.start(request("/x"));
        assert!(loader.recv_timeout(Duration::from_secs(10)).is_some());
    }

    #[test]
    fn a_pool_without_threads_fails_its_requests() {
        // As when no thread could start: the request does not wait for ever.
        let (fetcher, _release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        let empty = Pool::new(PoolKind::Api);
        let id = loader
            .shared
            .enqueue(&empty, NO_CLIENT, Owner::Loader, request("/x"));
        let completion = loader.try_recv().expect("the failure is queued at once");
        assert_eq!(completion.id, id);
        assert!(matches!(completion.result, Err(NetError::Internal(_))));
        assert_eq!(loader.tracked_requests(), 0);
        assert_eq!(loader.unsent_requests(), 0);
    }

    /// A slow rule marks the completion; the loader does not wait (M15 step
    /// 6b): the answers of the requests that the rule delays arrive at once,
    /// in the order that the fetches end, with their lateness.
    #[test]
    fn a_slow_rule_marks_the_completion_without_waiting() {
        use crate::slow::{Late, SlowFetcher, SlowRules};
        let (fetcher, _release) = echo();
        let rules = SlowRules::parse_all(&["after=1,count=2,delay=6000,match=/late"])
            .expect("the rule parses");
        let loader = Loader::new(Arc::new(SlowFetcher::new(fetcher, rules)), 1, no_notify());
        let paths = ["/late/0", "/late/1", "/late/2", "/late/3", "/other"];
        let ids: Vec<RequestId> = paths.iter().map(|p| loader.start(request(p))).collect();
        let started = Instant::now();
        let mut late = HashMap::new();
        for _ in &ids {
            let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
            assert!(completion.result.is_ok());
            late.insert(completion.id, completion.late);
        }
        assert!(started.elapsed() < Duration::from_secs(5), "no waiting");
        let six_seconds = Some(Late::After(Duration::from_millis(6000)));
        let want = [None, six_seconds, six_seconds, None, None];
        for (id, want) in ids.iter().zip(want) {
            assert_eq!(late[id], want, "request {id}");
        }
        wait_for("nothing is unsent", || loader.unsent_requests() == 0);
    }

    /// The body of `/stream` blocks in its read until `release` gets a
    /// message, then panics (`/stream/panic`), fails (`/stream/fail`) or
    /// ends.
    struct BlockingBodyFetcher {
        releases: Mutex<Vec<Receiver<()>>>,
    }

    struct BlockingBody {
        release: Receiver<()>,
        then: &'static str,
    }

    impl Read for BlockingBody {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            let _ = self.release.recv();
            match self.then {
                "panic" => panic!("test panic in a body read"),
                "fail" => Err(std::io::Error::other("test failure")),
                _ => Ok(0),
            }
        }
    }

    impl Fetcher for BlockingBodyFetcher {
        fn fetch(&self, request: &Request) -> Result<Response, NetError> {
            Err(NetError::Internal(format!("{}: only streams", request.url)))
        }

        fn fetch_stream(&self, request: &Request) -> Result<crate::StreamResponse, NetError> {
            let release = self
                .releases
                .lock()
                .unwrap()
                .pop()
                .expect("a release per request");
            let then = match request.url.path() {
                "/stream/panic" => "panic",
                "/stream/fail" => "fail",
                _ => "end",
            };
            Ok(crate::StreamResponse {
                head: Response {
                    url: request.url.clone(),
                    status: 200,
                    headers: Headers::new(),
                    body: Vec::new(),
                    redirected: false,
                },
                body: Box::new(BlockingBody { release, then }),
            })
        }
    }

    /// A loader over [`BlockingBodyFetcher`] for `n` requests, and the senders
    /// that release their bodies (the last request gets the first sender).
    fn blocking_bodies(n: usize) -> (Loader, Vec<Sender<()>>) {
        let (senders, receivers): (Vec<_>, Vec<_>) = (0..n).map(|_| mpsc::channel()).unzip();
        let fetcher = BlockingBodyFetcher {
            releases: Mutex::new(receivers),
        };
        (Loader::new(Arc::new(fetcher), 1, no_notify()), senders)
    }

    /// Starts an API request of `path` whose body arrives in parts and waits
    /// for its head.
    fn start_streamed(loader: &Loader, path: &str) -> (RequestId, Arc<Incoming>) {
        let incoming = Incoming::new(None);
        let mut request = request(path);
        request.incoming = Some(Arc::clone(&incoming));
        let id = loader.start_api(request);
        let head = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(head.id, id);
        assert!(head.result.is_ok());
        (id, incoming)
    }

    /// M22 step 6 review (S1): the page's first read of `body` moves the
    /// worker out of the pool at once, while it sits in a blocking read; a
    /// cancel gives its place among the streaming bodies back at once.
    #[test]
    fn stream_mode_frees_the_place_while_the_worker_blocks() {
        let (loader, senders) = blocking_bodies(1);
        let (id, incoming) = start_streamed(&loader, "/stream");
        assert!(running(&loader, id));
        incoming.want_stream();
        assert_eq!(loader.shared.states().get(&id), Some(&JobState::Streaming));
        assert_eq!(loader.shared.streaming.load(Ordering::Relaxed), 1);
        incoming.cancel();
        assert_eq!(
            loader.shared.states().get(&id),
            Some(&JobState::CancelledStream)
        );
        assert_eq!(loader.shared.streaming.load(Ordering::Relaxed), 0);
        assert_eq!(loader.shared.detached_streams.load(Ordering::Relaxed), 1);
        for sender in &senders {
            sender.send(()).unwrap();
        }
        wait_for("the worker ends", || {
            loader.tracked_requests() == 0
                && loader.shared.detached_streams.load(Ordering::Relaxed) == 0
        });
    }

    /// M22 step 6 review (S1): past [`MAX_STREAMING_BODIES`] the stream hook
    /// fails and the body is pinned to collect mode; the job stays in the
    /// pool.
    #[test]
    fn past_the_limit_a_body_stays_in_collect_mode() {
        let n = MAX_STREAMING_BODIES + 1;
        let (loader, senders) = blocking_bodies(n);
        let mut bodies = Vec::new();
        for i in 0..n {
            let (id, incoming) = start_streamed(&loader, &format!("/stream?{i}"));
            incoming.want_stream();
            bodies.push((id, incoming));
        }
        let streaming = bodies
            .iter()
            .filter(|(id, _)| loader.shared.states().get(id) == Some(&JobState::Streaming))
            .count();
        assert_eq!(streaming, MAX_STREAMING_BODIES);
        let (last, _) = bodies.last().unwrap();
        assert!(running(&loader, *last));
        for sender in &senders {
            sender.send(()).unwrap();
        }
        wait_for("all workers end", || {
            loader.tracked_requests() == 0 && loader.shared.streaming.load(Ordering::Relaxed) == 0
        });
    }

    /// M22 step 6 review (S3): a panic of the body's reader fails the body;
    /// the job leaves the table and the count of streaming bodies.
    #[test]
    fn a_panic_in_a_body_read_fails_the_body() {
        let (loader, senders) = blocking_bodies(2);
        let (_, incoming) = start_streamed(&loader, "/stream/panic");
        incoming.want_stream();
        assert_eq!(loader.shared.streaming.load(Ordering::Relaxed), 1);
        let reader = incoming.open_cursor();
        senders[1].send(()).unwrap();
        wait_for("the end of the body", || incoming.end().is_some());
        assert!(matches!(
            incoming.take(reader, 10).end,
            Some(BodyEnd::Failed(_))
        ));
        wait_for("the job ends", || {
            loader.tracked_requests() == 0 && loader.shared.streaming.load(Ordering::Relaxed) == 0
        });
        // The loader goes on.
        let (_, next) = start_streamed(&loader, "/stream");
        senders[0].send(()).unwrap();
        wait_for("the end of the next body", || {
            next.end() == Some(BodyEnd::Complete)
        });
    }

    #[test]
    fn every_cancel_call_is_counted() {
        let (fetcher, _release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        assert_eq!(loader.cancellations(), 0);
        loader.cancel(12345);
        loader.cancel_client(NO_CLIENT);
        loader.cancel_client(loader.new_client());
        loader.cancel_all();
        assert_eq!(loader.cancellations(), 4);
    }

    #[test]
    fn the_unsent_count_covers_queued_and_running_requests() {
        let (fetcher, release) = echo();
        let loader = Loader::new(fetcher, 1, no_notify());
        loader.start(request("/block"));
        loader.start(request("/x"));
        assert_eq!(loader.unsent_requests(), 2);
        release.send(()).unwrap();
        for _ in 0..2 {
            loader.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        wait_for("nothing is unsent", || loader.unsent_requests() == 0);
    }
}
