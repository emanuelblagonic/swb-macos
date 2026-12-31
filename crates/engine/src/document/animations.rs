//! The animations of a document for scripts (ADR 0044 section 7, ADR 0076):
//! `getAnimations()` in composite order, the state of one animation, the
//! events and `getKeyframes()` of CSS animations. The animations that
//! scripts make, and the commands of scripts, are in `animations/script.rs`.
//!
//! Composite order (CSS Animations 2 §2.2,
//! <https://drafts.csswg.org/css-animations-2/#animation-composite-order>;
//! CSS Transitions 2 §4.1,
//! <https://drafts.csswg.org/css-transitions-2/#animation-composite-order>):
//! all transitions before all animations; within each, the owning elements
//! in tree order, each element's pseudo-elements after it (`::marker`,
//! `::before`, `::after`); the transitions of one owner by transition
//! generation, then property name; the animations of one owner by their
//! position in `animation-name`. The animations of scripts come after them,
//! in the order of their creation.

use std::collections::{HashMap, HashSet};

use swb_dom::{Document, NodeId};
use swb_layout::FragmentRef;
use swb_style::animation::{
    AnimationOwner, AnimationRecord, PendingAnimationEvent, RangeName, Reach, member_of_property,
};
use swb_style::{PseudoKind, StyleMap};
use swb_web::{AnimationInfo, DispatchTarget, EventInterface, KeyframeInfo, TrustedEvent};

mod script;

use script::Scope;

use super::DocumentState;
use crate::selection::TreeOrder;

/// The place of a pseudo-element after its element in composite order.
fn pseudo_rank(pseudo: Option<PseudoKind>) -> u8 {
    match pseudo {
        None => 0,
        Some(PseudoKind::Marker) => 1,
        Some(PseudoKind::Before) => 2,
        Some(PseudoKind::After) => 3,
        Some(_) => 4,
    }
}

/// The sort key of a pending animation event (see
/// [`DocumentState::take_animation_events`]); the fields are in the order
/// of comparison.
struct EventOrder {
    /// An event without a scheduled time sorts first.
    timed: bool,
    time: f64,
    /// At one time the cancels come first (a style change cancels before
    /// the transitions it starts run: measured in Chromium 148,
    /// `events-cancel-and-reverse`).
    not_cancel: bool,
    /// Then the events of animations that scripts made.
    scripted: bool,
    /// Then transitions before animations.
    animation: bool,
    /// Then the owners in tree order, an element's pseudo-elements after it.
    owner_rank: u32,
    pseudo_rank: u8,
    /// The transitions of one owner by generation, the animations by their
    /// place in `animation-name`; the `finish` events of scripts come before
    /// their `remove` events, each by animation. The events of one record
    /// keep their queue order (the sort is stable).
    within: (u64, u64),
}

impl EventOrder {
    fn of(e: &PendingAnimationEvent, order: &TreeOrder) -> Self {
        use swb_style::animation::AnimationEventKind as Kind;
        let scripted = e.playback.is_some_and(|p| p.scripted);
        EventOrder {
            timed: e.scheduled.is_some(),
            time: e.scheduled.unwrap_or(0.0),
            not_cancel: !matches!(e.kind, Kind::Cancel | Kind::TransitionCancel),
            scripted,
            animation: e.generation.is_none(),
            owner_rank: order.rank(e.owner.node),
            pseudo_rank: pseudo_rank(e.owner.pseudo),
            within: if scripted {
                (u64::from(e.kind == Kind::Remove), e.id)
            } else {
                (e.generation.unwrap_or(0), e.index as u64)
            },
        }
    }

    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        self.timed
            .cmp(&other.timed)
            .then(self.time.total_cmp(&other.time))
            .then(self.not_cancel.cmp(&other.not_cancel))
            .then(self.scripted.cmp(&other.scripted))
            .then(self.animation.cmp(&other.animation))
            .then(self.owner_rank.cmp(&other.owner_rank))
            .then(self.pseudo_rank.cmp(&other.pseudo_rank))
            .then(self.within.cmp(&other.within))
    }
}

/// The event to dispatch for a pending one, and its target: the animation
/// for a playback event, the owning element otherwise.
fn dispatch_of(e: &PendingAnimationEvent) -> (DispatchTarget, TrustedEvent) {
    let mut event = TrustedEvent::new(e.kind.as_str());
    if let Some(times) = e.playback {
        event.interface = EventInterface::AnimationPlayback {
            current_time: times.current,
            timeline_time: times.timeline,
        };
        return (DispatchTarget::Animation(e.id), event);
    }
    event.bubbles = true;
    event.cancelable = true;
    let pseudo_element = pseudo_text(e.owner.pseudo).unwrap_or("").to_owned();
    event.interface = if e.kind.is_transition() {
        EventInterface::Transition {
            property_name: e.name.to_string(),
            elapsed_time: e.elapsed,
            pseudo_element,
        }
    } else {
        EventInterface::Animation {
            animation_name: e.name.to_string(),
            elapsed_time: e.elapsed,
            pseudo_element,
        }
    };
    (DispatchTarget::Node(e.owner.node), event)
}

/// The owners in tree order (an element's pseudo-elements after it),
/// those without a place in the tree dropped, and with `range` (the
/// ranks of a subtree) only those inside it.
fn sorted_owners(
    order: &TreeOrder,
    range: Option<(u32, u32)>,
    owners: Vec<AnimationOwner>,
) -> Vec<AnimationOwner> {
    let mut keyed: Vec<(u32, u8, AnimationOwner)> = owners
        .into_iter()
        .filter_map(|owner| {
            let rank = order.rank(owner.node);
            if rank == u32::MAX {
                return None;
            }
            let wanted = match range {
                Some((start, end)) => rank >= start && rank < end,
                None => true,
            };
            wanted.then_some((rank, pseudo_rank(owner.pseudo), owner))
        })
        .collect();
    keyed.sort_by_key(|&(rank, pseudo, _)| (rank, pseudo));
    keyed.into_iter().map(|(_, _, owner)| owner).collect()
}

/// The animation owners of a visibility test, by how it decides
/// ([`DocumentState::sort_requests`]).
#[derive(Default)]
struct SortedRequests {
    /// Visible without a test ([`Reach::Everywhere`], or a clip-reach
    /// owner with no clipping ancestor).
    visible: HashSet<NodeId>,
    /// Owners of [`Reach::Subtree`].
    subtree: HashSet<NodeId>,
    /// Owners with a clipping ancestor: the ancestor.
    clip_of: HashMap<NodeId, NodeId>,
    /// Owners of [`Reach::Rotation`] with no clipping ancestor.
    rotation: HashSet<NodeId>,
}

/// The nearest ancestor of `node` that clips it in both axes (`overflow`
/// other than `visible`, or paint containment), for an animation of
/// [`Reach::Clip`] or [`Reach::Rotation`]: the nearest one on the chain of
/// containing blocks, since `overflow` clips the boxes whose containing
/// block is the element or inside it (CSS Overflow 3 §3.2,
/// <https://drafts.csswg.org/css-overflow-3/#overflow-control>). The chain
/// goes to the flat-tree parent, except from an absolutely positioned box:
/// it goes to the nearest ancestor with a `position` other than `static`
/// (ADR 0044 section 22 gives the rule and its reasons). `None` (the
/// animation can paint anywhere) when there is none, when a fixed box is
/// on the chain, or when an element has no style. An element without a box
/// (`display: contents` or `none`) is neither a containing block nor a
/// clip. `memo` keeps the answer of every element on the way, so that many
/// owners on one chain cost one walk.
fn clip_ancestor(
    dom: &Document,
    styles: &StyleMap,
    memo: &mut HashMap<NodeId, Option<NodeId>>,
    node: NodeId,
) -> Option<NodeId> {
    let mut path = Vec::new();
    let mut current = node;
    let found = loop {
        if let Some(&known) = memo.get(&current) {
            break known;
        }
        path.push(current);
        let Some(next) = containing_block(dom, styles, current) else {
            break None;
        };
        match styles.get(next) {
            None => break None,
            Some(s) if has_box(s) && s.clips_x() && s.clips_y() => break Some(next),
            Some(_) => current = next,
        }
    };
    for n in path {
        memo.insert(n, found);
    }
    found
}

/// The next element on the chain of containing blocks of [`clip_ancestor`]
/// after `node`: the flat-tree parent, or for an absolutely positioned box
/// its [`positioned_ancestor`]; `None` for a fixed box or an element
/// without a style.
fn containing_block(dom: &Document, styles: &StyleMap, node: NodeId) -> Option<NodeId> {
    let style = styles.get(node)?;
    if !has_box(style) {
        return dom.flat_parent(node);
    }
    match style.position {
        swb_style::Position::Fixed => None,
        swb_style::Position::Absolute => positioned_ancestor(dom, styles, node),
        _ => dom.flat_parent(node),
    }
}

/// True if an element with `style` generates a box (its `display` is
/// neither `contents` nor `none`).
fn has_box(style: &swb_style::ComputedStyle) -> bool {
    !matches!(
        style.display,
        swb_style::Display::Contents | swb_style::Display::None
    )
}

/// The nearest flat-tree ancestor of `node` that has a box and a
/// `position` other than `static`: the containing block of an absolutely
/// positioned `node` (without the ancestors that a transform or a filter
/// makes containing blocks).
fn positioned_ancestor(dom: &Document, styles: &StyleMap, node: NodeId) -> Option<NodeId> {
    let mut current = dom.flat_parent(node);
    while let Some(n) = current {
        let style = styles.get(n)?;
        if style.position != swb_style::Position::Static && has_box(style) {
            return Some(n);
        }
        current = dom.flat_parent(n);
    }
    None
}

/// The nearest inclusive ancestor of `node` (in the flat tree) in
/// `owners`, with the answers kept in `memo` for every node on the way.
fn nearest_owner(
    dom: &Document,
    owners: &HashSet<NodeId>,
    memo: &mut HashMap<NodeId, Option<NodeId>>,
    node: NodeId,
) -> Option<NodeId> {
    let mut path = Vec::new();
    let mut current = Some(node);
    let found = loop {
        let Some(n) = current else {
            break None;
        };
        if let Some(known) = memo.get(&n) {
            break *known;
        }
        if owners.contains(&n) {
            break Some(n);
        }
        path.push(n);
        current = dom.flat_parent(n);
    };
    for n in path {
        memo.insert(n, found);
    }
    found
}

/// The bound of each rotating owner of `owners` (`parent_of` gives the
/// nearest rotating owner above it): the bounding square of the disc that
/// its subtree stays in while it turns ([`swb_paint::rotation_bound`]), or
/// `None` when it is unknown (no box of its own, a fragmented box, a matrix
/// that is not a similarity, or an unknown bound of a rotating owner below
/// it). Children before parents, in one pass: the subtree of an owner
/// holds the squares of the rotating owners below it, not their boxes now,
/// since they turn too: an inner owner reaches the distance from the outer
/// origin to its own origin plus its radius (ADR 0044 section 22).
fn rotation_squares(
    styles: &StyleMap,
    bounds: &swb_paint::AnimationBounds,
    owners: &HashSet<NodeId>,
    parent_of: &HashMap<NodeId, NodeId>,
) -> HashMap<NodeId, Option<swb_layout::Rect>> {
    let mut children: HashMap<NodeId, usize> = HashMap::new();
    for &parent in parent_of.values() {
        *children.entry(parent).or_default() += 1;
    }
    // The painted bounds of each owner's subtree, with the squares of the
    // owners below it; `unknown` once one of those has no bound.
    let mut subtree: HashMap<NodeId, swb_layout::Rect> = owners
        .iter()
        .filter_map(|&n| Some((n, *bounds.rects.get(&n)?)))
        .collect();
    let mut unknown: HashSet<NodeId> = HashSet::new();
    let mut ready: Vec<NodeId> = owners
        .iter()
        .copied()
        .filter(|n| !children.contains_key(n))
        .collect();
    let mut squares = HashMap::with_capacity(owners.len());
    while let Some(node) = ready.pop() {
        let found = if unknown.contains(&node) {
            None
        } else {
            subtree
                .get(&node)
                .and_then(|rect| square_of(styles, bounds, node, rect))
        };
        squares.insert(node, found);
        let Some(&parent) = parent_of.get(&node) else {
            continue;
        };
        match found {
            Some(square) => {
                subtree
                    .entry(parent)
                    .and_modify(|r| *r = r.union(&square))
                    .or_insert(square);
            }
            None => {
                unknown.insert(parent);
            }
        }
        if let Some(count) = children.get_mut(&parent) {
            *count -= 1;
            if *count == 0 {
                children.remove(&parent);
                ready.push(parent);
            }
        }
    }
    squares
}

/// The bounding square of the disc that the subtree of the rotating owner
/// `node`, with the painted bounds `subtree`, stays in
/// ([`swb_paint::rotation_bound`]); `None` without a pivot, a style or a
/// similarity.
fn square_of(
    styles: &StyleMap,
    bounds: &swb_paint::AnimationBounds,
    node: NodeId,
    subtree: &swb_layout::Rect,
) -> Option<swb_layout::Rect> {
    let pivot = bounds.pivots.get(&node)?.as_ref()?;
    let origin = &styles.get(node)?.transform_origin;
    swb_paint::rotation_bound(
        subtree,
        pivot,
        origin.x.resolve(pivot.rect.width),
        origin.y.resolve(pivot.rect.height),
    )
}

/// Whether the nearest flat-tree ancestor of `node` (not `node` itself)
/// that has painted `bounds` meets `viewport`; false when no ancestor has
/// any. `memo` keeps the answer of every node on the way (for a node: its
/// nearest inclusive ancestor with bounds), so many owners under one
/// ancestor cost one walk.
fn ancestor_shows(
    dom: &Document,
    bounds: &HashMap<NodeId, swb_layout::Rect>,
    viewport: &swb_layout::Rect,
    memo: &mut HashMap<NodeId, bool>,
    node: NodeId,
) -> bool {
    let mut path = Vec::new();
    let mut current = dom.flat_parent(node);
    let shows = loop {
        let Some(a) = current else {
            break false;
        };
        if let Some(&known) = memo.get(&a) {
            break known;
        }
        path.push(a);
        if let Some(rect) = bounds.get(&a) {
            break rect.intersection(viewport).is_some();
        }
        current = dom.flat_parent(a);
    };
    for a in path {
        memo.insert(a, shows);
    }
    shows
}

/// The text of a pseudo-element for `KeyframeEffect.pseudoElement`.
fn pseudo_text(pseudo: Option<PseudoKind>) -> Option<&'static str> {
    match pseudo? {
        PseudoKind::Marker => Some("::marker"),
        PseudoKind::Before => Some("::before"),
        PseudoKind::After => Some("::after"),
        PseudoKind::Backdrop => Some("::backdrop"),
        _ => None,
    }
}

/// A keyframe of `getKeyframes()` while it is put together: the values
/// carry the order of their property.
struct Frame {
    /// The offset, or the part of a named range.
    offset: f64,
    range: Option<RangeName>,
    /// The place in the animation: NaN for a named range without one.
    computed: f64,
    easing: String,
    composite: &'static str,
    values: Vec<(usize, String, String)>,
}

/// Adds `value` to the frame of `offset`, in the range `range`, and `easing`,
/// or to a new frame at `computed`.
fn add_value(
    frames: &mut Vec<Frame>,
    (range, offset, computed): (Option<RangeName>, f64, f64),
    easing: String,
    value: (usize, String, String),
) {
    match frames
        .iter_mut()
        .find(|f| f.offset == offset && f.range == range && f.easing == easing)
    {
        Some(frame) => frame.values.push(value),
        None => frames.push(Frame {
            offset,
            range,
            computed,
            easing,
            composite: "auto",
            values: vec![value],
        }),
    }
}

/// Adds the computed value of a property without a keyframe at `end` (0 or
/// 1): to the frame there with the easing of the animation, or to a new one.
fn add_computed(frames: &mut Vec<Frame>, end: f64, easing: &str, value: (usize, String, String)) {
    match frames
        .iter_mut()
        .find(|f| f.computed == end && f.easing == easing)
    {
        Some(frame) => frame.values.push(value),
        None => frames.push(Frame {
            offset: end,
            range: None,
            computed: end,
            easing: easing.to_owned(),
            composite: "replace",
            values: vec![value],
        }),
    }
}

impl DocumentState {
    /// Runs the catch-up of the animations' timeline that the page asked
    /// for (ADR 0044 section 2): before the styles or the state of the
    /// animations are read, not before each task.
    pub(crate) fn settle_animations(&self) {
        if let Ok(mut animations) = self.animations.try_borrow_mut() {
            animations.settle();
        }
    }

    /// Takes the document's pending animation event queue for the step
    /// "update animations and send events" (Web Animations 1 §4.3.1; ADR
    /// 0044 section 6), stable-sorted by scheduled event time (unresolved
    /// first), then by composite order (the owners in tree order, an
    /// element's pseudo-elements after it, then the position in
    /// `animation-name`), as trusted `AnimationEvent`s at the owning
    /// elements (`bubbles` and `cancelable` true, measured in Chromium
    /// 148), and as `AnimationPlaybackEvent`s at the animations.
    pub(crate) fn take_animation_events(&mut self) -> Vec<(DispatchTarget, TrustedEvent)> {
        let mut events = self.animations.get_mut().take_events();
        // An owner that the arena freed gets nothing (a removed element
        // that still exists gets its `animationcancel`).
        events.retain(|e| self.dom.get(e.owner.node).is_some());
        if events.is_empty() {
            return Vec::new();
        }
        let order = self.tree_order();
        let mut keyed: Vec<_> = events
            .drain(..)
            .map(|e| (EventOrder::of(&e, order), e))
            .collect();
        keyed.sort_by(|(a, x), (b, y)| {
            a.compare(b).then_with(|| {
                if x.generation.is_some() {
                    x.name.cmp(&y.name)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
        });
        keyed.iter().map(|(_, e)| dispatch_of(e)).collect()
    }

    /// True if a style computation can start or cancel animations or
    /// transitions: the document has `@keyframes` rules (in its current
    /// stylist) or a style that can start a transition was computed, and
    /// there is work for the style pass (styles dropped by DOM changes,
    /// stale styles, DOM changes not yet taken, or animation ticks that can
    /// start transitions of children). The rendering update
    /// then computes the styles, as a browser's frame does, so that the
    /// animations and transitions that a script starts by a style change
    /// run without a read of the styles.
    pub(crate) fn animation_styles_due(&self) -> bool {
        self.animations_enabled
            && !self.retired
            && (self
                .stylist
                .as_ref()
                .is_some_and(swb_style::Stylist::has_keyframes)
                || self
                    .animations
                    .try_borrow()
                    .is_ok_and(|a| a.transitions_seen()))
            && (self.styles.is_none()
                || self.styles_stale
                || self.drained != Some(self.dom.generation())
                || !self.dom.journal().is_empty()
                || self.ticks_can_start_transitions())
            && self.stylesheets_settled()
    }

    /// True if the restyle of this frame's animation ticks can start
    /// transitions: a style that can start one was computed, and owners
    /// whose values changed can show (their children with transitions of
    /// an inherited property start them in this frame, one frame after the
    /// parent's, as in Chromium; ADR 0044 section 20). A painted frame
    /// restyles them anyway; this also does it for the frames that paint
    /// nothing (headless runs).
    fn ticks_can_start_transitions(&self) -> bool {
        self.animations
            .try_borrow()
            .is_ok_and(|a| a.transitions_seen() && a.has_shown_marks())
    }

    /// The visibility test of the frame loop (ADR 0044 section 8): after a
    /// display list, a scroll or a resize, finds the owners of running
    /// animations that can change visible pixels, by the [`Reach`] of
    /// their animations: the painted bounds of the owner's subtree, or of
    /// the nearest ancestor that clips it, intersected with the viewport
    /// (`swb_paint::animation_bounds`); the others need painted frames
    /// only at their event times. An owner without a box and without painted
    /// descendants (a child of an `<svg>`, an empty `display: contents`
    /// element) counts with the box of its nearest ancestor that has one; a
    /// `display: contents` owner has those of its children.
    pub(crate) fn update_animation_visibility(&mut self) {
        let key = (self.list_serial, self.scroll, self.view.viewport);
        if self.animation_visibility == Some(key) || self.animations.get_mut().is_empty() {
            return;
        }
        self.animation_visibility = Some(key);
        let requests = self.animations.get_mut().bounds_requests();
        if let Some(visible) = self.visible_owners(&requests) {
            let checked = requests.iter().map(|&(node, _)| node).collect();
            self.animations.get_mut().set_visible(checked, visible);
        }
    }

    /// Sorts the requests by what decides their visibility: owners that
    /// count as visible without a test, owners whose subtree bounds
    /// decide, owners with a clipping ancestor, and rotations without one.
    fn sort_requests(&self, styles: &StyleMap, requests: &[(NodeId, Reach)]) -> SortedRequests {
        let mut sorted = SortedRequests::default();
        let mut chains = HashMap::new();
        for &(node, reach) in requests {
            match reach {
                Reach::Subtree => {
                    sorted.subtree.insert(node);
                }
                Reach::Rotation | Reach::Clip => {
                    match clip_ancestor(&self.dom, styles, &mut chains, node) {
                        Some(clip) => {
                            sorted.clip_of.insert(node, clip);
                        }
                        None if reach == Reach::Rotation => {
                            sorted.rotation.insert(node);
                        }
                        None => {
                            sorted.visible.insert(node);
                        }
                    }
                }
                Reach::Everywhere => {
                    sorted.visible.insert(node);
                }
            }
        }
        sorted
    }

    /// The owners of `requests` whose animations can change visible pixels;
    /// `None` (all) without a layout or styles.
    fn visible_owners(&self, requests: &[(NodeId, Reach)]) -> Option<HashSet<NodeId>> {
        let (Some(fragments), Some(styles)) = (&self.fragments, &self.styles) else {
            return None;
        };
        let SortedRequests {
            mut visible,
            subtree,
            clip_of,
            rotation,
        } = self.sort_requests(styles, requests);
        if subtree.is_empty() && clip_of.is_empty() && rotation.is_empty() {
            return Some(visible);
        }
        let clips: HashSet<NodeId> = clip_of.values().copied().collect();
        let mut owner_of: HashMap<NodeId, Option<NodeId>> = HashMap::new();
        let mut rotation_of: HashMap<NodeId, Option<NodeId>> = HashMap::new();
        let dom = &self.dom;
        let bounds = swb_paint::animation_bounds(
            fragments,
            self.scrollers.offsets(),
            self.scroll,
            &rotation,
            &mut |fragment, out| {
                let node = match fragment {
                    FragmentRef::Box(b) => b.node,
                    FragmentRef::Text(t) => Some(t.node),
                };
                let Some(node) = node else {
                    return;
                };
                if clips.contains(&node) {
                    out.push((node, false));
                }
                if !subtree.is_empty()
                    && let Some(owner) = nearest_owner(dom, &subtree, &mut owner_of, node)
                {
                    out.push((owner, true));
                }
                if !rotation.is_empty()
                    && let Some(owner) = nearest_owner(dom, &rotation, &mut rotation_of, node)
                {
                    out.push((owner, true));
                }
            },
        );
        let viewport = swb_layout::Rect::new(
            self.scroll.x,
            self.scroll.y,
            self.view.viewport.width,
            self.view.viewport.height,
        );
        visible.extend(self.rotations_in_view(
            styles,
            &rotation,
            &mut rotation_of,
            &bounds,
            &viewport,
        ));
        let bounds = bounds.rects;
        let shows = |key: NodeId| {
            bounds
                .get(&key)
                .is_some_and(|r| r.intersection(&viewport).is_some())
        };
        visible.extend(subtree.iter().copied().filter(|&n| shows(n)));
        visible.extend(clip_of.iter().filter(|&(_, &c)| shows(c)).map(|(&n, _)| n));
        // Owners without a box of their own that paint through an
        // ancestor's box (the descendants of an `<svg>`).
        let missing: Vec<NodeId> = subtree
            .iter()
            .copied()
            .filter(|n| !bounds.contains_key(n))
            .collect();
        if !missing.is_empty() {
            let through = self.painted_through_ancestor(&missing, &viewport);
            visible.extend(through);
        }
        Some(visible)
    }

    /// The owners of `rotation` (animations of rotations, no clipping
    /// ancestor) whose disc meets `viewport`, or whose disc is unknown
    /// ([`rotation_squares`]; `rotation_of` is the memo of [`nearest_owner`]
    /// over `rotation`).
    fn rotations_in_view(
        &self,
        styles: &StyleMap,
        rotation: &HashSet<NodeId>,
        rotation_of: &mut HashMap<NodeId, Option<NodeId>>,
        bounds: &swb_paint::AnimationBounds,
        viewport: &swb_layout::Rect,
    ) -> Vec<NodeId> {
        if rotation.is_empty() {
            return Vec::new();
        }
        let parent_of: HashMap<NodeId, NodeId> = rotation
            .iter()
            .filter_map(|&n| {
                let parent = self.dom.flat_parent(n)?;
                let owner = nearest_owner(&self.dom, rotation, rotation_of, parent)?;
                Some((n, owner))
            })
            .collect();
        let squares = rotation_squares(styles, bounds, rotation, &parent_of);
        rotation
            .iter()
            .copied()
            .filter(|n| match squares.get(n) {
                Some(Some(square)) => square.intersection(viewport).is_some(),
                _ => true,
            })
            .collect()
    }

    /// The owners of `missing` (no fragment of their own and no
    /// descendant's) that paint through the box of their nearest flat-tree
    /// ancestor that has one, and whose ancestor's painted bounds meet
    /// `viewport` (the children of an `<svg>` are painted by the svg box;
    /// the fragment tree has no boxes for them). An owner with no ancestor
    /// box (`display: none`) is not visible.
    fn painted_through_ancestor(
        &self,
        missing: &[NodeId],
        viewport: &swb_layout::Rect,
    ) -> Vec<NodeId> {
        let Some(fragments) = &self.fragments else {
            return missing.to_vec();
        };
        // Every flat-tree ancestor of the missing owners, each once: a walk
        // up stops at a node that an earlier walk added (its ancestors are
        // in the set already), so the cost is the size of the union, not
        // owners x depth.
        let mut candidates: HashSet<NodeId> = HashSet::new();
        for &n in missing {
            let mut current = self.dom.flat_parent(n);
            while let Some(a) = current {
                if !candidates.insert(a) {
                    break;
                }
                current = self.dom.flat_parent(a);
            }
        }
        let bounds = swb_paint::animation_bounds(
            fragments,
            self.scrollers.offsets(),
            self.scroll,
            &HashSet::new(),
            &mut |fragment, out| {
                let node = match fragment {
                    FragmentRef::Box(b) => b.node,
                    FragmentRef::Text(t) => Some(t.node),
                };
                if let Some(node) = node
                    && candidates.contains(&node)
                {
                    out.push((node, true));
                }
            },
        )
        .rects;
        let mut memo = HashMap::new();
        missing
            .iter()
            .copied()
            .filter(|&n| ancestor_shows(&self.dom, &bounds, viewport, &mut memo, n))
            .collect()
    }

    /// Brings the styles up to date, which create, change and cancel CSS animations and transitions.
    fn flush_animations(&mut self) {
        let outer = std::mem::replace(&mut self.in_query, true);
        self.update_style();
        // The styles in query containers are complete after the layout.
        let containers = swb_style::Stylist::has_container_dependence;
        if self.stylist.as_ref().is_some_and(containers) {
            self.unnoted_layout_flush();
        }
        self.in_query = outer;
    }

    /// [`DocumentState::flush_animations`] before a script reads what a style can change in the
    /// animation `id`.
    pub(crate) fn flush_css_animation(&mut self, id: u64) {
        let css = |r: &AnimationRecord| !r.is_scripted();
        if !self.retired && self.animations.get_mut().record(id).is_some_and(css) {
            self.flush_animations();
        }
    }

    /// `getAnimations()`: the relevant animations and transitions of the
    /// document, or of `element` (with `subtree`, of its inclusive
    /// descendants and their pseudo-elements), in composite order (all
    /// transitions first). Brings the styles up to date first (they create
    /// the animations and start the transitions).
    pub(crate) fn animation_list(&mut self, element: Option<NodeId>, subtree: bool) -> Vec<u64> {
        self.flush_animations();
        if self.animations.borrow().is_empty() {
            return Vec::new();
        }
        if let (Some(node), false) = (element, subtree) {
            return self.element_animations(node);
        }
        let (transition_owners, owners): (Vec<AnimationOwner>, Vec<AnimationOwner>) = {
            let animations = self.animations.borrow();
            (
                animations.transition_owners().collect(),
                animations.owners().collect(),
            )
        };
        // `getAnimations()` of the document and of a shadow root
        // (DocumentOrShadowRoot): the owners in that tree only (measured in
        // Chromium 148, probe `shadow-tree`).
        let scope = match element {
            None => Some(NodeId::DOCUMENT),
            Some(e) if self.dom.root(e) == e && e != NodeId::DOCUMENT => Some(e),
            Some(_) => None,
        };
        let scripted = self.script_animation_list(match (scope, element) {
            (Some(root), _) => Scope::Tree(root),
            (None, Some(e)) => Scope::Subtree(e),
            (None, None) => Scope::Tree(NodeId::DOCUMENT),
        });
        let (transition_owners, owners) = match scope {
            Some(root) => (
                self.owners_in_tree(root, transition_owners),
                self.owners_in_tree(root, owners),
            ),
            None => (transition_owners, owners),
        };
        // A subtree: the inclusive descendants of the element.
        let element = element.filter(|_| scope.is_none());
        let order = self.tree_order();
        let range = element.map(|e| (order.rank(e), order.end_of(e)));
        let transition_owners = sorted_owners(order, range, transition_owners);
        let owners = sorted_owners(order, range, owners);
        let animations = self.animations.borrow();
        let time = animations.time();
        transition_owners
            .into_iter()
            .flat_map(|owner| animations.transition_ids_of(owner).iter().copied())
            .chain(
                owners
                    .into_iter()
                    .flat_map(|owner| animations.ids_of(owner).iter().copied()),
            )
            .filter(|&id| {
                animations
                    .record(id)
                    .is_some_and(|r| r.is_relevant(time) && r.target() == Some(r.owner))
            })
            .chain(scripted)
            .collect()
    }

    /// `getAnimations()` of one element without its subtree: its own
    /// transitions and animations (the pseudo-elements' belong to the
    /// subtree), read directly.
    fn element_animations(&self, node: NodeId) -> Vec<u64> {
        let animations = self.animations.borrow();
        let time = animations.time();
        let owner = AnimationOwner { node, pseudo: None };
        animations
            .transition_ids_of(owner)
            .iter()
            .chain(animations.ids_of(owner))
            .copied()
            .filter(|&id| {
                animations
                    .record(id)
                    .is_some_and(|r| r.is_relevant(time) && r.target() == Some(owner))
            })
            .chain(self.script_animation_list(Scope::Element(node)))
            .collect()
    }

    /// The owners of `owners` in the tree of `root` (the document or a
    /// shadow root).
    fn owners_in_tree(&self, root: NodeId, owners: Vec<AnimationOwner>) -> Vec<AnimationOwner> {
        owners
            .into_iter()
            .filter(|o| self.dom.root(o.node) == root)
            .collect()
    }

    /// The state of the animation `id`.
    pub(crate) fn animation_info(&self, id: u64) -> Option<AnimationInfo> {
        self.settle_animations();
        let animations = self.animations.borrow();
        let time = animations.time();
        let record: &AnimationRecord = animations.record(id)?;
        let (specified, auto_duration) = record.specified_timing();
        Some(AnimationInfo {
            name: record.name.to_string(),
            transition: record.is_transition(),
            target: record.owner.node,
            pseudo: pseudo_text(record.owner.pseudo),
            play_state: record.play_state(time),
            pending: record.pending(),
            current_time: record.current_time(time),
            held: record.is_held(),
            start_time: record.start_time(),
            on_scroll: record.follows_scroll(),
            no_timeline: record.has_no_timeline(),
            specified: specified.clone(),
            auto_duration,
            timing: record.timing.clone(),
            keyframe_easing: record.keyframe_easing.computed_text(),
            computed: record.computed_timing(time),
            playback_rate: record.playback_rate(),
            replace_state: record.replace_state(),
        })
    }

    /// The current time of the document timeline (ms from its zero: the
    /// time of the last update, or of the frame grid at or before now when
    /// a task asked for a catch-up that has not run) and the page time of
    /// its zero.
    pub(crate) fn timeline_time(&self) -> (f64, f64) {
        self.settle_animations();
        let animations = self.animations.borrow();
        (animations.current_timeline_time(), animations.origin())
    }

    /// `getKeyframes()` of the animation `id`: the keyframes of its
    /// `@keyframes` rule, those of one offset and easing together, with
    /// their specified values, the properties in the order of their first
    /// declaration. A property without a keyframe at 0% or 100% adds its
    /// computed value there (into the keyframe of that offset with the
    /// animation's easing, or a keyframe of its own whose `composite` is
    /// `replace`), as Chromium 148 lists them (`keyframes-conditions`).
    /// Keyframes in named ranges come after the others, by their places
    /// (Chrome 159). Their `offset` is null: Chrome gives an object with the
    /// name and a `CSSUnitValue`, which swb does not have (ADR 0210).
    /// Departure: the value is the element's current one, which is the
    /// animated value for a property that the animation changes now.
    pub(crate) fn animation_keyframes(&mut self, id: u64) -> Vec<KeyframeInfo> {
        if let Some(infos) = self.transition_keyframe_infos(id) {
            return infos;
        }
        let Some((name, easing, owner)) = self
            .animations
            .borrow()
            .record(id)
            .filter(|r| !r.is_scripted())
            .map(|r| (r.name.clone(), r.keyframe_easing.computed_text(), r.owner))
        else {
            return Vec::new();
        };
        let env = self.media_environment();
        let Some(set) = self
            .stylist
            .as_ref()
            .and_then(|stylist| stylist.keyframes_in(&name, &env))
        else {
            return Vec::new();
        };
        let mut lists: Vec<(&swb_style::animation::PropertyKeyframes, &[RangeName])> = set
            .properties
            .iter()
            .map(|list| (list, [].as_slice()))
            .chain(set.ranged.iter().map(|r| (&r.list, r.ranges.as_slice())))
            .collect();
        lists.sort_by_key(|(list, _)| list.order);
        let place = |range: RangeName, part: f64| {
            let animations = self.animations.borrow();
            let place = animations
                .record(id)
                .and_then(|r| r.range_offset(range, part));
            place.unwrap_or(f64::NAN)
        };
        let mut frames: Vec<Frame> = Vec::new();
        // The properties, and whether each has a keyframe with a place, one at the start and one
        // at the end.
        let mut ends: Vec<(usize, &str, bool, [bool; 2])> = Vec::new();
        for (list, ranges) in &lists {
            if ends.last().is_none_or(|e| e.0 != list.order) {
                ends.push((list.order, &list.name, false, [false; 2]));
            }
            for (i, keyframe) in list.keyframes.iter().enumerate() {
                let range = ranges.get(i).copied();
                let computed = range.map_or(keyframe.offset, |r| place(r, keyframe.offset));
                if let Some((_, _, placed, [start, end])) = ends.last_mut() {
                    *placed |= !computed.is_nan();
                    *start |= computed <= 0.0;
                    *end |= computed >= 1.0;
                }
                let text = keyframe.easing.as_ref().map_or_else(
                    || easing.clone(),
                    swb_style::animation::Easing::computed_text,
                );
                let value = (
                    list.order,
                    member_of_property(&list.name),
                    keyframe.text.to_string(),
                );
                add_value(&mut frames, (range, keyframe.offset, computed), text, value);
            }
        }
        let pseudo = owner
            .pseudo
            .map(swb_style::cssom::resolved::PseudoElement::Styled);
        for (order, name, _, has) in ends.into_iter().filter(|e| e.2) {
            for (end, has) in [0.0, 1.0].into_iter().zip(has) {
                if !has {
                    let computed = self.resolved_value(owner.node, pseudo, name);
                    let value = (order, member_of_property(name), computed);
                    add_computed(&mut frames, end, &easing, value);
                }
            }
        }
        // Stable: the keyframes of one offset keep their order.
        frames.sort_by(|a, b| {
            (a.range.is_some().cmp(&b.range.is_some())).then(a.computed.total_cmp(&b.computed))
        });
        frames
            .into_iter()
            .map(|mut frame| {
                frame.values.sort_by_key(|v| v.0);
                KeyframeInfo {
                    offset: frame.range.is_none().then_some(frame.offset),
                    computed_offset: frame.computed,
                    easing: frame.easing,
                    composite: frame.composite,
                    values: frame.values.into_iter().map(|(_, n, v)| (n, v)).collect(),
                }
            })
            .collect()
    }

    /// The ids of the animations that went since the last call. The first
    /// call starts the bookkeeping: the bindings call it before they make a
    /// wrapper, and a document whose scripts never list animations keeps
    /// no ids.
    pub(crate) fn released_animations(&mut self) -> Vec<(u64, Option<f64>)> {
        let animations = self.animations.get_mut();
        animations.track_released();
        let ended = animations.take_ended();
        animations
            .take_released()
            .into_iter()
            .map(|id| (id, ended.get(&id).copied()))
            .collect()
    }
}
