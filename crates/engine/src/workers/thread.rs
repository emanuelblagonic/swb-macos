//! The thread of a worker (HTML "run a worker",
//! <https://html.spec.whatwg.org/multipage/workers.html#run-a-worker>; ADR 0057 sections 4,
//! 8 and 9): the start, the loop and the end.
//!
//! The loop takes the mail, runs a rendering update or one due task, and waits for mail, the
//! next timer or the next frame when nothing is due; it does not poll.
//!
//! With the Cargo feature `webgl` the runtime has a GPU channel of its own (ADR 0183 section
//! 3; `crate::webgl::WorkerWebGl`). The loop takes what the GPU process reported before each
//! task (losses, results). In real time, while the GPU process owes the worker a reply, a
//! wait ends after [`GPU_POLL_MS`] at the latest: the worker takes the replies that came (the
//! host's blame state then does not hold a request that was answered), and it finds a passed
//! deadline, so that a GPU process that hangs loses the contexts of a worker that waits. In
//! virtual time a worker that waits takes replies and learns of a loss at its next task.
//! The end of the worker drops the runtime and the channel: its contexts leave the limits,
//! and the GPU process ends them when it sees the closed socket.
//!
//! A rendering update (HTML "event loop processing model", the step "update the rendering
//! of that dedicated worker"; ADR 0183 section 3) runs the animation frame callbacks of the
//! worker, and then each `OffscreenCanvas` that changed gives its placeholder canvas element
//! the frame (`swb_canvas::PlaceholderFrames`). The worker does this alone: the page's thread
//! takes the frame when it paints. Updates are one frame length apart; one is due only when
//! callbacks wait or a canvas has a new frame. The stop flag decides about the end: it is tested before
//! each task and after each wait, and the interpreter tests it at its time checks. No task has
//! a time limit. The worker ends
//!
//! - when its owner said so (`terminate()`, the end of the owner or of the page);
//! - after the task in which a script called `close()`;
//! - when its runtime reached the limit of the heap;
//! - when no script can reach its `Worker` object and it has no task, no timer, no frame,
//!   no request and no open port.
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
use super::{HeapUse, Held, Job, WorkerHost, WorkerOrigin, log_url};

/// How long a worker that only a port keeps does nothing before it looks with a collection
/// whether a script still has the port: not after each message, which would cost a
/// collection each. In milliseconds of page time.
const QUIET_BEFORE_COLLECTION: f64 = 1000.0;

/// The time between two rendering updates of a worker, as between those of a page
/// (`page/rendering_update.rs`). In milliseconds of page time.
const FRAME_MS: f64 = 1000.0 / 60.0;

/// How long a worker in real time waits at most while the GPU process owes it a reply, in
/// milliseconds of page time.
#[cfg(feature = "webgl")]
const GPU_POLL_MS: f64 = 50.0;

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

/// In real time the bodies of `fetch()` wake the loop through the mailbox.
fn body_wake_of(control: &Arc<Control>) -> Option<Arc<swb_net::BodyWake>> {
    (!control.takes_turns()).then(|| {
        let control = Arc::downgrade(control);
        swb_net::BodyWake::new(Arc::new(move || {
            if let Some(control) = control.upgrade() {
                control.push(Mail::Bodies);
            }
        }))
    })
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
    #[cfg(feature = "webgl")]
    let gpu = control.pool().webgl().map(|webgl| webgl.give(&mut runtime));
    heap.publish(runtime.heap_size());
    let held = Held::new(control.pool());
    let kind = if module {
        Kind::OwnModule(credentials)
    } else {
        Kind::Own
    };
    let loaded = script::load(kind, url, &script, origin, &mut network, clock, held);
    let Ok(script) = loaded else {
        // Nobody hears it after `terminate()`: the other end is closed.
        port.fail(clock.now());
        return;
    };
    if control.stopped() {
        return;
    }
    let name = script.url.to_string();
    log::debug!("worker {}: {} runs", control.number(), log_url(&name));
    let network = Rc::new(RefCell::new(network));
    let body_wake = body_wake_of(control);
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
    // The worker's requests have its script as their source, under its own policy.
    let mut origin_of_worker = origin.of_worker(&script.url);
    if let Some(policy) = script.policy {
        origin_of_worker.source.policy = policy;
    }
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
        last_frame: None,
        after_frame: false,
        #[cfg(feature = "webgl")]
        gpu,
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
    /// The page time of the last rendering update.
    last_frame: Option<f64>,
    /// The last turn of the loop was a rendering update: a task comes next.
    after_frame: bool,
    /// The GPU channel of the runtime, if the page has WebGL. Declared after `runtime`: the
    /// contexts of the runtime end first.
    #[cfg(feature = "webgl")]
    gpu: Option<crate::webgl::WorkerChannel>,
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
            // What the GPU process reported (ADR 0060 section 5).
            #[cfg(feature = "webgl")]
            if self.gpu.is_some() {
                self.runtime.poll_webgl();
            }
            self.share_heap();
            // One task: the stop flag and the mail come between two. A frame that is due
            // comes first, so that tasks without end do not hold it back; and a task comes
            // between two frames, so that callbacks that take longer than a frame do not
            // hold the tasks back.
            let released = self.control.released();
            let frame = !std::mem::take(&mut self.after_frame) && self.run_frame();
            self.after_frame = frame;
            if frame || self.runtime.run_due_tasks(Duration::ZERO) > 0 {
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

    /// The page time of the next rendering update, if one is needed: animation frame
    /// callbacks wait, or an `OffscreenCanvas` has pixels that its placeholder canvas
    /// element does not have yet.
    fn frame_time(&self) -> Option<f64> {
        (self.runtime.has_animation_frame_callbacks() || self.runtime.has_canvas_frames()).then(
            || {
                self.last_frame
                    .map_or(f64::NEG_INFINITY, |last| last + FRAME_MS)
            },
        )
    }

    /// The rendering update of the worker, if one is due: the animation frame callbacks
    /// with the time of the update, then the frames of the canvases. Returns true if it
    /// ran.
    fn run_frame(&mut self) -> bool {
        let now = self.runtime.clock().now();
        if self.frame_time().is_none_or(|due| due > now) {
            return false;
        }
        self.last_frame = Some(now);
        self.runtime.run_animation_frame_callbacks(now);
        self.runtime.push_canvas_frames();
        true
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
                    wake.serve_collection(|| self.runtime.collect());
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
        // A frame that is due counts as a timer does.
        let timer = [self.runtime.next_task_time(), self.frame_time()];
        let timer = timer.into_iter().flatten().reduce(f64::min);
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
        let until = until.chain(self.gpu_due()).reduce(f64::min).or(collection);
        self.control
            .wait(self.runtime.clock(), until, activity, released);
    }

    /// The page time at which the loop looks at its GPU channel again (real time only):
    /// soon, while the GPU process owes the worker a reply.
    #[cfg(feature = "webgl")]
    fn gpu_due(&self) -> Option<f64> {
        if self.control.takes_turns() {
            return None;
        }
        self.gpu.as_ref()?.next_due()?;
        Some(self.runtime.clock().now() + GPU_POLL_MS)
    }

    /// No GPU process without WebGL.
    #[cfg(not(feature = "webgl"))]
    #[allow(clippy::unused_self, reason = "the same call as with the feature")]
    fn gpu_due(&self) -> Option<f64> {
        None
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
            || self.frame_time().is_some()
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
