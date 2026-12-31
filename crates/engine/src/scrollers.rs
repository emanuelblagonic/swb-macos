//! Scroll containers of a page (CSS Overflow 3 §3,
//! <https://www.w3.org/TR/css-overflow-3/#scroll-container>): their scroll
//! offsets, kept across layouts and keyed by the element; their scroll
//! ranges from the last layout; the scroll chain of a node; and the
//! alignment of a box in a scrollport for "scroll into view". The viewport
//! is scrolled by `DocumentState` (`document/queries.rs`). Design: ADR 0019.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use swb_dom::{Document, NodeId};
use swb_layout::{
    FragmentRef, FragmentTree, Point, Rect, Size, SnapContainer, clamp_scroll_offset,
    is_fixed_containing_block, is_snap_container, snap_containers,
};
use swb_style::{ComputedStyle, Display, Overflow, Position, PseudoKind, StyleMap};

/// What the user scrolls with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UserInput {
    /// The wheel: the content moves by the delta of each notch.
    Wheel,
    /// A key that moves by a step.
    Key,
    /// `Home` and `End`: to the start or the end of the content.
    KeyEnd,
}

/// One scroll container, from the last layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScrollBox {
    /// The largest scroll offset on each axis.
    pub(crate) max: Point,
    /// The size of the scrollport (the padding box).
    pub(crate) port: Size,
    /// The size of the scrollable overflow rectangle (at least the
    /// scrollport).
    pub(crate) scroll_size: Size,
    /// True if the user can scroll horizontally (`overflow-x` is not
    /// `hidden`; `hidden` scrolls only programmatically).
    pub(crate) user_x: bool,
    /// True if the user can scroll vertically.
    pub(crate) user_y: bool,
}

impl ScrollBox {
    /// The axes on which the user can scroll it now.
    pub(crate) fn user_axes(&self) -> (bool, bool) {
        (
            self.user_x && self.max.x > 0.0,
            self.user_y && self.max.y > 0.0,
        )
    }
}

/// The scroll containers of a document and their scroll offsets.
#[derive(Clone, Debug)]
pub(crate) struct Scrollers {
    /// Scroll offsets that are not zero, clamped to the ranges of the last
    /// layout.
    offsets: HashMap<NodeId, Point>,
    /// The offsets of elements in the document that have no box or do not scroll now: they come
    /// back with the scroll container (measured in Chrome 159 with `display: none` and
    /// `overflow: visible`). Scripts read 0 until then.
    saved: HashMap<NodeId, Point>,
    /// The scroll containers of the last layout.
    boxes: HashMap<NodeId, ScrollBox>,
    /// The transformed elements of the last layout (containing blocks of
    /// absolutely positioned and fixed boxes), as layout decides it
    /// (`swb_layout::is_fixed_containing_block`: not inline boxes).
    transformed: HashSet<NodeId>,
    /// The page scale S of the last layout (desktop scale times zoom): at S
    /// other than 1 the offsets and ranges are whole device px, as the
    /// viewport's (see [`snap_scroll_offset_scaled`]). 1 before the first
    /// layout.
    scale: f32,
    /// The scroll containers that snap (`scroll-snap-type`) in the last
    /// layout, with their snap areas; the document stands for the viewport.
    /// Empty for a document without one: the walk for the areas runs only
    /// when the layout has a snap container (ADR 0077 section 13).
    snap: HashMap<NodeId, SnapContainer>,
    /// The snap containers in tree order, for the steps that visit them all.
    snap_order: Vec<NodeId>,
    /// The elements that a snap container is snapped to on the horizontal
    /// and the vertical axis: a new layout keeps the container on them
    /// (CSS Scroll Snap 1 §6.3).
    snapped: HashMap<NodeId, [Option<NodeId>; 2]>,
    /// The notches of a wheel gesture without animation in a snap container
    /// (see [`WheelNotches`]).
    wheel_notches: HashMap<NodeId, WheelNotches>,
}

/// The wheel notches that a snap container took without animation: where
/// they add up to (`raw`, before the snap), where the container went
/// (`at`), and the time of the last one. A notch that comes within the
/// gesture adds to `raw`, as the notches of a gesture with animation do.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WheelNotches {
    /// The sum of the notches from where the gesture started.
    pub(crate) raw: Point,
    /// The offset that the container took.
    pub(crate) at: Point,
    /// The last notch.
    pub(crate) delta: Point,
    /// The page time of the last notch, in milliseconds.
    pub(crate) time: f64,
}

/// The ancestors that do not move a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Skip {
    None,
    /// Up to the nearest positioned or transformed ancestor.
    ToPositioned,
    /// Up to the nearest transformed ancestor.
    ToTransformed,
}

impl Skip {
    /// What the walk skips above a box with `position`. A box between another one and its
    /// containing block does not change what that one skips.
    fn above(self, position: Position) -> Skip {
        match position {
            Position::Fixed if self == Skip::None => Skip::ToTransformed,
            Position::Absolute if self == Skip::None => Skip::ToPositioned,
            _ => self,
        }
    }
}

/// The answers of [`Scrollers::nearest`] for the ancestors of boxes.
pub(crate) type NearestScrollers = HashMap<(NodeId, Skip), Option<NodeId>>;

/// The `position` of an element with a box.
fn box_position(style: Option<&Arc<ComputedStyle>>) -> Position {
    style
        .filter(|s| s.display != Display::Contents && s.display != Display::None)
        .map_or(Position::Static, |s| s.position)
}

impl Scrollers {
    /// Forgets the elements that left the arena `dom`.
    pub(crate) fn drop_gone(&mut self, dom: &Document) {
        self.offsets.retain(|node, _| dom.has(*node));
        self.saved.retain(|node, _| dom.has(*node));
        self.boxes.retain(|node, _| dom.has(*node));
        self.transformed.retain(|node| dom.has(*node));
        self.snapped.retain(|node, _| dom.has(*node));
        self.wheel_notches.retain(|node, _| dom.has(*node));
    }
}

impl Default for Scrollers {
    fn default() -> Self {
        Self {
            offsets: HashMap::new(),
            saved: HashMap::new(),
            boxes: HashMap::new(),
            transformed: HashSet::new(),
            scale: 1.0,
            snap: HashMap::new(),
            snap_order: Vec::new(),
            snapped: HashMap::new(),
            wheel_notches: HashMap::new(),
        }
    }
}

impl Scrollers {
    /// The scroll offsets, for layout walks and paint.
    pub(crate) fn offsets(&self) -> &HashMap<NodeId, Point> {
        &self.offsets
    }

    /// The scroll container of element `node`, if it is one.
    pub(crate) fn get(&self, node: NodeId) -> Option<&ScrollBox> {
        self.boxes.get(&node)
    }

    /// A number that stands for the scroll containers that the user can scroll, and their
    /// axes.
    pub(crate) fn user_serial(&self) -> u64 {
        // The order in the map is not fixed.
        self.boxes.iter().fold(0, |sum, (node, b)| {
            let (x, y) = b.user_axes();
            let mut hasher = DefaultHasher::new();
            (node, x, y).hash(&mut hasher);
            if x || y {
                sum.wrapping_add(hasher.finish())
            } else {
                sum
            }
        })
    }

    /// The scroll offset of `node` (zero if it is not scrolled).
    pub(crate) fn offset(&self, node: NodeId) -> Point {
        self.offsets.get(&node).copied().unwrap_or_default()
    }

    /// The scroll offsets, and those of the elements that do not scroll now: what the `scroll`
    /// events compare, because an element that is hidden and shown gets none.
    pub(crate) fn offsets_and_saved(&self) -> HashMap<NodeId, Point> {
        let mut offsets = self.offsets.clone();
        offsets.extend(self.saved.iter().map(|(node, offset)| (*node, *offset)));
        offsets
    }

    /// True if `node` is scrolled, or was when it last had a scroll container.
    pub(crate) fn is_scrolled(&self, node: NodeId) -> bool {
        self.offsets.contains_key(&node) || self.saved.contains_key(&node)
    }

    /// `node` left the document: when it comes back, it starts at 0.
    pub(crate) fn forget_offset(&mut self, node: NodeId) {
        self.offsets.remove(&node);
        self.saved.remove(&node);
    }

    /// Takes the scroll containers of a new layout at the page scale `scale`.
    /// The offsets of elements in `dom` that are no longer scroll containers
    /// are kept for when they come back, those of removed elements are
    /// dropped, and the others are clamped to the new ranges. Under a scale the
    /// ranges and offsets are whole device px, as the viewport's (measured
    /// in Chromium 148, the cases `scroller-*` of
    /// `tools/probes/zoom-chromium.json` and `z4-scroll-*` of
    /// `tools/probes/zoom-scale.json`, which have the desktop scale as well:
    /// `scrollTop` 1235 becomes
    /// 1235.4545 at 110 %, the end of 7200 px of content in a box of 300 px
    /// is 6897.27).
    pub(crate) fn update(&mut self, dom: &Document, tree: &FragmentTree, scale: f32) {
        self.scale = scale;
        self.boxes.clear();
        self.transformed.clear();
        let mut snaps = false;
        tree.walk(|fragment, _| {
            if let FragmentRef::Box(b) = fragment {
                snaps |= is_snap_container(b);
            }
            if let FragmentRef::Box(b) = fragment
                && is_fixed_containing_block(b)
                && b.pseudo.is_none()
                && let Some(node) = b.node
            {
                self.transformed.insert(node);
            }
            if let FragmentRef::Box(b) = fragment
                && let (Some(node), Some(overflow)) = (b.scroll_node(), b.scrollable_overflow)
            {
                let port = b.scrollport();
                let max = scroll_range_scaled(
                    Size::new(overflow.width, overflow.height),
                    Size::new(port.width, port.height),
                    scale,
                );
                self.boxes.insert(
                    node,
                    ScrollBox {
                        max,
                        port: Size::new(port.width, port.height),
                        scroll_size: Size::new(overflow.width, overflow.height),
                        user_x: b.style.overflow_x != Overflow::Hidden,
                        user_y: b.style.overflow_y != Overflow::Hidden,
                    },
                );
            }
        });
        self.snap.clear();
        self.snap_order.clear();
        if snaps {
            for container in snap_containers(tree) {
                let node = container.node.unwrap_or(NodeId::DOCUMENT);
                self.snap_order.push(node);
                self.snap.insert(node, container);
            }
        }
        if !self.snapped.is_empty() {
            let snap = &self.snap;
            self.snapped.retain(|node, _| snap.contains_key(node));
        }
        if !self.wheel_notches.is_empty() {
            let snap = &self.snap;
            self.wheel_notches.retain(|node, _| snap.contains_key(node));
        }
        let boxes = &self.boxes;
        let offsets = &mut self.offsets;
        self.saved.retain(|node, offset| {
            if boxes.contains_key(node) {
                offsets.insert(*node, *offset);
                return false;
            }
            dom.is_connected(*node)
        });
        let saved = &mut self.saved;
        offsets.retain(|node, offset| {
            if let Some(b) = boxes.get(node) {
                *offset = snap_scroll_offset_scaled(*offset, b.max, scale);
                return *offset != Point::default();
            }
            if dom.is_connected(*node) {
                saved.insert(*node, *offset);
            }
            false
        });
    }

    /// True if a scroll container of the last layout snaps.
    pub(crate) fn has_snap_containers(&self) -> bool {
        !self.snap.is_empty()
    }

    /// The scroll containers that snap, in tree order (the document is the
    /// viewport).
    pub(crate) fn snapping_nodes(&self) -> &[NodeId] {
        &self.snap_order
    }

    /// The snap areas of `node`, if it snaps.
    pub(crate) fn snap_container(&self, node: NodeId) -> Option<&SnapContainer> {
        self.snap.get(&node)
    }

    /// The elements that `node` is snapped to on each axis.
    pub(crate) fn snapped_to(&self, node: NodeId) -> [Option<NodeId>; 2] {
        self.snapped.get(&node).copied().unwrap_or_default()
    }

    /// Notes the elements that `node` is snapped to.
    pub(crate) fn note_snap(&mut self, node: NodeId, to: [Option<NodeId>; 2]) {
        self.snapped.insert(node, to);
    }

    /// The wheel notches that `node` took without animation, if any.
    pub(crate) fn wheel_notches(&self, node: NodeId) -> Option<WheelNotches> {
        self.wheel_notches.get(&node).copied()
    }

    /// Notes the wheel notches that `node` took.
    pub(crate) fn note_wheel_notches(&mut self, node: NodeId, notches: WheelNotches) {
        self.wheel_notches.insert(node, notches);
    }

    /// `node` scrolls to a place that is not a snap position: it is not
    /// snapped to an element any more.
    pub(crate) fn forget_snap(&mut self, node: NodeId) {
        self.snapped.remove(&node);
    }

    /// Sets the scroll offset of scroll container `node`, clamped to its
    /// range. Returns true if it changed. Does nothing for other nodes.
    pub(crate) fn set(&mut self, node: NodeId, offset: Point) -> bool {
        let Some(b) = self.boxes.get(&node) else {
            return false;
        };
        let new = snap_scroll_offset_scaled(offset, b.max, self.scale);
        let old = self.offset(node);
        if new == old {
            return false;
        }
        if new == Point::default() {
            self.offsets.remove(&node);
        } else {
            self.offsets.insert(node, new);
        }
        true
    }

    /// `offset` clamped to the range of scroll container `node` and rounded
    /// to whole device px: where a scroll to it ends. `None` if `node` is
    /// not a scroll container.
    pub(crate) fn clamped(&self, node: NodeId, offset: Point) -> Option<Point> {
        let b = self.boxes.get(&node)?;
        Some(snap_scroll_offset_scaled(offset, b.max, self.scale))
    }

    /// The offset that the user scrolls `node` to with a delta of (`dx`,
    /// `dy`): the axes with `overflow: hidden` do not move. `None` if no
    /// axis that the user can scroll can move in the direction of the
    /// delta (the offset is at the end of the range), or if `node` is not
    /// a scroll container.
    pub(crate) fn user_target(&self, node: NodeId, dx: f32, dy: f32) -> Option<Point> {
        let b = self.boxes.get(&node)?;
        let offset = self.offset(node);
        let can = |delta: f32, offset: f32, max: f32| {
            (delta > 0.0 && offset < max) || (delta < 0.0 && offset > 0.0)
        };
        let x = b.user_x && can(dx, offset.x, b.max.x);
        let y = b.user_y && can(dy, offset.y, b.max.y);
        (x || y).then(|| {
            let dx = if b.user_x { dx } else { 0.0 };
            let dy = if b.user_y { dy } else { 0.0 };
            Point::new(offset.x + dx, offset.y + dy)
        })
    }

    /// The scroll containers whose offsets move `node` (an element or a
    /// text node), innermost first: its ancestors in the chain of
    /// containing blocks (an absolutely positioned element skips the
    /// ancestors below its nearest positioned or transformed ancestor, a
    /// fixed element those below its nearest transformed ancestor, so
    /// without one all of them), and with `include_self` the element
    /// `node` itself. For a text node, the chain starts at its parent
    /// element. The ancestors are those of the flat tree (ADR 0036 section
    /// 4). This is the scroll chain of wheel and keyboard scrolling
    /// and the list of boxes that "scroll into view" scrolls. The same rule
    /// as `swb_layout::ScrollState`. At most the DOM depth long.
    pub(crate) fn chain(
        &self,
        doc: &Document,
        styles: &StyleMap,
        node: NodeId,
        include_self: bool,
    ) -> Vec<NodeId> {
        self.chain_and_fixed(doc, styles, node, include_self).0
    }

    /// [`Scrollers::chain`], and whether `node` is fixed to the viewport (a
    /// fixed box or inside one, without a transformed ancestor between
    /// them): a scroll of the viewport does not move it.
    pub(crate) fn chain_and_fixed(
        &self,
        doc: &Document,
        styles: &StyleMap,
        node: NodeId,
        include_self: bool,
    ) -> (Vec<NodeId>, bool) {
        let start = if doc.get(node).is_some_and(swb_dom::Node::is_element) {
            Some(node)
        } else {
            doc.flat_parent_element(node)
        };
        let mut chain = Vec::new();
        let mut skip = Skip::None;
        // True while `element` is `node` itself.
        let mut is_self = start == Some(node);
        let mut current = start;
        while let Some(element) = current {
            let position = box_position(styles.get(element));
            if !is_self {
                skip = self.skip_at(element, position, skip);
            }
            if (include_self || !is_self) && skip == Skip::None && self.boxes.contains_key(&element)
            {
                chain.push(element);
            }
            skip = skip.above(position);
            is_self = false;
            current = doc.flat_parent_element(element);
        }
        (chain, skip == Skip::ToTransformed)
    }

    /// What a walk up that skips `skip` skips at the ancestor `element` with `position`.
    fn skip_at(&self, element: NodeId, position: Position, skip: Skip) -> Skip {
        // As layout decides it (`swb_layout::is_fixed_containing_block`).
        let transformed = self.transformed.contains(&element);
        match skip {
            Skip::ToPositioned if position != Position::Static || transformed => Skip::None,
            Skip::ToTransformed if transformed => Skip::None,
            _ => skip,
        }
    }

    /// The scroll container that moves the box of `owner`, an element or a pseudo-element of it
    /// (the first of [`Scrollers::chain`]); `None` for the viewport. `known` keeps the answers
    /// for the ancestors, so that many boxes of one tree cost one walk.
    pub(crate) fn nearest(
        &self,
        doc: &Document,
        styles: &StyleMap,
        (node, pseudo): (NodeId, Option<PseudoKind>),
        known: &mut NearestScrollers,
    ) -> Option<NodeId> {
        let (style, mut current) = match pseudo {
            Some(kind) => (styles.pseudo(node, kind), Some(node)),
            None => (styles.get(node), doc.flat_parent_element(node)),
        };
        let mut skip = Skip::None.above(box_position(style));
        let mut passed = Vec::new();
        let mut found = None;
        while let Some(element) = current {
            if let Some(answer) = known.get(&(element, skip)) {
                found = *answer;
                break;
            }
            passed.push((element, skip));
            let position = box_position(styles.get(element));
            skip = self.skip_at(element, position, skip);
            if skip == Skip::None && self.boxes.contains_key(&element) {
                found = Some(element);
                break;
            }
            skip = skip.above(position);
            current = doc.flat_parent_element(element);
        }
        known.extend(passed.into_iter().map(|key| (key, found)));
        found
    }

    /// The scrollports (padding boxes) of the scroll containers in
    /// `nodes`, as painted in document coordinates at the viewport scroll
    /// offset `scroll` (with the scroll offsets of scroll containers, and
    /// transforms and fixed and sticky positioning; a transformed
    /// scrollport gives its bounding box), as `Page::element_box`.
    pub(crate) fn ports(
        &self,
        tree: &FragmentTree,
        nodes: &[NodeId],
        scroll: Point,
    ) -> HashMap<NodeId, Rect> {
        let mut ports = HashMap::new();
        if nodes.is_empty() {
            return ports;
        }
        let wanted: HashSet<NodeId> = nodes.iter().copied().collect();
        tree.walk_painted(&self.offsets, scroll, |fragment, rect, matrix| {
            if let FragmentRef::Box(b) = fragment
                && let Some(node) = b.scroll_node()
                && wanted.contains(&node)
            {
                ports.insert(node, matrix.map_visible(&rect.inset(&b.border)));
            }
        });
        ports
    }
}

/// A scroll offset in whole device px under a page scale S (the desktop
/// scale times the zoom; ADR 0063). Measured in Chromium 148: a scale other
/// than 1 keeps the scroll offset in device px, where it keeps whole CSS px
/// at scale 1. The offset in CSS px is a multiple of `1 / scale`, rounded to
/// the nearest (halves up) and clamped to `0..=max` (NaN becomes 0). At
/// scale 1 it is a whole number of CSS px.
pub(crate) fn snap_scroll_offset_scaled(offset: Point, max: Point, scale: f32) -> Point {
    let snap = |v: f32| (v * scale).round() / scale;
    clamp_scroll_offset(Point::new(snap(offset.x), snap(offset.y)), max)
}

/// The viewport's largest scroll offset under a page scale: as
/// `swb_layout::scroll_range`, in whole device px (the sizes times the scale
/// are rounded; a page of 21593.7 device px in a viewport of 800 gives
/// 20794, which is 23104.44 CSS px at 90 %).
pub(crate) fn scroll_range_scaled(content: Size, port: Size, scale: f32) -> Point {
    let range = |content: f32, port: f32| {
        ((content * scale).round() - (port * scale).round()).max(0.0) / scale
    };
    Point::new(
        range(content.width, port.width),
        range(content.height, port.height),
    )
}

/// The page step of Page Up, Page Down and Space for a scrollport of
/// `length` px, as Chromium computes it (`ScrollableArea::PageStep`):
/// 87.5 % of the length in whole pixels, truncated, at least 1.
pub(crate) fn page_step(length: f32) -> f32 {
    (length.round() * 0.875).trunc().max(1.0)
}

/// How "scroll into view" aligns a box in a scrollport on one axis
/// (CSSOM View, <https://drafts.csswg.org/cssom-view/#scroll-a-target-into-view>).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Align {
    /// The start edges together (`"start"`; the block axis of fragment
    /// navigation).
    Start,
    /// The centers together (`"center"`).
    Center,
    /// The end edges together (`"end"`).
    End,
    /// No scroll if the box is visible, else the nearest edges together
    /// (`"nearest"`).
    Nearest,
    /// Chromium's "center if needed" for focus navigation: no scroll if
    /// the box is visible (or, with a value, if that many px of it are
    /// visible) or covers the view; the nearest edge if it is partly
    /// visible; centered if it is not visible.
    CenterIfNeeded(Option<f32>),
}

impl Align {
    /// [`Align::position`] for a view whose first `before` px and last
    /// `after` px are left out (the `scroll-padding` of the scroll
    /// container, CSS Scroll Snap 1): the box is placed in the rest of the
    /// view, and "visible" means visible there.
    pub(crate) fn position_padded(
        self,
        start: f32,
        size: f32,
        scroll: f32,
        view: f32,
        (before, after): (f32, f32),
    ) -> f32 {
        self.position(start, size, scroll + before, view - before - after) - before
    }

    /// The scroll position on one axis that shows `start..start + size` in
    /// a view of `view` px scrolled to `scroll` (all in the coordinates of
    /// the scrolled content). Not clamped to the scroll range.
    pub(crate) fn position(self, start: f32, size: f32, scroll: f32, view: f32) -> f32 {
        match self {
            Align::Start => start,
            Align::Center => start + size / 2.0 - view / 2.0,
            Align::End => start + size - view,
            Align::Nearest => nearest(start, size, scroll, view),
            Align::CenterIfNeeded(min_reveal) => {
                center_if_needed(start, size, scroll, view, min_reveal)
            }
        }
    }
}

/// The `"nearest"` alignment of CSSOM View: no scroll if the box is inside
/// the view or covers it; otherwise its start edge at the view's start if
/// it is before the view and smaller than it (or after the view and
/// larger), else its end edge at the view's end.
fn nearest(start: f32, size: f32, scroll: f32, view: f32) -> f32 {
    let (end, view_end) = (start + size, scroll + view);
    if (start >= scroll && end <= view_end) || (start <= scroll && end >= view_end) {
        scroll
    } else if (start < scroll && size < view) || (end > view_end && size > view) {
        start
    } else {
        end - view
    }
}

/// Chromium's "center if needed" alignment (`ScrollAlignment` in Blink):
/// no scroll if the box is visible (or, with `min_reveal`, if that much of
/// it is visible) or covers the view; the nearest edge if it is partly
/// visible; centered if it is not visible.
fn center_if_needed(start: f32, size: f32, scroll: f32, view: f32, min_reveal: Option<f32>) -> f32 {
    let (end, view_end) = (start + size, scroll + view);
    let visible = (end.min(view_end) - start.max(scroll)).max(0.0);
    if visible >= size || min_reveal.is_some_and(|m| visible >= m) || visible >= view {
        scroll
    } else if visible > 0.0 {
        // The nearest edge is the end if the box is after the view and
        // smaller than it, or before the view and larger than it.
        let align_end = (end > view_end && size < view) || (end < view_end && size > view);
        if align_end { end - view } else { start }
    } else {
        start + size / 2.0 - view / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Chromium 148's `scrollTop` after `scrollTop = 1235.3` and `1e9` at
    /// a device scale (`z4-scroll-*` of `tools/probes/zoom-scale.json`):
    /// whole device px, whatever the page zoom.
    #[test]
    fn offsets_are_whole_device_px_at_a_scale() {
        let at = |scale: f32, y: f32, max: f32| {
            snap_scroll_offset_scaled(Point::new(0.0, y), Point::new(0.0, max), scale).y
        };
        assert_eq!(at(2.0, 1235.3, 3133.0), 1235.5);
        assert!((at(1.5, 1235.3, 3133.333) - 1853.0 / 1.5).abs() < 1e-3);
        assert_eq!(at(0.8, 1235.3, 3132.5), 1235.0);
        assert_eq!(at(1.0, 1235.3, 3133.0), 1235.0);
        assert_eq!(at(2.0, 0.25, 3133.0), 0.5);
        assert_eq!(at(0.8, 0.5, 3132.5), 0.0);
        assert_eq!(at(2.0, 1e9, 3133.0), 3133.0);
        // The range: 3333.7 px of content in a port of 200.7 px.
        let range = scroll_range_scaled(Size::new(0.0, 3333.7), Size::new(0.0, 200.7), 1.5);
        assert!((range.y - 4700.0 / 1.5).abs() < 1e-3);
    }

    #[test]
    fn center_if_needed_alignment() {
        let y = |start, size, scroll| center_if_needed(start, size, scroll, 600.0, None);
        // Visible: no scroll.
        assert_eq!(y(100.0, 50.0, 0.0), 0.0);
        // Below the view: centered.
        assert_eq!(y(1000.0, 50.0, 0.0), 725.0);
        // Partly below: the bottom edge at the bottom of the view.
        assert_eq!(y(580.0, 50.0, 0.0), 30.0);
        // Partly above: the top edge at the top of the view.
        assert_eq!(y(80.0, 50.0, 100.0), 80.0);
        // Larger than the view and covering it: no scroll.
        assert_eq!(y(500.0, 2000.0, 1000.0), 1000.0);
        // Larger than the view, partly below: the top edge at the top.
        assert_eq!(y(300.0, 2000.0, 0.0), 300.0);
        // Horizontally, 32 visible px are enough.
        assert_eq!(center_if_needed(760.0, 100.0, 0.0, 800.0, Some(32.0)), 0.0);
        assert_eq!(center_if_needed(780.0, 100.0, 0.0, 800.0, Some(32.0)), 80.0);
    }

    /// Chromium's values for a 600 px view with `scroll-padding` 10 px
    /// before and 30 px after (`tools/probes/web-scroll.json`, case
    /// `scroll-padding`), for a box at 1000 with the size 50.
    #[test]
    fn padded_alignment() {
        let pad = (10.0, 30.0);
        let p = |align: Align, scroll| align.position_padded(1000.0, 50.0, scroll, 600.0, pad);
        assert_eq!(p(Align::Start, 0.0), 990.0);
        assert_eq!(p(Align::End, 0.0), 480.0);
        assert_eq!(p(Align::Center, 0.0), 735.0);
        // The region [scroll + 10, scroll + 570] must contain the box.
        assert_eq!(p(Align::Nearest, 1000.0), 990.0);
        assert_eq!(p(Align::Nearest, 980.0), 980.0);
        assert_eq!(p(Align::Nearest, 410.0), 480.0);
        assert_eq!(p(Align::Nearest, 455.0), 480.0);
        // Centered if the box is not in the region (with 100 px of
        // padding on both sides, scrolled to 450 and 600).
        let c = |scroll| {
            Align::CenterIfNeeded(None).position_padded(1000.0, 50.0, scroll, 600.0, (100.0, 100.0))
        };
        assert_eq!(c(450.0), 725.0);
        assert_eq!(c(600.0), 600.0);
        // A padding larger than the view changes start and end by the
        // padding only.
        assert_eq!(
            Align::Start.position_padded(1000.0, 50.0, 0.0, 600.0, (400.0, 400.0)),
            600.0
        );
    }

    #[test]
    fn nearest_alignment() {
        let x = |start, size, scroll| nearest(start, size, scroll, 100.0);
        assert_eq!(x(20.0, 50.0, 0.0), 0.0);
        // After the view: the end edges together.
        assert_eq!(x(150.0, 50.0, 0.0), 100.0);
        // Before the view: the start edges together.
        assert_eq!(x(20.0, 50.0, 60.0), 20.0);
        // Larger than the view and after it: the start edges together.
        assert_eq!(x(50.0, 300.0, 0.0), 50.0);
        // Covering the view: no scroll.
        assert_eq!(x(0.0, 300.0, 50.0), 50.0);
        assert_eq!(Align::Start.position(70.0, 10.0, 0.0, 100.0), 70.0);
    }

    #[test]
    fn offsets_are_clamped_and_zero_offsets_are_not_stored() {
        let node = NodeId::from_index(5).expect("a node ID");
        let mut s = Scrollers::default();
        s.boxes.insert(
            node,
            ScrollBox {
                max: Point::new(0.0, 100.0),
                port: Size::new(100.0, 100.0),
                scroll_size: Size::new(100.0, 200.0),
                user_x: true,
                user_y: true,
            },
        );
        assert!(s.set(node, Point::new(50.0, 500.0)));
        assert_eq!(s.offset(node), Point::new(0.0, 100.0));
        assert!(!s.set(node, Point::new(0.0, 100.0)));
        assert!(s.set(node, Point::new(f32::NAN, -5.0)));
        assert!(s.offsets.is_empty());
        assert_eq!(s.user_target(node, 0.0, 10.0), Some(Point::new(0.0, 10.0)));
        assert_eq!(s.user_target(node, 0.0, -10.0), None);
        assert_eq!(s.user_target(node, 10.0, 0.0), None);
        let other = NodeId::from_index(6).expect("a node ID");
        assert!(!s.set(other, Point::new(1.0, 1.0)));
        assert_eq!(s.user_target(other, 0.0, 10.0), None);
    }

    #[test]
    fn hidden_axes_do_not_move_with_the_user() {
        let node = NodeId::from_index(5).expect("a node ID");
        let mut s = Scrollers::default();
        s.boxes.insert(
            node,
            ScrollBox {
                max: Point::new(100.0, 100.0),
                port: Size::new(100.0, 100.0),
                scroll_size: Size::new(200.0, 200.0),
                user_x: false,
                user_y: true,
            },
        );
        assert_eq!(s.user_target(node, 30.0, 30.0), Some(Point::new(0.0, 30.0)));
        assert_eq!(s.user_target(node, 30.0, 0.0), None);
    }

    /// A document laid out with the test fonts (inline styles only), and
    /// its scroll containers.
    fn laid_out(html: &str) -> (Document, StyleMap, FragmentTree, Scrollers) {
        let doc = swb_dom::parse_html(html);
        let stylist = swb_style::Stylist::new(doc.quirks_mode);
        let base = swb_net::Url::parse("about:blank").expect("a valid URL");
        let styles = swb_style::compute_styles(
            &doc,
            &stylist,
            &swb_css::MediaEnvironment::default(),
            &swb_style::ElementStates::default(),
            &base,
        );
        let input = swb_layout::LayoutInput {
            document: &doc,
            styles: &styles,
            viewport: Size::new(800.0, 600.0),
            scale: 1.0,
            replaced: &swb_layout::NoReplacedSizes,
            controls: &swb_layout::NoFormControls,
            smil: None,
        };
        let tree = swb_layout::layout(&input, &mut swb_text::FontContext::for_tests());
        let mut scrollers = Scrollers::default();
        scrollers.update(&doc, &tree, 1.0);
        (doc, styles, tree, scrollers)
    }

    /// Scroll containers in scroll containers, with absolutely positioned
    /// and fixed boxes whose containing blocks are inside and outside
    /// them. Every scroll container has a range.
    const NESTED: &str = "<!DOCTYPE html><body style='margin:0'>\
        <div id=s1 style='overflow:auto;height:50px'><div id=a style='height:100px'>\
        <div id=abs style='position:absolute;width:5px;height:5px'></div>\
        <div id=rel style='position:relative;height:30px'>\
        <div id=s2 style='overflow:auto;height:20px'><div id=tall style='height:100px'></div>\
        <div id=abs2 style='position:absolute;width:5px;height:5px'></div>text</div></div>\
        <div id=fix style='position:fixed;width:5px;height:5px'>\
        <div id=infix style='height:5px'></div></div>\
        <div id=s3 style='position:relative;overflow:auto;height:20px'>\
        <div style='height:100px'></div>\
        <div id=abs3 style='position:absolute;width:5px;height:5px'></div></div>\
        <span id=pi style='position:relative'><div id=card style='height:10px'></div>\
        <div id=badge style='position:absolute;width:5px;height:5px'></div>\
        <span style='display:block'><div id=badge2 style='position:absolute;width:5px;\
        height:5px'></div></span>\
        <div style='float:left;width:5px;height:5px'><div id=badge3 style='position:absolute;\
        width:5px;height:5px'></div></div></span>\
        <div id=tr style='transform:translateX(1px);height:10px'>\
        <div id=abs4 style='position:absolute;width:5px;height:5px'></div>\
        <div id=fix2 style='position:fixed;width:5px;height:5px'></div></div>\
        <div id=s4 style='overflow:auto;height:20px;transform:translateX(1px)'>\
        <div style='height:100px'></div>\
        <div id=fix3 style='position:fixed;width:5px;height:5px'></div></div>\
        <div style='position:relative'><div id=s5 style='overflow:auto;height:20px'>\
        <div id=abs5 style='position:absolute;width:20px'>\
        <div id=s6 style='overflow:auto;height:10px'><div style='height:50px'></div>\
        <div id=fix5 style='position:fixed;width:5px;height:5px'></div></div></div>\
        <div style='height:50px'></div></div></div>\
        <button style='display:inline;transform:translateX(5px)'>\
        <span id=fix6 style='position:fixed;width:5px;height:5px'></span></button></div></div>";

    #[test]
    fn the_scroll_chain_follows_the_containing_blocks() {
        let (doc, styles, _, scrollers) = laid_out(NESTED);
        let id = |id: &str| doc.element_by_id(id).expect("an element");
        let chain =
            |node: NodeId, include_self: bool| scrollers.chain(&doc, &styles, node, include_self);
        let (s1, s2) = (id("s1"), id("s2"));
        assert_eq!(chain(id("tall"), false), vec![s2, s1]);
        assert_eq!(chain(id("abs"), false), Vec::<NodeId>::new());
        assert_eq!(chain(id("abs2"), false), vec![s1]);
        assert_eq!(chain(id("fix"), false), Vec::<NodeId>::new());
        assert_eq!(chain(id("infix"), false), Vec::<NodeId>::new());
        assert_eq!(chain(s2, false), vec![s1]);
        assert_eq!(chain(s2, true), vec![s2, s1]);
        // A positioned scroll container contains its absolutely positioned
        // children.
        assert_eq!(chain(id("abs3"), false), vec![id("s3"), s1]);
        // A positioned inline box around blocks contains the absolutely
        // positioned boxes in it, also in a nested block.
        assert_eq!(chain(id("badge"), false), vec![s1]);
        assert_eq!(chain(id("badge2"), false), vec![s1]);
        assert_eq!(chain(id("badge3"), false), vec![s1]);
        // A transformed box contains absolutely positioned and fixed boxes;
        // a transformed scroll container moves its fixed children.
        assert_eq!(chain(id("abs4"), false), vec![s1]);
        assert_eq!(chain(id("fix2"), false), vec![s1]);
        assert_eq!(chain(id("fix3"), false), vec![id("s4"), s1]);
        // An absolutely positioned ancestor does not end what a fixed
        // element skips.
        assert_eq!(chain(id("abs5"), false), vec![s1]);
        assert_eq!(chain(id("fix5"), false), Vec::<NodeId>::new());
        // Without form controls, the inline button is an inline box: a
        // transform does not apply to it, so it contains nothing (as layout
        // decides; with controls, see the engine test
        // `a_fixed_box_in_an_inline_transformed_control_scrolls_with_its_scroll_container`).
        assert_eq!(chain(id("fix6"), false), Vec::<NodeId>::new());
        // A text node starts at its parent element, which moves it.
        let text = doc
            .children(s2)
            .find(|&n| doc.get(n).is_some_and(|n| n.as_text().is_some()))
            .expect("a text node");
        assert_eq!(chain(text, false), vec![s2, s1]);
    }

    #[test]
    fn the_scroll_chain_agrees_with_the_scroll_state() {
        let (doc, styles, tree, scrollers) = laid_out(NESTED);
        let plain = tree.element_boxes();
        for &scroller in scrollers.boxes.keys() {
            let offsets = HashMap::from([(scroller, Point::new(0.0, 1.0))]);
            let scrolled = tree.element_boxes_scrolled(&offsets, Point::default());
            for (node, rect) in &plain {
                let moved = scrolled[node].y != rect.y;
                let in_chain = scrollers
                    .chain(&doc, &styles, *node, false)
                    .contains(&scroller);
                let name = |n: NodeId| doc.element(n).and_then(|e| e.attr("id")).map(str::to_owned);
                assert_eq!(
                    moved,
                    in_chain,
                    "{node:?} ({:?}) and the scroller {:?}",
                    name(*node),
                    name(scroller)
                );
            }
        }
    }
}
