//! The scrolls that scripts, links, the history, `focus()` and the user ask
//! for, at once or smooth (CSSOM View 1 §10 "scroll-behavior",
//! <https://drafts.csswg.org/cssom-view/#smooth-scrolling>; ADR 0077), and
//! the steps of the running scrolls (`crate::scroll_animation`).
//!
//! In this module the document ([`NodeId::DOCUMENT`]) stands for the
//! viewport.

use swb_dom::NodeId;
use swb_layout::Point;
use swb_style::ScrollBehavior;
use swb_text::FontContext;
use swb_web::ScrollMotion;

use super::DocumentState;
use crate::scroll_animation::{Motion, StartAt};
use crate::scrollers::{scroll_range_scaled, snap_scroll_offset_scaled};

impl DocumentState {
    /// The scroll offset of a scroll container.
    pub(crate) fn offset_of(&self, node: NodeId) -> Point {
        if node == NodeId::DOCUMENT {
            self.scroll
        } else {
            self.scrollers.offset(node)
        }
    }

    /// Where a scroll of `node` to `to` ends: clamped to the scroll range and
    /// rounded to whole device px. `None` if `node` is not a scroll container
    /// of the current layout.
    fn end_of(&self, node: NodeId, to: Point) -> Option<Point> {
        if node == NodeId::DOCUMENT {
            let content = self.fragments.as_ref()?.scroll_size;
            let scale = self.view.scale;
            let max = scroll_range_scaled(content, self.view.viewport, scale);
            return Some(snap_scroll_offset_scaled(to, max, scale));
        }
        self.scrollers.clamped(node, to)
    }

    /// Moves a scroll container to `offset` (clamped). True if it moved.
    /// Notes the move for the `scroll` event; stops nothing.
    fn put_offset(&mut self, node: NodeId, offset: Point) -> bool {
        if node == NodeId::DOCUMENT {
            let before = std::mem::replace(&mut self.scroll, offset);
            self.clamp_scroll();
            if self.scroll == before {
                return false;
            }
        } else {
            if !self.scrollers.set(node, offset) {
                return false;
            }
            self.display_list = None;
        }
        self.note_scrolled(node);
        true
    }

    /// True if a scroll with `motion` is smooth: the `behavior` of the call,
    /// or `scroll-behavior` of the scroll container (of the root element for
    /// the viewport; measured in Chromium 148: the `body`'s value does not
    /// count).
    fn is_smooth(&self, node: NodeId, motion: ScrollMotion) -> bool {
        match motion {
            ScrollMotion::Smooth => true,
            ScrollMotion::Instant => false,
            ScrollMotion::Auto => {
                let element = if node == NodeId::DOCUMENT {
                    self.dom.document_element()
                } else {
                    Some(node)
                };
                let style = element.and_then(|e| self.styles.as_ref()?.get(e));
                style.is_some_and(|s| s.rare().scroll_behavior == ScrollBehavior::Smooth)
            }
        }
    }

    /// When a smooth scroll that starts now starts: at the time of the
    /// rendering update that runs (an animation frame callback made the
    /// call), else with the next frame (measured in Chromium 148).
    fn animation_start(&self) -> StartAt {
        self.frame_time.map_or(StartAt::NextFrame, StartAt::Time)
    }

    /// Scrolls the scroll container `node` to `to` (clamped), at once or
    /// smoothly as `motion` and its `scroll-behavior` say. A scroll at once
    /// stops a running one; a smooth one replaces it, and does nothing if it
    /// has this target already. Returns where the container ends (a smooth
    /// scroll moves it in the next frames), and whether it moved now. Does
    /// not touch the scroll to a fragment that waits for the document.
    pub(crate) fn scroll_container(
        &mut self,
        node: NodeId,
        to: Point,
        motion: ScrollMotion,
    ) -> (Point, bool) {
        let current = self.offset_of(node);
        let Some(to) = self.end_of(node, to) else {
            return (current, false);
        };
        if to != current && self.is_smooth(node, motion) {
            let at = self.animation_start();
            self.scroll_animations
                .start(node, current, to, Motion::Smooth, at);
            return (to, false);
        }
        self.scroll_animations.interrupt(node);
        (to, self.put_offset(node, to))
    }

    /// Scrolls the viewport to the position of a history entry of the same
    /// document, smoothly if the root element has `scroll-behavior:
    /// smooth` (measured in Chromium 148). False if it does not: the caller
    /// scrolls at once.
    pub(crate) fn restore_smoothly(&mut self, to: Point, fonts: &mut FontContext) -> bool {
        self.update_layout(fonts);
        let node = NodeId::DOCUMENT;
        if !self.is_smooth(node, ScrollMotion::Auto) {
            return false;
        }
        self.pending_scroll = None;
        self.scroll_container(node, to, ScrollMotion::Smooth);
        true
    }

    /// Moves `node` by `delta` for the wheel or a key that the user turned
    /// at the page time `now`, over some frames. The delta adds to the target
    /// of the user's scroll that still moves it. Returns true if the target
    /// changed.
    pub(crate) fn user_scroll_smoothly(
        &mut self,
        node: NodeId,
        delta: Point,
        key: bool,
        now: f64,
    ) -> bool {
        self.pending_scroll = None;
        let current = self.offset_of(node);
        let running = self.scroll_animations.target(node);
        let user = running.filter(|(_, motion)| !matches!(motion, Motion::Smooth));
        let base = user.map_or(current, |(target, _)| target);
        let Some(to) = self.end_of(node, Point::new(base.x + delta.x, base.y + delta.y)) else {
            return false;
        };
        if to == base {
            return false;
        }
        if !key {
            self.scroll_animations.wheel_notch(node);
        }
        let motion = if key {
            Motion::Key
        } else {
            Motion::Wheel {
                again: user.is_some(),
            }
        };
        self.scroll_animations
            .start(node, current, to, motion, StartAt::Time(now));
        true
    }

    /// Moves the running scrolls to the time `now` of the frame. True if
    /// something moved.
    pub(crate) fn step_scrolls(&mut self, now: f64) -> bool {
        if !self.scroll_animations.is_active() {
            return false;
        }
        let mut moved = false;
        for (node, offset) in self.scroll_animations.step(now) {
            moved |= self.put_offset(node, offset);
        }
        moved
    }
}
