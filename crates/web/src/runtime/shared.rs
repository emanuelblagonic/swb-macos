//! What the runtimes of a page share (ADR 0031 sections 6, 7 and 11, ADR 0057 section 5).
//! It has two parts: [`PageShared`] for all threads of the page, and [`AgentShared`], the
//! first with what only the runtimes on the page's thread share.

use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use swb_js::TerminationHandle;

use super::console::{ConsoleBuffer, ConsoleMessage};
use crate::long_tasks::LongTaskTime;
use crate::message_port::{MessageBudget, PortHub, PortMail, PortMailbox};
use crate::messaging::{Mail, PageMail};
use crate::page_budget::{ByteCount, PageBudgets};
use crate::workers::WorkerSurroundings;

/// What all runtimes of a page share, also those of its workers, on whatever thread: the
/// console buffer, so that its messages keep their order, with the count of its lines for
/// the log; the byte budgets, which the heap limit does not count; and the message ports.
/// Cloning shares it. Each part has its own lock, and no code takes one of them while it
/// holds another; the rules are in `message_port/hub.rs`.
#[derive(Clone, Debug, Default)]
pub struct PageShared {
    pub(super) console: Arc<ConsoleBuffer>,
    /// What the runtimes of the page's frames hold together.
    pub(super) frames: PageBudgets,
    /// What the runtimes of the page's workers hold together.
    pub(super) workers: PageBudgets,
    pub(super) port_hub: Arc<PortHub>,
    /// The `Worker` objects of all runtimes of the page ([`crate::workers::MAX_WORKER_OBJECTS`]).
    pub(super) worker_objects: ByteCount,
    /// The databases of `IndexedDB`. Without any, the page makes its own at the first use.
    pub(super) databases: Arc<OnceLock<swb_idb::Databases>>,
}

impl PageShared {
    /// The budget of the messages of a runtime of a worker.
    pub(crate) fn worker_messages(&self) -> MessageBudget {
        MessageBudget::in_page(&self.workers.messages)
    }

    /// The number of the `Worker` objects of all runtimes of the page.
    pub(crate) fn worker_objects(&self) -> &ByteCount {
        &self.worker_objects
    }

    /// The databases of the page.
    pub(crate) fn databases(&self) -> &swb_idb::Databases {
        crate::indexed_db::databases_of(&self.databases)
    }

    /// The bytes of Blobs that the workers of the page hold.
    pub(crate) fn worker_blobs(&self) -> &ByteCount {
        &self.workers.held_blobs
    }

    /// Does what the runtimes that went and the messages that were dropped left to do:
    /// disentangles and closes their ports.
    pub fn settle_ports(&self) {
        self.port_hub.reap();
    }

    /// The live message ports of the page (tests and measurements).
    pub fn live_message_ports(&self) -> usize {
        self.port_hub.live()
    }
}

/// What the runtimes on the page's thread share: [`PageShared`], the sequence counter of
/// their tasks, and what the page has to hand from one of them to another.
#[derive(Clone, Debug, Default)]
pub struct AgentShared {
    pub(super) page: PageShared,
    pub(super) task_counter: Rc<Cell<u64>>,
    pub(super) mail: Rc<PageMail>,
    pub(super) long_tasks: Rc<Cell<LongTaskSums>>,
}

/// The time of the long tasks of the runtimes on the page's thread.
///
/// These are sums of their own, not additions of
/// [`ScriptRuntime::long_task_time`](crate::ScriptRuntime::long_task_time): when the times fall
/// again, each of those falls also while another runtime is busy, and runtimes that take turns
/// would never reach a limit.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct LongTaskSums {
    /// All runtimes.
    page: LongTaskTime,
    /// The runtimes other than the top level's.
    frames: LongTaskTime,
}

impl AgentShared {
    /// The real time of the long tasks of all runtimes on the page's thread, also of those that
    /// have gone.
    pub fn long_task_time(&self) -> Duration {
        self.long_tasks.get().page.get()
    }

    /// The part of [`AgentShared::long_task_time`] of the runtimes other than the top level's.
    pub fn long_task_time_of_frames(&self) -> Duration {
        self.long_tasks.get().frames.get()
    }

    /// Starts the sums of the long tasks anew; they fall by `part` seconds in each second
    /// ([`LongTaskTime::new`]).
    pub fn set_long_task_refill(&self, part: f64) {
        self.long_tasks.set(LongTaskSums {
            page: LongTaskTime::new(part),
            frames: LongTaskTime::new(part),
        });
    }

    /// Counts a long task of the top level's runtime, or of another one (`of_frames`).
    pub(super) fn add_long_task(&self, time: Duration, of_frames: bool) {
        let mut sums = self.long_tasks.get();
        sums.page.add(time);
        if of_frames {
            sums.frames.add(time);
        }
        self.long_tasks.set(sums);
    }

    /// The part that the threads of the page's workers may have.
    pub fn page(&self) -> &PageShared {
        &self.page
    }

    /// The function that wakes the page's loop, from any thread, when another thread left
    /// a port mail for a runtime of the page ([`AgentShared::take_port_mail`]). The page
    /// sets it once, before it starts a worker.
    pub fn set_page_waker(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.page.port_hub.set_page_waker(wake);
    }

    /// The `BroadcastChannel`s of the page reach those of the pages in `group`. The page
    /// calls it once, before its scripts run.
    pub fn join_broadcasts(&self, group: &crate::BroadcastGroup) {
        group.join(&self.page.port_hub);
    }

    /// The page uses `databases`, which other pages have too. The page calls it once,
    /// before its scripts run.
    pub fn set_databases(&self, databases: &swb_idb::Databases) {
        if self.page.databases.set(databases.clone()).is_err() {
            log::debug!("the page has its databases already");
        }
    }

    /// The console messages of all runtimes of the page (at most the last
    /// 1,000).
    pub fn console_messages(&self) -> Vec<ConsoleMessage> {
        self.page.console.messages()
    }

    /// True if a task, or another thread, left something for a runtime of the page.
    #[inline]
    pub fn has_mail(&self) -> bool {
        self.mail.waiting() || self.page.port_hub.has_page_mail()
    }

    /// What the tasks left for other runtimes of the page, in the order of the calls. The
    /// page gives each to its runtime ([`crate::ScriptRuntime::receive_mail`]) or drops it.
    pub fn take_mail(&self) -> VecDeque<Mail> {
        self.mail.take()
    }

    /// The port mails that other threads left for runtimes of the page, in the order of
    /// their arrival. The page gives each to the runtime with its tag
    /// ([`crate::ScriptRuntime::receive_port_mail`]) or drops it.
    pub fn take_port_mail(&self) -> Vec<PortMail> {
        self.page.port_hub.take_page_mail()
    }

    /// [`PageShared::settle_ports`].
    pub fn settle_ports(&self) {
        self.page.settle_ports();
    }

    /// The bytes of the waiting messages that the frames' runtimes sent (tests and
    /// measurements).
    pub fn frames_message_bytes(&self) -> u64 {
        let messages = &self.page.frames.messages;
        messages.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The live message ports of the page (tests and measurements).
    pub fn live_message_ports(&self) -> usize {
        self.page.live_message_ports()
    }
}

/// What the runtime of a worker on a thread of its own gets
/// ([`crate::ScriptRuntime::for_worker_of_page`]).
#[derive(Clone, Debug)]
pub struct WorkerShared {
    /// What the worker shares with its page ([`crate::WorkerStart`]).
    pub surroundings: WorkerSurroundings,
    /// Where the port mails for the worker go. The worker's loop gives each to its runtime
    /// ([`crate::ScriptRuntime::receive_port_mail`]).
    pub mailbox: PortMailbox,
    /// The end of the worker, from any thread
    /// ([`TerminationHandle::terminate_always`]): the running task stops at its next time
    /// check, with nothing in the console, and no other starts.
    pub stop: TerminationHandle,
}
