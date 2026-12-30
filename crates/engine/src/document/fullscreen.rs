//! The document's side of the Fullscreen API (ADR 0048 section 10;
//! <https://fullscreen.spec.whatwg.org/>): the requests and exits that
//! scripts queued and that the page applies at the next rendering update
//! (`page/fullscreen.rs`).
//!
//! A call checks what the specification checks in the calling task: the
//! element is connected, the document is allowed to use fullscreen, and the
//! window has a transient activation, which the request then consumes
//! (measured in Chromium 148: `isActive` is false right after a request, and
//! a second request without a new activation rejects). The outcome of the
//! checks is stored with the request; the update settles the promise.

use std::collections::HashSet;

use swb_dom::{Document, NodeId};
use swb_web::FullscreenRejection;

use super::DocumentState;

/// The most requests and exits that wait in a document: a script that calls
/// `requestFullscreen()` in a loop gets the rest rejected at once.
pub(crate) const MAX_PENDING: usize = 256;

/// One queued call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Job {
    /// `requestFullscreen()` of `element`; `error`: the checks failed.
    Request {
        element: NodeId,
        webkit: bool,
        error: Option<FullscreenRejection>,
    },
    /// `exitFullscreen()`.
    Exit {
        webkit: bool,
        error: Option<FullscreenRejection>,
    },
}

/// The queued calls of a document and the numbers of their promises.
#[derive(Debug, Default)]
pub(crate) struct FullscreenWork {
    next_id: u64,
    /// The calls, in order, with the engine's number of each.
    pending: Vec<(u64, Job)>,
}

impl FullscreenWork {
    /// Adds the elements of the waiting calls.
    pub(super) fn add_nodes(&self, nodes: &mut HashSet<NodeId>) {
        for (_, job) in &self.pending {
            if let Job::Request { element, .. } = job {
                nodes.insert(*element);
            }
        }
    }

    /// True if calls wait.
    pub(crate) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Takes the calls.
    pub(crate) fn take(&mut self) -> Vec<(u64, Job)> {
        std::mem::take(&mut self.pending)
    }

    /// Takes the calls whose checks failed in the calling task, in order.
    /// The page settles them at the start of the next rendering update,
    /// before it applies the others (measured in Chromium 148: a
    /// `fullscreenerror` of a failed request comes before the
    /// `fullscreenchange` of a request of the same task that passed, and
    /// sees the state from before it).
    pub(crate) fn take_failed(&mut self) -> Vec<(u64, Job)> {
        let (failed, rest) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|(_, job)| match job {
                Job::Request { error, .. } | Job::Exit { error, .. } => error.is_some(),
            });
        self.pending = rest;
        failed
    }

    /// The user left fullscreen (Escape): the requests that wait fail, as
    /// if their checks had (no measurement is possible for this race: a
    /// real request settles at the next rendering update, the key arrives in
    /// another task). Their promises reject and their entries are freed at
    /// the next update.
    pub(crate) fn fail_requests(&mut self) {
        for (_, job) in &mut self.pending {
            if let Job::Request { error, .. } = job
                && error.is_none()
            {
                *error = Some(FullscreenRejection::Permissions);
            }
        }
    }

    fn push(&mut self, job: Job) -> Option<u64> {
        if self.pending.len() >= MAX_PENDING {
            return None;
        }
        self.next_id += 1;
        self.pending.push((self.next_id, job));
        Some(self.next_id)
    }
}

impl DocumentState {
    /// `requestFullscreen()` of `element` (Fullscreen "request fullscreen",
    /// the checks of the calling task). `None`: too many calls wait.
    pub(crate) fn queue_fullscreen_request(
        &mut self,
        element: NodeId,
        webkit: bool,
        now: f64,
    ) -> Option<u64> {
        let error = self.fullscreen_request_error(element, now);
        self.fullscreen.push(Job::Request {
            element,
            webkit,
            error,
        })
    }

    /// `exitFullscreen()`.
    pub(crate) fn queue_fullscreen_exit(&mut self, webkit: bool) -> Option<u64> {
        let error = (!self.dom.has_fullscreen()).then_some(FullscreenRejection::NotActive);
        self.fullscreen.push(Job::Exit { webkit, error })
    }

    /// The checks of a request, in the order of Chromium (measured: a
    /// detached element does not consume the activation).
    fn fullscreen_request_error(
        &mut self,
        element: NodeId,
        now: f64,
    ) -> Option<FullscreenRejection> {
        let connected = self.dom.element(element).is_some()
            && self.dom.is_connected(element)
            && Self::in_window_document(&self.dom, element);
        if !connected {
            return Some(FullscreenRejection::NotConnected);
        }
        if !self.fullscreen_allowed || self.retired {
            return Some(FullscreenRejection::Permissions);
        }
        if !self.activation_state(now).1 {
            return Some(FullscreenRejection::Permissions);
        }
        // HTML "consume user activation": every window of the page's tree
        // loses the transient activation now, in this task (measured:
        // `tools/probes/fullscreen-frames.json`, a request in a frame and one
        // in its parent in one task: the second rejects whichever it is, and
        // `navigator.userActivation.isActive` is false in both windows). The
        // sticky activation stays.
        self.activations.consume();
        None
    }

    /// True if `element` belongs to the window's document (not to a document
    /// made by script, or to template contents).
    pub(super) fn in_window_document(dom: &Document, element: NodeId) -> bool {
        dom.node_document(element) == NodeId::DOCUMENT
    }

    /// Sets `display-mode: fullscreen` for the document's media queries. The
    /// styles are computed again only if a condition of the document tests
    /// `display-mode`.
    pub(crate) fn set_display_fullscreen(&mut self, on: bool) {
        if self.display_fullscreen == on {
            return;
        }
        self.display_fullscreen = on;
        if self
            .stylist
            .as_ref()
            .is_some_and(swb_style::Stylist::uses_display_mode)
        {
            self.invalidate_styles();
        }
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
    fn a_request_needs_the_activation_and_consumes_it() {
        let mut state = state_of("<div id=a></div>");
        let a = state.dom.element_by_id("a").expect("a");
        // No activation: the checks fail.
        let first = state
            .queue_fullscreen_request(a, false, 0.0)
            .expect("queued");
        state.note_user_activation(10.0, state.activations.note());
        let second = state
            .queue_fullscreen_request(a, false, 20.0)
            .expect("queued");
        let third = state
            .queue_fullscreen_request(a, false, 20.0)
            .expect("queued");
        assert_eq!(state.activation_state(20.0), (true, false));
        let jobs = state.fullscreen.take();
        let errors: Vec<_> = jobs
            .iter()
            .map(|(id, job)| match job {
                Job::Request { error, .. } => (*id, *error),
                Job::Exit { .. } => unreachable!(),
            })
            .collect();
        assert_eq!(
            errors,
            vec![
                (first, Some(FullscreenRejection::Permissions)),
                (second, None),
                (third, Some(FullscreenRejection::Permissions)),
            ]
        );
        // A new activation comes back.
        state.note_user_activation(30.0, state.activations.note());
        assert_eq!(state.activation_state(30.0), (true, true));
        // The activation expires after five seconds of page time.
        let late = state
            .queue_fullscreen_request(a, false, 5031.0)
            .expect("queued");
        let jobs = state.fullscreen.take();
        assert_eq!(
            jobs.last().map(|j| j.0),
            Some(late),
            "the late request is queued"
        );
        assert!(matches!(
            jobs.last().map(|j| j.1),
            Some(Job::Request {
                error: Some(FullscreenRejection::Permissions),
                ..
            })
        ));
    }

    #[test]
    fn a_detached_element_does_not_consume() {
        let mut state = state_of("<div id=a></div>");
        state.note_user_activation(0.0, state.activations.note());
        let a = state.dom.element_by_id("a").expect("a");
        state.dom.remove(a);
        state
            .queue_fullscreen_request(a, false, 1.0)
            .expect("queued");
        assert_eq!(state.activation_state(1.0), (true, true));
        let jobs = state.fullscreen.take();
        assert!(matches!(
            jobs[0].1,
            Job::Request {
                error: Some(FullscreenRejection::NotConnected),
                ..
            }
        ));
    }

    #[test]
    fn an_exit_without_fullscreen_fails_and_the_queue_is_bounded() {
        let mut state = state_of("<div id=a></div>");
        let id = state.queue_fullscreen_exit(false).expect("queued");
        assert_eq!(
            state.fullscreen.take(),
            vec![(
                id,
                Job::Exit {
                    webkit: false,
                    error: Some(FullscreenRejection::NotActive)
                }
            )]
        );
        for _ in 0..MAX_PENDING {
            assert!(state.queue_fullscreen_exit(false).is_some());
        }
        assert_eq!(state.queue_fullscreen_exit(false), None);
    }
}
