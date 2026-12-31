//! The rendering update of a document with scripts (HTML "update the
//! rendering",
//! <https://html.spec.whatwg.org/multipage/webappapis.html#update-the-rendering>;
//! ADR 0028 section 7): the update runs, in this order, the resize steps
//! (`resize` at the window), the scroll steps (`scroll` events, CSSOM View
//! "run the scroll steps"), the media query changes (`change` at
//! `MediaQueryList`s), the animation frame callbacks, the check of the lazy
//! images (ADR 0032) and the observers. "Frame" in this file is an
//! animation frame; the frames of `iframe` elements are in `frames.rs`.
//!
//! An update is due when something needs it: a scroll or a resize, a change
//! of the media environment (`frame_due`, one frame length after it), an
//! animation frame callback, or a deferred lazy image whose surroundings
//! changed (the next frame on a grid of 60 frames per
//! second of page time, at least one frame length after the last frame).
//! In virtual time the clock jumps to the frame like to a task, so a
//! `requestAnimationFrame` loop sees 16.67 ms between frames, as in
//! Chromium's headless shell (measured: 16.7 ms on average over 20
//! frames). Style and layout are not part of the frame here: they run when
//! something needs them (painting in the GUI, a query of a script, a
//! screenshot), which no script can tell apart (ADR 0028 section 9).

use std::collections::{HashMap, HashSet};

use swb_dom::NodeId;
use swb_layout::Point;
use swb_web::{DispatchTarget, ScriptRuntime, TrustedEvent};

use super::Page;
use crate::document::DocumentState;
use crate::frames::FrameId;

/// The length of a frame in milliseconds of page time (60 Hz), if the embedder
/// does not set another one ([`Page::set_frame_rate`]).
pub(super) const FRAME_MS: f64 = 1000.0 / 60.0;

/// The scroll offsets that `scroll` events were fired for, to find what
/// scrolled since the last frame.
#[derive(Clone, Debug, Default)]
pub(super) struct ScrollSeen {
    document: Point,
    elements: HashMap<NodeId, Point>,
}

/// What can change an observation: the DOM, the layouts that ran, the scroll
/// offsets and the viewport. The observers run in a frame when this differs
/// from what they saw at the last one (or when an observation was added).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ObservedState {
    generation: u64,
    layouts: u32,
    document_scroll: Point,
    scrollers: HashMap<NodeId, Point>,
    viewport: swb_layout::Size,
    frames: u64,
}

/// The first time of the grid of frames of `frame` ms at or after `time` (the
/// grid starts at page time 0; a small tolerance keeps a time on the grid
/// there).
fn grid_at_or_after(time: f64, frame: f64) -> f64 {
    (time / frame - 1e-6).ceil() * frame
}

impl Page {
    /// Sets the frames per second of the display that shows the page: rendering
    /// updates that nobody sees are wasted. At most 60, the default.
    pub fn set_frame_rate(&mut self, hertz: f64) {
        self.frame_ms = if hertz.is_finite() {
            1000.0 / hertz.clamp(10.0, 60.0)
        } else {
            FRAME_MS
        };
    }

    /// Asks for a frame one frame length from now (if none is due
    /// earlier), for documents with scripts.
    pub(super) fn request_frame(&mut self) {
        if self.agents.enabled && self.input.frame_due.is_none() {
            self.input.frame_due = Some(self.clock.now() + self.frame_ms);
        }
    }

    /// Notes that something that can change what is under the pointer
    /// changed (a DOM change, a scroll, a resize, a network completion): the
    /// next frame hit-tests once and updates the hover state
    /// (`Page::refresh_hover`). Nothing if the pointer is not in the page, or
    /// without a rendering update (no scripts). Not for a frame document's
    /// page state: the top-level page asks.
    pub(super) fn note_hover_stale(&mut self) {
        if self.input.pointer.is_some()
            && self.active_frame == FrameId::TOP
            && self.runs_rendering_updates()
        {
            self.input.hover_stale = true;
            self.request_frame();
        }
    }

    /// The hover step of the rendering update: after the content under a
    /// still pointer changed, the element under it is found again; the
    /// hover state (`:hover`, the hovered link, the cursor) follows, and
    /// scripts get the boundary events (`pointerout`, `pointerleave`,
    /// `pointerover`, `pointerenter`, then the same `mouse` events) with
    /// the targets and related targets of a real move, but no `pointermove`
    /// and `mousemove`. Measured in Chromium 148 (probe
    /// `tools/probes/events-after-layout.json`, three equal runs): a change
    /// by a script, a click handler, a class, an inserted or hidden
    /// overlay, a removed element, a script scroll and a wheel scroll all
    /// give the events after the change task and before the second
    /// animation frame, also while a button is held; an update that finds
    /// the same element gives nothing. The events come before the `scroll`
    /// event of the same change and (in most runs) before the animation
    /// frame callbacks; here they are the first step of the update. A page
    /// that changes the content again in a handler gets the next update one
    /// frame later (at most one hit test per update). Returns true if the
    /// page changed or needs a repaint.
    fn refresh_hover(&mut self) -> bool {
        if !std::mem::take(&mut self.input.hover_stale) {
            return false;
        }
        let Some(pointer) = self.input.pointer else {
            return false;
        };
        // The press of a frame keeps the hover state of the documents.
        if self.input.press_frame.is_some() {
            return false;
        }
        let route = self.route_for_pointer(pointer);
        let mut changed = self.move_in_frames(&route, pointer, false);
        // The element that the press activated left the document: the
        // element under the pointer is active now (measured: `:active`
        // follows the replacement while a button is held; it stays on the
        // pressed element if that is still there).
        let active_gone = self.input.press.is_some()
            && self
                .doc
                .as_deref()
                .is_some_and(|d| d.states.active.is_none_or(|n| !d.dom.is_connected(n)));
        if active_gone {
            changed |= self.update_states(|s| s.active = s.hover);
        }
        changed
    }

    /// Notes that a task changed the DOM while an element of the page's
    /// document has the focus: the next rendering update checks that the
    /// element can still have it ([`Page::run_focus_fixup`]).
    pub(super) fn note_focus_stale(&mut self) {
        if self.active_frame == FrameId::TOP
            && self.runs_rendering_updates()
            && self.focused_element().is_some()
        {
            self.input.focus_stale = true;
            self.request_frame();
        }
    }

    /// HTML "focus fixup rule"
    /// (<https://html.spec.whatwg.org/multipage/interaction.html#focus-fixup-rule>)
    /// in the rendering update: the focused element that is no longer a
    /// focusable area that the page shows loses the focus: the viewport has
    /// it, `document.activeElement` is the body, and `blur` and `focusout`
    /// fire at the element with no `relatedTarget`
    /// ([`DocumentState::focus_lost_in_layout`] has the test). It runs after
    /// the layout of the update, which is after the animation frame
    /// callbacks: they and their microtasks still see the element. The rule
    /// after a layout that a script read, and the measurements
    /// (`tools/probes/focus-fixup.json`), are in `swb_web::html::focus`.
    /// Returns true if the focus moved.
    fn run_focus_fixup(&mut self) -> bool {
        // A lent page keeps the flag for the next rendering update.
        if self.lent || !std::mem::take(&mut self.input.focus_stale) {
            return false;
        }
        let lost = self.parts().is_some_and(|(doc, fonts)| {
            doc.update_layout(fonts);
            doc.focus_lost_in_layout()
        });
        lost && self.scripted_focus(None, false)
    }

    /// Notes that something may have scrolled (`element`: the scroll
    /// container that the caller scrolled, if it is one): the frame fires
    /// `scroll` events for what did, in the order it scrolled (CSSOM View
    /// "pending scroll event targets"; the document recorded the scrolls of
    /// the viewport and of its scroll containers, also those of a script
    /// task, in `DocumentState::scrolled`).
    pub(super) fn note_scroll(&mut self, element: Option<NodeId>) {
        let scrolled = self
            .doc
            .as_deref_mut()
            .map(|d| std::mem::take(&mut d.scrolled))
            .unwrap_or_default();
        // The content under the pointer moved.
        self.note_hover_stale();
        if !self.agents.enabled {
            return;
        }
        self.order_scrolls(scrolled.into_iter().chain(element));
        self.request_frame();
    }

    /// Adds scroll containers to the targets of the next `scroll` events.
    fn order_scrolls(&mut self, nodes: impl Iterator<Item = NodeId>) {
        let mut seen: HashSet<NodeId> = self.input.scroll_order.iter().copied().collect();
        for node in nodes {
            if seen.insert(node) {
                self.input.scroll_order.push(node);
            }
        }
    }

    /// Moves the smooth scrolls of the documents to the frame time (ADR
    /// 0077). Their `scroll` events and the hover step follow in the same
    /// update. True if something moved.
    fn step_scrolls(&mut self, due: f64) -> bool {
        let mut moved = false;
        if let Some(doc) = self.doc.as_deref_mut()
            && doc.step_scrolls(due)
        {
            moved = true;
            let scrolled = std::mem::take(&mut doc.scrolled);
            if self.agents.enabled {
                self.order_scrolls(scrolled.into_iter());
            }
        }
        if self.frames.count() > 0 {
            for id in self.frames.tree_order().into_iter().skip(1) {
                if let Some(doc) = self.frames.get_mut(id).and_then(|f| f.doc.as_deref_mut()) {
                    moved |= doc.step_scrolls(due);
                }
            }
        }
        if moved && self.input.pointer.is_some() {
            self.input.hover_stale = true;
        }
        moved
    }

    /// Drops the waiting `scrollend` events of the documents that have no
    /// script to see them.
    fn drop_scroll_ends(&mut self) {
        let scripts = self.runs_rendering_updates();
        if let Some(doc) = self.doc.as_deref_mut().filter(|_| !scripts) {
            doc.scroll_animations.drop_ended();
        }
        if self.frames.count() == 0 {
            return;
        }
        for id in self.frames.tree_order().into_iter().skip(1) {
            if scripts && self.frame_runtime(id).is_some() {
                continue;
            }
            if let Some(doc) = self.frames.get_mut(id).and_then(|f| f.doc.as_deref_mut()) {
                doc.scroll_animations.drop_ended();
            }
        }
    }

    /// Sets the time of the rendering update in the documents while its
    /// steps run (`DocumentState::frame_time`), or clears it.
    fn set_frame_time(&mut self, time: Option<f64>) {
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.frame_time = time;
        }
        if self.frames.count() > 0 {
            for id in self.frames.tree_order().into_iter().skip(1) {
                if let Some(doc) = self.frames.get_mut(id).and_then(|f| f.doc.as_deref_mut()) {
                    doc.frame_time = time;
                }
            }
        }
    }

    /// What the observers would see now; `None` while the document state is
    /// lent to a task.
    fn observed_state(&self) -> Option<ObservedState> {
        let doc = self.doc.as_deref()?;
        Some(ObservedState {
            generation: doc.dom.generation(),
            layouts: doc
                .flushes
                .layout_runs
                .saturating_add(doc.flushes.style_runs),
            document_scroll: doc.scroll,
            scrollers: doc.scrollers.offsets().clone(),
            viewport: self.view.viewport,
            frames: self.frames_observed_state(),
        })
    }

    /// What can change an observation in the frame documents with a realm: a
    /// sum, which is enough to see that something changed.
    fn frames_observed_state(&self) -> u64 {
        if self.frames.count() == 0 {
            return 0;
        }
        let mut sum = 0u64;
        for id in self.documents_with_realms() {
            if let Some(doc) = self.doc_of(id) {
                sum = sum
                    .wrapping_add(doc.dom.generation())
                    .wrapping_add(u64::from(doc.flushes.layout_runs))
                    .wrapping_add(u64::from(doc.flushes.style_runs))
                    .wrapping_add(f64::from(doc.scroll.x + doc.scroll.y).to_bits());
            }
        }
        sum
    }

    /// True if the observers need a frame: an observation was added, or
    /// something that changes an observation changed since the last frame.
    fn observers_due(&self) -> bool {
        self.any_runtime(ScriptRuntime::has_observations)
            && (self.any_runtime(ScriptRuntime::observations_requested)
                || self
                    .observed_state()
                    .is_some_and(|now| self.input.observed.as_ref() != Some(&now)))
    }

    /// The time of the next frame on the grid, at least one frame length
    /// after the last.
    fn grid_frame_time(&self) -> f64 {
        // The grid keeps the time stable between calls; after a pause the
        // frame is due at once (one frame, not one per grid time missed).
        let latest_passed = (self.clock.now() / self.frame_ms).floor() * self.frame_ms;
        match self.input.last_frame {
            Some(last) => grid_at_or_after(last + self.frame_ms, self.frame_ms).max(latest_passed),
            None => latest_passed,
        }
    }

    /// True if the page has a runtime whose scripts can run (not stopped by
    /// the time limits): only then are frames due.
    pub(super) fn runs_rendering_updates(&self) -> bool {
        self.any_runtime(|s| !s.stopped())
    }

    /// The page time of the next frame, if one is needed: for scripts
    /// (none after they were stopped: no frame runs for them then, and a
    /// due time in the past would keep the event loop from advancing or
    /// being idle), and for the animations of the documents, also without
    /// scripts (ADR 0044 section 2).
    pub(super) fn frame_time(&self) -> Option<f64> {
        let animations = self.animation_time();
        if !self.runs_rendering_updates() {
            // The fullscreen button of the native controls works without
            // scripts (M15 step 5).
            let fullscreen = self.fullscreen_due().then(|| self.grid_frame_time());
            return [animations, fullscreen]
                .into_iter()
                .flatten()
                .reduce(f64::min);
        }
        let callbacks = (self.any_runtime(ScriptRuntime::has_animation_frame_callbacks)
            || self.any_runtime(ScriptRuntime::has_canvas_frames)
            || self.placeholder_sizes_due()
            || self.observers_due()
            || self.lazy_due()
            || self.fullscreen_due()
            || self.pointer_lock_due())
        .then(|| self.grid_frame_time());
        [self.input.frame_due, callbacks, animations]
            .into_iter()
            .flatten()
            .reduce(f64::min)
    }

    /// The documents of the page whose animations run: the top-level
    /// document and the frame documents.
    fn animated_documents(&self) -> impl Iterator<Item = &DocumentState> {
        let frames = (self.frames.count() > 0).then(|| self.frames.tree_order());
        self.doc.as_deref().into_iter().chain(
            frames
                .into_iter()
                .flatten()
                .skip(1)
                .filter_map(|id| self.frames.get(id)?.doc.as_deref()),
        )
    }

    /// The page time of the next rendering update that an animation needs
    /// (ADR 0044 section 8): on the frame grid, at least one frame after
    /// the last update. With painted frames (the GUI) a running animation
    /// needs each frame (or its next step); without, only its event times.
    pub(super) fn animation_time(&self) -> Option<f64> {
        let next = self
            .animated_documents()
            .flat_map(|d| {
                [
                    d.animations.borrow().next_time(self.paints_frames),
                    d.smil_time(self.paints_frames),
                    d.image_animation_time(self.paints_frames),
                    // Each frame, also without painted frames: scripts see
                    // the offsets (a smooth scroll takes at most 1.5 s).
                    d.scroll_animations.is_active().then_some(0.0),
                    d.scroll_timelines_due().then_some(0.0),
                ]
            })
            .flatten()
            .reduce(f64::min)?;
        Some(grid_at_or_after(next, self.frame_ms).max(self.grid_frame_time()))
    }

    /// True if a smooth scroll runs in one of the documents: it ends soon,
    /// so a page that waits for the end of the work waits for it.
    pub(super) fn scrolls_run(&self) -> bool {
        self.animated_documents()
            .any(|d| d.scroll_animations.is_active())
    }

    /// The step "update animations" of the rendering update (ADR 0044
    /// section 2; Web Animations 1 §4.3.1): the timeline of each document
    /// takes the frame time, and the owners of animations whose values can
    /// have changed wait for a restyle. True if one does.
    fn update_animations(&mut self, due: f64) -> bool {
        // The scroll timelines measure the layout (ADR 0210).
        if self
            .animated_documents()
            .any(DocumentState::has_scroll_timelines)
        {
            self.update_layout();
        }
        let mut marked = false;
        let update = |doc: &mut DocumentState| {
            if doc.has_scroll_timelines() {
                doc.sample_scroll_timelines();
            }
            let animations = doc.animations.get_mut();
            let css = if animations.is_empty() {
                animations.advance(due);
                false
            } else {
                animations.update(due)
            };
            // The SMIL animations of inline SVG at the frame time (ADR 0049);
            // a page that has some drains its DOM changes first, so that new
            // `svg` elements start their timelines in this frame.
            if !animations.smil().is_idle() || doc.dom.created_smil_elements() {
                doc.process_changes();
            }
            // The animated images change a frame, not a style (ADR 0056).
            doc.refresh_image_animations();
            doc.refresh_smil(true) | css
        };
        if let Some(doc) = self.doc.as_deref_mut() {
            marked |= update(doc);
        }
        if self.frames.count() > 0 {
            for id in self.frames.tree_order().into_iter().skip(1) {
                if let Some(doc) = self.frames.get_mut(id).and_then(|f| f.doc.as_deref_mut()) {
                    marked |= update(doc);
                }
            }
        }
        marked
    }

    /// The script part of "update animations and send events" for the
    /// document of `frame` (Web Animations 1 §4.3.1; ADR 0044 section 6):
    /// the `ready` and `finished` promises that the update settled, a
    /// microtask checkpoint, then the queued animation events in their
    /// order. True if a task ran.
    fn send_animation_events(&mut self, frame: FrameId) -> bool {
        let events = self
            .doc_of_mut(frame)
            .map(DocumentState::take_animation_events)
            .unwrap_or_default();
        // The promises wait for a change of a play state or a pending flag
        // (the epoch), not for each update.
        let epoch = self
            .doc_of(frame)
            .map_or(0, |d| d.animations.borrow().state_epoch());
        let promises = self
            .frame_runtime(frame)
            .is_some_and(|(script, key)| script.has_animation_promises_in(key, epoch));
        // The bindings let go of the objects of animations that ended, and
        // now and then search for those that nothing can observe.
        let sweep = self.doc_of(frame).is_some_and(|d| {
            let animations = d.animations.borrow();
            animations.has_rested() || animations.search_due()
        });
        if events.is_empty() && !promises && !sweep {
            return false;
        }
        self.run_task_in(frame, |s| {
            s.update_animations_and_send_events(&events, epoch)
        })
        .unwrap_or(false)
    }

    /// Drops the queued animation events of the page's documents (no
    /// script runtime runs them).
    fn drop_animation_events(&mut self) {
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.animations.get_mut().take_events();
        }
        for id in self.frames.tree_order().into_iter().skip(1) {
            if let Some(doc) = self.frames.get_mut(id).and_then(|f| f.doc.as_deref_mut()) {
                doc.animations.get_mut().take_events();
            }
        }
    }

    /// Drops the queued animation events of the frame documents that have
    /// no realm (a sandboxed frame without `allow-scripts`): no task takes
    /// them, and a waiting queue would keep the next update due at once.
    fn drop_animation_events_without_realm(&mut self) {
        if self.frames.count() == 0 {
            return;
        }
        for id in self.frames.tree_order().into_iter().skip(1) {
            if self.frame_runtime(id).is_some() {
                continue;
            }
            if let Some(doc) = self.frames.get_mut(id).and_then(|f| f.doc.as_deref_mut()) {
                doc.animations.get_mut().take_events();
            }
        }
    }

    /// The style step of the rendering update for animations: the styles
    /// of the top-level document and of the frame documents in `documents`
    /// whose style changes can start animations
    /// ([`DocumentState::animation_styles_due`]). True if one ran.
    fn update_animation_styles(&mut self, documents: &[FrameId]) -> bool {
        let mut ran = false;
        for id in std::iter::once(FrameId::TOP).chain(documents.iter().copied()) {
            if let Some(doc) = self.doc_of_mut(id)
                && doc.animation_styles_due()
            {
                doc.update_style();
                // The transitions of this style step start in this frame.
                doc.animations.get_mut().start_pending_transitions();
                ran = true;
            }
        }
        ran
    }

    /// True if a task left style changes that can start animations: the
    /// next rendering update computes the styles
    /// ([`Page::update_animation_styles`]).
    pub(super) fn note_animation_styles(&mut self) {
        if self
            .doc
            .as_deref()
            .is_some_and(DocumentState::animation_styles_due)
        {
            self.request_frame();
        }
    }

    /// True if an animation of the page's documents needs a rendering
    /// update (one that runs, or waits for its delay or a pending play).
    pub fn animations_running(&self) -> bool {
        self.animation_time().is_some()
    }

    /// True if a smooth scroll of the page's documents runs, or the `scrollend`
    /// of a scroll waits (ADR 0077): a smooth scroll of at most 1.5 s, a key
    /// or a wheel notch of about 0.2 s, and a wheel gesture's end 0.5 s after
    /// its last notch. A test or a tool that needs the final offsets runs the
    /// event loop until this is false.
    pub fn scrolls_running(&self) -> bool {
        self.animated_documents()
            .any(|d| d.scroll_animations.is_active())
    }

    /// The number of animation updates of the page's document so far (the
    /// rendering updates and catch-ups that advanced its timeline; ADR 0044
    /// section 8). For the tests of the scheduling.
    pub fn animation_updates(&self) -> u64 {
        self.doc
            .as_deref()
            .map_or(0, |d| d.animations.borrow().updates())
    }

    /// The number of animation records of the page's document, for the tests
    /// of their release.
    pub fn animation_records(&self) -> usize {
        let doc = self.doc.as_deref();
        doc.map_or(0, |d| d.animations.borrow().len())
    }

    /// The catch-up of the animations before a style computation for a
    /// paint, a screenshot or a task (ADR 0044 section 2): asks that a
    /// document whose last animation update is older than the last time of
    /// the frame grid at or before now advances its timeline to it. The
    /// advance itself
    /// ([`swb_style::animation::DocumentAnimations::settle`]) runs when
    /// something reads the styles or the animations, so a task that reads
    /// neither costs no pass over the records.
    pub(super) fn catch_up_animations(&mut self) {
        let now = self.clock.now();
        let grid = (now / self.frame_ms + 1e-6).floor() * self.frame_ms;
        let request = |doc: &mut DocumentState| {
            let animations = doc.animations.get_mut();
            if animations.is_empty() {
                // `document.timeline.currentTime` reads it.
                animations.note_grid_time(grid);
            } else {
                animations.request_catch_up(grid);
            }
        };
        if let Some(doc) = self.doc.as_deref_mut() {
            request(doc);
        }
        if self.frames.count() > 0 {
            for id in self.frames.tree_order().into_iter().skip(1) {
                if let Some(doc) = self.frames.get_mut(id).and_then(|f| f.doc.as_deref_mut()) {
                    request(doc);
                }
            }
        }
    }

    /// True if a frame is due for something other than animation frame
    /// callbacks (a page with a `requestAnimationFrame` loop can still be
    /// idle).
    pub(super) fn frame_work_due(&self) -> Option<f64> {
        // The frames of placeholder canvases count: a canvas that a task
        // drew shows before the page is idle.
        let observers = ((self.runs_rendering_updates()
            && (self.observers_due()
                || self.lazy_due()
                || self.any_runtime(ScriptRuntime::has_canvas_frames)
                || self.placeholder_sizes_due()))
            || self.fullscreen_due()
            || self.pointer_lock_due())
        .then(|| self.grid_frame_time());
        self.input
            .frame_due
            .filter(|_| self.runs_rendering_updates())
            .into_iter()
            .chain(observers)
            .chain(self.scrolls_run().then(|| self.grid_frame_time()))
            .reduce(f64::min)
    }

    /// The rendering update of a frame that is due: `resize`, `scroll`,
    /// media query changes and animation frame callbacks, each step as one
    /// or more tasks. Returns true if a step ran something.
    pub(super) fn run_frame(&mut self) -> bool {
        let Some(due) = self.frame_time() else {
            return false;
        };
        if due > self.clock.now() || self.lent || self.active_frame != FrameId::TOP {
            return false;
        }
        self.input.frame_due = None;
        // The time the frame was due, so that a late pump keeps the grid.
        self.input.last_frame = Some(due);
        // A smooth scroll that a callback of this update starts starts at
        // its time.
        self.set_frame_time(Some(due));
        let ran = self.run_frame_steps(due);
        self.set_frame_time(None);
        ran
    }

    /// The steps of [`Page::run_frame`] for the frame due at `due`.
    fn run_frame_steps(&mut self, due: f64) -> bool {
        // The timelines first (their update changes no script state); the
        // promises and events of the animations follow the media queries,
        // as HTML orders "update animations and send events". The smooth
        // scrolls move in the same step, before the `scroll` events.
        let scrolled = self.step_scrolls(due);
        let animated = self.update_animations(due) | scrolled;
        self.drop_scroll_ends();
        if !self.runs_rendering_updates() {
            // No script sees the events.
            self.drop_animation_events();
            return animated | self.run_fullscreen_steps();
        }
        let mut ran = self.refresh_hover() | animated;
        let documents = self.documents_with_realms();
        // A frame's viewport comes from its parent's layout: a size that a
        // change in the parent gave it shows in this update, if the frame's
        // window reacts to it.
        if self.documents_watch_viewports(&documents) {
            self.update_layout();
        }
        if std::mem::take(&mut self.input.resized) {
            self.dispatch_event(DispatchTarget::Window, &TrustedEvent::new("resize"));
            ran = true;
        }
        ran |= self.fire_scroll_events();
        ran |= self
            .run_task(ScriptRuntime::evaluate_media_queries)
            .unwrap_or(false);
        ran |= self.send_animation_events(FrameId::TOP);
        self.drop_animation_events_without_realm();
        // HTML "update the rendering": the fullscreen steps follow the
        // animation events and come before the animation frame callbacks.
        ran |= self.run_fullscreen_steps();
        ran |= self.run_pointer_lock_steps();
        if self.has_animation_frames_in(FrameId::TOP) {
            self.run_task(|s| s.run_animation_frame_callbacks(due));
            ran = true;
        }
        // The documents in tree order, top first (measured order of the
        // animation frame callbacks: parent, parent, child).
        for &id in &documents {
            ran |= self.frame_rendering_steps(id, due);
        }
        // The focus fixup rule, after the callbacks and the layout.
        ran |= self.run_focus_fixup();
        ran |= self.run_lazy_check();
        // The style step for animations: a style change of a task can
        // start or cancel animations (their events come in the next
        // update).
        ran |= self.update_animation_styles(&documents);
        // Style and layout, then the observers (HTML "update the
        // rendering"): resize observers, then intersection observers.
        if self.any_runtime(ScriptRuntime::has_observations) {
            if !documents.is_empty() {
                self.update_layout();
            }
            ran |= self.run_observers_in(FrameId::TOP, due);
            for &id in &documents {
                ran |= self.run_observers_in(id, due);
            }
            self.input.observed = self.observed_state();
        }
        ran |= self.update_placeholder_canvases(&documents);
        // The end of the update is the present of the WebGL canvases that
        // drew (ADR 0060 section 4; WebGL 1 §2.2): their drawing buffers
        // are cleared then, also without a render (headless).
        self.request_canvas_frames();
        // The completions that waited for this update (`completions.rs`).
        ran |= self.release_held_completions();
        ran
    }

    /// The placeholder canvases in a rendering update (ADR 0183 section 3):
    /// each `OffscreenCanvas` of the page that changed gives its
    /// placeholder canvas element the frame, and the placeholder elements
    /// that got a frame (from the page or from a worker) get its size in
    /// their `width` and `height` attributes. Returns true if a document
    /// had such a frame.
    fn update_placeholder_canvases(&mut self, documents: &[FrameId]) -> bool {
        for runtime in self.all_runtimes_mut() {
            runtime.push_canvas_frames();
        }
        let mut ran = false;
        for &id in [FrameId::TOP].iter().chain(documents) {
            if self.doc_of(id).is_some_and(|d| d.canvases.take_sizes_due()) {
                self.run_task_in(id, ScriptRuntime::sync_placeholder_sizes);
                ran = true;
            }
        }
        ran
    }

    /// The frames whose documents have a realm, in tree order, without the
    /// top level.
    fn documents_with_realms(&self) -> Vec<FrameId> {
        if !self.frames_may_have_realms() {
            return Vec::new();
        }
        self.frames
            .tree_order()
            .into_iter()
            .skip(1)
            .filter(|&id| self.frames.get(id).is_some_and(|f| f.script.is_some()))
            .collect()
    }

    /// True if a frame document among `documents` reacts to a new size of its
    /// viewport.
    fn documents_watch_viewports(&self, documents: &[FrameId]) -> bool {
        documents.iter().any(|&id| {
            self.frame_runtime(id)
                .is_some_and(|(script, key)| script.watches_viewport_in(key))
        })
    }

    /// True if the document of `frame` has animation frame callbacks.
    fn has_animation_frames_in(&self, frame: FrameId) -> bool {
        self.frame_runtime(frame)
            .is_some_and(|(script, key)| script.has_animation_frames_in(key))
    }

    /// The steps of the rendering update for a frame document before layout:
    /// `resize`, `scroll`, media queries, animation frame callbacks. True if
    /// a step ran something.
    fn frame_rendering_steps(&mut self, id: FrameId, due: f64) -> bool {
        let mut ran = false;
        let resized = self
            .frames
            .get_mut(id)
            .is_some_and(|f| std::mem::take(&mut f.resized));
        if resized {
            let event = TrustedEvent::new("resize");
            self.run_task_in(id, |s| s.dispatch_event(DispatchTarget::Window, &event));
            ran = true;
        }
        let events = self
            .doc_of_mut(id)
            .map(|d| {
                let scrolled = std::mem::take(&mut d.scrolled);
                let ends = take_scroll_ends(d, &scrolled);
                let mut events: Vec<_> = ends
                    .interrupted
                    .into_iter()
                    .map(|n| ("scrollend", n))
                    .collect();
                for node in scrolled {
                    events.push(("scroll", node));
                    if ends.at_once.contains(&node) {
                        events.push(("scrollend", node));
                    }
                }
                events.extend(ends.later.into_iter().map(|n| ("scrollend", n)));
                events
            })
            .unwrap_or_default();
        for (name, node) in events {
            let mut event = TrustedEvent::new(name);
            event.bubbles = node == NodeId::DOCUMENT;
            self.run_task_in(id, |s| s.dispatch_event(DispatchTarget::Node(node), &event));
            ran = true;
        }
        ran |= self
            .run_task_in(id, ScriptRuntime::evaluate_media_queries)
            .unwrap_or(false);
        ran |= self.send_animation_events(id);
        if self.has_animation_frames_in(id) {
            self.run_task_in(id, |s| s.run_animation_frame_callbacks(due));
            ran = true;
        }
        ran
    }

    /// The observers of the document of `frame`, after layout. True if one
    /// ran.
    fn run_observers_in(&mut self, frame: FrameId, due: f64) -> bool {
        let observing = self
            .frame_runtime(frame)
            .is_some_and(|(script, key)| script.has_observations_in(key));
        if !observing {
            return false;
        }
        let resize = self
            .run_task_in(frame, ScriptRuntime::run_resize_observers)
            .unwrap_or(false);
        let intersection = self
            .run_task_in(frame, |s| s.update_intersection_observers(due))
            .unwrap_or(false);
        resize || intersection
    }

    /// A task changed the DOM of the top-level document, or of a frame
    /// document: a frame's viewport may have a new size, which the next
    /// rendering update finds if a frame's window reacts to it.
    pub(super) fn note_frame_viewports_may_change(&mut self) {
        if self.frames.count() > 0 {
            let documents = self.documents_with_realms();
            if self.documents_watch_viewports(&documents) {
                self.request_frame();
            }
        }
    }

    /// True if a deferred lazy image can be in range now: some are
    /// deferred and a new one, a scroll offset, the viewport, the style
    /// sheets or a layout that happened for another reason changed since
    /// the last check (a DOM change alone does not count; ADR 0032).
    fn lazy_due(&self) -> bool {
        self.runs_rendering_updates()
            && (self.doc.as_deref().is_some_and(DocumentState::lazy_due) || self.frame_lazy_due())
    }

    /// True if a frame document has a lazy image that can be in range now
    /// (a scroll of the frame's viewport, a new frame size, ...). The
    /// documents of frames have the scripting flag of the page, so their
    /// lazy images are deferred; the frame loop of the page checks them
    /// (ADR 0032, ADR 0031 section 8).
    fn frame_lazy_due(&self) -> bool {
        self.frames.count() > 0
            && self
                .frames
                .tree_order()
                .into_iter()
                .skip(1)
                .filter_map(|id| self.frames.get(id)?.doc.as_deref())
                .any(DocumentState::lazy_due)
    }

    /// The check of the lazy images, if it is due (the loads of the images
    /// near the viewport start), in the page's document and in the frame
    /// documents. True if a load started.
    fn run_lazy_check(&mut self) -> bool {
        if self.lent {
            return false;
        }
        let started = match self.parts() {
            Some((doc, fonts)) => doc.release_lazy_images(fonts),
            None => false,
        };
        started | self.run_frame_lazy_checks()
    }

    /// The check of the lazy images of the frame documents whose check is
    /// due, each in the viewport of its frame.
    fn run_frame_lazy_checks(&mut self) -> bool {
        if !self.frame_lazy_due() {
            return false;
        }
        self.layout_frames();
        let mut started = false;
        for id in self.frames.tree_order().into_iter().skip(1) {
            let Some(doc) = self.frames.get_mut(id).and_then(|f| f.doc.as_deref_mut()) else {
                continue;
            };
            if doc.lazy_due() {
                started |= doc.with_own_fonts(&mut self.fonts, DocumentState::release_lazy_images);
            }
        }
        started
    }

    /// A document whose scripts cannot run frames (no runtime, or stopped
    /// by the time limits) starts all its deferred lazy images.
    pub(super) fn release_lazy_without_frames(&mut self) -> bool {
        if self.lent || self.runs_rendering_updates() {
            return false;
        }
        let mut released = match self.doc.as_deref_mut() {
            Some(doc) if doc.has_deferred_images() => {
                doc.release_all_lazy_images();
                true
            }
            _ => false,
        };
        for id in self.frames.tree_order().into_iter().skip(1) {
            if let Some(doc) = self.frames.get_mut(id).and_then(|f| f.doc.as_deref_mut())
                && doc.has_deferred_images()
            {
                doc.release_all_lazy_images();
                released = true;
            }
        }
        released
    }

    /// The scroll steps: fires `scroll` once at each target that scrolled
    /// since the last frame (the document for the viewport), in the order
    /// they scrolled (measured in Chromium 148: a container that a script
    /// scrolled before the viewport gets its event first; a scroll back to
    /// the old position still fires). Targets whose offsets changed without
    /// a note (a layout clamped them) follow, the document first, then in
    /// tree order. Returns true if an event was fired.
    fn fire_scroll_events(&mut self) -> bool {
        let Some(doc) = self.doc.as_deref() else {
            return false;
        };
        let seen = std::mem::take(&mut self.input.scroll_seen);
        let current = ScrollSeen {
            document: doc.scroll,
            elements: doc.scrollers.offsets_and_saved(),
        };
        let mut targets = std::mem::take(&mut self.input.scroll_order);
        // The scrolls of scripts and of the user; the others are clamps of
        // a layout, which fire no `scrollend`.
        let noted = targets.len();
        if current.document != seen.document && !targets.contains(&NodeId::DOCUMENT) {
            targets.push(NodeId::DOCUMENT);
        }
        let unnoted: HashSet<NodeId> = current
            .elements
            .iter()
            .filter(|(node, offset)| seen.elements.get(node) != Some(offset))
            .map(|(node, _)| *node)
            .chain(
                seen.elements
                    .keys()
                    .filter(|node| !current.elements.contains_key(node))
                    .copied(),
            )
            .filter(|node| !targets.contains(node))
            .collect();
        if !unnoted.is_empty() {
            let doc = self.document();
            targets.extend(doc.into_iter().flat_map(|d| {
                d.descendants(NodeId::DOCUMENT)
                    .filter(|n| unnoted.contains(n))
                    .collect::<Vec<_>>()
            }));
        }
        self.input.scroll_seen = current;
        // `scrollend` (CSSOM View "scrollend"): an animation that an instant
        // scroll stopped gives it before the `scroll` events, a scroll at
        // once in the same frame after them, a smooth one two frames after
        // its last step.
        let ends = self
            .doc
            .as_deref_mut()
            .map(|doc| take_scroll_ends(doc, &targets[..noted]))
            .unwrap_or_default();
        let fired = !(targets.is_empty() && ends.interrupted.is_empty() && ends.later.is_empty());
        for node in ends.interrupted {
            self.fire_scroll("scrollend", node);
        }
        for node in targets {
            self.fire_scroll("scroll", node);
            if ends.at_once.contains(&node) {
                self.fire_scroll("scrollend", node);
            }
        }
        for node in ends.later {
            self.fire_scroll("scrollend", node);
        }
        fired
    }

    /// Fires `scroll` or `scrollend` at `node` (it bubbles for the
    /// document only).
    fn fire_scroll(&mut self, name: &'static str, node: NodeId) {
        if !self.is_connected(node) {
            return;
        }
        let mut event = TrustedEvent::new(name);
        event.bubbles = node == NodeId::DOCUMENT;
        self.dispatch_event(DispatchTarget::Node(node), &event);
    }
}

/// The `scrollend` events that a frame fires for a document.
#[derive(Debug, Default)]
struct ScrollEnds {
    /// The ones of animations that an instant scroll stopped: before the
    /// `scroll` events.
    interrupted: Vec<NodeId>,
    /// The targets of scrolls at once: `scrollend` follows the `scroll` of
    /// the target at once (measured in Chromium 148: one pair after the
    /// other).
    at_once: HashSet<NodeId>,
    /// The ends of animations that are due: after the `scroll` events.
    later: Vec<NodeId>,
}

/// Takes the `scrollend` events that a frame fires for `doc`
/// (`scrolled`: the scrolls of scripts and of the user of this frame, in
/// their order).
fn take_scroll_ends(doc: &mut DocumentState, scrolled: &[NodeId]) -> ScrollEnds {
    let animations = &mut doc.scroll_animations;
    // A scroll at once ends in its frame; one that moves, or whose end is
    // on its way, ends later.
    let at_once = scrolled
        .iter()
        .copied()
        .filter(|n| !animations.moves(*n) && !animations.ends(*n))
        .collect();
    ScrollEnds {
        interrupted: animations.take_interrupted(),
        at_once,
        later: animations.take_ended(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_grid_keeps_times_on_it() {
        let at = |time| grid_at_or_after(time, FRAME_MS);
        assert_eq!(at(0.0), 0.0);
        let one = at(1.0);
        assert!((one - FRAME_MS).abs() < 1e-9);
        assert_eq!(at(one), one);
        let two = at(one + FRAME_MS);
        assert!((two - 2.0 * FRAME_MS).abs() < 1e-9);
        assert_eq!(at(two), two);
    }
}
