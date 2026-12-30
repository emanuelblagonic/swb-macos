//! Scrolling of the page: the scroll queries and scrolls of the document
//! (`crate::document`), with the hover state that follows the content; the
//! scrolling by the user (the mouse wheel; the keys are in `input.rs`) and
//! scrolling to a fragment. Design: ADR 0019.

use swb_dom::NodeId;
use swb_layout::{Point, Rect, Size};

use super::Page;
use crate::document::ElementScroll;
pub(super) use crate::scrollers::UserInput;

impl Page {
    /// The size of the scrollable content in CSS px.
    pub fn content_size(&mut self) -> Size {
        let viewport = self.view.viewport;
        self.parts()
            .map_or(viewport, |(doc, fonts)| doc.content_size(fonts))
    }

    /// Scrolls by a delta in CSS px.
    pub fn scroll_by(&mut self, dx: f32, dy: f32) {
        let scroll = self.scroll_position();
        self.scroll_to(Point::new(scroll.x + dx, scroll.y + dy));
    }

    /// Scrolls to a position in CSS px, clamped to the content. Replaces a
    /// scroll to the fragment that waits for the page to load. A viewport
    /// that snaps (`scroll-snap-type`) goes to the snap position nearest to
    /// the target, as the script call `scrollTo` does, and stays there at
    /// the next layouts: read the position after the call.
    pub fn scroll_to(&mut self, p: Point) {
        if let Some((doc, fonts)) = self.parts()
            && doc.scroll_to(p, fonts)
        {
            // Other content is under the pointer now.
            self.update_hover(false);
            self.note_scroll(None);
        }
    }

    /// Scrolls to the position of a history entry of the same document,
    /// smoothly if the root element has `scroll-behavior: smooth` (measured
    /// in Chromium 148).
    pub(super) fn restore_scroll(&mut self, p: Point) {
        let smooth = self
            .parts()
            .is_some_and(|(doc, fonts)| doc.restore_smoothly(p, fonts));
        if smooth {
            self.request_frame();
        } else {
            self.scroll_to(p);
        }
    }

    /// The scroll state of element `node`. `None` if it has no box.
    pub fn element_scroll(&mut self, node: NodeId) -> Option<ElementScroll> {
        let (doc, fonts) = self.parts()?;
        doc.element_scroll(node, fonts)
    }

    /// Scrolls element `node` to `offset` (clamped to its scroll range),
    /// as the DOM's `scrollTo` does: also with `overflow: hidden`. The
    /// element that scrolls the page scrolls the viewport; other elements
    /// that are not scroll containers do not scroll. A scroll container
    /// that snaps goes to the snap position nearest to `offset`, and stays
    /// there at the next layouts. Returns the new offset (the snap position
    /// then), or `None` if the element has no box.
    pub fn scroll_element_to(&mut self, node: NodeId, offset: Point) -> Option<Point> {
        let (doc, fonts) = self.parts()?;
        let (offset, scrolled) = doc.scroll_element_to(node, offset, fonts);
        if scrolled {
            self.update_hover(false);
            self.note_scroll(Some(node));
        }
        offset
    }

    /// Scrolls by the user (wheel or keys): the first scroll container in
    /// the scroll chain of `start` (itself included) that the user can
    /// scroll in the direction of the delta, else the viewport. `delta`
    /// gives the delta for a scroll container from the size of its
    /// scrollport; `viewport` is the delta for the viewport. Returns true
    /// if something scrolled.
    pub(super) fn user_scroll(
        &mut self,
        input: UserInput,
        start: Option<NodeId>,
        delta: impl Fn(Size) -> (f32, f32),
        viewport: (f32, f32),
    ) -> bool {
        // With smooth user scrolling the scroll moves over some frames from
        // the time of the input.
        let now = self.clock.now();
        let smooth = self.smooth_user_scroll.then_some(now);
        let Some((doc, fonts)) = self.parts() else {
            return false;
        };
        doc.update_layout(fonts);
        let chain = match (start, &doc.styles) {
            (Some(start), Some(styles)) => doc.scrollers.chain(&doc.dom, styles, start, true),
            _ => Vec::new(),
        };
        for node in chain {
            let Some(port) = doc.scrollers.get(node).map(|b| b.port) else {
                continue;
            };
            let (dx, dy) = delta(port);
            if let Some(to) = doc.scrollers.user_target(node, dx, dy) {
                let scrolled = if input == UserInput::Wheel && doc.scroll_animations.in_gesture() {
                    doc.gesture_scroll(node, to)
                } else if let Some(now) = smooth {
                    let by = to - doc.scrollers.offset(node);
                    doc.user_scroll_smoothly(node, by, input, now)
                } else {
                    let to = doc.user_snap_target(node, to, input, now);
                    doc.set_element_scroll_exact(node, to)
                };

                if scrolled {
                    self.update_hover(false);
                    self.note_scroll(Some(node));
                }
                return scrolled;
            }
        }
        // The viewport, on the axes that the user can scroll.
        let (user_x, user_y) = doc.viewport_user_axes();
        let dx = if user_x { viewport.0 } else { 0.0 };
        let dy = if user_y { viewport.1 } else { 0.0 };
        if dx == 0.0 && dy == 0.0 {
            return false;
        }
        if input == UserInput::Wheel && doc.scroll_animations.in_gesture() {
            let to = Point::new(doc.scroll.x + dx, doc.scroll.y + dy);
            let scrolled = doc.gesture_scroll(NodeId::DOCUMENT, to);
            if scrolled {
                self.update_hover(false);
                self.note_scroll(None);
            }
            return scrolled;
        }
        if let Some(now) = smooth {
            let scrolled = self.parts().is_some_and(|(doc, _)| {
                doc.user_scroll_smoothly(NodeId::DOCUMENT, Point::new(dx, dy), input, now)
            });
            if scrolled {
                self.update_hover(false);
                self.note_scroll(None);
            }
            return scrolled;
        }

        let before = self.scroll_position();
        let to = Point::new(before.x + dx, before.y + dy);
        let scrolled = self.parts().is_some_and(|(doc, _)| {
            let to = doc.user_snap_target_viewport(to, input, now);
            doc.scroll_to_exact(to)
        });
        if scrolled {
            // Other content is under the pointer now.
            self.update_hover(false);
            self.note_scroll(None);
        }
        self.scroll_position() != before
    }

    /// The fingers go on the trackpad (`true`), or the gesture with its
    /// momentum ends (`false`). Between the two the content follows the
    /// fingers: it moves at once, also with [`Page::set_smooth_user_scroll`],
    /// the scroll containers do not snap and fire no `scrollend`, however long
    /// the fingers rest. A front end that does not know the gesture (a mouse
    /// wheel) does not call this.
    pub fn wheel_gesture(&mut self, running: bool) {
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.scroll_animations.set_gesture(running);
        }
        if self.frames.count() > 0 {
            for id in self.frames.tree_order().into_iter().skip(1) {
                if let Some(doc) = self.frames.get_mut(id).and_then(|f| f.doc.as_deref_mut()) {
                    doc.scroll_animations.set_gesture(running);
                }
            }
        }
        if !running && self.scrolls_run() {
            self.request_frame();
        }
    }

    /// Handles the mouse wheel outside the page area (over the browser's
    /// toolbar): scrolls the viewport by (`dx`, `dy`) CSS px on the axes
    /// that the user can scroll. Returns true if it scrolled.
    pub fn wheel_page(&mut self, dx: f32, dy: f32) -> bool {
        let delta = (finite_or_zero(dx), finite_or_zero(dy));
        self.user_scroll(UserInput::Wheel, None, |_| (0.0, 0.0), delta)
    }

    /// Handles the mouse wheel at a point in viewport coordinates: scrolls
    /// by (`dx`, `dy`) CSS px the innermost scroll container under the
    /// pointer that can scroll in that direction, else the next one in its
    /// scroll chain, else the viewport (as Chromium chains scrolling;
    /// deviation: each event picks the scroll container again, Chromium
    /// keeps it for a whole wheel gesture). Returns true if something
    /// scrolled or a listener changed the page.
    pub fn wheel(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> bool {
        let (dx, dy) = (finite_or_zero(dx), finite_or_zero(dy));
        // The pointer is where the wheel turns (the hovered link and the
        // cursor follow it after the scroll).
        let point = self.point_while_locked(Point::new(x, y));
        let (x, y) = (point.x, point.y);
        self.input.pointer = Some(point);
        if self.frames.count() > 0 {
            let route = self.route_at(point);
            if route.in_frame() {
                let scrolled = self.wheel_in_frames(&route, dx, dy);
                // Other content is under the pointer now.
                self.update_hover(false);
                if scrolled {
                    self.note_hover_stale();
                }
                return scrolled;
            }
        }
        // With scripts: a `wheel` event that a listener can cancel (one on
        // the path is not passive) goes first, and a cancel keeps the page
        // from scrolling. With only passive listeners the page scrolls
        // first and the listeners see the new scroll position (Chromium's
        // compositor scrolls before the main thread dispatches the event).
        // The target is the one under the pointer before the scroll.
        let generation = self.dom_generation();
        let point = Point::new(x, y);
        let target = if self.script_input() {
            self.pointer_target(point)
        } else {
            None
        };
        let blocking = target.is_some_and(|t| self.wheel_is_blocking(t));
        if let Some(t) = target.filter(|_| blocking)
            && !self.fire_wheel(t, point, dx, dy)
        {
            return generation != self.dom_generation();
        }
        let start = self.hit_doc(x, y).map(|h| h.node);
        let scrolled = self.user_scroll(UserInput::Wheel, start, |_| (dx, dy), (dx, dy));
        if let Some(t) = target.filter(|_| !blocking) {
            self.fire_wheel(t, point, dx, dy);
        }
        // Listeners may have changed the page as well.
        scrolled || generation != self.dom_generation()
    }

    /// The wheel turned by `by` at `place` as in [`Page::wheel`] (`None`: as in
    /// [`Page::wheel_page`]), and the window has already moved the viewport by `moved`
    /// for it ([`MovingPage`](crate::MovingPage)): the page follows, and no listener can
    /// cancel that. `document`: [`MovingPage::document`](crate::MovingPage::document); if
    /// the page shows another one now, nothing happens. Returns true if the page scrolled.
    pub fn wheel_moved(
        &mut self,
        document: u64,
        place: Option<(f32, f32)>,
        by: (f32, f32),
        moved: (f32, f32),
    ) -> bool {
        let doc = self.doc.as_deref();
        if !doc.is_some_and(|doc| doc.is_document(document)) {
            return false;
        }
        let point = place.map(|(x, y)| self.point_while_locked(Point::new(x, y)));
        if point.is_some() {
            self.input.pointer = point;
        }
        // The target is the one before the scroll. The documents above a frame get no
        // event.
        let in_page = point.filter(|&point| {
            by != (0.0, 0.0)
                && self.script_input()
                && !(self.frames.count() > 0 && self.route_at(point).in_frame())
        });
        let target = in_page.and_then(|point| Some((point, self.pointer_target(point)?)));
        let scrolled = self.parts().is_some_and(|(doc, fonts)| {
            doc.update_layout(fonts);
            let by = Point::new(finite_or_zero(moved.0), finite_or_zero(moved.1));
            let to = doc.scroll + by;
            let scrolled = by != Point::default() && doc.gesture_scroll(NodeId::DOCUMENT, to);
            if scrolled && !doc.scroll_animations.in_gesture() {
                // One `scrollend` for all the steps of a notch.
                doc.scroll_animations.follow_wheel(NodeId::DOCUMENT);
            }
            scrolled
        });
        if scrolled {
            self.update_hover(false);
            self.note_scroll(None);
        }
        if let Some((point, target)) = target {
            self.fire_wheel_after(target, point, by);
        }
        scrolled
    }

    /// Scrolls so that the element is visible, as Chromium does for focus
    /// navigation: every scroll container that contains it, then the
    /// viewport, with "center if needed" on each axis (no scroll if it is
    /// visible, the nearest edge if it is partly visible, centered if it
    /// is not visible). Replaces a scroll to the fragment that waits for
    /// the page to load.
    pub fn scroll_into_view(&mut self, node: NodeId) {
        if let Some((doc, fonts)) = self.parts()
            && doc.scroll_into_view(node, fonts)
        {
            self.update_hover(false);
            self.note_scroll(None);
        }
    }

    /// The area that the scroll containers of `node` leave visible: the
    /// intersection of their scrollports, in document coordinates with the
    /// scroll offsets applied. `Some(None)` if they leave nothing visible;
    /// `None` if no scroll container contains the node (or there is no
    /// layout). The viewport is not part of it.
    pub fn scroll_clip(&mut self, node: NodeId) -> Option<Option<Rect>> {
        let (doc, fonts) = self.parts()?;
        doc.scroll_clip(node, fonts)
    }

    // ----- Fragments -----

    /// Scrolls to the element that the fragment indicates (HTML "scroll to
    /// the fragment"). Without a layout yet, scrolls after the first
    /// layout.
    pub(super) fn scroll_to_fragment(&mut self, fragment: &str) {
        if let Some((doc, fonts)) = self.parts()
            && doc.scroll_to_fragment(fragment, fonts)
        {
            self.update_hover(false);
            self.note_scroll(None);
        }
    }

    /// Makes the element that `fragment` indicates the target (`:target`)
    /// and returns it.
    pub(super) fn set_target(&mut self, fragment: Option<&str>) -> Option<NodeId> {
        let target = self
            .doc
            .as_ref()
            .and_then(|doc| crate::document::indicated(doc.dom(), fragment?));
        self.update_states(|s| s.target = target);
        target
    }
}

/// Replaces values that are not finite by 0.
fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}
