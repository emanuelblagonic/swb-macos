//! The control of a worker: what other threads tell it (ADR 0057 sections 6 and 8). The
//! `Worker` object of the page has it as its [`WorkerHandle`], the worker's loop waits on it,
//! and the hub of the ports and the network put their mail into it.
//!
//! In real time the mailbox is here, and the worker sleeps until its next timer. In virtual
//! time it is in the table of the turns (`turns.rs`), and the worker waits for its turn.

use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use swb_net::{Completion, RequestId};
use swb_web::{ClockSeed, PageClock, PortMail, TerminationHandle, WorkerHandle};

use super::WorkerPool;

/// What the loop of a worker gets.
pub(super) enum Mail {
    /// A port of the worker has a message.
    Port(PortMail),
    /// The answer to a request of the worker.
    Response(Box<Completion>),
    /// A body of a `fetch()` of the worker has news (M22 step 6; real time
    /// only).
    Bodies,
}

/// What a worker does, as the page sees it ([`WorkerPool::busy`], [`WorkerPool::timers`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Activity {
    /// It starts, runs a task, has mail, or waits for an answer of the network.
    Busy,
    /// It waits for a timer, or for mail.
    Timer,
    /// It waits for mail.
    Idle,
}

struct Inbox {
    mail: VecDeque<Mail>,
    /// The request whose answer the worker waits for in a synchronous call, and the answer,
    /// which does not go through `mail`.
    awaits: Option<RequestId>,
    awaited: Option<Box<Completion>>,
    /// `None` after the end.
    activity: Option<Activity>,
    /// No script can reach the `Worker` object any more.
    released: bool,
}

/// See the module comment.
pub(super) struct Control {
    /// The number of the worker in its page: the order of the constructors.
    number: u64,
    /// True for a worker in virtual time: it takes turns, and `inbox` and `ready` are not
    /// used.
    turns: bool,
    /// The stop flag, and the end of the running script at its next time check: one state,
    /// which nothing clears ([`TerminationHandle::terminate_always`]).
    stop: TerminationHandle,
    ended: AtomicBool,
    inbox: Mutex<Inbox>,
    /// The inbox has something for the worker, or it was told to end.
    ready: Condvar,
    pool: Arc<WorkerPool>,
}

impl fmt::Debug for Control {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Control")
            .field("number", &self.number)
            .field("stopped", &self.stopped())
            .field("ended", &self.ended)
            .finish_non_exhaustive()
    }
}

impl Control {
    /// The control of a new worker, which is busy until it waits for the first time. `clock`
    /// is that of its owner.
    pub(super) fn new(pool: &Arc<WorkerPool>, clock: &ClockSeed) -> Arc<Control> {
        let number = pool.made.fetch_add(1, Ordering::Relaxed) + 1;
        let stop = TerminationHandle::default();
        let turns = clock.is_virtual();
        if turns {
            pool.turns.add(number, clock.page_time(), stop.clone());
        } else {
            pool.busy.fetch_add(1, Ordering::AcqRel);
        }
        Arc::new(Control {
            number,
            turns,
            stop,
            ended: AtomicBool::new(false),
            inbox: Mutex::new(Inbox {
                mail: VecDeque::new(),
                awaits: None,
                awaited: None,
                activity: Some(Activity::Busy),
                released: false,
            }),
            ready: Condvar::new(),
            pool: Arc::clone(pool),
        })
    }

    pub(super) fn number(&self) -> u64 {
        self.number
    }

    /// True in virtual time.
    pub(super) fn takes_turns(&self) -> bool {
        self.turns
    }

    pub(super) fn pool(&self) -> &Arc<WorkerPool> {
        &self.pool
    }

    /// The stop flag, for the runtime of the worker.
    pub(super) fn stop(&self) -> TerminationHandle {
        self.stop.clone()
    }

    /// True after `terminate()`: the worker tests it before each task and after each wait.
    pub(super) fn stopped(&self) -> bool {
        self.stop.is_final()
    }

    fn inbox(&self) -> MutexGuard<'_, Inbox> {
        self.inbox.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the activity, with the counts of the pool.
    fn set_activity(&self, inbox: &mut Inbox, new: Option<Activity>) {
        let old = std::mem::replace(&mut inbox.activity, new);
        if old == new {
            return;
        }
        let count = |activity| match activity {
            Some(Activity::Busy) => Some(&self.pool.busy),
            Some(Activity::Timer) => Some(&self.pool.timers),
            Some(Activity::Idle) | None => None,
        };
        // The new count first: the page never sees a worker in none of them that is in one.
        if let Some(count) = count(new) {
            count.fetch_add(1, Ordering::AcqRel);
        }
        if let Some(count) = count(old) {
            count.fetch_sub(1, Ordering::AcqRel);
        }
    }

    /// Wakes a loop of the page that waits for the end of all activity. Without a lock.
    fn tell_page(&self) {
        if self.pool.busy.load(Ordering::Acquire) == 0 && self.pool.watched.load(Ordering::Acquire)
        {
            (self.pool.wake)();
        }
    }

    /// The worker asks the network: [`Control::answer`] gets the answer of `id` later. `waits`:
    /// the worker waits for it and for nothing else ([`Control::wait_for_answer`]).
    pub(super) fn asks(&self, id: RequestId, now: f64, waits: bool) {
        if self.turns {
            self.pool.turns.asks(self.number, id, now, waits);
        } else if waits {
            self.inbox().awaits = Some(id);
        }
    }

    /// The worker does not wait for the answer of `id` any more. An answer that is in the
    /// mailbox of a worker in real time stays there, and the worker drops it.
    pub(super) fn forgets(&self, id: RequestId) {
        let left = if self.turns {
            self.pool.turns.forgets(self.number, id)
        } else {
            let mut inbox = self.inbox();
            if inbox.awaits == Some(id) {
                inbox.awaits = None;
            }
            inbox.awaited.take_if(|completion| completion.id == id)
        };
        drop(left);
    }

    /// The answer of the network to a request of the worker. Any thread.
    pub(super) fn answer(&self, completion: Box<Completion>) {
        if self.turns {
            let (refused, wake_page) = self.pool.turns.answer(self.number, completion);
            drop(refused);
            if wake_page {
                (self.pool.wake)();
            }
            return;
        }
        {
            let mut inbox = self.inbox();
            if inbox.awaits != Some(completion.id) || inbox.activity.is_none() {
                drop(inbox);
                self.push(Mail::Response(completion));
                return;
            }
            inbox.awaits = None;
            inbox.awaited = Some(completion);
        }
        self.ready.notify_one();
    }

    /// Puts `mail` into the mailbox and wakes the worker. Any thread. After the end the
    /// mail goes.
    pub(super) fn push(&self, mail: Mail) {
        if self.turns {
            drop(self.pool.turns.push(self.number, mail));
            return;
        }
        let refused = {
            let mut inbox = self.inbox();
            if inbox.activity.is_some() {
                inbox.mail.push_back(mail);
                self.set_activity(&mut inbox, Some(Activity::Busy));
                None
            } else {
                Some(mail)
            }
        };
        // The drop of a response can be long: without the lock.
        drop(refused);
        self.ready.notify_one();
    }

    /// The mail that came, in its order.
    pub(super) fn take(&self) -> VecDeque<Mail> {
        if self.turns {
            return self.pool.turns.take(self.number);
        }
        std::mem::take(&mut self.inbox().mail)
    }

    /// True after [`WorkerHandle::release`].
    pub(super) fn released(&self) -> bool {
        if self.turns {
            return self.pool.turns.released(self.number);
        }
        self.inbox().released
    }

    /// The thread of the worker starts: in virtual time it waits for its first turn.
    pub(super) fn wait_for_start(&self, clock: &PageClock) {
        if self.turns {
            clock.advance_to(self.pool.turns.wait_for_start(self.number));
        }
    }

    /// A time check of the worker, in a script or between two tasks: in virtual time it waits
    /// for its next turn if this one has ended. The caller holds no lock.
    pub(super) fn check_turn(&self, clock: &PageClock) {
        if self.turns {
            self.pool.turns.check(self.number, clock.now());
        }
    }

    /// The worker ends at this time of its clock.
    pub(super) fn note_end(&self, clock: &PageClock) {
        if self.turns {
            self.pool.turns.note_time(self.number, clock.now());
        }
    }

    /// Waits for mail, the stop flag, a change of [`Control::released`] (from
    /// `released`) or the page time `until`; meanwhile the worker has the activity
    /// `meanwhile`.
    pub(super) fn wait(
        &self,
        clock: &PageClock,
        until: Option<f64>,
        meanwhile: Activity,
        released: bool,
    ) {
        if self.turns {
            let until = until.unwrap_or(f64::INFINITY);
            let busy = meanwhile == Activity::Busy;
            let turns = &self.pool.turns;
            clock.advance_to(turns.wait(self.number, clock.now(), until, released, busy));
            return;
        }
        let until = until.map(|time| clock.instant_of(time));
        self.wait_in_real_time(until, meanwhile, |inbox| {
            !inbox.mail.is_empty() || inbox.released != released
        });
    }

    /// Waits for the answer of the request that the worker asked for last, at most until the
    /// page time `until`, or for the stop flag; the other mail stays. `None` without an answer.
    /// In virtual time the clock stands still, so the wait has no end of its own.
    pub(super) fn wait_for_answer(&self, clock: &PageClock, until: f64) -> Option<Box<Completion>> {
        if self.turns {
            return self.pool.turns.wait_for_answer(self.number, clock.now());
        }
        let until = until.is_finite().then(|| clock.instant_of(until));
        self.wait_in_real_time(until, Activity::Busy, |inbox| inbox.awaited.is_some());
        self.inbox().awaited.take()
    }

    /// Waits until the page time `until`, or for the stop flag; the mail stays.
    pub(super) fn sleep(&self, clock: &PageClock, until: f64) {
        if self.turns {
            self.pool.turns.sleep(self.number, clock.now(), until);
            if !self.stopped() {
                clock.advance_to(until);
            }
            return;
        }
        // One that sleeps for ever does nothing that the page could wait for.
        let (until, meanwhile) = if until.is_finite() {
            (Some(clock.instant_of(until)), Activity::Busy)
        } else {
            (None, Activity::Idle)
        };
        self.wait_in_real_time(until, meanwhile, |_| false);
    }

    /// Waits for what `something` looks for, the stop flag or the time `until`.
    fn wait_in_real_time(
        &self,
        until: Option<Instant>,
        meanwhile: Activity,
        something: impl Fn(&Inbox) -> bool,
    ) {
        let mut inbox = self.inbox();
        let something = |inbox: &Inbox| something(inbox) || self.stopped();
        if something(&inbox) {
            return;
        }
        if meanwhile != Activity::Busy {
            self.set_activity(&mut inbox, Some(meanwhile));
            drop(inbox);
            self.tell_page();
            inbox = self.inbox();
        }
        while !something(&inbox) {
            let left = until.map(|until| until.saturating_duration_since(Instant::now()));
            inbox = match left {
                None => self
                    .ready
                    .wait(inbox)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(left) if left.is_zero() => break,
                Some(left) => {
                    self.ready
                        .wait_timeout(inbox, left)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
            };
        }
        self.set_activity(&mut inbox, Some(Activity::Busy));
    }

    /// The worker has ended: it gets no more mail.
    fn end(&self) {
        self.ended.store(true, Ordering::Release);
        if self.turns {
            drop(self.pool.turns.remove(self.number));
            return;
        }
        let left = {
            let mut inbox = self.inbox();
            self.set_activity(&mut inbox, None);
            (std::mem::take(&mut inbox.mail), inbox.awaited.take())
        };
        drop(left);
        self.tell_page();
    }

    /// Wakes the worker after a change that is not in the inbox.
    fn wake(&self) {
        // With the lock, so that the worker is before its test or waits.
        drop(self.inbox());
        self.ready.notify_one();
    }
}

impl WorkerHandle for Control {
    fn terminate(&self) {
        if self.stopped() {
            return;
        }
        self.stop.terminate_always();
        self.pool.forget(self.number);
        if self.turns {
            self.pool.turns.terminate(self.number);
        } else {
            self.wake();
        }
    }

    fn release(&self) {
        if self.turns {
            self.pool.turns.release(self.number);
            return;
        }
        {
            let mut inbox = self.inbox();
            inbox.released = true;
            if inbox.activity.is_some() {
                // It looks whether it can end.
                self.set_activity(&mut inbox, Some(Activity::Busy));
            }
        }
        self.ready.notify_one();
    }

    fn ended(&self) -> bool {
        self.stopped() || self.ended.load(Ordering::Acquire)
    }
}

/// The end of a worker, also one that never ran: its drop. The thread drops it after the
/// runtime.
pub(super) struct Ending(pub(super) Arc<Control>);

impl Drop for Ending {
    fn drop(&mut self) {
        self.0.end();
    }
}
