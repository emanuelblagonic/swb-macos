//! The load state of frames and the refresh of frame documents (ADR 0031
//! sections 2 and 4): the completion of a frame document's requests, the
//! declarative refresh (`<meta http-equiv=refresh>`), when a frame has
//! loaded, when the frames delay the page's `load` event, and the `load`
//! event at the container. `frames.rs` has the frame tree, `frame_commit.rs`
//! the arrival of documents.

use swb_dom::NodeId;
use swb_net::Url;
use swb_web::{DispatchTarget, ScriptRuntime, TrustedEvent};

use super::{HistoryHandling, Page};
use crate::document::DocumentState;
use crate::document::frames::DueRefresh;
use crate::frames::{FrameId, FrameScript, MAX_NAVIGATIONS};
use crate::resources::Pending;

impl Page {
    /// Hands a completion of a request of frame `id`'s document to it. Its
    /// scripts and events follow, as for the top-level document.
    pub(super) fn frame_completion(
        &mut self,
        id: FrameId,
        completion: swb_net::Completion,
    ) -> bool {
        let Some(frame) = self.frames.get_mut(id) else {
            return false;
        };
        let Some(doc) = frame.doc.as_deref_mut() else {
            return false;
        };
        if doc.is_api_fetch(completion.id) {
            doc.api_fetch_completed(
                completion.id,
                completion.result,
                completion.kind,
                completion.reservation,
                completion.timing,
                completion.followed,
            );
            self.deliver_api_fetches_in(id);
            return true;
        }
        let Some(pending) = doc.requests.pending.remove(&completion.id) else {
            return false;
        };
        let sheet = matches!(pending, Pending::Stylesheet { .. } | Pending::Import { .. });
        doc.note_resource_end(completion.id, completion.timing, completion.followed);
        doc.with_own_fonts(&mut self.fonts, |doc, fonts| {
            doc.handle_completion(
                pending,
                completion.result,
                completion.kind,
                completion.prepared,
                fonts,
            );
        });
        self.deliver_resource_entries(id);
        self.deliver_element_events_in(id);
        self.deliver_font_events_in(id);
        self.deliver_scripts_in(id, sheet);
        true
    }

    // ----- The declarative refresh -----

    /// Notes the declarative refresh of the page's document, which has
    /// loaded: the delay starts now.
    pub(super) fn note_page_refresh(&mut self) {
        // A listener of `load` may have started another navigation.
        if self.pending.is_some() {
            return;
        }
        let now = self.clock.now();
        let refresh = self
            .doc
            .as_deref_mut()
            .and_then(|doc| doc.start_refresh(now, None));
        self.frames.top_mut().refresh = refresh;
    }

    /// Arms the timers of the refreshes that scripts made by inserting or changing a `meta`
    /// element. The earlier of two timers wins; the other goes with the navigation.
    fn arm_script_refreshes(&mut self) {
        let now = self.clock.now();
        // A pending navigation of the page ends its refresh.
        if self.pending.is_none() {
            self.arm_script_refresh(FrameId::TOP, now);
        }
        if self.frames.count() == 0 {
            return;
        }
        for id in self.frames.tree_order() {
            if id != FrameId::TOP {
                self.arm_script_refresh(id, now);
            }
        }
    }

    /// Arms the refresh that a script made in the document of frame `id`, if it is due
    /// before the frame's timer.
    fn arm_script_refresh(&mut self, id: FrameId, now: f64) {
        let Some(due) = self
            .doc_of_mut(id)
            .and_then(|doc| doc.refresh_update.take())
            .map(|r| r.due(now))
        else {
            return;
        };
        if let Some(frame) = self.frames.get_mut(id)
            && frame.refresh.as_ref().is_none_or(|old| due.time < old.time)
        {
            frame.refresh = Some(due);
        }
    }

    /// Navigates the page if its refresh is due. After a short delay, the new
    /// document takes the place of the history entry (measured in Chromium;
    /// HTML says so for all delays).
    fn run_page_refresh(&mut self) -> bool {
        let now = self.clock.now();
        let top = self.frames.top_mut();
        if top.refresh.as_ref().is_none_or(|r| r.time > now) {
            return false;
        }
        let Some(DueRefresh { url, short, .. }) = top.refresh.take() else {
            return false;
        };
        // Chromium blocks the navigation of the top-level document to a `data:` URL that a
        // page starts (measured, case `refresh-meta-content-data`).
        if !super::is_loadable(&url) || url.scheme() == "data" || !self.may_load_subresource(&url) {
            log::warn!("no refresh to {url}");
            return false;
        }
        log::debug!("refresh to {url}");
        if self.navigate_to_fragment(&url) {
            return true;
        }
        // The limit of the frames: a page that refreshes itself without a delay ends here,
        // also in virtual time, where the page time stands still (ADR 0064).
        let top = self.frames.top_mut();
        if !top.note_navigation(now) {
            if !std::mem::replace(&mut top.navigation_warned, true) {
                log::warn!(
                    "the page refreshed {MAX_NAVIGATIONS} times in 10 s; later refreshes are dropped"
                );
            }
            return false;
        }
        let handling = if short {
            HistoryHandling::Replace
        } else {
            HistoryHandling::Push
        };
        let initiator = self.document_initiator();
        // A timer starts the refresh, not the user (Fetch Metadata, `Sec-Fetch-User`).
        self.start_navigation_as(url, None, handling, None, initiator, false);
        true
    }

    /// The page time of the next refresh of a document.
    pub(super) fn next_refresh(&self) -> Option<f64> {
        let page = self.frames.top().refresh.as_ref().map(|r| r.time);
        if self.frames.count() == 0 {
            return page;
        }
        self.frames
            .tree_order()
            .into_iter()
            .filter_map(|id| self.frames.get(id)?.refresh.as_ref().map(|r| r.time))
            .chain(page)
            .reduce(f64::min)
    }

    /// Navigates the page or the frames whose refresh is due. True if any
    /// did.
    pub(super) fn run_refreshes(&mut self) -> bool {
        if self.lent {
            return false;
        }
        self.arm_script_refreshes();
        if self.run_page_refresh() {
            return true;
        }
        if self.frames.count() == 0 {
            return false;
        }
        let now = self.clock.now();
        let due: Vec<(FrameId, Url)> = self
            .frames
            .tree_order()
            .into_iter()
            .filter_map(|id| {
                let frame = self.frames.get_mut(id)?;
                if frame.refresh.as_ref().is_some_and(|r| r.time <= now) {
                    frame.refresh.take().map(|r| (id, r.url))
                } else {
                    None
                }
            })
            .collect();
        let any = !due.is_empty();
        for (id, url) in due {
            log::debug!("{id}: refresh to {url}");
            // The frame's document starts it; elsewhere swb names the parent.
            let own = self.initiator_of(id);
            // A refresh to a fragment of the document scrolls it, as a link does.
            self.navigate_frame_as(id, url, None, own, false);
        }
        any
    }

    // ----- Load state -----

    /// True if frame `id` has loaded: its `load` fired, or its document
    /// and its frames have loaded (without a check of its layout).
    fn frame_settled(&self, id: FrameId) -> bool {
        let Some(frame) = self.frames.get(id) else {
            return true;
        };
        frame.load_fired
            || (frame.pending.is_none()
                && !self.doc_of(id).is_some_and(DocumentState::is_loading)
                && frame.children.iter().all(|&c| self.frame_settled(c)))
    }

    /// True while frames delay the page's load (JavaScript off, or before
    /// the `load` event with JavaScript on).
    pub(super) fn frames_loading(&self) -> bool {
        let top = self.frames.top();
        !top.load_fired && top.children.iter().any(|&c| !self.frame_settled(c))
    }

    /// True if a child frame has not fired its container's `load`: the
    /// page's `load` event waits.
    pub(super) fn frames_delay_load(&self) -> bool {
        let top = self.frames.top();
        !top.load_fired
            && top
                .children
                .iter()
                .any(|&c| self.frames.get(c).is_some_and(|f| !f.load_fired))
    }

    /// True if any frame loads (requests, a navigation): the loops of the
    /// event loop do not jump in virtual time meanwhile.
    pub(super) fn frames_busy(&self) -> bool {
        !self.frame_navigations.is_empty()
            || self
                .frames
                .tree_order()
                .into_iter()
                .skip(1)
                .any(|id| self.frame_is_loading(id))
    }

    /// Marks the frames whose document and frames loaded, children first,
    /// and fires the `load` event at their containers (HTML "iframe load
    /// event steps"): as a task of the parent's document when it has a
    /// realm. A document that the runtime drives fires its own `load` first;
    /// that task also fires the container's. True if any frame loaded.
    pub(super) fn check_frame_loads(&mut self) -> bool {
        if self.lent || self.frames.count() == 0 {
            return false;
        }
        let mut any = false;
        for id in self.frames.descendants_post_order(FrameId::TOP) {
            let Some(frame) = self.frames.get(id) else {
                continue;
            };
            if frame.load_fired
                || frame.pending.is_some()
                || self.doc_of(id).is_none_or(DocumentState::is_loading)
                || frame
                    .children
                    .iter()
                    .any(|&c| self.frames.get(c).is_some_and(|f| !f.load_fired))
            {
                continue;
            }
            let script = frame.script;
            if let Some((runtime, key)) = self.frame_runtime(id) {
                if runtime.load_event_due_in(key) {
                    // Layout can find more resources (ADR 0031 section 2).
                    self.layout_frame_alone(id);
                    if self.doc_of(id).is_none_or(DocumentState::is_loading) {
                        continue;
                    }
                    self.run_task_in(id, ScriptRuntime::fire_load_event);
                    any = true;
                    if let Some(script) = script {
                        self.finish_load_across_agents(id, script);
                        self.finish_load_after_limit(id, script);
                    }
                    continue;
                }
                if !runtime.document_loaded_in(key) {
                    continue;
                }
            }
            any = true;
            self.mark_frame_loaded(id);
        }
        any
    }

    /// A limit can end the task of the `load` event of frame `id`'s document
    /// before the container's `load`, which marks the frame. No later event has
    /// to come, and the page's `load` waits for the frame, so the frame is done
    /// here. A listener that navigated the frame left a pending navigation or
    /// another document.
    fn finish_load_after_limit(&mut self, id: FrameId, script: FrameScript) {
        let waiting = self
            .frames
            .get(id)
            .is_some_and(|f| !f.load_fired && f.pending.is_none() && f.script == Some(script));
        if waiting
            && self
                .frame_runtime(id)
                .is_some_and(|(runtime, key)| runtime.document_loaded_in(key))
        {
            self.mark_frame_loaded(id);
        }
    }

    /// The `load` task of frame `id`'s document ended, and its container is in
    /// another runtime, where no task of the frame can run a listener: the page
    /// fires the container's `load` now, then the frame's `pageshow` (ADR 0031
    /// section 6).
    fn finish_load_across_agents(&mut self, id: FrameId, script: FrameScript) {
        let waits = self
            .frames
            .get(id)
            .is_some_and(|f| f.script == Some(script))
            && self
                .frame_runtime(id)
                .is_some_and(|(runtime, key)| runtime.pageshow_waits_in(key));
        if !waits {
            return;
        }
        if let Some((parent, container)) = self
            .frames
            .get(id)
            .and_then(|f| Some((f.parent?, f.container?)))
        {
            self.fire_container_load(id, parent, container);
        }
        if self
            .frames
            .get(id)
            .is_some_and(|f| f.script == Some(script))
        {
            self.run_task_in(id, ScriptRuntime::fire_waiting_pageshow);
        }
    }

    /// Frame `id` has loaded: its container gets `load`.
    fn mark_frame_loaded(&mut self, id: FrameId) {
        let Some(frame) = self.frames.get_mut(id) else {
            return;
        };
        frame.load_fired = true;
        frame.reuse_window = false;
        let (parent, container) = (frame.parent, frame.container);
        if let (Some(parent), Some(container)) = (parent, container) {
            self.fire_container_load(id, parent, container);
        }
    }

    /// Fires `load` at the container of frame `id`, if its parent's document
    /// has a realm. A listener of an earlier `load` may have removed the
    /// container, or removed and inserted it again (a new frame, which has
    /// not loaded).
    fn fire_container_load(&mut self, id: FrameId, parent: FrameId, container: NodeId) {
        if self.frames.by_container(parent, container) != Some(id) {
            return;
        }
        if self.frames.get(parent).is_some_and(|f| f.script.is_some()) {
            let event = TrustedEvent::new("load");
            self.run_task_in(parent, |script| {
                script.dispatch_event(DispatchTarget::Node(container), &event)
            });
        }
    }
}
