//! [`Prepare`]: work with a response before its request completes (ADR 0188).
//!
//! The decode of an image takes 10 to 100 ms and more. On the thread of the page it
//! stops scrolling and input. A request can name such work ([`Request::prepare`]): the
//! loader does it on threads of its own when the response is there, and the
//! [`Completion`] carries the result. The page sees a load that took a little longer,
//! so no order of events depends on it.
//!
//! - The threads start with the first such request. They are not those of the network,
//!   so that a page with many images goes on with its downloads, and they are fewer than
//!   the cores of the machine ([`threads`]), so that the page can draw meanwhile.
//! - The work gets successful fetches only (any HTTP status). It can decline (`None`);
//!   the owner then does it itself.
//! - The work of a load that was cancelled ([`Loader::cancel_all`](super::Loader::cancel_all),
//!   [`Loader::cancel_client`](super::Loader::cancel_client)) is left out if it has not
//!   begun.

use std::any::Any;
use std::collections::VecDeque;
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;

use log::{error, warn};

use super::{ClientId, Completion, Owner, Shared};
use crate::response::Response;

/// What a [`Prepare`] made of a response.
pub type Prepared = Box<dyn Any + Send + Sync>;

type Work = dyn Fn(&Response) -> Option<Prepared> + Send + Sync;

/// Work with a response on a thread of the loader: see the module comment.
#[derive(Clone)]
pub struct Prepare(Arc<Work>);

impl Prepare {
    /// `work` may run on any thread.
    pub fn new(work: impl Fn(&Response) -> Option<Prepared> + Send + Sync + 'static) -> Prepare {
        Prepare(Arc::new(work))
    }

    /// Does the work with `response` on this thread.
    pub fn run_now(&self, response: &Response) -> Option<Prepared> {
        (self.0)(response)
    }

    /// Does the work for `completion`. A panic is a bug in the work; the completion then
    /// arrives as without it.
    fn run(&self, completion: &mut Completion) {
        let Ok(response) = &completion.result else {
            return;
        };
        match panic::catch_unwind(AssertUnwindSafe(|| self.run_now(response))) {
            Ok(prepared) => completion.prepared = prepared,
            Err(_) => warn!(
                "the work with the response of request {} panicked",
                completion.id
            ),
        }
    }
}

impl fmt::Debug for Prepare {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Prepare")
    }
}

/// The same work, not work that does the same (a [`Request`](crate::Request) is compared
/// by value otherwise).
impl PartialEq for Prepare {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Prepare {}

/// The stack of a thread that prepares responses: that of the main thread on Linux, where
/// the decoders ran before.
const STACK: usize = 8 << 20;

/// The number of threads that prepare responses: half of the cores, at most 4.
pub(super) fn threads() -> usize {
    thread::available_parallelism().map_or(1, |cores| (cores.get() / 2).clamp(1, 4))
}

/// A completion that waits for its work.
pub(super) struct Unprepared {
    pub(super) owner: Owner,
    pub(super) completion: Completion,
    /// `None` after a cancellation.
    pub(super) prepare: Option<Prepare>,
    /// The generation of the job (`Shared::generation`).
    pub(super) generation: u64,
}

/// The queue and the threads.
#[derive(Default)]
pub(super) struct PreparePool {
    queue: Mutex<Queue>,
    /// The queue got work or closed.
    news: Condvar,
    start: OnceLock<()>,
    started: AtomicUsize,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Unprepared>,
    /// The loader went.
    closed: bool,
}

impl PreparePool {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The loader goes: the threads take what is in the queue and end.
    pub(super) fn close(&self) {
        self.queue().closed = true;
        self.news.notify_all();
    }

    /// Nobody waits for the requests of `client`: their completions need no work.
    pub(super) fn cancel_client(&self, client: ClientId) {
        for unprepared in &mut self.queue().waiting {
            if unprepared.completion.client == client {
                unprepared.prepare = None;
            }
        }
    }

    /// The number of completions that no thread has taken.
    #[cfg(test)]
    pub(super) fn waiting(&self) -> usize {
        self.queue().waiting.len()
    }

    /// Queues `unprepared`; gives it back if no thread will take it.
    fn send(&self, unprepared: Unprepared) -> Result<(), Box<Unprepared>> {
        let mut queue = self.queue();
        if queue.closed || self.started.load(Ordering::Relaxed) == 0 {
            return Err(Box::new(unprepared));
        }
        queue.waiting.push_back(unprepared);
        self.news.notify_one();
        Ok(())
    }

    /// Waits for the next work; `None` after the end of the queue.
    fn next(&self) -> Option<Unprepared> {
        let mut queue = self
            .news
            .wait_while(self.queue(), |queue| {
                queue.waiting.is_empty() && !queue.closed
            })
            .unwrap_or_else(PoisonError::into_inner);
        queue.waiting.pop_front()
    }
}

impl Shared {
    /// Completes a request after its work, if it has any. Without a thread for the work
    /// the completion arrives as it is.
    pub(super) fn prepare_and_complete(
        self: &Arc<Self>,
        owner: Owner,
        completion: Completion,
        prepare: Option<Prepare>,
        generation: u64,
    ) {
        if prepare.is_none() || completion.result.is_err() {
            self.complete_request(&owner, completion);
            return;
        }
        self.preparing.start.get_or_init(|| {
            for index in 0..threads() {
                self.start_preparing(index);
            }
        });
        let unprepared = Unprepared {
            owner,
            completion,
            prepare,
            generation,
        };
        if let Err(back) = self.preparing.send(unprepared) {
            let Unprepared {
                owner, completion, ..
            } = *back;
            self.complete_request(&owner, completion);
        }
    }

    fn start_preparing(self: &Arc<Self>, index: usize) {
        let shared = Arc::clone(self);
        let thread = thread::Builder::new()
            .name(format!("swb-prepare-{index}"))
            .stack_size(STACK);
        match thread.spawn(move || shared.prepare_responses()) {
            Ok(_) => {
                self.preparing.started.fetch_add(1, Ordering::Relaxed);
            }
            Err(error) => error!("cannot start a thread that prepares responses: {error}"),
        }
    }

    /// The loop of one thread.
    fn prepare_responses(&self) {
        while let Some(Unprepared {
            owner,
            mut completion,
            prepare,
            generation,
        }) = self.preparing.next()
        {
            if let Some(prepare) = prepare
                && self.is_wanted(&owner, generation)
            {
                prepare.run(&mut completion);
            }
            self.complete_request(&owner, completion);
        }
    }
}
