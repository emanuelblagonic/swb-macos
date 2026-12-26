//! The scrolls that scripts, links and keys ask for (ADR 0175): the
//! position with its snap position (CSS Scroll Snap 1, `crate::snap`), at
//! once or as a smooth scroll (CSS Overflow 3 `scroll-behavior`,
//! `crate::scroll_animation`), and the steps of the running scrolls.
//!
//! In this module the document ([`NodeId::DOCUMENT`]) stands for the
//! viewport.

use swb_dom::NodeId;
use swb_layout::{Point, SnapContainer};
use swb_style::ScrollBehavior;
use swb_text::FontContext;
use swb_web::ScrollMotion;

use super::DocumentState;
use crate::scroll_animation::Motion;
use crate::scrollers::{scroll_range_scaled, snap_scroll_offset_scaled};
use crate::snap::{self, Port, SnapFrom};

impl DocumentState {
    /// The scroll offset of a scroll container.
    fn offset_of(&self, node: NodeId) -> Point {
        if node == NodeId::DOCUMENT {
            self.scroll
        } else {
            self.scrollers.offset(node)
        }
    }

    /// The scrollport and the scroll range of a scroll container in the
    /// current layout.
    fn port_of(&self, node: NodeId) -> Option<Port> {
        if node == NodeId::DOCUMENT {
            let size = self.view.viewport;
            let content = self.fragments.as_ref()?.scroll_size;
            return Some(Port {
                size,
                scale: self.view.scale,
                max: scroll_range_scaled(content, size, self.view.scale),
            });
        }
        let b = self.scrollers.get(node)?;
        Some(Port {
            size: b.port,
            scale: self.view.scale,
            max: b.max,
        })
    }

    /// Moves a scroll container to `offset` (clamped). True if it moved.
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

    /// True if a scroll with `motion` is smooth: `behavior` of the call, or
    /// `scroll-behavior` of the scroll container (of the root element for
    /// the viewport).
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

    /// Scrolls the scroll container `node` to `to` or to the snap position
    /// for it. It replaces a running scroll and a scroll to the fragment
    /// that waits for the document to load. Returns the offset that the
    /// container has at the end (a smooth scroll moves it in the next
    /// frames), and whether it moved now.
    pub(crate) fn scroll_container(
        &mut self,
        node: NodeId,
        to: Point,
        from: SnapFrom,
        motion: ScrollMotion,
    ) -> (Point, bool) {
        self.pending_scroll = None;
        let current = self.offset_of(node);
        let Some(port) = self.port_of(node) else {
            return (current, false);
        };
        let to = self.snapped(
            node,
            port,
            snap_scroll_offset_scaled(to, port.max, self.view.scale),
            from,
        );
        if to != current && self.is_smooth(node, motion) {
            self.scroll_animations
                .start(node, current, to, Motion::Smooth);
            return (to, false);
        }
        let stopped = self.scroll_animations.stop(node);
        let moved = self.put_offset(node, to);
        if stopped && !moved {
            self.scroll_animations.end(node, true);
        }
        (to, moved)
    }

    /// Starts a smooth scroll of the viewport to the position of a history
    /// entry. False if `scroll-behavior` is not `smooth`.
    pub(crate) fn restore_smoothly(&mut self, to: Point, fonts: &mut FontContext) -> bool {
        self.update_layout(fonts);
        let node = NodeId::DOCUMENT;
        if !self.is_smooth(node, ScrollMotion::Auto) {
            return false;
        }
        self.scroll_container(node, to, SnapFrom::Position, ScrollMotion::Smooth);
        true
    }

    /// The snap position of `node` for a scroll to `to` (clamped), which
    /// the container keeps at the next layouts; `to` if it does not snap.
    fn snapped(&mut self, node: NodeId, port: Port, to: Point, from: SnapFrom) -> Point {
        self.scrollers.forget_snap(node);
        let Some(container) = self.snap_container(node) else {
            return to;
        };
        let Some(snapped) = snap::choose(container, port, to, from) else {
            return to;
        };
        self.scrollers.note_snap(node, snapped.nodes);
        snapped.offset
    }

    /// The snap areas of a scroll container that snaps.
    fn snap_container(&self, node: NodeId) -> Option<&SnapContainer> {
        self.scrollers.snap_container(node)
    }

    /// The wheel moved the scroll container `node`. If it snaps, or if the
    /// trackpad says when its gesture ends, the scroll ends later: one
    /// `scrollend` for the gesture.
    pub(crate) fn wheel_scrolled(&mut self, node: NodeId) {
        if self.snap_container(node).is_some() || self.scroll_animations.in_gesture() {
            self.scroll_animations.settle(node);
        }
    }

    /// True if a scroll by (`dx`, `dy`) moves the viewport.
    pub(crate) fn viewport_can_scroll(&self, dx: f32, dy: f32) -> bool {
        let to = Point::new(self.scroll.x + dx, self.scroll.y + dy);
        self.port_of(NodeId::DOCUMENT).is_none_or(|port| {
            snap_scroll_offset_scaled(to, port.max, self.view.scale) != self.scroll
        })
    }

    /// Scrolls the snap container `node` for a key that moves it by
    /// `delta`: to the next snap position in the direction. `None` if it
    /// does not snap.
    ///
    /// As in Chrome (measured), a key during a movement to a snap position
    /// counts from where the content is, so that three quick presses move
    /// by one item; without a snap position the steps add up.
    pub(crate) fn key_snap(&mut self, node: NodeId, delta: Point) -> Option<bool> {
        self.snap_container(node)?;
        let port = self.port_of(node)?;
        let current = self.offset_of(node);
        let base = match self.scroll_animations.key_target(node) {
            Some(target) if !turns_back(target - current, delta) => target,
            _ => current,
        };
        let want = snap_scroll_offset_scaled(base + delta, port.max, self.view.scale);
        // Home and End go to the end, not in a direction.
        let far = delta.x.abs().max(delta.y.abs()) >= swb_style::Length::MAX_PX;
        let kind = if far {
            SnapFrom::Position
        } else {
            SnapFrom::Offset(current)
        };
        let to = self.snapped(node, port, want, kind);
        if to == current {
            if self.scroll_animations.stop(node) {
                self.scroll_animations.end(node, true);
            }
            return Some(false);
        }
        let motion = if self.scrollers.snapped_to(node) == [None, None] {
            Motion::Key
        } else {
            Motion::Smooth
        };
        self.scroll_animations.start(node, current, to, motion);
        Some(true)
    }

    /// After a layout: each container that snaps goes to the element that
    /// it was snapped to, or snaps for the first time (CSS Scroll Snap 1
    /// §6.3). Not while it moves.
    pub(crate) fn snap_after_layout(&mut self) {
        if !self.scrollers.has_snap_containers() {
            return;
        }
        for node in self.scrollers.snapping_nodes() {
            if self.scroll_animations.moves(node) {
                continue;
            }
            let (Some(container), Some(port)) = (self.snap_container(node), self.port_of(node))
            else {
                continue;
            };
            let nodes = self.scrollers.snapped_to(node);
            let Some(to) = snap::again(container, port, self.offset_of(node), nodes) else {
                continue;
            };
            self.scrollers.note_snap(node, to.nodes);
            self.put_offset(node, to.offset);
        }
    }

    /// Moves the running scrolls to the time `now` of the frame. True if
    /// something moved.
    pub(crate) fn step_scrolls(&mut self, now: f64) -> bool {
        if !self.scroll_animations.is_active() {
            return false;
        }
        let step = self.scroll_animations.step(now);
        let mut moved = false;
        for (node, offset) in step.moves {
            moved |= self.put_offset(node, offset);
        }
        for node in step.settled {
            let Some(port) = self.port_of(node) else {
                continue;
            };
            let current = self.offset_of(node);
            let to = self.snapped(node, port, current, SnapFrom::Position);
            if to == current {
                self.scroll_animations.end(node, true);
            } else {
                self.scroll_animations
                    .start(node, current, to, Motion::Snap);
            }
        }
        moved
    }
}

/// True if a key step by `delta` goes against the rest of a movement.
fn turns_back(rest: Point, delta: Point) -> bool {
    rest.x * delta.x < 0.0 || rest.y * delta.y < 0.0
}
