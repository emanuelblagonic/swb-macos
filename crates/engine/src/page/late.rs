//! Late completions: the slow replay in page time (M15 step 6b, ADR 0048
//! "Implementation notes (M15 step 6b)").
//!
//! A slow replay rule (`swb_net::SlowRules`, `--replay-slow`) makes the
//! answer of a request late. The loader's thread answers at once and marks
//! the completion with how late it is (`Completion::late`); the page holds
//! it here until its clock has passed that time since it got the
//! completion, then handles it as if it had just arrived (the held
//! completions of `completions.rs` come after). The page thread never
//! sleeps, and no thread waits:
//!
//! - In real time the next task time includes the due time of the oldest
//!   late completion, so the loops wake for it as for a timer.
//! - In virtual time the delay counts in page time: the clock jumps to the
//!   due time when nothing else can happen, that is when every request of
//!   the loader has completed and only late completions wait
//!   ([`Page::late_wait`]). A delay of 6 s is 6 s of the page's
//!   clock (`performance.now`, timers), and the test takes no real time.
//!   Time while the request was in flight counts as none: the clock does not
//!   jump while a request that is not late is pending.
//!
//! The time is counted from the arrival of the completion at the page, not
//! from the start of the request: in virtual time the two are the same
//! page time (the clock does not jump while a request is in flight, except
//! to a frame that held completions wait for, `completions.rs`), in real
//! time the fetch of a replay takes under a millisecond.
//!
//! A `stall` rule's completion is held for ever and does not count as work
//! for idleness or for the time jump: the request stays pending, as in
//! Chromium, where the answer never comes.
//!
//! A completion of a request that the page no longer waits for (script
//! aborted it, the page stopped, the document went) is dropped as soon as the
//! loader has counted a cancel call ([`Page::purge_late`]), so it neither
//! moves the clock nor keeps its body. A frame that waits for a late
//! completion of its own does not stop the clock ([`LateWait`]).
//!
//! Cost: one comparison per pump when nothing is late; a list insert per
//! late completion; one atomic read per pump while the list is not empty,
//! and a scan of the list after a cancel call. The list holds at most the
//! requests in flight (each holds its response body, counted in the page's
//! budgets).

use std::time::Duration;

use swb_net::{ClientId, Completion, Late, RequestId};

use super::Page;
use crate::frames::FrameId;

/// How long the loops wait for a completion while late completions wait for the
/// loader's count of requests ([`Page::late_waits_for_the_count`]).
pub(super) const LATE_POLL: Duration = Duration::from_millis(2);

/// The late completions of the page, by due time.
#[derive(Debug, Default)]
pub(super) struct LateCompletions {
    /// Page time (ms) and completion, by time then request id; the
    /// completions of `stall` rules (time `f64::INFINITY`) are last.
    waiting: Vec<(f64, Completion)>,
    /// [`swb_net::Loader::cancellations`] at the last purge, or at the last
    /// insert into an empty list.
    seen_cancellations: u64,
}

impl LateCompletions {
    /// Adds `completion`, due at `due`.
    fn insert(&mut self, due: f64, completion: Completion) {
        let key = (due, completion.id);
        let at = self
            .waiting
            .partition_point(|(time, held)| (*time, held.id) <= key);
        self.waiting.insert(at, (due, completion));
    }

    /// The earliest finite due time.
    fn next_due(&self) -> Option<f64> {
        self.waiting
            .first()
            .map(|(due, _)| *due)
            .filter(|due| due.is_finite())
    }

    /// Takes the completions due at `now` or before, in order.
    fn take_due(&mut self, now: f64) -> Vec<Completion> {
        let end = self.waiting.partition_point(|(due, _)| *due <= now);
        self.waiting
            .drain(..end)
            .map(|(_, completion)| completion)
            .collect()
    }
}

impl Page {
    /// True if the page still waits for the answer of request `id` of
    /// client `client`: the same places that [`Page::handle_completion`]
    /// looks in. A request that script cancelled (`xhr.abort()`, an
    /// `AbortController`), that `stop` or a navigation cancelled, or whose
    /// document is gone, is not awaited. While a runtime lends the state
    /// everything counts as awaited.
    fn is_awaited(&self, id: RequestId, client: ClientId) -> bool {
        self.lent
            || self.document_request == Some(id)
            || self.frames.frame_of_request(id).is_some()
            || self.frames.by_client(client).is_some()
            || self.doc.as_deref().is_some_and(|doc| {
                doc.is_awaited_api_fetch(id) || doc.requests.pending.contains_key(&id)
            })
    }

    /// Drops the late completions that the page no longer waits for, when
    /// the loader had a cancellation since the last look (a cancel of the
    /// page, of its documents or of a script; the cost is one atomic read
    /// per call, a scan of the list only after a cancellation). A dropped
    /// completion goes through [`Page::handle_completion`], which ignores
    /// it (a call that script aborted still frees its place in the queue of
    /// the document's fetches) and releases its body.
    pub(super) fn purge_late(&mut self) {
        if self.lent {
            return;
        }
        let cancellations = self.loader.cancellations();
        if self.late.waiting.is_empty() {
            self.late.seen_cancellations = cancellations;
            return;
        }
        if cancellations == self.late.seen_cancellations {
            return;
        }
        self.late.seen_cancellations = cancellations;
        let waiting = std::mem::take(&mut self.late.waiting);
        let (keep, stale): (Vec<_>, Vec<_>) = waiting
            .into_iter()
            .partition(|(_, held)| self.is_awaited(held.id, held.client));
        self.late.waiting = keep;
        for (_, completion) in stale {
            self.handle_completion(completion);
        }
    }

    /// Holds the completion that a slow replay rule made late. One that the
    /// page no longer waits for (its request was cancelled while the
    /// response came) is not held.
    pub(super) fn hold_late(&mut self, completion: Completion, late: Late) {
        self.purge_late();
        if !self.is_awaited(completion.id, completion.client) {
            self.handle_completion(completion);
            return;
        }
        if self.late.waiting.is_empty() {
            // The check above is the latest reading.
            self.late.seen_cancellations = self.loader.cancellations();
        }
        let due = match late {
            Late::After(delay) => self.clock.now() + delay.as_secs_f64() * 1000.0,
            Late::Never => f64::INFINITY,
        };
        self.late.insert(due, completion);
    }

    /// The page time of the earliest late completion that will come.
    pub(super) fn late_next_due(&self) -> Option<f64> {
        self.late.next_due()
    }

    /// True if a late completion that will come waits (not one that never
    /// comes).
    pub(super) fn has_late(&self) -> bool {
        self.late.next_due().is_some()
    }

    /// Handles the late completions that are due, in order. Returns true if
    /// one changed something.
    pub(super) fn release_due_late(&mut self) -> bool {
        if self.lent {
            return false;
        }
        self.purge_late();
        if self.late.waiting.is_empty() {
            return false;
        }
        let mut changed = false;
        for completion in self.late.take_due(self.clock.now()) {
            changed |= self.accept_ready_completion(completion);
        }
        changed
    }

    /// Whether, in virtual time, the page waits for nothing but late
    /// completions: every request of the loader has completed and no
    /// completion is queued, so the clock may jump to the next due time
    /// without a request that is in flight arriving "late". It reads the
    /// loader's count first and the channel after, so that a completion
    /// that came in between is handled and reported as
    /// [`LateWait::Arrived`] (the caller then runs its loop again).
    pub(super) fn late_wait(&mut self) -> LateWait {
        self.purge_late();
        if !self.clock.is_virtual()
            || self.late.waiting.is_empty()
            || self.lent
            || self.loader.unsent_requests() != 0
        {
            return LateWait::No;
        }
        let mut arrived = false;
        while let Some(completion) = self.loader.try_recv() {
            self.accept_completion(completion);
            arrived = true;
        }
        if arrived {
            LateWait::Arrived
        } else if self.media_pending() || self.frames_busy_apart_from_late() {
            LateWait::No
        } else {
            LateWait::Only
        }
    }

    /// True if [`Page::late_wait`] can change without a completion: a worker of
    /// the loader sends a completion first and counts it as sent after, so the
    /// page can read the last completion and still see its request in the
    /// count. The loop must look again soon then, not wait for a completion
    /// that never comes.
    pub(super) fn late_waits_for_the_count(&self) -> bool {
        self.clock.is_virtual() && !self.late.waiting.is_empty()
    }

    /// [`Page::frames_busy`] without the frames that wait for a late
    /// completion (their own document or a subresource of it). At the call
    /// of [`Page::late_wait`] every request of the loader has completed, so
    /// a loading frame waits for something else exactly when none of its
    /// requests is in the late list.
    fn frames_busy_apart_from_late(&self) -> bool {
        if !self.frame_navigations.is_empty() {
            return true;
        }
        let late_frames: Vec<FrameId> = self
            .late
            .waiting
            .iter()
            .filter_map(|(_, held)| {
                self.frames
                    .frame_of_request(held.id)
                    .or_else(|| self.frames.by_client(held.client))
            })
            .collect();
        self.frames
            .tree_order()
            .into_iter()
            .skip(1)
            .any(|id| self.frame_is_loading(id) && !late_frames.contains(&id))
    }
}

/// The answer of [`Page::late_wait`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LateWait {
    /// Something else is pending, or the clock is real.
    No,
    /// A completion came while the loader was asked; it was handled.
    Arrived,
    /// Only late completions are pending.
    Only,
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use swb_net::{Completion, Late, NetError};

    use super::LateCompletions;

    fn completion(id: u64) -> Completion {
        Completion {
            id,
            client: 0,
            result: Err(NetError::Aborted),
            kind: swb_net::ResponseKind::Basic,
            reservation: None,
            late: Some(Late::After(Duration::ZERO)),
            timing: None,
            followed: false,
            prepared: None,
        }
    }

    #[test]
    fn completions_come_due_by_time_then_id_and_a_stall_never() {
        let mut late = LateCompletions::default();
        late.insert(30.0, completion(1));
        late.insert(f64::INFINITY, completion(2));
        late.insert(10.0, completion(5));
        late.insert(10.0, completion(3));
        assert_eq!(late.next_due(), Some(10.0));
        let ids = |list: Vec<Completion>| list.into_iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(ids(late.take_due(9.9)), Vec::<u64>::new());
        assert_eq!(ids(late.take_due(10.0)), vec![3, 5]);
        assert_eq!(late.next_due(), Some(30.0));
        assert_eq!(ids(late.take_due(1e12)), vec![1]);
        // Only the stalled one is left: nothing will come.
        assert_eq!(late.next_due(), None);
        assert_eq!(late.waiting.len(), 1);
    }
}
