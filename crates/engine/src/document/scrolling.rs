//! The scrolls that scripts, links, the history, `focus()` and the user ask
//! for, at once or smooth (CSSOM View 1 §10 "scroll-behavior",
//! <https://drafts.csswg.org/cssom-view/#smooth-scrolling>; ADR 0077), the
//! steps of the running scrolls (`crate::scroll_animation`), and the snap
//! positions of the scroll containers that snap (CSS Scroll Snap 1,
//! `crate::snap`; ADR 0077 section 13).
//!
//! In this module the document ([`NodeId::DOCUMENT`]) stands for the
//! viewport.

use swb_dom::NodeId;
use swb_layout::Point;
use swb_style::ScrollBehavior;
use swb_text::FontContext;
use swb_web::ScrollMotion;

use super::DocumentState;
use crate::scroll_animation::{Motion, SNAP_LEAD_MS, StartAt};
use crate::scrollers::{UserInput, WheelNotches, scroll_range_scaled, snap_scroll_offset_scaled};
use crate::snap::{self, Port, SnapFrom};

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
            let max = self.viewport_range()?;
            return Some(snap_scroll_offset_scaled(to, max, self.view.scale));
        }
        self.scrollers.clamped(node, to)
    }

    /// The scroll range of the viewport in the current layout (the largest
    /// offsets, whole device px). `None` without a layout. The one place
    /// that computes it for scrolling.
    pub(crate) fn viewport_range(&self) -> Option<Point> {
        let content = self.fragments.as_ref()?.scroll_size;
        Some(scroll_range_scaled(
            content,
            self.view.viewport,
            self.view.scale,
        ))
    }

    /// Moves a scroll container to `offset` (clamped). True if it moved.
    /// Notes the move for the `scroll` event; stops nothing.
    pub(crate) fn put_offset(&mut self, node: NodeId, offset: Point) -> bool {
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

    /// Scrolls the scroll container `node` to `to` (clamped; for a snap
    /// container the snap position for it, as `from` says), at once or
    /// smoothly as `motion` and its `scroll-behavior` say. A scroll at once
    /// stops a running one; a smooth one replaces it, and does nothing if it
    /// has this target already. Returns where the container ends (a smooth
    /// scroll moves it in the next frames), and whether it moved now. Does
    /// not touch the scroll to a fragment that waits for the document.
    pub(crate) fn scroll_container(
        &mut self,
        node: NodeId,
        to: Point,
        from: SnapFrom,
        motion: ScrollMotion,
    ) -> (Point, bool) {
        let current = self.offset_of(node);
        let Some(end) = self.end_of(node, to) else {
            if node == NodeId::DOCUMENT {
                // A viewport without a layout (a document without styles):
                // the offset is kept as far as `clamp_scroll` can clamp it
                // (the layout clamps it again), and a running scroll stops.
                self.scroll_animations.interrupt(node);
                let moved = self.put_offset(node, to);
                return (self.scroll, moved);
            }
            return (current, false);
        };
        let to = self.snap_target(node, end, from);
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
        self.scroll_container(node, to, SnapFrom::Position, ScrollMotion::Smooth);
        true
    }

    /// Moves `node` by `delta` for the wheel or a key that the user turned
    /// at the page time `now`, over some frames. The delta adds to the target
    /// of the user's scroll that still moves it. A snap container goes to a
    /// snap position (a key: at once the position that it moves to; the
    /// wheel: after its animation, [`DocumentState::settle_wheel`]). Returns
    /// true if the target changed.
    pub(crate) fn user_scroll_smoothly(
        &mut self,
        node: NodeId,
        delta: Point,
        input: UserInput,
        now: f64,
    ) -> bool {
        self.pending_scroll = None;
        let key = input != UserInput::Wheel;
        let current = self.offset_of(node);
        let snaps = self.scrollers.snap_container(node).is_some();
        if key && snaps {
            return self.snap_key(node, current, delta, input, now);
        }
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
            if snaps {
                self.scrollers.forget_snap(node);
                self.scroll_animations.wheel_snap(node, delta);
            }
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

    /// A key moves the snap container `node` by `delta`: to the next snap
    /// position in its direction from where the content is now, in the time
    /// of a smooth scroll (measured in Chromium 148: also for `Home` and
    /// `End`, which take the nearest position). A key while the container
    /// moves counts from where it goes, so that three quick presses move by
    /// one item; without a snap position the steps add up.
    fn snap_key(
        &mut self,
        node: NodeId,
        current: Point,
        delta: Point,
        input: UserInput,
        now: f64,
    ) -> bool {
        let base = match self.scroll_animations.target(node) {
            Some((target, _)) if !turns_back(target - current, delta) => target,
            _ => current,
        };
        let Some(want) = self.end_of(node, base + delta) else {
            return false;
        };
        let from = if input == UserInput::KeyEnd {
            SnapFrom::Position
        } else {
            SnapFrom::Offset(current)
        };
        let to = self.snap_target(node, want, from);
        if to == current {
            self.scroll_animations.interrupt(node);
            return false;
        }
        self.scroll_animations
            .start(node, current, to, Motion::Smooth, StartAt::Time(now));
        true
    }

    /// The target of a scroll of the snap container `node` by the user
    /// without animation (page time `now`): the snap position (a key: the
    /// next one in its direction; the wheel: the nearest to where the
    /// notches of the gesture add up to, see [`DocumentState::wheel_target`]).
    /// `to` if it does not snap.
    pub(crate) fn user_snap_target(
        &mut self,
        node: NodeId,
        to: Point,
        input: UserInput,
        now: f64,
    ) -> Point {
        if self.scrollers.snap_container(node).is_none() {
            return to;
        }
        let from = match input {
            UserInput::Key => SnapFrom::Offset(self.offset_of(node)),
            UserInput::KeyEnd => SnapFrom::Position,
            UserInput::Wheel => return self.wheel_target(node, to, now),
        };
        self.snap_target(node, to, from)
    }

    /// [`DocumentState::user_snap_target`] for the viewport: `to` is not
    /// clamped yet.
    pub(crate) fn user_snap_target_viewport(
        &mut self,
        to: Point,
        input: UserInput,
        now: f64,
    ) -> Point {
        let node = NodeId::DOCUMENT;
        if self.scrollers.snap_container(node).is_none() {
            return to;
        }
        let Some(to) = self.end_of(node, to) else {
            return to;
        };
        self.user_snap_target(node, to, input, now)
    }

    /// A wheel notch without animation moves the snap container `node`
    /// from its offset to `to`. Chromium without animation (measured with
    /// Playwright's wheel in the headless shell, `head-wheel-*` of
    /// `tools/probes/scroll-snap.json`) moves at once and takes the nearest
    /// snap position to where the notches of the gesture add up, when they
    /// stop (three notches of 120 px on items 400 px apart end at 400, one
    /// notch stays at 0). With no timer here, each notch takes the nearest
    /// position to the sum of the gesture: a notch within 520 ms of the last
    /// one (the end of a gesture) that goes on in its direction adds to the
    /// sum that the container remembers.
    fn wheel_target(&mut self, node: NodeId, to: Point, now: f64) -> Point {
        let current = self.offset_of(node);
        let delta = to - current;
        let base = match self.scrollers.wheel_notches(node) {
            Some(n)
                if n.at == current
                    && now - n.time <= WHEEL_GESTURE_MS
                    && !turns_back(n.delta, delta) =>
            {
                n.raw
            }
            _ => current,
        };
        let raw = base + delta;
        let want = self.end_of(node, raw).unwrap_or(to);
        let at = self.snap_target(node, want, SnapFrom::Position);
        self.scrollers.note_wheel_notches(
            node,
            WheelNotches {
                raw,
                at,
                delta,
                time: now,
            },
        );
        at
    }

    /// The fingers on a trackpad, or the momentum after them, move `node` to
    /// `to` at once and without a snap ([`Page::wheel_gesture`]). True if it
    /// moved; one that does not move `node` stops nothing.
    ///
    /// [`Page::wheel_gesture`]: crate::Page::wheel_gesture
    pub(crate) fn gesture_scroll(&mut self, node: NodeId, to: Point) -> bool {
        self.pending_scroll = None;
        let Some(to) = self.end_of(node, to) else {
            return false;
        };
        if to == self.offset_of(node) {
            return false;
        }
        self.scrollers.forget_snap(node);
        self.scroll_animations.follow(node);
        self.put_offset(node, to)
    }

    /// The snap position of `node` for a scroll to `to` (clamped) as `from`
    /// says, which the container keeps at the next layouts; `to` if it does
    /// not snap there.
    fn snap_target(&mut self, node: NodeId, to: Point, from: SnapFrom) -> Point {
        if !self.scrollers.has_snap_containers() {
            return to;
        }
        self.scrollers.forget_snap(node);
        let Some(port) = self.snap_port(node) else {
            return to;
        };
        let Some(container) = self.scrollers.snap_container(node) else {
            return to;
        };
        let Some(snapped) = snap::choose(container, port, to, from) else {
            return to;
        };
        self.scrollers.note_snap(node, snapped.nodes);
        self.end_of(node, snapped.offset).unwrap_or(to)
    }

    /// The scrollport and the scroll range of a scroll container in the
    /// current layout.
    fn snap_port(&self, node: NodeId) -> Option<Port> {
        if node == NodeId::DOCUMENT {
            let max = self.viewport_range()?;
            return Some(Port {
                size: self.view.viewport,
                max,
            });
        }
        let b = self.scrollers.get(node)?;
        Some(Port {
            size: b.port,
            max: b.max,
        })
    }

    /// The animation of a wheel notch of the snap container `node` ended
    /// at its offset: it goes on to the snap position at or beyond it in the
    /// direction of the wheel (`delta`, the last notch), in 150 ms. Without
    /// one the container stays, and its gesture ends later.
    fn settle_wheel(&mut self, node: NodeId, delta: Point, now: f64) {
        let current = self.offset_of(node);
        let from = SnapFrom::Wheel(current - delta);
        let to = self.snap_target(node, current, from);
        if to != current {
            self.scroll_animations.start(
                node,
                current,
                to,
                Motion::Snap,
                StartAt::Time(now - SNAP_LEAD_MS),
            );
        }
    }

    /// The gesture of a trackpad that moved `node` ended: a snap container
    /// goes to the nearest snap position, and the scroll ends.
    fn settle_gesture(&mut self, node: NodeId, now: f64) {
        let current = self.offset_of(node);
        let to = self.snap_target(node, current, SnapFrom::Position);
        if to == current {
            self.scroll_animations.end(node, true);
        } else {
            self.scroll_animations
                .start(node, current, to, Motion::Snap, StartAt::Time(now));
        }
    }

    /// After a layout: each container that snaps goes to the element that
    /// it was snapped to (where it is now), or snaps for the first time
    /// (CSS Scroll Snap 1 §6.3; measured in Chromium 148: also for a new
    /// `scroll-snap-type` and the first layout). Not while it moves.
    pub(crate) fn snap_after_layout(&mut self) {
        if !self.scrollers.has_snap_containers() {
            return;
        }
        for node in self.scrollers.snapping_nodes().to_vec() {
            if self.scroll_animations.moves(node) {
                continue;
            }
            let (Some(container), Some(port)) =
                (self.scrollers.snap_container(node), self.snap_port(node))
            else {
                continue;
            };
            let current = self.offset_of(node);
            let nodes = self.scrollers.snapped_to(node);
            let Some(to) = snap::again(container, port, current, nodes) else {
                continue;
            };
            self.scrollers.note_snap(node, to.nodes);
            if let Some(offset) = self.end_of(node, to.offset) {
                self.put_offset(node, offset);
            }
        }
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
        for (node, delta) in self.scroll_animations.take_settled() {
            self.settle_wheel(node, delta, now);
        }
        for node in self.scroll_animations.take_rested() {
            self.settle_gesture(node, now);
        }
        moved
    }
}

/// The time without a wheel notch after which a gesture ends, in
/// milliseconds (the 520 ms of the `scrollend` of a wheel gesture).
const WHEEL_GESTURE_MS: f64 = 520.0;

/// True if a key step by `delta` goes against the rest of a movement.
fn turns_back(rest: Point, delta: Point) -> bool {
    rest.x * delta.x < 0.0 || rest.y * delta.y < 0.0
}
