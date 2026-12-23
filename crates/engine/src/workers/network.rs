//! The requests of a page's workers: their scripts, `importScripts()`, `fetch()` and
//! `XMLHttpRequest` (ADR 0057 section 5).
//!
//! They do not go through the page's thread. Each worker has a [`Network`] on its thread, with
//! a handle of the page's loader; all workers of a page share one [`WorkerRequests`]: a
//! [`RequestQueue`] with the limits [`WORKER_LIMITS`], so that workers that wait for a silent
//! server do not stop the `fetch()` calls of the page, and one busy worker does not stop the
//! others.
//!
//! **The life of a request.** [`Network::start`] puts it into the queue. It starts when it has
//! a place: at once, or on the network thread that finished another one. The loader gives the
//! answer to the handle's sink on a network thread, which frees the place and puts the answer
//! into the mailbox of the worker ([`Control::answer`]). The worker's loop takes it
//! ([`Network::receive`]) and makes a task of it, or a synchronous call takes it
//! ([`Network::fetch_and_wait`]), while the other mail stays where it is.
//!
//! **The end.** [`Network::cancel`] takes a waiting request out. One that runs gives its place
//! back when another thread takes the place of the one that reads (`swb_net::Loader::cancel`),
//! else with its answer, which nobody gets. The drop of the [`Network`], at the end of the
//! worker, does it for all requests.
//!
//! **Late answers** (`--replay-slow`). As for a page (`page/late.rs`): the answer is due a time
//! after it came, on the clock of the worker, and a request that a rule stalls never ends and
//! is no work.
//!
//! **Lock.** The one of [`WorkerRequests`]. The loader, the mailbox and the drop of a request
//! are outside it.

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use swb_net::{Completion, Late, Loader, LoaderHandle, Request, RequestId};
use swb_web::{FetchedScript, PageClock};

use super::Held;
use super::control::Control;
use crate::request_queue::{RequestQueue, WORKER_LIMITS, shown};

/// A request that was taken out of the queue to start.
struct Running {
    host: String,
    /// The number of its worker.
    worker: u64,
    has_place: bool,
    /// The loader has it.
    started: bool,
    /// Nobody waits for its answer.
    cancelled: bool,
}

/// What a waiting request needs to start.
struct Start {
    loader: Arc<LoaderHandle>,
    control: Arc<Control>,
}

struct State {
    queue: RequestQueue<Start>,
    running: HashMap<RequestId, Running>,
}

/// The requests of all workers of a page.
pub(super) struct WorkerRequests {
    state: Mutex<State>,
}

thread_local! {
    /// True while this thread is in [`WorkerRequests::start_waiting`]: an answer that comes in
    /// the call that starts a request (the loader has gone) leaves the next request to the
    /// loop that is there, so a full queue needs no deep stack.
    static STARTS: Cell<bool> = const { Cell::new(false) };
}

impl WorkerRequests {
    pub(super) fn new() -> Arc<WorkerRequests> {
        Arc::new(WorkerRequests {
            state: Mutex::new(State {
                queue: RequestQueue::new(WORKER_LIMITS),
                running: HashMap::new(),
            }),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts requests while places are free.
    fn start_waiting(&self) {
        if STARTS.replace(true) {
            return;
        }
        while let Some((id, request, loader)) = self.take_next() {
            loader.start_as(id, request);
            // A cancel between the two did not find it in the loader.
            let cancelled = self.state().running.get_mut(&id).is_some_and(|running| {
                running.started = true;
                running.cancelled
            });
            if cancelled {
                self.cut_off(id, &loader);
            }
        }
        STARTS.set(false);
    }

    /// The next request that can run. Those of workers that were told to end go: `terminate()`
    /// of many workers must not start the requests of one after the other.
    fn take_next(&self) -> Option<(RequestId, Request, Arc<LoaderHandle>)> {
        loop {
            let (next, stopped) = {
                let mut state = self.state();
                let next = state.queue.next()?;
                let stopped = next.with.control.stopped();
                if stopped {
                    state.queue.give_back(&next.host);
                } else {
                    let running = Running {
                        host: next.host.clone(),
                        worker: next.client,
                        has_place: true,
                        started: false,
                        cancelled: false,
                    };
                    state.running.insert(next.id, running);
                }
                (next, stopped)
            };
            if !stopped {
                return Some((next.id, next.request, next.with.loader));
            }
        }
    }

    /// The loader has the answer of `id`. False if nobody waits for it.
    fn completed(&self, id: RequestId) -> bool {
        let wanted = {
            let mut state = self.state();
            match state.running.remove(&id) {
                Some(running) => {
                    if running.has_place {
                        state.queue.give_back(&running.host);
                    }
                    !running.cancelled
                }
                None => false,
            }
        };
        self.start_waiting();
        wanted
    }

    /// The cancelled request `id` gives its place back, if the loader can end its thread.
    fn cut_off(&self, id: RequestId, loader: &LoaderHandle) {
        if loader.cancel(id) {
            let mut state = self.state();
            let host = state.running.get_mut(&id).and_then(|running| {
                let had_place = std::mem::take(&mut running.has_place);
                had_place.then(|| running.host.clone())
            });
            if let Some(host) = host {
                state.queue.give_back(&host);
            }
        }
    }

    /// Nobody waits for the request `id` of `worker` any more.
    fn cancel(&self, worker: u64, id: RequestId, loader: &LoaderHandle) {
        let (waited, runs) = {
            let mut state = self.state();
            let waited = state.queue.remove(worker, id);
            let runs = state.running.get_mut(&id).is_some_and(|running| {
                running.cancelled = true;
                running.started
            });
            (waited, runs)
        };
        drop(waited);
        if runs {
            self.cut_off(id, loader);
            self.start_waiting();
        }
    }

    /// The worker ends.
    fn end_worker(&self, worker: u64, loader: &LoaderHandle) {
        let (waited, running) = {
            let mut state = self.state();
            let waited = state.queue.remove_client(worker);
            let running: Vec<RequestId> = state
                .running
                .iter()
                .filter(|(_, running)| running.worker == worker)
                .map(|(&id, _)| id)
                .collect();
            (waited, running)
        };
        drop(waited);
        for id in running {
            self.cancel(worker, id, loader);
        }
    }

    /// The requests with a place, the requests that wait, and the bytes that all of them hold.
    pub(super) fn counts(&self) -> (usize, usize, usize) {
        let state = self.state();
        (
            state.queue.places(),
            state.queue.waiting(),
            state.queue.used_bytes(),
        )
    }
}

/// How [`Network::fetch_and_wait`] ended.
#[derive(Debug)]
pub(super) enum Waited {
    Answer(Box<Completion>),
    /// The deadline came first.
    TimedOut,
    /// The queue did not take the request.
    Refused,
    /// The worker was told to end.
    Ended,
}

/// The way of one worker to the network, on its thread.
pub(super) struct Network {
    requests: Arc<WorkerRequests>,
    control: Arc<Control>,
    loader: Arc<LoaderHandle>,
    /// The requests whose answers the worker has not taken.
    asked: BTreeSet<RequestId>,
    /// The late answers by the page time at which they are due; their ids are in `asked`.
    late: Vec<(f64, Box<Completion>)>,
    /// The requests that fetch a module of the module map, with the map's fetch id.
    modules: HashMap<RequestId, u64>,
    /// The modules that needed no network (a Blob or `data:` URL, or a URL that cannot load):
    /// the module map's fetch id and the text, in the order of the calls.
    locals: VecDeque<LocalModule>,
}

/// A module that is there without a request.
pub(super) struct LocalModule {
    pub(super) id: u64,
    pub(super) script: Option<FetchedScript>,
    pub(super) held: Held,
}

/// Where a worker gets its handle of the loader.
#[derive(Clone, Copy)]
pub(crate) enum Source<'a> {
    /// A document's loader.
    Page(&'a Loader),
    /// The handle of a parent worker: the worker is nested.
    Worker(&'a LoaderHandle),
}

impl Network {
    /// For the worker of `control`.
    pub(super) fn new(
        requests: &Arc<WorkerRequests>,
        control: &Arc<Control>,
        from: Source<'_>,
    ) -> Network {
        let sink = {
            let (control, requests) = (Arc::clone(control), Arc::clone(requests));
            move |completion: Completion| {
                if requests.completed(completion.id) {
                    control.answer(Box::new(completion));
                }
            }
        };
        let sink = Arc::new(sink);
        let handle = match from {
            Source::Page(loader) => loader.handle(sink),
            Source::Worker(parent) => parent.sibling(sink),
        };
        Network {
            requests: Arc::clone(requests),
            control: Arc::clone(control),
            loader: Arc::new(handle),
            asked: BTreeSet::new(),
            late: Vec::new(),
            modules: HashMap::new(),
            locals: VecDeque::new(),
        }
    }

    /// The handle of a worker that this one starts ([`Source::Worker`]).
    pub(super) fn handle(&self) -> Arc<LoaderHandle> {
        Arc::clone(&self.loader)
    }

    /// Opens the connection of a `WebSocket`, whose events signal `wake`.
    pub(super) fn open_socket(
        &self,
        request: swb_net::SocketRequest,
        wake: &Arc<swb_net::BodyWake>,
    ) -> Option<swb_net::Socket> {
        self.loader.open_socket(request, wake)
    }

    /// True if the requests go to servers.
    pub(super) fn is_live(&self) -> bool {
        self.loader.is_live()
    }

    /// [`Network::start`] for the fetch `module` of the module map. False if the queue does
    /// not take it.
    pub(super) fn start_module(&mut self, request: Request, now: f64, module: u64) -> bool {
        let Some(id) = self.start(request, now) else {
            return false;
        };
        self.modules.insert(id, module);
        true
    }

    /// The fetch of the module map that the request `id` is for, if it is for one.
    pub(super) fn take_module(&mut self, id: RequestId) -> Option<u64> {
        self.modules.remove(&id)
    }

    /// The module fetch `id` is answered without the network; the loop gets it
    /// ([`Network::take_local`]).
    pub(super) fn add_local(&mut self, local: LocalModule) {
        self.locals.push_back(local);
    }

    /// The next module that needed no network.
    pub(super) fn take_local(&mut self) -> Option<LocalModule> {
        self.locals.pop_front()
    }

    /// Starts `request` or queues it, at the page time `now`; its id, or `None` if the queue
    /// does not take it.
    pub(super) fn start(&mut self, request: Request, now: f64) -> Option<RequestId> {
        self.ask(request, now, false)
    }

    /// With `waits` the worker waits for the answer, and nothing else, right after the call.
    fn ask(&mut self, request: Request, now: f64, waits: bool) -> Option<RequestId> {
        let id = self.loader.reserve_id();
        let url = shown(&request.url);
        log::debug!("worker {}: {} {url}", self.control.number(), request.method);
        // First, because the answer can come before this call returns.
        self.control.asks(id, now, waits);
        let inserted = self.requests.state().queue.insert(
            self.control.number(),
            id,
            waits,
            request,
            Start {
                loader: Arc::clone(&self.loader),
                control: Arc::clone(&self.control),
            },
        );
        if let Err(refused) = inserted {
            refused.log(&url);
            self.control.forgets(id);
            return None;
        }
        self.asked.insert(id);
        self.requests.start_waiting();
        Some(id)
    }

    /// Nobody waits for the request `id` any more.
    pub(super) fn cancel(&mut self, id: RequestId) {
        if self.asked.remove(&id) {
            self.modules.remove(&id);
            self.late.retain(|(_, completion)| completion.id != id);
            self.control.forgets(id);
            self.requests
                .cancel(self.control.number(), id, &self.loader);
        }
    }

    /// True if an answer will still come.
    pub(super) fn is_waiting(&self) -> bool {
        !self.asked.is_empty()
    }

    /// An answer from the mailbox: the completion if the script waits for it and it is due at
    /// the page time `now`.
    pub(super) fn receive(
        &mut self,
        completion: Box<Completion>,
        now: f64,
    ) -> Option<Box<Completion>> {
        if !self.asked.contains(&completion.id) {
            return None;
        }
        match completion.late {
            None => {
                self.asked.remove(&completion.id);
                Some(completion)
            }
            Some(Late::After(delay)) => {
                let due = now + delay.as_secs_f64() * 1000.0;
                let at = self.late.partition_point(|(time, _)| *time <= due);
                self.late.insert(at, (due, completion));
                None
            }
            Some(Late::Never) => {
                self.asked.remove(&completion.id);
                None
            }
        }
    }

    /// The page time of the next late answer.
    pub(super) fn next_late(&self) -> Option<f64> {
        self.late.first().map(|(due, _)| *due)
    }

    /// The first late answer, if it is due at `now`.
    pub(super) fn take_late(&mut self, now: f64) -> Option<Box<Completion>> {
        self.next_late().filter(|&due| due <= now)?;
        let (_, completion) = self.late.remove(0);
        self.asked.remove(&completion.id);
        Some(completion)
    }

    /// Runs `request` and waits for its answer, for at most `timeout` milliseconds of page time.
    /// The rest of the mail of the worker stays in its mailbox.
    pub(super) fn fetch_and_wait(
        &mut self,
        clock: &PageClock,
        request: Request,
        timeout: Option<f64>,
    ) -> Waited {
        let end = timeout.map_or(f64::INFINITY, |ms| clock.now() + ms);
        let Some(id) = self.ask(request, clock.now(), true) else {
            return Waited::Refused;
        };
        let Some(completion) = self.control.wait_for_answer(clock, end) else {
            self.cancel(id);
            return if self.control.stopped() {
                Waited::Ended
            } else {
                Waited::TimedOut
            };
        };
        self.asked.remove(&id);
        let due = match completion.late {
            None => return Waited::Answer(completion),
            Some(Late::After(delay)) => clock.now() + delay.as_secs_f64() * 1000.0,
            Some(Late::Never) => f64::INFINITY,
        };
        self.control.sleep(clock, due.min(end));
        if self.control.stopped() {
            Waited::Ended
        } else if due <= end {
            Waited::Answer(completion)
        } else {
            Waited::TimedOut
        }
    }
}

impl Drop for Network {
    fn drop(&mut self) {
        self.requests
            .end_worker(self.control.number(), &self.loader);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use swb_net::{Destination, Fetcher, NetError, Response, Url};
    use swb_web::{ClockMode, ScriptRuntime};

    use super::super::host::HostNetwork;
    use super::super::{WorkerHost, WorkerOrigin, WorkerPool};
    use super::*;

    /// Answers each request at once with a script; `/silent` waits for the end of the test.
    struct Server(Mutex<bool>, std::sync::Condvar);

    impl Server {
        fn new() -> Arc<Server> {
            Arc::new(Server(Mutex::new(false), std::sync::Condvar::new()))
        }

        fn release(&self) {
            *self.0.lock().unwrap() = true;
            self.1.notify_all();
        }
    }

    impl Fetcher for Server {
        fn fetch(&self, request: &Request) -> Result<Response, NetError> {
            if request.url.path() == "/silent" {
                drop(self.1.wait_while(self.0.lock().unwrap(), |go| !*go));
            }
            Ok(Response {
                url: request.url.clone(),
                status: 200,
                headers: [("content-type", "text/javascript")].into_iter().collect(),
                body: b"1;".to_vec(),
                redirected: false,
            })
        }
    }

    fn request(path: &str) -> Request {
        let url = Url::parse(&format!("http://a.test{path}")).unwrap();
        Request::get(url, Destination::Other)
    }

    fn pool() -> Arc<WorkerPool> {
        Arc::new(WorkerPool::new(Arc::new(|| {})))
    }

    /// No lock is held at a time check of a script that uses the network: in virtual time the
    /// thread can wait there for its next turn, for which the page needs the locks.
    #[test]
    fn no_lock_is_held_at_a_time_check() {
        let pool = pool();
        let clock = PageClock::real();
        let control = Control::new(&pool, &clock.seed());
        let server = Server::new();
        let loader = Loader::new(Arc::clone(&server) as Arc<dyn Fetcher>, 1, Arc::new(|| {}));
        let network = Network::new(&pool.requests, &control, Source::Page(&loader));
        let network = Rc::new(RefCell::new(network));
        let mut runtime = ScriptRuntime::for_worker(clock.clone(), "").unwrap();
        let url = Url::parse("http://a.test/w.js").unwrap();
        let origin = WorkerOrigin {
            storage: super::super::StorageOwner::first_party(&url),
            source: crate::referrer::Initiator {
                origin: url.origin(),
                url: url.clone(),
                policy: swb_net::ReferrerPolicy::default(),
                partition: None,
            },
            site_for_cookies: None,
        };
        let host = HostNetwork {
            network: Rc::clone(&network),
            clock: clock.clone(),
            pool: Arc::clone(&pool),
            depth: 1,
            credentials: swb_net::CredentialsMode::SameOrigin,
            body_wake: None,
        };
        runtime.lend(Box::new(WorkerHost::with_network(url, origin, host)));
        let checks = Rc::new(Cell::new(0));
        let (count, requests) = (Rc::clone(&checks), Arc::clone(&pool.requests));
        runtime.set_time_gate(Box::new(move || {
            count.set(count.get() + 1);
            assert!(network.try_borrow_mut().is_ok(), "the network is in use");
            // Another thread can have it, but not for long.
            let free = || requests.state.try_lock().is_ok();
            assert!((0..1000).any(|_| free() || {
                std::thread::yield_now();
                false
            }));
        }));
        for script in [
            "for (let i = 0; i < 2000; i++) { const c = new AbortController(); \
               fetch('a?' + i, {signal: c.signal}).catch(() => {}); if (i % 2) c.abort(); }",
            "for (let i = 0; i < 300; i++) { importScripts('a?' + i, 'b'); for (let k = 0; k < 100; k++); }",
            "for (let i = 0; i < 300; i++) { const x = new XMLHttpRequest(); x.open('GET', 'a', false); x.send(); for (let k = 0; k < 100; k++); }",
            "const b = URL.createObjectURL(new Blob(['//' + 'x'.repeat(20000)])); \
               for (let i = 0; i < 300; i++) { fetch(b).catch(() => {}); const x = new XMLHttpRequest(); \
                 x.open('GET', b, false); x.send(); importScripts(b); for (let k = 0; k < 100; k++); }",
            "for (let i = 0; i < 20000; i++) fetch('silent', {method: 'POST', body: 'x'.repeat(1000)}).catch(() => {});",
            "for (let i = 0; i < 300; i++) { import('http://a.test/m?' + i).catch(() => {}); for (let k = 0; k < 100; k++); }",
            "const m = URL.createObjectURL(new Blob(['export const x = 1;'])); \
               for (let i = 0; i < 300; i++) { import(m + '#' + i).catch(() => {}); for (let k = 0; k < 100; k++); }",
        ] {
            let before = checks.get();
            runtime.run_classic_script(script, "test").unwrap();
            assert!(checks.get() > before, "no check in {script}");
        }
        assert_eq!(pool.requests.counts().1, WORKER_LIMITS.waiting);
        drop(runtime);
        server.release();
    }

    /// The loader goes while a full queue waits: each request fails without a deep stack, and
    /// nothing is left.
    #[test]
    fn a_full_queue_ends_with_the_loader() {
        let pool = pool();
        let control = Control::new(&pool, &PageClock::real().seed());
        let server = Server::new();
        let loader = Loader::new(Arc::clone(&server) as Arc<dyn Fetcher>, 1, Arc::new(|| {}));
        let mut network = Network::new(&pool.requests, &control, Source::Page(&loader));
        for _ in 0..4 + WORKER_LIMITS.waiting {
            network.start(request("/silent"), 0.0).unwrap();
        }
        assert!(network.start(request("/silent"), 0.0).is_none());
        assert_eq!(pool.requests.counts().0, 4);
        drop(loader);
        server.release();
        while pool.requests.counts().0 + pool.requests.counts().1 > 0 {
            std::thread::yield_now();
        }
        assert!(network.is_waiting());
        drop(network);
        while pool.requests.counts() != (0, 0, 0) {
            // A network thread can be on its way to the mailbox.
            drop(control.take());
        }
    }

    /// Requests that start, end and are cancelled on several threads at the same time give all
    /// places and bytes back.
    #[test]
    fn many_threads_share_the_places() {
        let pool = pool();
        let loader = Loader::new(Server::new(), 1, Arc::new(|| {}));
        std::thread::scope(|scope| {
            for worker in 0..8 {
                let control = Control::new(&pool, &PageClock::real().seed());
                let mut network = Network::new(&pool.requests, &control, Source::Page(&loader));
                scope.spawn(move || {
                    let clock = PageClock::new(ClockMode::Real, None);
                    for i in 0..500 {
                        let id = network.start(request("/a"), 0.0).unwrap();
                        if i % 3 == 0 {
                            network.cancel(id);
                        }
                        if i % 50 == worker {
                            let waited = network.fetch_and_wait(&clock, request("/b"), None);
                            assert!(matches!(waited, Waited::Answer(_)), "{waited:?}");
                        }
                    }
                    if worker % 2 == 0 {
                        while network.is_waiting() {
                            for mail in control.take() {
                                if let super::super::control::Mail::Response(completion) = mail {
                                    network.receive(completion, 0.0);
                                }
                            }
                            std::thread::yield_now();
                        }
                    }
                    drop(network);
                    // The end of the thread, after which the mailbox takes nothing.
                    drop(super::super::control::Ending(control));
                });
            }
        });
        while pool.requests.counts() != (0, 0, 0) {
            std::thread::yield_now();
        }
    }
}
