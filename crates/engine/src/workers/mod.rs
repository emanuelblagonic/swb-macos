//! Dedicated workers in real time (ADR 0057 sections 4, 8 and 9): the threads of a page's
//! workers and their limits.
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
//! waits for a thread of a worker, so the page never does, also not when it is dropped.
//!
//! **Locks.** The pool has two: [`WorkerPool::threads`] and the places of the requests
//! (`script.rs`); each control has one, its inbox. No code holds one of them while it takes
//! another lock, starts a thread, drops a job (which closes a port) or calls into a runtime;
//! what is counted for the page is in atomic counters.
//!
//! **Virtual time.** A page with a virtual clock has no pool (until step 3.4 of M22), so its
//! workers are the stand-in of `swb_web`.

use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use swb_net::{Loader, Origin, Url};
use swb_web::{WorkerHandle, WorkerScript, WorkerStart};

mod control;
mod host;
mod script;
mod thread;

pub use host::WorkerHost;

use control::{Control, Ending};
use script::{Network, WorkerRequests};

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

/// The stack of a worker's thread: that of a page thread (ADR 0028 section 2).
const STACK_BYTES: usize = 16 << 20;

/// What the owner of a worker says about its requests.
#[derive(Clone, Debug)]
pub(crate) struct WorkerOrigin {
    /// The origin of the owner.
    pub(crate) origin: Origin,
    /// The site for cookies of the owner's requests.
    pub(crate) site_for_cookies: Option<Origin>,
}

/// A worker that waits for its thread. Its drop ends the worker, so a job that nobody runs
/// leaves nothing behind.
struct Job {
    ending: Ending,
    start: WorkerStart,
    url: Url,
    origin: WorkerOrigin,
    /// The way to the network, for a script that comes from there.
    network: Option<Network>,
}

/// The threads of a page's workers.
struct Threads {
    limits: WorkerLimits,
    /// The threads that run or have not ended yet.
    count: usize,
    queue: VecDeque<Job>,
    /// True after the end of the page: no thread starts any more.
    page_ended: bool,
    /// The number of the next worker.
    next: u64,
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
    requests: Arc<WorkerRequests>,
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
                next: 1,
                warned_waits: false,
                warned_full: false,
            }),
            busy: AtomicUsize::new(0),
            timers: AtomicUsize::new(0),
            watched: AtomicBool::new(false),
            wake,
            heap: HeapShare::new(limits.heap),
            requests: WorkerRequests::new(),
        }
    }

    fn threads(&self) -> MutexGuard<'_, Threads> {
        self.threads.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts the worker `start` of a document of `origin`, and returns at once. A worker
    /// that cannot run gets its `error` event.
    pub(crate) fn start(
        self: &Arc<Self>,
        start: WorkerStart,
        origin: WorkerOrigin,
        loader: &Loader,
    ) -> Arc<dyn WorkerHandle> {
        let control = Control::new(self);
        let handle: Arc<dyn WorkerHandle> = Arc::clone(&control) as Arc<dyn WorkerHandle>;
        let ending = Ending(control);
        if start.module {
            log::warn!(
                "new Worker({}): module workers are not supported yet; the script does not run",
                thread::short(&start.url)
            );
            start.port.fail();
            return handle;
        }
        let Ok(url) = Url::parse(&start.url) else {
            start.port.fail();
            return handle;
        };
        if matches!(start.script, WorkerScript::Blob(None)) {
            log::warn!("new Worker({url}): the Blob URL is not there; the script does not run");
            start.port.fail();
            return handle;
        }
        let network = (matches!(start.script, WorkerScript::Url) && url.scheme() != "data")
            .then(|| Network::new(&self.requests, &ending.0, loader));
        let job = Job {
            ending,
            start,
            url,
            origin,
            network,
        };
        match self.place(job) {
            Place::Start(job) => self.spawn(*job),
            Place::Queued => {}
            Place::Refused(job) => job.start.port.fail(),
        }
        handle
    }

    /// Counts a thread for `job`, or puts it into the queue.
    fn place(&self, job: Job) -> Place {
        let mut threads = self.threads();
        job.ending.0.set_number(threads.next);
        threads.next += 1;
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
        let counted = Counted(Arc::clone(self));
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
                job.start.port.fail();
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
    }
}

/// The place of a thread in [`Threads::count`].
struct Counted(Arc<WorkerPool>);

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.thread_ended();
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

/// The heap of one worker in the sum. Its drop takes it out.
struct HeapUse {
    pool: Arc<WorkerPool>,
    mine: usize,
    /// What the worker holds besides its heap ([`HeapUse::hold`]).
    held: usize,
}

impl HeapUse {
    fn new(pool: &Arc<WorkerPool>) -> HeapUse {
        pool.heap.workers.fetch_add(1, Ordering::Relaxed);
        HeapUse {
            pool: Arc::clone(pool),
            mine: 0,
            held: 0,
        }
    }

    /// The worker holds `bytes` besides its heap from now on: its script, while it loads
    /// and runs for the first time. False if the workers of the page hold too much: then
    /// nothing changes.
    fn hold(&mut self, bytes: usize) -> bool {
        let share = &self.pool.heap;
        if let Some(less) = self.held.checked_sub(bytes) {
            share.used.fetch_sub(less, Ordering::Relaxed);
        } else {
            let more = bytes - self.held;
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
        self.held = bytes;
        true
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
        self.hold(0);
        self.publish(0);
        self.pool.heap.workers.fetch_sub(1, Ordering::Relaxed);
    }
}

// ----- The page's end -----

/// The page's hold on its workers. Its drop is the end of the page: no worker starts any
/// more, and nothing waits for those that still end.
#[derive(Debug)]
pub(crate) struct PageWorkers(Arc<WorkerPool>);

impl PageWorkers {
    /// No workers yet; `wake` wakes the page's loop, from any thread.
    pub(crate) fn new(wake: Arc<dyn Fn() + Send + Sync>) -> PageWorkers {
        PageWorkers(Arc::new(WorkerPool::new(wake)))
    }

    /// The pool, for the documents.
    pub(crate) fn pool(&self) -> &Arc<WorkerPool> {
        &self.0
    }

    /// Sets the limits (tests).
    pub(crate) fn set_limits(&self, limits: WorkerLimits) {
        self.0.threads().limits = limits;
        self.0.heap.limit.store(limits.heap, Ordering::Relaxed);
    }

    /// True if a worker has a due task, mail or a request, or starts.
    pub(crate) fn are_busy(&self) -> bool {
        self.0.busy.load(Ordering::Acquire) > 0
    }

    /// True if a worker can still do something without the page: it is busy or waits for a
    /// timer.
    pub(crate) fn can_act(&self) -> bool {
        self.are_busy() || self.0.timers.load(Ordering::Acquire) > 0
    }

    /// A loop of the page waits (`true`) for what the workers do: the last worker that has
    /// nothing more to do wakes it.
    pub(crate) fn watch(&self, watched: bool) {
        self.0.watched.store(watched, Ordering::Release);
    }

    /// The threads, for tests that outlive the page.
    pub(crate) fn counter(&self) -> WorkerThreads {
        WorkerThreads(Arc::clone(&self.0))
    }
}

impl Drop for PageWorkers {
    fn drop(&mut self) {
        self.0.end();
    }
}

/// The number of threads of a page's workers, also after the end of the page (tests and
/// measurements).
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
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What workers hold besides their heaps takes from the share, never passes it, and goes
    /// back with the worker, also when its thread panics.
    #[test]
    fn what_a_worker_holds_counts_in_the_share() {
        let pool = Arc::new(WorkerPool::new(Arc::new(|| {})));
        pool.heap.limit.store(100, Ordering::Relaxed);
        let used = || pool.heap.used.load(Ordering::Relaxed);
        let mut a = HeapUse::new(&pool);
        let mut b = HeapUse::new(&pool);
        a.publish(10);
        assert!(a.hold(60));
        assert!(!b.hold(31) && b.hold(30));
        assert_eq!((used(), b.limit()), (100, 0));
        // Less is always possible, and a size that does not fit changes nothing.
        assert!(a.hold(20) && !a.hold(61) && a.hold(60));
        assert!(!b.hold(usize::MAX));
        assert_eq!(used(), 100);
        assert!(a.hold(0));
        assert_eq!((used(), a.limit(), b.limit()), (40, 40, 30));
        let thread = std::thread::spawn(move || {
            let _b = b;
            panic!("test panic");
        });
        assert!(thread.join().is_err());
        assert_eq!(used(), 10);
        drop(a);
        assert_eq!(used(), 0);
        assert_eq!(pool.heap.workers.load(Ordering::Relaxed), 0);
    }
}
