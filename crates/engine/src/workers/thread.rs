//! The thread of a worker (HTML "run a worker",
//! <https://html.spec.whatwg.org/multipage/workers.html#run-a-worker>; ADR 0057 sections 4,
//! 8 and 9): the start, the loop and the end.
//!
//! The loop takes the mail, runs one due task, and waits for mail or the next timer when
//! nothing is due; it does not poll. The stop flag decides about the end: it is tested before
//! each task and after each wait, and the interpreter tests it at its time checks. No task has
//! a time limit. The worker ends
//!
//! - when its owner said so (`terminate()`, the end of the owner or of the page);
//! - after the task in which a script called `close()`;
//! - when its runtime reached the limit of the heap;
//! - when no script can reach its `Worker` object and it has no task, no timer, no request
//!   and no open port.
//!
//! In virtual time all of this happens in the turns of the worker (`turns.rs`), from the
//! start of its runtime to the drop of it.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use swb_net::{Completion, CredentialsMode, Url};
use swb_web::{DocumentKey, PageClock, PortMailbox, ScriptRuntime, WorkerShared, WorkerStart};

use super::control::{Activity, Control, Mail};
use super::host::HostNetwork;
use super::network::Network;
use super::script::{self, Kind};
use super::{HeapUse, Held, Job, WorkerHost, WorkerOrigin};

/// How long a worker that only a port keeps does nothing before it looks with a collection
/// whether a script still has the port: not after each message, which would cost a
/// collection each. In milliseconds of page time.
const QUIET_BEFORE_COLLECTION: f64 = 1000.0;

/// Runs a worker from its start to its end, on its thread.
pub(super) fn run(job: Job) {
    let Job {
        // Dropped last: the runtime is gone then.
        ending,
        start,
        url,
        origin,
        network,
        depth,
    } = job;
    let control = &ending.0;
    let clock = PageClock::from_seed(start.clock.clone());
    control.wait_for_start(&clock);
    if !control.stopped() {
        run_worker(control, &clock, start, (url, depth), &origin, network);
    }
    control.note_end(&clock);
}

fn run_worker(
    control: &Arc<Control>,
    clock: &PageClock,
    start: WorkerStart,
    (url, depth): (Url, u32),
    origin: &WorkerOrigin,
    mut network: Network,
) {
    let WorkerStart {
        script,
        name,
        surroundings,
        port,
        module,
        credentials,
        ..
    } = start;
    let shared = WorkerShared {
        surroundings,
        mailbox: {
            let control = Arc::clone(control);
            PortMailbox::new(move |mail| control.push(Mail::Port(mail)))
        },
        stop: control.stop(),
    };
    let mut heap = HeapUse::new(control.pool());
    let mut runtime = match ScriptRuntime::for_worker_of_page(clock.clone(), &name, shared) {
        Ok(runtime) => runtime,
        Err(error) => {
            log::warn!("cannot create the script runtime of a worker: {error}");
            port.fail(clock.now());
            return;
        }
    };
    if control.takes_turns() {
        let (control, clock) = (Arc::clone(control), clock.clone());
        runtime.set_time_gate(Box::new(move || control.check_turn(&clock)));
    }
    heap.publish(runtime.heap_size());
    let origin_of_worker = origin.of_worker(&url);
    let held = Held::new(control.pool());
    let kind = if module {
        Kind::OwnModule(credentials)
    } else {
        Kind::Own
    };
    let loaded = script::load(kind, url, script, origin, &mut network, clock, held);
    let Ok(script) = loaded else {
        // Nobody hears it after `terminate()`: the other end is closed.
        port.fail(clock.now());
        return;
    };
    if control.stopped() {
        return;
    }
    let name = script.url.to_string();
    log::debug!("worker {}: {} runs", control.number(), short(&name));
    let network = Rc::new(RefCell::new(network));
    // In real time the bodies of `fetch()` wake the loop through the mailbox.
    let body_wake = (!control.takes_turns()).then(|| {
        let control = Arc::downgrade(control);
        swb_net::BodyWake::new(Arc::new(move || {
            if let Some(control) = control.upgrade() {
                control.push(Mail::Bodies);
            }
        }))
    });
    let host = HostNetwork {
        body_wake: body_wake.clone(),
        network: Rc::clone(&network),
        clock: clock.clone(),
        pool: Arc::clone(control.pool()),
        depth,
        credentials: if module {
            credentials
        } else {
            CredentialsMode::SameOrigin
        },
    };
    let host = WorkerHost::with_network(script.url, origin_of_worker, host);
    runtime.lend(Box::new(host));
    if let Err(error) = runtime.adopt_worker_port(port) {
        log::warn!("a worker cannot get its port: {error}");
        return;
    }
    let mut worker = Worker {
        control,
        runtime,
        heap,
        network,
        collect_at: Some(clock.now()),
        body_wake,
    };
    worker.share_heap();
    if module {
        // The graph loads in the loop; the port starts when the evaluation returns.
        let _ = worker.runtime.start_module_worker(&script.source, &name);
        drop((script.source, script.held));
    } else {
        // An exception is reported, and the worker goes on (measured).
        let _ = worker.runtime.run_classic_script(&script.source, &name);
        drop((script.source, script.held));
        worker.runtime.start_worker_port();
    }
    worker.serve();
    log::debug!("worker {}: ends", control.number());
}

impl Drop for Worker<'_> {
    /// The global of the worker ends, and so do its Blob URLs.
    fn drop(&mut self) {
        self.runtime.remove_blob_urls_of(DocumentKey::FIRST);
    }
}

/// The start of a URL, for the log: a `data:` URL holds the whole script.
pub(super) fn short(url: &str) -> &str {
    url.get(..120).unwrap_or(url)
}

/// A worker whose script ran.
struct Worker<'a> {
    control: &'a Control,
    runtime: ScriptRuntime,
    heap: HeapUse,
    network: Rc<RefCell<Network>>,
    /// The page time at which a collection looks for ports that no script can reach
    /// ([`Worker::is_done`]); `None` after it, until a task runs.
    collect_at: Option<f64>,
    /// The wake-up of the bodies of `fetch()` (real time).
    body_wake: Option<Arc<swb_net::BodyWake>>,
}

impl Worker<'_> {
    /// The loop, until the worker ends.
    fn serve(&mut self) {
        loop {
            self.heap.publish(self.runtime.heap_size());
            self.control.check_turn(self.runtime.clock());
            if self.has_ended() {
                return;
            }
            self.take_mail();
            self.share_heap();
            // One task: the stop flag and the mail come between two.
            let released = self.control.released();
            if self.runtime.run_due_tasks(Duration::ZERO) > 0 {
                if released {
                    self.collect_at = Some(self.runtime.clock().now() + QUIET_BEFORE_COLLECTION);
                }
                continue;
            }
            if released && self.is_done() {
                log::debug!(
                    "worker {}: no script can reach it and it has nothing to do",
                    self.control.number()
                );
                return;
            }
            self.wait(released);
        }
    }

    /// Makes tasks of the messages and the answers that came, in their order.
    fn take_mail(&mut self) {
        let now = self.runtime.clock().now();
        loop {
            let local = self.network.borrow_mut().take_local();
            let Some(local) = local else {
                break;
            };
            self.runtime
                .receive_module(local.id, local.script, Box::new(local.held));
        }
        loop {
            let late = self.network.borrow_mut().take_late(now);
            let Some(completion) = late else {
                break;
            };
            self.deliver(completion);
        }
        for mail in self.control.take() {
            match mail {
                Mail::Port(mail) => self.runtime.receive_port_mail(mail),
                Mail::Bodies => {
                    let Some(wake) = self.body_wake.clone() else {
                        continue;
                    };
                    if !wake.take() {
                        continue;
                    }
                    if wake.wants_collection() {
                        if wake.collection_due() {
                            self.runtime.collect();
                        }
                        wake.answer_collection();
                    }
                    self.runtime.poll_bodies();
                }
                Mail::Response(completion) => {
                    let due = self.network.borrow_mut().receive(completion, now);
                    if let Some(completion) = due {
                        self.deliver(completion);
                    }
                }
            }
        }
    }

    /// An answer of the network that is due: a task of the runtime makes it a module of the
    /// module map or the result of a `fetch()` call.
    fn deliver(&mut self, completion: Box<Completion>) {
        let module = self.network.borrow_mut().take_module(completion.id);
        let Some(id) = module else {
            self.runtime.receive_answer(completion);
            return;
        };
        let mut held = Held::new(self.control.pool());
        let script = script::module_of(completion.result, &mut held);
        self.runtime.receive_module(id, script, Box::new(held));
    }

    /// True if no task runs any more.
    fn has_ended(&self) -> bool {
        self.control.stopped() || self.runtime.worker_closing() || self.runtime.stopped()
    }

    /// Waits for mail, the next timer, the next late answer or the next collection of
    /// [`Worker::is_done`].
    fn wait(&self, released: bool) {
        let network = self.network.borrow();
        let timer = self.runtime.next_task_time();
        let activity = match timer {
            _ if network.is_waiting() || self.runtime.has_arriving_bodies() => Activity::Busy,
            Some(_) => Activity::Timer,
            None => Activity::Idle,
        };
        // With a timer or a request the worker is not done, so nothing looks for its ports.
        let collection = self
            .collect_at
            .filter(|_| released && !network.is_waiting());
        let until = timer.into_iter().chain(network.next_late());
        let until = until.reduce(f64::min).or(collection);
        self.control
            .wait(self.runtime.clock(), until, activity, released);
    }

    /// The limit of the heap for the next task.
    fn share_heap(&mut self) {
        self.runtime.set_heap_limit(self.heap.limit());
    }

    /// True if a worker that nobody can reach has nothing to do any more. An open port
    /// keeps it: a message can come. One collection after each quiet time looks whether a
    /// script still has the port.
    fn is_done(&mut self) -> bool {
        if self.runtime.next_task_time().is_some()
            || self.network.borrow().is_waiting()
            || self.runtime.has_arriving_bodies()
        {
            return false;
        }
        let now = self.runtime.clock().now();
        if self.runtime.has_open_port() && self.collect_at.is_some_and(|at| at <= now) {
            self.collect_at = None;
            self.runtime.collect();
        }
        self.runtime.next_task_time().is_none() && !self.runtime.has_open_port()
    }
}
