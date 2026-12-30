//! The document's side of the Pointer Lock API (ADR 0062;
//! <https://www.w3.org/TR/pointerlock-2/>): the locked element, and the
//! requests and exits that scripts queued and that the page applies in its
//! next rendering update (`page/pointer_lock.rs`).
//!
//! A call checks what Chromium 148 checks in the calling task (measured with
//! `tools/probes/pointer-lock.json`): the element is connected, no other
//! request waits for its answer, the options are supported, and, after the
//! user ended a lock, the window has a transient activation (not measured).
//! A request does not need an activation otherwise and does not consume one.
//! With the host policy "ask" (the GUI) the rules of Pointer Lock 2.0
//! "requestPointerLock" apply instead (not measured, headless Chromium has
//! no host that asks): the window has the focus, and the call has a
//! transient activation unless the document's last lock ended by its own
//! `exitPointerLock()`.
//! The outcome of the checks is stored with the request; the update settles
//! the promise and fires the events in the order of the calls.

use std::collections::HashSet;

use swb_dom::NodeId;
use swb_layout::Point;
use swb_web::{PointerLockCall, PointerLockRejection};

use super::DocumentState;
use crate::PointerLockHost;

/// The most calls of the page that wait in a document: a script that calls
/// `requestPointerLock()` in a loop gets the rest rejected at once. The jobs
/// of the host (`Answer`, `Fail`) and the exits do not count and are never
/// dropped: the host gives one answer per waiting request, and an exit is
/// queued only after a job that is not an exit.
pub(crate) const MAX_PENDING: usize = 256;

/// One queued call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Job {
    /// `requestPointerLock()` of `element` that passed the checks;
    /// `cancelled`: an `exitPointerLock()` followed in the same task (the
    /// promise resolves and no lock starts; measured).
    Request {
        id: u64,
        element: NodeId,
        cancelled: bool,
    },
    /// A request for the element that is locked already: the promise
    /// resolved in its task, and the event fires in the update.
    Relock,
    /// A request that failed the checks of its task: its promise rejected
    /// at once, and the `pointerlockerror` event fires first in the update
    /// (measured: before the events of earlier requests).
    Failed,
    /// `exitPointerLock()`, or the end of the lock by the host: `event`
    /// says that a `pointerlockchange` follows (the document had a locked
    /// element, or a request was cancelled).
    Exit { event: bool },
    /// The host answered the request `id` of `element` (the host policy "ask").
    Answer {
        id: u64,
        element: NodeId,
        granted: bool,
    },
    /// The lock ended before the host answered the request `id`.
    Fail { id: u64 },
}

/// The pointer lock state and the queued calls of a document.
#[derive(Debug, Default)]
pub(crate) struct PointerLockWork {
    next_id: u64,
    /// The calls, in order.
    pending: Vec<Job>,
    /// The locked element, set when the host granted the lock and cleared
    /// at once by `exitPointerLock()` (measured: `pointerLockElement` is null
    /// right after the call, the event comes later).
    element: Option<NodeId>,
    /// Where the pointer was when the lock started, in viewport
    /// coordinates: the position of the events of a locked pointer.
    pub(crate) point: Point,
    /// The request that the host has not answered (the policy "ask").
    awaiting: Option<(u64, NodeId)>,
    /// The user ended the last lock (Escape in the window) and no lock
    /// started since: a request needs a transient activation.
    needs_gesture: bool,
    /// What the host does with a request (set by the page; the rules of the
    /// activation and of the focus depend on it).
    host: PointerLockHost,
    /// The last lock ended by the document's own `exitPointerLock()`, and no
    /// lock started or ended since by other means: with the policy "ask" a
    /// request needs no transient activation then.
    script_released: bool,
}

impl PointerLockWork {
    /// Adds the locked element and those of the waiting calls.
    pub(super) fn add_nodes(&self, nodes: &mut HashSet<NodeId>) {
        nodes.extend(self.element);
        nodes.extend(self.awaiting.map(|(_, element)| element));
        for job in &self.pending {
            if let Job::Request { element, .. } = job {
                nodes.insert(*element);
            }
        }
    }

    /// Tells the document what the host does with a request.
    pub(crate) fn set_host(&mut self, host: PointerLockHost) {
        self.host = host;
    }

    /// The locked element (it may have left the document).
    pub(crate) fn element(&self) -> Option<NodeId> {
        self.element
    }

    /// True if calls wait.
    pub(crate) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Takes the calls.
    pub(crate) fn take(&mut self) -> Vec<Job> {
        std::mem::take(&mut self.pending)
    }

    /// The request that waits for the host's answer.
    pub(crate) fn awaiting(&self) -> Option<(u64, NodeId)> {
        self.awaiting
    }

    /// Records the request that the host has to answer.
    pub(crate) fn set_awaiting(&mut self, request: Option<(u64, NodeId)>) {
        self.awaiting = request;
    }

    /// Locks `element` (the host granted the lock) at `point`.
    pub(crate) fn lock(&mut self, element: NodeId, point: Point) {
        self.element = Some(element);
        self.point = point;
        self.needs_gesture = false;
        self.script_released = false;
    }

    /// Ends the lock; true if there was one.
    pub(crate) fn unlock(&mut self) -> bool {
        self.element.take().is_some()
    }

    /// The lock ended other than by `exitPointerLock()` (the host, or the
    /// locked element left the document): a request needs an activation.
    pub(crate) fn note_host_end(&mut self) {
        self.script_released = false;
    }

    /// The user ended the lock: the next request needs an activation.
    pub(crate) fn note_user_exit(&mut self) {
        self.needs_gesture = true;
    }

    /// Queues the end of the lock by the host or the user. A request that
    /// waits for the host fails instead. True if anything was queued.
    pub(crate) fn queue_end(&mut self) -> bool {
        let had = self.unlock();
        self.cancel_requests();
        if had {
            self.script_released = false;
            self.push_exit();
        }
        had
    }

    /// Marks the queued requests as cancelled.
    fn cancel_requests(&mut self) -> bool {
        let mut any = false;
        for job in &mut self.pending {
            if let Job::Request { cancelled, .. } = job
                && !*cancelled
            {
                *cancelled = true;
                any = true;
            }
        }
        any
    }

    /// True if a request that passed its checks has no result yet.
    fn request_waits(&self) -> bool {
        self.awaiting.is_some()
            || self.pending.iter().any(|job| {
                matches!(
                    job,
                    Job::Request {
                        cancelled: false,
                        ..
                    } | Job::Answer { .. }
                )
            })
    }

    /// Queues a job of the page; false if the queue is full (the jobs of the
    /// host and the exits do not count).
    pub(crate) fn push_job(&mut self, job: Job) -> bool {
        let counted = self
            .pending
            .iter()
            .filter(|j| !matches!(j, Job::Exit { .. } | Job::Answer { .. } | Job::Fail { .. }))
            .count();
        if counted >= MAX_PENDING {
            return false;
        }
        self.pending.push(job);
        true
    }

    /// Queues a job of the host (`Answer`, `Fail`): never dropped. There is
    /// at most one per request that waited for the host.
    pub(crate) fn push_host_job(&mut self, job: Job) {
        self.pending.push(job);
    }

    /// Queues an exit unless the last job is one already (a second exit
    /// would find nothing more to end), so a loop of calls queues one.
    fn push_exit(&mut self) {
        if !matches!(self.pending.last(), Some(Job::Exit { .. })) {
            self.pending.push(Job::Exit { event: true });
        }
    }

    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

impl DocumentState {
    /// `requestPointerLock()` of `element` (Pointer Lock 2.0
    /// "requestPointerLock", the checks of the calling task). `Err`: the
    /// rejection of the promise.
    pub(crate) fn queue_pointer_lock_request(
        &mut self,
        element: NodeId,
        unadjusted: bool,
        now: f64,
    ) -> Result<PointerLockCall, PointerLockRejection> {
        if let Some(why) = self.pointer_lock_request_error(element, unadjusted, now) {
            // A frame document has no steps of its own: no event there.
            if !self.frame {
                self.pointer_lock.push_job(Job::Failed);
            }
            return Err(why);
        }
        if self.pointer_lock.element() == Some(element) {
            return if self.pointer_lock.push_job(Job::Relock) {
                Ok(PointerLockCall::Resolved)
            } else {
                Err(PointerLockRejection::Pending)
            };
        }
        let id = self.pointer_lock.next_id();
        let job = Job::Request {
            id,
            element,
            cancelled: false,
        };
        if self.pointer_lock.push_job(job) {
            Ok(PointerLockCall::Pending(id))
        } else {
            Err(PointerLockRejection::Pending)
        }
    }

    /// `exitPointerLock()`: the document has no locked element at once; the
    /// queued requests are cancelled, and the event follows in the update
    /// (once for the lock and the requests that it ended; measured).
    pub(crate) fn queue_pointer_lock_exit(&mut self) {
        let had = self.pointer_lock.unlock();
        let cancelled = self.pointer_lock.cancel_requests();
        let waiting = self.pointer_lock.awaiting().is_some();
        if had {
            self.pointer_lock.script_released = true;
        }
        if had || cancelled || waiting {
            self.pointer_lock.push_exit();
        }
    }

    /// The checks of a request, in the order of Chromium where it was
    /// measured: not connected, another request waits, unsupported options.
    fn pointer_lock_request_error(
        &self,
        element: NodeId,
        unadjusted: bool,
        now: f64,
    ) -> Option<PointerLockRejection> {
        if self.frame {
            return Some(PointerLockRejection::InFrame);
        }
        // Pointer Lock 2.0 steps 1 and 2 with a host that asks: the window
        // has the focus, and the call has a transient activation unless the
        // last lock ended by `exitPointerLock()`. Not measured.
        let asks = self.pointer_lock.host == PointerLockHost::Ask;
        if asks && self.window_blurred {
            return Some(PointerLockRejection::NotFocused);
        }
        if asks && !self.pointer_lock.script_released && !self.activation_state(now).1 {
            return Some(PointerLockRejection::NeedsGesture);
        }
        let connected = self.dom.element(element).is_some()
            && self.dom.is_connected(element)
            && Self::in_window_document(&self.dom, element);
        if !connected {
            return Some(PointerLockRejection::NotConnected);
        }
        if self.pointer_lock.request_waits() {
            return Some(PointerLockRejection::Pending);
        }
        if unadjusted {
            return Some(PointerLockRejection::Unsupported);
        }
        // The other policies: an activation only after an end by the user.
        if !asks && self.pointer_lock.needs_gesture && !self.activation_state(now).1 {
            return Some(PointerLockRejection::NeedsGesture);
        }
        None
    }

    /// True if the locked element is still in the document.
    pub(crate) fn pointer_lock_element_connected(&self) -> bool {
        self.pointer_lock
            .element()
            .is_some_and(|e| self.dom.is_connected(e))
    }
}

#[cfg(test)]
mod tests {
    use swb_dom::parse_html;

    use super::*;

    fn state_of(html: &str) -> DocumentState {
        crate::document::tests::state(
            parse_html(html),
            None,
            &"https://example.test/".parse().expect("url"),
        )
    }

    #[test]
    fn a_request_needs_a_connected_element_and_no_waiting_request() {
        let mut state = state_of("<div id=a></div><div id=b></div><div id=c></div>");
        let a = state.dom.element_by_id("a").expect("a");
        let b = state.dom.element_by_id("b").expect("b");
        let loose = state.dom.element_by_id("c").expect("c");
        state.dom.remove(loose);
        let first = state.queue_pointer_lock_request(a, false, 0.0);
        let second = state.queue_pointer_lock_request(b, false, 0.0);
        let third = state.queue_pointer_lock_request(loose, false, 0.0);
        assert_eq!(first, Ok(PointerLockCall::Pending(1)));
        assert_eq!(second, Err(PointerLockRejection::Pending));
        assert_eq!(third, Err(PointerLockRejection::NotConnected));
        // Each failure queues its event.
        let jobs = state.pointer_lock.take();
        assert_eq!(jobs.iter().filter(|j| **j == Job::Failed).count(), 2);
    }

    #[test]
    fn unadjusted_motion_is_unsupported_and_an_activation_comes_after_a_user_exit() {
        let mut state = state_of("<div id=a></div>");
        let a = state.dom.element_by_id("a").expect("a");
        assert_eq!(
            state.queue_pointer_lock_request(a, true, 0.0),
            Err(PointerLockRejection::Unsupported)
        );
        state.pointer_lock.note_user_exit();
        assert_eq!(
            state.queue_pointer_lock_request(a, false, 0.0),
            Err(PointerLockRejection::NeedsGesture)
        );
        state.note_user_activation(10.0, state.activations.note());
        assert!(state.queue_pointer_lock_request(a, false, 20.0).is_ok());
        // The activation stays: a request does not consume it.
        assert_eq!(state.activation_state(20.0), (true, true));
    }

    #[test]
    fn an_exit_cancels_the_requests_of_its_task_and_the_queue_is_bounded() {
        let mut state = state_of("<div id=a></div>");
        let a = state.dom.element_by_id("a").expect("a");
        state
            .queue_pointer_lock_request(a, false, 0.0)
            .expect("queued");
        state.queue_pointer_lock_exit();
        let jobs = state.pointer_lock.take();
        assert!(matches!(
            jobs[0],
            Job::Request {
                cancelled: true,
                ..
            }
        ));
        assert_eq!(jobs[1], Job::Exit { event: true });
        // An exit without a lock or a request queues nothing.
        state.queue_pointer_lock_exit();
        assert!(!state.pointer_lock.has_pending());
        for _ in 0..MAX_PENDING {
            state.pointer_lock.push_job(Job::Failed);
        }
        assert!(state.queue_pointer_lock_request(a, false, 0.0).is_err());
    }

    /// A queue that the page's failed calls filled still takes the jobs of the
    /// host, and a loop of exits queues one job.
    #[test]
    fn host_jobs_and_exits_are_never_dropped() {
        let mut state = state_of("<div id=a></div>");
        let a = state.dom.element_by_id("a").expect("a");
        for _ in 0..MAX_PENDING {
            assert!(state.pointer_lock.push_job(Job::Failed));
        }
        assert!(!state.pointer_lock.push_job(Job::Failed));
        state.pointer_lock.push_host_job(Job::Fail { id: 1 });
        state.pointer_lock.push_host_job(Job::Answer {
            id: 2,
            element: a,
            granted: true,
        });
        state.pointer_lock.set_awaiting(Some((3, a)));
        for _ in 0..1000 {
            state.queue_pointer_lock_exit();
        }
        let jobs = state.pointer_lock.take();
        assert_eq!(jobs.len(), MAX_PENDING + 3);
        assert!(matches!(jobs[MAX_PENDING], Job::Fail { id: 1 }));
        assert_eq!(jobs[MAX_PENDING + 2], Job::Exit { event: true });
    }

    fn asking(html: &str) -> (DocumentState, NodeId) {
        let mut state = state_of(html);
        state.pointer_lock.set_host(PointerLockHost::Ask);
        let a = state.dom.element_by_id("a").expect("a");
        (state, a)
    }

    #[test]
    fn a_host_that_asks_needs_an_activation_and_the_focus() {
        let (mut state, a) = asking("<div id=a></div>");
        // No activation: rejected, in every state of the document.
        assert_eq!(
            state.queue_pointer_lock_request(a, false, 0.0),
            Err(PointerLockRejection::NeedsGesture)
        );
        state.note_user_activation(10.0, state.activations.note());
        assert_eq!(
            state.queue_pointer_lock_request(a, false, 20.0),
            Ok(PointerLockCall::Pending(1))
        );
        // The window without the focus rejects, activation or not.
        state.pointer_lock.take();
        state.pointer_lock.set_awaiting(None);
        state.window_blurred = true;
        assert_eq!(
            state.queue_pointer_lock_request(a, false, 20.0),
            Err(PointerLockRejection::NotFocused)
        );
    }

    #[test]
    fn with_a_host_that_asks_only_a_script_exit_waives_the_activation() {
        let (mut state, a) = asking("<div id=a></div>");
        // A granted lock that the document's own exit released.
        state.pointer_lock.lock(a, Point::default());
        state.queue_pointer_lock_exit();
        assert!(state.queue_pointer_lock_request(a, false, 0.0).is_ok());
        state.pointer_lock.take();
        state.pointer_lock.set_awaiting(None);
        // A lock that the host (Escape, a lost grab) ended: needs it again.
        state.pointer_lock.lock(a, Point::default());
        assert!(state.pointer_lock.queue_end());
        assert_eq!(
            state.queue_pointer_lock_request(a, false, 0.0),
            Err(PointerLockRejection::NeedsGesture)
        );
        // A lock that ended because its element left the document.
        state.pointer_lock.lock(a, Point::default());
        state.queue_pointer_lock_exit();
        state.pointer_lock.note_host_end();
        assert_eq!(
            state.queue_pointer_lock_request(a, false, 0.0),
            Err(PointerLockRejection::NeedsGesture)
        );
        // The default host policy keeps the measured rule: no activation.
        let mut headless = state_of("<div id=a></div>");
        let a = headless.dom.element_by_id("a").expect("a");
        assert!(headless.queue_pointer_lock_request(a, false, 0.0).is_ok());
    }
}
