//! The Pointer Lock API in the page (ADR 0062;
//! <https://www.w3.org/TR/pointerlock-2/>): the steps that apply the queued
//! requests and exits in the rendering update, the host interface, and the
//! relative motion of a locked pointer.
//!
//! Scripts queue requests and exits in their document
//! (`document/pointer_lock.rs`). The update applies them in the order of the
//! calls, then settles the promises and fires the events, each event in a
//! task of its own after the promises (measured in Chromium 148 with
//! `tools/probes/pointer-lock.json`: the promise resolves before
//! `pointerlockchange`; a request that passed fires `pointerlockchange` also
//! when the element is the locked one already; a rejected request fires
//! `pointerlockerror`).
//!
//! The host. The engine does not lock the pointer itself: it asks the
//! host. [`PointerLockHost`] says what the host does:
//!
//! - `Grant` (the default; headless runs and tests): the engine grants a
//!   request at once, as headless Chromium does (measured). No cursor is
//!   grabbed: the host sends relative motion with [`Page::pointer_motion`]
//!   (the automation step `lockmove`).
//! - `Ask` (the GUI, step 7b): a request waits until the host answers.
//!   [`Page::pointer_lock_pending`] is true then; the host grabs the cursor
//!   and calls [`Page::pointer_lock_answer`]. While the lock lasts
//!   ([`Page::pointer_lock_active`]) the host sends the motion of the mouse
//!   as [`Page::pointer_motion`] and nothing else of the pointer's position,
//!   and it ends the lock when the page ends it
//!   ([`Page::pointer_lock_wanted`] turns false and
//!   [`Page::pointer_lock_queued`] is false).
//! - `Refuse`: every request rejects (a host that cannot lock the pointer);
//!   the rejection comes in the next rendering update, not in the calling
//!   task.
//!
//! The host ends the lock with [`Page::end_pointer_lock`]: Escape in the
//! window (`by_user`; the key is not given to the page then, as for
//! fullscreen, ADR 0048 section 10) or the loss of the grab. The window
//! losing the focus ends it too ([`Page::set_window_focus`]).
//!
//! While the pointer is locked, the pointer and mouse events go to the locked
//! element with the coordinates of the lock, there are no boundary events
//! and no hover change, clicks and the wheel go to the locked element, and
//! `movementX` and `movementY` are the host's deltas (measured: the target
//! stays the locked element when the motion would leave it).

use swb_layout::Point;
use swb_web::{PointerLockFire, PointerLockRejection, PointerLockSettle};

use super::Page;
use crate::document::pointer_lock::Job;
use swb_dom::NodeId;

/// What the host does with a pointer lock request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerLockHost {
    /// The engine grants the request at once (headless runs, tests).
    #[default]
    Grant,
    /// The host answers with [`Page::pointer_lock_answer`].
    Ask,
    /// The host cannot lock the pointer: every request rejects. The
    /// rejection comes at the next rendering update, not in the calling
    /// task.
    Refuse,
}

/// One result of the steps, delivered in this order.
#[derive(Clone, Copy, Debug)]
enum Out {
    Settle(PointerLockSettle),
    Event(PointerLockFire),
}

impl Out {
    fn settle(id: u64, rejection: Option<PointerLockRejection>) -> Out {
        Out::Settle(PointerLockSettle { id, rejection })
    }

    const CHANGE: Out = Out::Event(PointerLockFire { error: false });
    const ERROR: Out = Out::Event(PointerLockFire { error: true });
}

impl Page {
    /// Sets what the host does with a pointer lock request (see the module
    /// documentation).
    pub fn set_pointer_lock_host(&mut self, host: PointerLockHost) {
        self.input.lock_host = host;
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.pointer_lock.set_host(host);
        }
    }

    /// True if the pointer is locked to an element of the document.
    pub fn pointer_lock_active(&self) -> bool {
        self.locked_target().is_some()
    }

    /// True if a request waits for [`Page::pointer_lock_answer`].
    pub fn pointer_lock_pending(&self) -> bool {
        self.doc
            .as_deref()
            .is_some_and(|d| d.pointer_lock.awaiting().is_some())
    }

    /// True if the page wants the pointer locked: a request waits for the
    /// host, or the lock holds. The host releases its grab when this turns
    /// false.
    pub fn pointer_lock_wanted(&self) -> bool {
        self.pointer_lock_active() || self.pointer_lock_pending()
    }

    /// True if calls of the page or the host's answers wait for the next
    /// rendering update. The host keeps its grab until they are applied:
    /// after `pointer_lock_answer(true)` the lock is not active before the
    /// update, so `pointer_lock_wanted` is false meanwhile.
    pub fn pointer_lock_queued(&self) -> bool {
        self.doc
            .as_deref()
            .is_some_and(|d| d.pointer_lock.has_pending())
    }

    /// The host's answer to a request (the policy [`PointerLockHost::Ask`]):
    /// `granted` locks the pointer; else the promise rejects and a
    /// `pointerlockerror` event follows. Does nothing if no request waits.
    pub fn pointer_lock_answer(&mut self, granted: bool) {
        let Some(doc) = self.doc.as_deref_mut() else {
            return;
        };
        let Some((id, element)) = doc.pointer_lock.awaiting() else {
            return;
        };
        doc.pointer_lock.set_awaiting(None);
        doc.pointer_lock.push_host_job(Job::Answer {
            id,
            element,
            granted,
        });
        self.request_frame();
    }

    /// The host ended the lock: Escape in the window (`by_user`: the next
    /// request needs a transient activation) or the loss of the grab. The
    /// element is no longer locked, and `pointerlockchange` fires in the next
    /// update. A request that waits for the host fails. Returns true if a
    /// lock or a request ended.
    pub fn end_pointer_lock(&mut self, by_user: bool) -> bool {
        let Some(doc) = self.doc.as_deref_mut() else {
            return false;
        };
        if by_user {
            doc.pointer_lock.note_user_exit();
        }
        let had = doc.pointer_lock.queue_end();
        let waiting = doc.pointer_lock.awaiting();
        if let Some((id, _)) = waiting {
            doc.pointer_lock.set_awaiting(None);
            doc.pointer_lock.push_host_job(Job::Fail { id });
        }
        if had || waiting.is_some() {
            self.request_frame();
        }
        had || waiting.is_some()
    }

    /// The relative motion of the mouse while the pointer is locked
    /// (`movementX` and `movementY`, in CSS px): `pointermove` and
    /// `mousemove` at the locked element. Does nothing, and returns false,
    /// without a lock. Returns true if listeners changed the page.
    pub fn pointer_motion(&mut self, dx: f32, dy: f32) -> bool {
        let Some((target, point)) = self.locked_target() else {
            return false;
        };
        if !self.script_input() {
            return false;
        }
        let generation = self.dom_generation();
        let movement = (finite_or_zero(dx), finite_or_zero(dy));
        self.fire_mouse("pointermove", target, point, None, 0, 0, movement);
        self.fire_mouse("mousemove", target, point, None, 0, 0, movement);
        generation != self.dom_generation()
    }

    /// The locked element and the point of its events, if the pointer is
    /// locked to an element that is in the document.
    pub(super) fn locked_target(&self) -> Option<(NodeId, Point)> {
        let doc = self.doc.as_deref()?;
        let element = doc.pointer_lock.element()?;
        doc.dom()
            .is_connected(element)
            .then_some((element, doc.pointer_lock.point))
    }

    /// The point of a pointer input: the lock's while the pointer is locked
    /// (the host's position does not matter then), else `point`.
    pub(super) fn point_while_locked(&self, point: Point) -> Point {
        self.locked_target().map_or(point, |(_, locked)| locked)
    }

    /// True if the next rendering update has pointer lock work: queued
    /// calls, or a locked element that left the document.
    pub(super) fn pointer_lock_due(&self) -> bool {
        self.doc.as_deref().is_some_and(|d| {
            d.pointer_lock.has_pending()
                || (d.pointer_lock.element().is_some() && !d.pointer_lock_element_connected())
        })
    }

    /// The pointer lock steps of the rendering update: the events of the
    /// requests that failed their checks first, then the queued calls in
    /// order, each with its promise and events delivered before the next one
    /// applies (measured: an exit and a request of one task fire
    /// `pointerlockchange` with no element, then resolve the request and
    /// fire it again with the element). True if anything ran.
    pub(super) fn run_pointer_lock_steps(&mut self) -> bool {
        if !self.pointer_lock_due() {
            return false;
        }
        let mut ran = false;
        // The locked element left the document.
        let removed = self.doc.as_deref_mut().is_some_and(|doc| {
            doc.pointer_lock.element().is_some()
                && !doc.pointer_lock_element_connected()
                && doc.pointer_lock.unlock()
        });
        if removed && let Some(doc) = self.doc.as_deref_mut() {
            doc.pointer_lock.note_host_end();
        }
        if removed {
            self.deliver_pointer_lock(vec![Out::CHANGE], &mut 0);
            ran = true;
        }
        let jobs = self
            .doc
            .as_deref_mut()
            .map(|doc| doc.pointer_lock.take())
            .unwrap_or_default();
        // The `pointerlockerror` events of the requests that failed in their
        // task follow the promise of the first call that settles and come
        // before its event (measured: a request, then a request that fails
        // with `InUseAttributeError`: the first promise resolves, the error
        // event fires, `pointerlockchange` fires), else they come last.
        let mut failures = jobs.iter().filter(|job| **job == Job::Failed).count();
        ran |= failures > 0;
        for job in jobs.into_iter().filter(|job| *job != Job::Failed) {
            let outs = self.apply_pointer_lock_job(job);
            ran |= !outs.is_empty();
            self.deliver_pointer_lock(outs, &mut failures);
        }
        self.flush_pointer_lock_errors(&mut failures);
        // A locked pointer changes what the cursor and the hover follow.
        self.request_frame();
        ran
    }

    /// Delivers promises and events in order: the promises that come
    /// together in one task, each event in a task of its own. The `errors`
    /// events of failed requests go out before the first event.
    fn deliver_pointer_lock(&mut self, outs: Vec<Out>, errors: &mut usize) {
        let mut batch: Vec<PointerLockSettle> = Vec::new();
        for out in outs {
            match out {
                Out::Settle(settle) => batch.push(settle),
                Out::Event(event) => {
                    self.settle_pointer_lock(&std::mem::take(&mut batch));
                    self.flush_pointer_lock_errors(errors);
                    self.run_task(|script| script.pointer_lock_events(&[event]));
                }
            }
        }
        self.settle_pointer_lock(&batch);
    }

    /// Fires the `pointerlockerror` events that wait (`errors` of them).
    fn flush_pointer_lock_errors(&mut self, errors: &mut usize) {
        for _ in 0..std::mem::take(errors) {
            self.run_task(|script| script.pointer_lock_events(&[PointerLockFire { error: true }]));
        }
    }

    fn settle_pointer_lock(&mut self, batch: &[PointerLockSettle]) {
        if !batch.is_empty() {
            self.run_task(|script| script.pointer_lock_settle(batch));
        }
    }

    /// Applies one queued call of the document and returns what to deliver.
    fn apply_pointer_lock_job(&mut self, job: Job) -> Vec<Out> {
        let host = self.input.lock_host;
        let point = self.input.pointer.unwrap_or_default();
        let Some(doc) = self.doc.as_deref_mut() else {
            return Vec::new();
        };
        let connected = |doc: &crate::DocumentState, e: NodeId| doc.dom().is_connected(e);
        let mut outs = Vec::new();
        match job {
            Job::Failed => {}
            Job::Relock => {
                if doc.pointer_lock.element().is_some() {
                    outs.push(Out::CHANGE);
                }
            }
            Job::Request {
                id,
                element,
                cancelled,
            } => {
                if cancelled {
                    // The exit that cancelled it follows and fires the event.
                    outs.push(Out::settle(id, None));
                } else if !connected(doc, element) {
                    outs.push(Out::settle(id, Some(PointerLockRejection::NotConnected)));
                    outs.push(Out::ERROR);
                } else {
                    match host {
                        PointerLockHost::Grant => {
                            doc.pointer_lock.lock(element, point);
                            outs.push(Out::settle(id, None));
                            outs.push(Out::CHANGE);
                        }
                        PointerLockHost::Refuse => {
                            outs.push(Out::settle(id, Some(PointerLockRejection::Refused)));
                            outs.push(Out::ERROR);
                        }
                        PointerLockHost::Ask => {
                            doc.pointer_lock.set_awaiting(Some((id, element)));
                        }
                    }
                }
            }
            Job::Exit { event } => {
                // Not measured: an exit while a request waits for the host
                // resolves that request's promise (as the exit of a request
                // that the host has not seen yet does, which is measured).
                if let Some((id, _)) = doc.pointer_lock.awaiting() {
                    doc.pointer_lock.set_awaiting(None);
                    outs.push(Out::settle(id, None));
                }
                if event {
                    outs.push(Out::CHANGE);
                }
            }
            Job::Answer {
                id,
                element,
                granted,
            } => {
                if granted && connected(doc, element) {
                    doc.pointer_lock.lock(element, point);
                    outs.push(Out::settle(id, None));
                    outs.push(Out::CHANGE);
                } else {
                    outs.push(Out::settle(id, Some(PointerLockRejection::Refused)));
                    outs.push(Out::ERROR);
                }
            }
            Job::Fail { id } => {
                outs.push(Out::settle(
                    id,
                    Some(PointerLockRejection::EndedBeforeGrant),
                ));
                outs.push(Out::ERROR);
            }
        }
        outs
    }
}

/// `value`, or 0 for a value that is not finite.
fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}
