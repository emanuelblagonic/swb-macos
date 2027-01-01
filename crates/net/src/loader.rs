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
//! 10a). A third pool with one thread runs the navigations of a page whose
//! document goes on meanwhile ([`Loader::start_navigation`]).
//!
//! [`Loader::cancel_all`] cancels the requests that are queued: each job
//! carries the loader's generation number at the time it was queued, and
//! workers drop jobs from an older generation without fetching them, and
//! wake the owner, for which these requests no longer count
//! ([`Loader::unread_requests`]).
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
//! *Shared downloads* (ADR 0172 section 1): a request with a [`Share`] that
//! follows another one uses no worker; it completes with the other's
//! response ([`SharedDownload`]).
//!
//! *Work with a response* (ADR 0188): the loader does the [`Prepare`] of a request on
//! threads of its own before the request completes (the decode of an image).
//!
//! *Integrity* (ADR 0176): [`Request::integrity`] is checked here, for each
//! request that has it, whoever loaded the response. A body in parts cannot be
//! taken back when its last byte is wrong, so the whole body comes first.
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

mod prepare;
mod share;

pub use prepare::{Prepare, Prepared};
pub use share::{KEPT_PREFIX, Share, SharedDownload};

use std::collections::HashMap;
use std::io::Read;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use log::{error, warn};

use crate::budget::{ByteBudget, Reservation};
use crate::cookies::CookieJar;
use crate::cors::{PreflightCache, ResponseKind};
use crate::cors_fetch::{fetch_request, fetch_request_with, filtered, with_redirect_mode};
use crate::error::NetError;
use crate::fetch::Fetcher;
use crate::incoming::{BodyEnd, BodyWake, Incoming, Pushed};
use crate::media::{self, MediaOptions, MediaPool, MediaResource, PAGE_BUDGET_BYTES};
use crate::request::{CacheMode, Request};
use crate::response::Response;
use crate::slow::{Claim, Late};
use crate::timing::Timing;
use crate::websocket::{Socket, SocketPool, SocketRequest};
use prepare::PreparePool;
use share::{Joined, Outcome};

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
    /// The times that a page may know, for a response that the loader
    /// fetched ([`crate::Timing`]). `None` for an error.
    pub timing: Option<Box<Timing>>,
    /// The response is that of another request, which this one followed
    /// ([`SharedDownload`]): it is no fetch of its own.
    pub followed: bool,
    /// What [`Request::prepare`] made of the response.
    pub prepared: Option<Prepared>,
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
            timing: None,
            followed: false,
            prepared: None,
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
    Navigation,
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
    /// When the loader got the request: the times of its [`Timing`] count from it.
    begun: Instant,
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
    /// The WebSocket connections of the page and its workers (ADR 0072).
    sockets: Arc<SocketPool>,
    page: Pool,
    api: Pool,
    /// See [`Loader::start_navigation`].
    navigations: Pool,
    navigation_start: Once,
    /// The threads that prepare responses ([`Prepare`]).
    preparing: PreparePool,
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
    /// The requests of the loader's owner whose completion it has not read
    /// ([`Loader::unread_requests`]).
    unread: AtomicUsize,
    /// Incremented by every call of [`Loader::cancel`],
    /// [`Loader::cancel_client`] and [`Loader::cancel_all`]
    /// ([`Loader::cancellations`]).
    cancellations: AtomicU64,
    /// See [`Loader::set_cache_mode`].
    cache_mode: Mutex<CacheMode>,
}

impl Shared {
    fn open_socket(&self, request: SocketRequest, wake: &Arc<BodyWake>) -> Option<Socket> {
        if self.shutdown.load(Ordering::Relaxed) {
            return None;
        }
        self.sockets.open(&self.fetcher, request, wake)
    }

    fn states(&self) -> MutexGuard<'_, HashMap<RequestId, JobState>> {
        self.states.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn clients(&self) -> MutexGuard<'_, HashMap<RequestId, ClientId>> {
        self.clients.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn cache_mode(&self) -> CacheMode {
        *self
            .cache_mode
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn pool(&self, kind: PoolKind) -> &Pool {
        match kind {
            PoolKind::Page => &self.page,
            PoolKind::Api => &self.api,
            PoolKind::Navigation => &self.navigations,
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

    /// The thread for navigations, once one starts.
    fn navigation_pool(self: &Arc<Self>) -> &Pool {
        self.navigation_start.call_once(|| {
            self.navigations.spawn_worker(self, 0);
        });
        &self.navigations
    }

    /// Queues `request` of `owner` in `pool`, with a new id.
    fn enqueue(
        self: &Arc<Self>,
        pool: &Pool,
        client: ClientId,
        owner: Owner,
        request: Request,
    ) -> RequestId {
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
        self: &Arc<Self>,
        id: RequestId,
        pool: &Pool,
        client: ClientId,
        owner: Owner,
        request: Request,
    ) {
        let open = match &owner {
            Owner::Loader => &self.unread,
            Owner::Handle(handle) => &handle.unsent,
        };
        open.fetch_add(1, Ordering::Relaxed);
        self.states().insert(id, JobState::Queued);
        if client != NO_CLIENT {
            self.clients().insert(id, client);
        }
        let mut job = Job {
            id,
            client,
            owner,
            generation: self.generation.load(Ordering::Relaxed),
            request,
            claim: None,
            begun: Instant::now(),
        };
        if let Some(share) = job.request.share.clone() {
            if share.leads {
                share.download.begin(&job.request);
            }
            let joined = if share.leads {
                Joined::Over(Box::new(job))
            } else {
                share.download.join(job)
            };
            match joined {
                Joined::Waits => return,
                Joined::Ready(job, outcome) => {
                    self.answer(*job, *outcome);
                    return;
                }
                Joined::Over(over) => job = *over,
            }
        }
        // The slow replay rules count the request here, on the caller's
        // thread, so that `after` follows the order of the requests.
        job.claim = self
            .fetcher
            .slow_rules()
            .and_then(|rules| rules.claim(&job.request.url));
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
            self.abandon_followers(job.request.share.as_ref());
        }
    }

    /// Completes the request of `job`, which follows a [`SharedDownload`],
    /// with the response that the download gave. It takes no time worth a
    /// worker: the thread of the leading request, or the caller's, does it.
    fn answer(self: &Arc<Self>, job: Job, outcome: Outcome) {
        let Some((job, cancelled)) = self.still_wanted(job) else {
            return;
        };
        let Job {
            id,
            client,
            owner,
            generation,
            request,
            ..
        } = job;
        let _ = self.finish(id);
        let result = if cancelled {
            Err(NetError::Aborted)
        } else {
            outcome
                .result
                .and_then(|response| with_redirect_mode(&request, response, outcome.kind))
        };
        let result = result.and_then(|(response, kind)| {
            // Often a preload and its use want the same: one hash is enough.
            if let Some(integrity) = &request.integrity
                && (kind != outcome.kind || outcome.checked.as_ref() != Some(integrity))
            {
                integrity.check(&request.url, kind, &response.body)?;
            }
            Ok((filtered(&request, response, kind), kind))
        });
        let (response, kind) = match result {
            Ok(result) => result,
            Err(error) => {
                self.complete_request(&owner, Completion::failed(id, client, error));
                return;
            }
        };
        let reservation = request.reservation.clone();
        if let Some(reservation) = &reservation {
            reservation.release_request();
        }
        let mut completion = Completion {
            id,
            client,
            late: outcome.late,
            result: Err(NetError::Aborted),
            kind,
            reservation: None,
            timing: None,
            followed: true,
            prepared: None,
        };
        if let Some(incoming) = &request.incoming {
            completion.result = Ok(response);
            completion.reservation = reservation;
            self.complete_whole(&owner, completion, incoming);
            return;
        }
        completion.result = match &reservation {
            Some(held) if !held.set_response(response.body.len()) => Err(NetError::OverBudget {
                limit: held.limit(),
            }),
            _ => Ok(response),
        };
        if completion.result.is_ok() {
            completion.reservation = reservation;
        }
        self.prepare_and_complete(owner, completion, request.prepare, generation);
    }

    /// Completes a request whose body was to arrive in parts, `incoming`, but is
    /// here already.
    fn complete_whole(&self, owner: &Owner, mut completion: Completion, incoming: &Incoming) {
        // No thread reads the body, so nothing waits for the page and nothing is
        // to cancel.
        let reservation = completion.reservation.take();
        let Ok(response) = &mut completion.result else {
            self.complete_request(owner, completion);
            return;
        };
        let body = std::mem::take(&mut response.body);
        let reads = incoming.begin(reservation, Box::new(|| {}), Box::new(|| false));
        self.complete_request(owner, completion);
        if reads {
            incoming.push(body);
        }
        incoming.finish(BodyEnd::Complete);
        incoming.release_thread();
    }

    /// `job` if somebody waits for its completion, and whether it was
    /// cancelled. Else the job is over.
    fn still_wanted(&self, job: Job) -> Option<(Job, bool)> {
        if !self.is_wanted(&job.owner, job.generation) {
            let _ = self.finish(job.id);
            self.unread.fetch_sub(1, Ordering::Release);
            self.wake();
            return None;
        }
        let cancelled = self.states().get(&job.id) == Some(&JobState::Cancelled);
        Some((job, cancelled))
    }

    /// False if nobody waits for a request of `owner` from `generation`: the loader
    /// went, or it cancelled its requests.
    fn is_wanted(&self, owner: &Owner, generation: u64) -> bool {
        !matches!(owner, Owner::Loader)
            || !(self.shutdown.load(Ordering::Relaxed)
                || generation != self.generation.load(Ordering::Relaxed))
    }

    /// The request with `share` ended without a response: if others follow
    /// it, they fail.
    fn abandon_followers(&self, share: Option<&Share>) {
        let Some(share) = share.filter(|share| share.leads) else {
            return;
        };
        for job in share.download.abandon() {
            if let Some((job, _)) = self.still_wanted(job) {
                let _ = self.finish(job.id);
                let completion = Completion::failed(job.id, job.client, NetError::Aborted);
                self.complete_request(&job.owner, completion);
            }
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

    /// Gives the completion of a started request to its owner. A request of
    /// the loader's owner counts until the owner reads the completion
    /// ([`Loader::read`]); one of a handle until the sink has it.
    fn complete_request(&self, owner: &Owner, completion: Completion) {
        match owner {
            Owner::Loader => self.complete(completion),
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
            PoolKind::Navigation => format!("swb-net-nav-{index}"),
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
            sockets: SocketPool::new(),
            fetcher,
            page: Pool::new(PoolKind::Page),
            api: Pool::new(PoolKind::Api),
            navigations: Pool::new(PoolKind::Navigation),
            navigation_start: Once::new(),
            preparing: PreparePool::default(),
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
            unread: AtomicUsize::new(0),
            cancellations: AtomicU64::new(0),
            cache_mode: Mutex::new(CacheMode::Default),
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
    pub fn start_for(&self, client: ClientId, mut request: Request) -> RequestId {
        if request.cache == CacheMode::Default {
            request.cache = self.shared.cache_mode();
        }
        self.shared
            .enqueue(&self.shared.page, client, Owner::Loader, request)
    }

    /// Like [`Loader::start`], on the pool of the script's API calls
    /// ([`API_WORKERS`] threads, apart from the page's loads).
    pub fn start_api(&self, request: Request) -> RequestId {
        self.start_api_for(NO_CLIENT, request)
    }

    /// [`Loader::start_api`] for `client` (see [`Loader::start_for`]).
    pub fn start_api_for(&self, client: ClientId, mut request: Request) -> RequestId {
        if request.cache == CacheMode::Default && self.shared.cache_mode() == CacheMode::Reload {
            request.cache = CacheMode::Reload;
        }
        self.shared
            .enqueue(self.shared.api_pool(), client, Owner::Loader, request)
    }

    /// Like [`Loader::start`], for a navigation of a page whose document stays until
    /// the response arrives: neither its images nor its API calls, which may fill the
    /// other pools with servers that never answer, delay it. The pool has one thread:
    /// cancel the last navigation first ([`Loader::cancel`] frees the place).
    pub fn start_navigation(&self, request: Request) -> RequestId {
        self.shared.enqueue(
            self.shared.navigation_pool(),
            NO_CLIENT,
            Owner::Loader,
            request,
        )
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
        self.shared.preparing.cancel_client(client);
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

    /// The number of started requests whose completion the owner has not read
    /// (queued, being fetched, or in the completion channel). When it is 0,
    /// nothing arrives while the owner waits (M15 step 6b: the page jumps
    /// its virtual clock to the time of a late completion). When it is not
    /// 0, a wait ([`Loader::recv_timeout`]) ends: each of the requests
    /// queues a completion, and one that [`Loader::cancel_all`] dropped a
    /// wake-up.
    ///
    /// The owner's read ends the count, not the worker's send. A worker that
    /// counted after its send could lose the CPU between the two: the owner
    /// then read the last completion, still saw a request, and waited for a
    /// completion that never came.
    pub fn unread_requests(&self) -> usize {
        self.shared.unread.load(Ordering::Acquire)
    }

    /// Returns the next completion if one is ready. Does not block.
    pub fn try_recv(&self) -> Option<Completion> {
        self.read(self.completions.try_recv().ok())
    }

    /// Waits up to `timeout` for the next completion.
    pub fn recv_timeout(&self, timeout: Duration) -> Option<Completion> {
        self.read(self.completions.recv_timeout(timeout).ok())
    }

    /// Notes that the owner read a completion: its request no longer counts;
    /// after a wake-up the next one can queue.
    fn read(&self, completion: Option<Completion>) -> Option<Completion> {
        match &completion {
            Some(c) if c.client == WAKE_CLIENT => {
                // A swap, not a store: a worker that found the flag set and
                // sent nothing changed the count before, and this read of its
                // flag makes the change visible to the owner's next look.
                self.shared.wake_pending.swap(false, Ordering::AcqRel);
            }
            Some(_) => {
                self.shared.unread.fetch_sub(1, Ordering::Release);
            }
            None => {}
        }
        completion
    }

    /// How the page's loads ([`Loader::start_for`]) use the HTTP cache if they do
    /// not say it: a page that is loaded again around the cache, or from the
    /// session history, loads its subresources in the same way. The API calls
    /// follow only [`CacheMode::Reload`].
    pub fn set_cache_mode(&self, mode: CacheMode) {
        *self
            .shared
            .cache_mode
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = mode;
    }

    /// True if the fetcher has an HTTP cache.
    pub fn caches(&self) -> bool {
        self.shared.fetcher.http_cache().is_some()
    }

    /// The fetcher of the workers, for a thread that reads a body on its own
    /// (a download).
    pub fn fetcher(&self) -> &Arc<dyn Fetcher> {
        &self.shared.fetcher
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

    /// Opens a WebSocket connection for one of the loader's own runtimes (ADR
    /// 0072): its events signal [`Loader::body_wake`]. `None` if it fails at
    /// once: the fetcher has no network, the port is blocked, or the page has
    /// too many connections.
    pub fn open_socket(&self, request: SocketRequest) -> Option<Socket> {
        self.shared.open_socket(request, &self.body_wake)
    }

    /// True if the fetcher talks to servers: a connection can then stay open
    /// for ever. A replay has none.
    pub fn is_live(&self) -> bool {
        self.shared.fetcher.socket_dialer().is_some()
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
        self.shared.navigations.close();
        self.shared.preparing.close();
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

    /// [`Loader::open_socket`] for the thread of the handle: the events of the
    /// socket signal `wake`. The sockets of a page and of its workers share
    /// the limits.
    pub fn open_socket(&self, request: SocketRequest, wake: &Arc<BodyWake>) -> Option<Socket> {
        self.shared.open_socket(request, wake)
    }

    /// [`Loader::is_live`].
    pub fn is_live(&self) -> bool {
        self.shared.fetcher.socket_dialer().is_some()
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
    #[allow(clippy::too_many_arguments)] // One job's parts.
    fn stream(
        &self,
        id: RequestId,
        client: ClientId,
        owner: &Owner,
        request: Request,
        claim: Option<Claim>,
        incoming: &Arc<Incoming>,
        begun: Instant,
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
        let trace = fetched.trace;
        let completion = Completion {
            id,
            client,
            late: claim.and_then(|claim| claim.lateness(0)),
            result: Ok(fetched.response),
            kind: fetched.kind,
            reservation: None,
            timing: Some(Box::new(trace.timing(begun, None))),
            followed: false,
            prepared: None,
        };
        self.shared.complete_request(owner, completion);
        let allowed = trace.allowed;
        if !reads {
            incoming.finish(BodyEnd::Complete);
            return;
        }
        // As for a fetcher: a panic of the reader (the transport, a decoder)
        // must not end the worker with the job and the body left open.
        let read = panic::catch_unwind(AssertUnwindSafe(|| {
            let Some(decoded) = self.read_body(id, body, incoming) else {
                return;
            };
            // Before the end: who sees the end also sees the sizes.
            let sizes = allowed.then(|| (trace.coded_size(decoded), decoded));
            incoming.set_outcome(sizes, begun.elapsed());
            incoming.finish(BodyEnd::Complete);
        }));
        if read.is_err() {
            warn!("the reader of the body of request {id} panicked");
            incoming.finish(BodyEnd::Failed("the body reader panicked".to_string()));
        }
        incoming.release_thread();
    }

    /// Reads `body` into `incoming` in parts of up to 64 KiB. Returns the
    /// bytes of a body that arrived whole, else `None`; the caller ends the
    /// body in the first case.
    fn read_body(
        &self,
        id: RequestId,
        mut body: Box<dyn Read + Send>,
        incoming: &Incoming,
    ) -> Option<u64> {
        let mut buffer = vec![0; BODY_PART];
        let mut decoded = 0;
        loop {
            let part = match body.read(&mut buffer) {
                Ok(0) => return Some(decoded),
                Ok(n) => buffer.get(..n).unwrap_or_default().to_vec(),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    incoming.finish(BodyEnd::Failed(error.to_string()));
                    return None;
                }
            };
            decoded += part.len() as u64;
            match incoming.push(part) {
                Pushed::Go => {}
                Pushed::Stop => return None,
                Pushed::Full => {
                    // The stream hook made the job `Streaming` already (this
                    // call then only confirms it), or it runs right now.
                    if !self.shared.make_streaming(id) {
                        incoming.pin_collect();
                    } else if !incoming.wait_for_room() {
                        return None;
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
        begun: Instant,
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
                timing: Some(Box::new(
                    fetched
                        .trace
                        .timing(begun, Some(fetched.response.body.len() as u64)),
                )),
                followed: false,
                prepared: None,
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
                begun,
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
                self.shared.abandon_followers(request.share.as_ref());
                continue;
            }
            if matches!(owner, Owner::Loader)
                && generation != self.shared.generation.load(Ordering::Relaxed)
            {
                // Cancelled by `Loader::cancel_all` before it started. No
                // completion comes, so an owner that waits because of the
                // count needs a wake-up.
                let _ = self.shared.finish(id);
                self.shared.unread.fetch_sub(1, Ordering::Release);
                self.shared.wake();
                self.shared.abandon_followers(request.share.as_ref());
                continue;
            }
            let share = request.share.clone().filter(|share| share.leads);
            let started = self.begin(id);
            let integrity = request.integrity.clone();
            let url = integrity.is_some().then(|| request.url.clone());
            let incoming = request.incoming.clone();
            let prepare = request.prepare.clone();
            if started
                && integrity.is_none()
                && let Some(incoming) = &incoming
            {
                // The body arrives in parts: the head is the completion.
                self.stream(id, client, &owner, request, claim, incoming, begun);
                if self.end_job(id) {
                    return;
                }
                continue;
            }
            let completion = if started {
                self.fetch(id, client, request, claim, begun)
            } else {
                // Cancelled by `Loader::cancel` or `Loader::cancel_client`
                // before it started.
                Completion::failed(id, client, NetError::Aborted)
            };
            let refused = integrity.as_deref().zip(url).and_then(|(integrity, url)| {
                let response = completion.result.as_ref().ok()?;
                integrity.check(&url, completion.kind, &response.body).err()
            });
            // The others get the response, not the answer of this check: each has
            // its own.
            let checked = integrity.filter(|_| refused.is_none());
            let (mut completion, followers) = match &share {
                Some(share) => share.download.complete(completion, checked),
                None => (completion, Vec::new()),
            };
            if let Some(error) = refused {
                completion = Completion::failed(id, client, error);
            }
            let state = self.shared.finish(id);
            match &incoming {
                Some(incoming) => self.shared.complete_whole(&owner, completion, incoming),
                None => self
                    .shared
                    .prepare_and_complete(owner, completion, prepare, generation),
            }
            for (job, outcome) in followers {
                self.shared.answer(job, outcome);
            }
            if self.leaves(state) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests;
