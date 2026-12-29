//! Dedicated workers (ADR 0057 sections 4 and 8 to 10): the threads of a page's workers and
//! their limits.
//!
//! `new Worker` on a page gives the engine a [`WorkerStart`]. The [`WorkerPool`] of the page
//! starts a thread for it, or queues it. The states of a worker:
//!
//! - *queued*: its [`Job`] waits in [`Threads::queue`] for a place;
//! - *starting*: its thread makes the runtime and loads the script (`script.rs`);
//! - *running*: the script ran, and the loop takes its mail, its tasks and its timers
//!   (`thread.rs`);
//! - *closing*: a script called `close()`; the running task goes to its end;
//! - *ended*: [`Control`] says so; the runtime and the thread go.
//!
//! The `Worker` object of the page has the [`Control`] of its worker: the stop flag, the
//! mailbox and what the collector says (`control.rs`). No method of the pool or of a control
//! waits for a thread of a worker, so in real time the page never does, also not when it is
//! dropped.
//!
//! **Locks.** The pool has three: [`WorkerPool::threads`], the queue of the requests
//! (`network.rs`) and the table of the turns; each control has one, its inbox. No code holds
//! one of them while it takes another lock, starts a thread, drops a job (which closes a
//! port) or calls into a runtime; what is counted for the page is in atomic counters.
//!
//! **Virtual time.** The workers of a page with a virtual clock take turns with the page
//! (`turns.rs`): the page's loop waits for them, in the order of the page time, and only
//! there ([`PageWorkers::catch_up`], [`PageWorkers::pass`]).

use std::cell::Cell;
use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use swb_net::{Origin, Request, Url};
use swb_web::{WorkerHandle, WorkerScript, WorkerStart};

mod control;
mod host;
mod network;
mod script;
mod thread;
mod turns;

pub use host::WorkerHost;

use control::{Control, Ending};
pub(crate) use network::Source;
use network::{Network, WorkerRequests};
use turns::{Advance, Turns};

/// The limits of the workers of a page (ADR 0057 section 9). Tests use smaller ones
/// ([`crate::Page::set_worker_limits`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkerLimits {
    /// The threads, all frames together. A thread counts until it has ended.
    pub threads: usize,
    /// The workers that wait for a thread; a further one gets an `error` event.
    pub queued: usize,
    /// The bytes of the script heaps of all workers together.
    pub heap: usize,
}

impl Default for WorkerLimits {
    fn default() -> WorkerLimits {
        WorkerLimits {
            threads: 128,
            queued: 1024,
            heap: 512 << 20,
        }
    }
}

/// The depth of nested workers (ADR 0057 section 9): a worker of a document has 1.
const MAX_DEPTH: u32 = 16;

/// The stack of a worker's thread: that of a page thread (ADR 0028 section 2).
const STACK_BYTES: usize = 16 << 20;

/// Who makes the requests of a worker: its owner, for its script, or the worker.
#[derive(Clone, Debug)]
pub(crate) struct WorkerOrigin {
    /// The document or the worker, with its URL.
    pub(crate) source: crate::referrer::Initiator,
    /// The site for cookies of the requests (`swb_net::Request::site_for_cookies`).
    pub(crate) site_for_cookies: Option<Origin>,
    /// What gives the owner its storage key.
    pub(crate) storage: StorageOwner,
}

/// What gives a document or a worker its storage key
/// (<https://storage.spec.whatwg.org/#obtain-a-storage-key>): a worker has that of its owner,
/// so a frame reaches nothing through a worker that it does not reach itself.
#[derive(Clone, Debug)]
pub(crate) struct StorageOwner {
    /// The URL whose origin the storage has (`EngineHost::storage_url`).
    pub(crate) url: String,
    /// The partition (`EngineHost::storage_partition`).
    pub(crate) partition: swb_web::StoragePartition,
    /// Whether a sandbox takes the origin away (`EngineHost::sandboxed_origin`).
    pub(crate) sandboxed: bool,
}

impl StorageOwner {
    /// That of a top-level document or worker at `url`.
    fn first_party(url: &Url) -> StorageOwner {
        StorageOwner {
            url: url.to_string(),
            partition: swb_web::StoragePartition::FirstParty,
            sandboxed: false,
        }
    }
}

impl WorkerOrigin {
    /// The origin of the worker whose script is at `url`, of this owner. The one of a `data:`
    /// URL is opaque, so its requests are cross-site for cookies, and it has no storage.
    fn of_worker(&self, url: &Url) -> WorkerOrigin {
        if url.scheme() == "data" {
            return WorkerOrigin {
                source: crate::referrer::Initiator {
                    origin: Origin::new_opaque(),
                    partition: None,
                    ..self.source.clone()
                },
                site_for_cookies: None,
                storage: StorageOwner {
                    url: url.to_string(),
                    ..self.storage.clone()
                },
            };
        }
        let mut own = self.clone();
        own.source.url = url.clone();
        own.source.policy = swb_net::ReferrerPolicy::default();
        own
    }

    /// Makes `request` one of this origin.
    fn sign(&self, request: &mut Request) {
        self.source.sign(request);
        request.site_for_cookies.clone_from(&self.site_for_cookies);
    }
}

/// A worker that waits for its thread. Its drop ends the worker, so a job that nobody runs
/// leaves nothing behind.
struct Job {
    ending: Ending,
    start: WorkerStart,
    url: Url,
    origin: WorkerOrigin,
    network: Network,
    /// 1 for a worker of a document, one more than its owner's for a nested one.
    depth: u32,
}

/// The threads of a page's workers.
struct Threads {
    limits: WorkerLimits,
    /// The threads that run or have not ended yet.
    count: usize,
    queue: VecDeque<Job>,
    /// True after the end of the page: no thread starts any more.
    page_ended: bool,
    /// True after the warning about a worker that waits, and about a full queue.
    warned_waits: bool,
    warned_full: bool,
}

/// What the pool does with a new job.
enum Place {
    Start(Box<Job>),
    Queued,
    Refused(Box<Job>),
}

/// The workers of a page: their threads, and what they count together. The page has it
/// through [`PageWorkers`]; its documents start workers with it, and the threads hold it
/// until they have ended, which can be after the end of the page.
pub(crate) struct WorkerPool {
    threads: Mutex<Threads>,
    /// The workers that were made.
    made: AtomicU64,
    /// The workers in virtual time.
    turns: Turns,
    /// The workers that have something to do: they start, run a task, have mail or wait for
    /// a response.
    busy: AtomicUsize,
    /// The workers that wait for a timer.
    timers: AtomicUsize,
    /// True while a loop of the page waits for the end of all activity.
    watched: AtomicBool,
    /// Wakes the page's loop.
    wake: Arc<dyn Fn() + Send + Sync>,
    heap: HeapShare,
    /// The canvas memory of all workers of the page together: one document's budget
    /// (ADR 0071 section 8).
    canvas_bytes: swb_canvas::SharedCanvasBytes,
    requests: Arc<WorkerRequests>,
    /// The WebGL of the workers that start from now on (ADR 0183 section 3).
    #[cfg(feature = "webgl")]
    webgl: Mutex<Option<crate::webgl::WorkerWebGl>>,
}

impl fmt::Debug for WorkerPool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkerPool")
            .field("busy", &self.busy)
            .field("timers", &self.timers)
            .finish_non_exhaustive()
    }
}

impl WorkerPool {
    fn new(wake: Arc<dyn Fn() + Send + Sync>) -> WorkerPool {
        let limits = WorkerLimits::default();
        WorkerPool {
            threads: Mutex::new(Threads {
                limits,
                count: 0,
                queue: VecDeque::new(),
                page_ended: false,
                warned_waits: false,
                warned_full: false,
            }),
            made: AtomicU64::new(0),
            turns: Turns::default(),
            busy: AtomicUsize::new(0),
            timers: AtomicUsize::new(0),
            watched: AtomicBool::new(false),
            wake,
            heap: HeapShare::new(limits.heap),
            canvas_bytes: swb_canvas::SharedCanvasBytes::new(swb_canvas::DOCUMENT_BYTES),
            requests: WorkerRequests::new(),
            #[cfg(feature = "webgl")]
            webgl: Mutex::new(None),
        }
    }

    fn threads(&self) -> MutexGuard<'_, Threads> {
        self.threads.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The WebGL of a worker that starts now.
    #[cfg(feature = "webgl")]
    fn webgl(&self) -> Option<crate::webgl::WorkerWebGl> {
        let webgl = self.webgl.lock().unwrap_or_else(PoisonError::into_inner);
        webgl.clone()
    }

    /// What another thread calls when it made work for the page (a mail, a
    /// frame of a placeholder canvas): it wakes the page's loop. In virtual
    /// time it also ends the turn of the worker that made the work.
    pub(crate) fn page_waker(self: &Arc<Self>) -> Arc<dyn Fn() + Send + Sync> {
        let pool = Arc::clone(self);
        Arc::new(move || {
            pool.turns.page_has_work();
            (pool.wake)();
        })
    }

    /// Starts the worker `start` of a document of `origin`, and returns at once. A worker
    /// that cannot run gets its `error` event.
    pub(crate) fn start(
        self: &Arc<Self>,
        start: WorkerStart,
        origin: WorkerOrigin,
        from: Source<'_>,
        depth: u32,
    ) -> Arc<dyn WorkerHandle> {
        let control = Control::new(self, &start.clock);
        let now = start.clock.page_time();
        let handle: Arc<dyn WorkerHandle> = Arc::clone(&control) as Arc<dyn WorkerHandle>;
        let ending = Ending(control);
        if depth > MAX_DEPTH {
            log::warn!(
                "new Worker({}): workers in workers go {MAX_DEPTH} levels deep, the limit; it does not run",
                log_url(&start.url)
            );
            start.port.fail(now);
            return handle;
        }
        let Ok(url) = Url::parse(&start.url) else {
            start.port.fail(now);
            return handle;
        };
        if matches!(start.script, WorkerScript::Blob(None)) {
            log::warn!("new Worker({url}): the Blob URL is not there; the script does not run");
            start.port.fail(now);
            return handle;
        }
        let network = Network::new(&self.requests, &ending.0, from);
        let job = Job {
            ending,
            start,
            url,
            origin,
            network,
            depth,
        };
        match self.place(job) {
            Place::Start(job) => {
                self.turns.place(job.ending.0.number(), false);
                self.spawn(*job);
            }
            Place::Queued => {}
            Place::Refused(job) => job.start.port.fail(now),
        }
        handle
    }

    /// Counts a thread for `job`, or puts it into the queue.
    fn place(&self, job: Job) -> Place {
        let mut threads = self.threads();
        if threads.page_ended {
            return Place::Refused(Box::new(job));
        }
        if threads.count < threads.limits.threads {
            threads.count += 1;
            return Place::Start(Box::new(job));
        }
        if threads.queue.len() >= threads.limits.queued {
            if !std::mem::replace(&mut threads.warned_full, true) {
                log::warn!(
                    "{} workers of the page wait for a thread, the limit; further ones do not run",
                    threads.queue.len()
                );
            }
            return Place::Refused(Box::new(job));
        }
        if !std::mem::replace(&mut threads.warned_waits, true) {
            log::warn!(
                "the page has {} workers, the limit; further ones start when one ends",
                threads.count
            );
        }
        threads.queue.push_back(job);
        Place::Queued
    }

    /// Starts the thread of `job`, which is counted.
    fn spawn(self: &Arc<Self>, job: Job) {
        let number = job.ending.0.number();
        let counted = Counted(Arc::clone(self), number);
        // The job comes back if there is no thread for it.
        let job = Arc::new(Mutex::new(Some(job)));
        let take =
            |job: &Mutex<Option<Job>>| job.lock().unwrap_or_else(PoisonError::into_inner).take();
        let for_thread = Arc::clone(&job);
        let spawned = std::thread::Builder::new()
            .name(format!("swb-worker-{number}"))
            .stack_size(STACK_BYTES)
            .spawn(move || {
                // The last thing that goes: the worker's runtime is gone then.
                let _counted = counted;
                if let Some(job) = take(&for_thread) {
                    thread::run(job);
                }
            });
        if let Err(error) = spawned {
            log::warn!("cannot start the thread of a worker: {error}");
            if let Some(job) = take(&job) {
                let now = job.start.clock.page_time();
                job.start.port.fail(now);
            }
        }
    }

    /// A thread has ended: the first worker of the queue gets its place.
    fn thread_ended(self: &Arc<Self>) {
        let next = {
            let mut threads = self.threads();
            let next = if threads.page_ended {
                None
            } else {
                threads.queue.pop_front()
            };
            if next.is_none() {
                threads.count -= 1;
            }
            next
        };
        if let Some(job) = next {
            self.turns.place(job.ending.0.number(), true);
            self.spawn(job);
        }
    }

    /// The worker `number` was terminated: it leaves the queue if it is there.
    fn forget(&self, number: u64) {
        let job = {
            let mut threads = self.threads();
            let at = threads
                .queue
                .iter()
                .position(|job| job.ending.0.number() == number);
            at.and_then(|at| threads.queue.remove(at))
        };
        // The drop of the job closes its port: without the lock.
        drop(job);
    }

    /// The page ended. Its documents ended the workers that run; those in the queue never
    /// start.
    fn end(&self) {
        let queue = {
            let mut threads = self.threads();
            threads.page_ended = true;
            std::mem::take(&mut threads.queue)
        };
        drop(queue);
        self.turns.end_page();
    }
}

/// The place of a thread in [`Threads::count`], and the number of its worker.
struct Counted(Arc<WorkerPool>, u64);

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.thread_ended();
        // After the next worker of the queue has its place.
        self.0.turns.leave(self.1);
    }
}

// ----- The heaps -----

/// What the script heaps of all workers hold together (ADR 0057 section 9, "The heap
/// share").
struct HeapShare {
    limit: AtomicUsize,
    /// The sum of the sizes that the workers published after their last tasks, and of what
    /// they hold besides their heaps.
    used: AtomicUsize,
    /// The workers that have a heap.
    workers: AtomicUsize,
}

impl HeapShare {
    fn new(limit: usize) -> HeapShare {
        HeapShare {
            limit: AtomicUsize::new(limit),
            used: AtomicUsize::new(0),
            workers: AtomicUsize::new(0),
        }
    }
}

/// What a worker holds besides its heap: a script, while it loads and until it is in the heap.
/// Its drop gives it back.
struct Held {
    pool: Arc<WorkerPool>,
    bytes: usize,
}

impl Held {
    fn new(pool: &Arc<WorkerPool>) -> Held {
        Held {
            pool: Arc::clone(pool),
            bytes: 0,
        }
    }

    /// The worker holds `bytes` from now on. False if the workers of the page hold too much:
    /// then nothing changes.
    fn set(&mut self, bytes: usize) -> bool {
        let share = &self.pool.heap;
        if let Some(less) = self.bytes.checked_sub(bytes) {
            share.used.fetch_sub(less, Ordering::Relaxed);
        } else {
            let more = bytes - self.bytes;
            let limit = share.limit.load(Ordering::Relaxed);
            let add = |used: usize| used.checked_add(more).filter(|&sum| sum <= limit);
            if share
                .used
                .try_update(Ordering::Relaxed, Ordering::Relaxed, add)
                .is_err()
            {
                return false;
            }
        }
        self.bytes = bytes;
        true
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.set(0);
    }
}

/// The heap of one worker in the sum. Its drop takes it out.
struct HeapUse {
    pool: Arc<WorkerPool>,
    mine: usize,
}

impl HeapUse {
    fn new(pool: &Arc<WorkerPool>) -> HeapUse {
        pool.heap.workers.fetch_add(1, Ordering::Relaxed);
        HeapUse {
            pool: Arc::clone(pool),
            mine: 0,
        }
    }

    /// The heap has `size` bytes now.
    fn publish(&mut self, size: usize) {
        // The sum wraps as its parts do.
        let change = size.wrapping_sub(self.mine);
        self.pool.heap.used.fetch_add(change, Ordering::Relaxed);
        self.mine = size;
    }

    /// The limit of the heap for the next task: its size and an equal part of what is free.
    fn limit(&self) -> usize {
        let share = &self.pool.heap;
        let free = share
            .limit
            .load(Ordering::Relaxed)
            .saturating_sub(share.used.load(Ordering::Relaxed));
        let workers = share.workers.load(Ordering::Relaxed).max(1);
        self.mine.saturating_add(free / workers)
    }
}

impl Drop for HeapUse {
    fn drop(&mut self) {
        self.publish(0);
        self.pool.heap.workers.fetch_sub(1, Ordering::Relaxed);
    }
}

// ----- The page's end -----

/// The most real time that the page waits for its workers outside a loop of its own, in
/// virtual time: an event of the user, an evaluation. (The time limit of a task.)
const CATCH_UP: Duration = Duration::from_secs(5);

/// How far the page follows its workers at a time when it has nothing to do itself, in
/// milliseconds of page time.
const FOLLOW_MS: f64 = 10.0;

/// Until when the page waits for its workers in virtual time.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Patience {
    /// No loop of the page runs: at most [`CATCH_UP`].
    Task,
    /// A loop of the page runs until this time.
    Loop(Option<Instant>),
    /// The time of the last loop was over while a worker ran: no wait until the next loop.
    Over,
}

/// The page's hold on its workers. Its drop is the end of the page: no worker starts any
/// more, and nothing waits for those that still end.
#[derive(Debug)]
pub(crate) struct PageWorkers {
    pool: Arc<WorkerPool>,
    patience: Cell<Patience>,
    /// True after the warning about a wait that was too long.
    warned: Cell<bool>,
}

impl PageWorkers {
    /// No workers yet; `wake` wakes the page's loop, from any thread.
    pub(crate) fn new(wake: Arc<dyn Fn() + Send + Sync>) -> PageWorkers {
        PageWorkers {
            pool: Arc::new(WorkerPool::new(wake)),
            patience: Cell::new(Patience::Task),
            warned: Cell::new(false),
        }
    }

    /// What a mail of another thread for the page calls: it wakes the page's loop. In virtual
    /// time it also ends the turn of the worker that posted.
    pub(crate) fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        self.pool.page_waker()
    }

    /// The pool, for the documents.
    pub(crate) fn pool(&self) -> &Arc<WorkerPool> {
        &self.pool
    }

    /// Sets the WebGL of the workers that start from now on: that of the
    /// page's new top-level document.
    #[cfg(feature = "webgl")]
    pub(crate) fn set_webgl(&self, webgl: Option<crate::webgl::WorkerWebGl>) {
        *self
            .pool
            .webgl
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = webgl;
    }

    /// Sets the limits (tests).
    pub(crate) fn set_limits(&self, limits: WorkerLimits) {
        self.pool.threads().limits = limits;
        self.pool.heap.limit.store(limits.heap, Ordering::Relaxed);
    }

    /// True if a worker has a due task at the page time `now`, mail or a request, or starts.
    pub(crate) fn are_busy(&self, now: f64) -> bool {
        self.any_busy() || (self.take_turns() && self.pool.turns.are_busy(now))
    }

    fn any_busy(&self) -> bool {
        self.pool.busy.load(Ordering::Acquire) > 0
    }

    /// True if a worker in real time can still do something without the page: it is busy or
    /// waits for a timer.
    pub(crate) fn can_act(&self) -> bool {
        self.any_busy() || self.pool.timers.load(Ordering::Acquire) > 0
    }

    /// A loop of the page waits (`true`) for what the workers do: the last worker that has
    /// nothing more to do wakes it.
    pub(crate) fn watch(&self, watched: bool) {
        self.pool.watched.store(watched, Ordering::Release);
    }

    // ----- Virtual time: each worker of the page has its turns (`turns.rs`) -----

    /// True if a worker of the page is in virtual time. All that other pages pay.
    #[inline]
    pub(crate) fn take_turns(&self) -> bool {
        self.pool.turns.any()
    }

    /// A loop of the page starts and waits for its workers until `deadline`. Returns what
    /// [`PageWorkers::leave_loop`] needs.
    pub(crate) fn enter_loop(&self, deadline: Option<Instant>) -> Patience {
        self.patience.replace(Patience::Loop(deadline))
    }

    /// The loop ended.
    pub(crate) fn leave_loop(&self, before: Patience) {
        let after = match (before, self.patience.get()) {
            (Patience::Loop(_), _) => before,
            (_, Patience::Over) => Patience::Over,
            _ => Patience::Task,
        };
        self.patience.set(after);
    }

    /// Gives turns to the workers that have work before the page time `until`.
    fn advance(&self, until: f64, stop_for_page: bool) -> Advance {
        let deadline = match self.patience.get() {
            Patience::Over => return Advance::Late,
            Patience::Loop(deadline) => deadline,
            Patience::Task => Instant::now().checked_add(CATCH_UP),
        };
        let advance = self.pool.turns.advance(until, stop_for_page, deadline);
        if advance == Advance::Late {
            if !self.warned.replace(true) {
                log::warn!(
                    "the time of the run is over before the workers of the page reached {until:.1} ms; the result depends on the machine"
                );
            }
            self.patience.set(Patience::Over);
        }
        advance
    }

    /// The page runs a task at its time `now`: the workers do what they have before.
    pub(crate) fn catch_up(&self, now: f64) {
        self.pool.turns.release_old_answers(now);
        self.advance(now, false);
    }

    /// The page wants to jump to the time `target`: the workers do what they have before.
    /// False if it may not jump yet: a worker made work for the page, the time is over, or a
    /// worker waits for the network now, unless the page jumps in spite of requests
    /// (`with_requests`).
    pub(crate) fn pass(&self, target: f64, with_requests: bool) -> bool {
        if !self.take_turns() {
            return true;
        }
        matches!(self.advance(target, true), Advance::Clear(_))
            && (with_requests || !self.wait_for_network())
    }

    /// The page has nothing to do at its time `now` but to wait for the network: the workers
    /// do what they have now and go on with their tasks, then they get their answers. `jump`
    /// sets the clock of the page, at most to `next`, where the page has something to do.
    /// Returns true if a worker did something.
    pub(crate) fn settle(&self, now: f64, next: Option<f64>, jump: impl FnOnce(f64)) -> bool {
        let turns = &self.pool.turns;
        match self.advance(now.next_up(), true) {
            Advance::Late => return false,
            Advance::Clear(false) => {}
            Advance::Clear(true) | Advance::PageHasWork => return true,
        }
        if let Some(reached) = turns.reached(now) {
            let next = next.filter(|&next| next > now).unwrap_or(reached);
            jump(reached.min(next));
            return true;
        }
        turns.release_answers(now)
    }

    /// The page has nothing to do at all, and goes on with its workers: to the time of their
    /// next work, which `jump` sets. False if they have none.
    pub(crate) fn follow(&self, jump: impl FnOnce(f64)) -> bool {
        let Some(next) = self.pool.turns.next_time() else {
            return false;
        };
        jump(next);
        self.advance(next + FOLLOW_MS, true);
        true
    }

    /// True if a worker in virtual time waits for the network: the clock does not jump.
    pub(crate) fn wait_for_network(&self) -> bool {
        self.take_turns() && self.pool.turns.network_pending()
    }

    /// The threads, for tests that outlive the page.
    pub(crate) fn counter(&self) -> WorkerThreads {
        WorkerThreads(Arc::clone(&self.pool))
    }
}

impl Drop for PageWorkers {
    fn drop(&mut self) {
        self.pool.end();
    }
}

/// The number of threads and requests of a page's workers, also after the end of the page
/// (tests and measurements).
#[derive(Clone, Debug)]
pub struct WorkerThreads(Arc<WorkerPool>);

impl WorkerThreads {
    /// The threads that have not ended.
    pub fn count(&self) -> usize {
        self.0.threads().count
    }

    /// The workers that wait for a thread.
    pub fn queued(&self) -> usize {
        self.0.threads().queue.len()
    }

    /// The requests of all workers: how many run, how many wait, and the bytes that they and
    /// their answers hold.
    pub fn requests(&self) -> (usize, usize, usize) {
        self.0.requests.counts()
    }
}

/// The start of a URL, for the log: a `data:` URL holds the whole script. It ends at the last
/// character boundary at or before byte 120.
fn log_url(url: &str) -> &str {
    let mut end = url.len().min(120);
    while !url.is_char_boundary(end) {
        end -= 1;
    }
    url.get(..end).unwrap_or(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A URL is cut at 120 bytes, or before the character that crosses byte 120.
    #[test]
    fn a_logged_url_is_cut_at_a_character_boundary() {
        assert_eq!(log_url("http://a.test/"), "http://a.test/");
        let ascii = "a".repeat(200);
        assert_eq!(log_url(&ascii).len(), 120);
        // A 2-byte character at bytes 119 and 120.
        let text = format!("{}é{}", "a".repeat(119), "b".repeat(50));
        assert_eq!(log_url(&text), "a".repeat(119));
        // A character that ends at byte 120 stays.
        let text = format!("{}é{}", "a".repeat(118), "b".repeat(50));
        assert_eq!(log_url(&text).len(), 120);
    }

    /// A loop that is over leaves no wait for the tasks after it, until a loop ends in time;
    /// a loop around it goes on.
    #[test]
    fn the_patience_of_the_page_follows_its_loops() {
        let workers = PageWorkers::new(Arc::new(|| {}));
        workers
            .pool
            .turns
            .add(1, 0.0, swb_web::TerminationHandle::default());
        workers.pool.turns.place(1, false);
        let is_over = || matches!(workers.patience.get(), Patience::Over);
        let outer = workers.enter_loop(None);
        // No thread takes the turn, so the wait ends with the time of the loop.
        let soon = Instant::now() + Duration::from_millis(1);
        let inner = workers.enter_loop(Some(soon));
        assert!(!workers.pass(1.0, false));
        assert!(is_over() && !workers.pass(1.0, false));
        workers.leave_loop(inner);
        assert!(matches!(workers.patience.get(), Patience::Loop(None)));
        workers.enter_loop(Some(soon));
        workers.catch_up(1.0);
        workers.leave_loop(outer);
        assert!(is_over());
        let before = workers.enter_loop(None);
        workers.leave_loop(before);
        assert!(matches!(workers.patience.get(), Patience::Task));
    }

    /// What workers hold besides their heaps takes from the share, never passes it, and goes
    /// back with the worker, also when its thread panics.
    #[test]
    fn what_a_worker_holds_counts_in_the_share() {
        let pool = Arc::new(WorkerPool::new(Arc::new(|| {})));
        pool.heap.limit.store(100, Ordering::Relaxed);
        let used = || pool.heap.used.load(Ordering::Relaxed);
        let (mut a, b) = (HeapUse::new(&pool), HeapUse::new(&pool));
        let (mut held_a, mut held_b) = (Held::new(&pool), Held::new(&pool));
        a.publish(10);
        assert!(held_a.set(60));
        assert!(!held_b.set(31) && held_b.set(30));
        assert_eq!((used(), b.limit()), (100, 0));
        // Less is always possible, and a size that does not fit changes nothing.
        assert!(held_a.set(20) && !held_a.set(61) && held_a.set(60));
        assert!(!held_b.set(usize::MAX));
        assert_eq!(used(), 100);
        drop(held_a);
        assert_eq!((used(), a.limit(), b.limit()), (40, 40, 30));
        let thread = std::thread::spawn(move || {
            let _b = (b, held_b);
            panic!("test panic");
        });
        assert!(thread.join().is_err());
        assert_eq!(used(), 10);
        drop(a);
        assert_eq!(used(), 0);
        assert_eq!(pool.heap.workers.load(Ordering::Relaxed), 0);
    }
}
