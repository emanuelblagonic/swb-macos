//! What the slicer must know about a box before it cuts the boxes around
//! it: the break values that propagate from its first and last children
//! (CSS Fragmentation 3 §3.1,
//! <https://www.w3.org/TR/css-break-3/#break-propagation>), forced breaks
//! inside, content that overflows its bottom edge, and spanners. One walk
//! over the strip collects it. Only boxes where something is special have
//! an entry ([`FactMap`]).
//!
//! The file also has the questions about a single fragment that the other
//! files of `columns` ask: what kind of child it is ([`ChildKind`]), whether
//! its box has rows of items ([`Items`]), whether it can be cut
//! ([`is_solid`]), and where it is in the strip ([`strip_top`]).

use std::collections::HashMap;

use swb_style::{BreakBetween, BreakInside, ComputedStyle, Float};

use crate::block::{ContainingBlock, margin_or_zero, relative_offset};
use crate::fragment::{BoxContent, BoxFragment, Fragment};
use crate::positioned::is_absolute_containing_block;

/// The least lines before and after a break in a box with `style` (`orphans` and `widows`,
/// CSS Fragmentation 3 §3.3).
pub(super) fn line_limits(style: &ComputedStyle) -> (usize, usize) {
    let inherited = style.rare_inherited();
    let lines = |v: i32| usize::try_from(v).unwrap_or(1).max(1);
    (lines(inherited.orphans), lines(inherited.widows))
}

/// The effect of a break value on column breaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Break {
    #[default]
    Auto,
    Avoid,
    /// A forced break wins over `avoid` (§3.1).
    Forced,
}

impl From<BreakBetween> for Break {
    /// The page values have no effect on columns (measured in Chromium 148).
    fn from(value: BreakBetween) -> Self {
        match value {
            BreakBetween::Avoid | BreakBetween::AvoidColumn => Break::Avoid,
            BreakBetween::Column => Break::Forced,
            _ => Break::Auto,
        }
    }
}

/// The facts of a box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Facts {
    /// The break before the box, with those of its first descendants.
    pub(super) before: Break,
    /// The break after the box, with those of its last descendants.
    pub(super) after: Break,
    /// True if a forced break is inside the box.
    pub(super) forced: bool,
    /// How far the content goes below the bottom edge of the box.
    pub(super) overflow: f32,
    /// How far absolutely positioned boxes go below the bottom edge of the
    /// box, if their containing block is in the columns. They count for the
    /// height of balanced columns, but a box does not go to the next column
    /// for them (measured in Chromium 148).
    pub(super) reach: f32,
    /// How far these boxes go above the top edge of the box.
    pub(super) rise: f32,
    /// True if the containing block of such a box is a positioned inline box
    /// in the lines of the box.
    pub(super) holds: bool,
    /// The height of the highest box with `break-inside: avoid`, with the
    /// absolutely positioned boxes that go on below it: balanced columns are
    /// not lower (measured in Chromium 148). 0 without such positioned boxes.
    pub(super) least: f32,
    /// The number of spanners in the box (1 for a spanner).
    pub(super) spanners: usize,
    /// How much less height the box can take in columns than in the strip:
    /// where a nested container goes on in the next column, its content has
    /// less blank space at the end of its columns.
    pub(super) slack: f32,
}

impl Facts {
    /// How far the box and all in it go below its bottom edge.
    pub(super) fn below(&self) -> f32 {
        self.overflow.max(self.reach)
    }

    /// True if absolutely positioned boxes go out of the box.
    pub(super) fn reaches(&self) -> bool {
        self.reach > 0.0 || self.rise > 0.0
    }
}

/// How far the absolutely positioned boxes in inline content go above its top
/// and below it.
#[derive(Clone, Copy, Debug)]
struct InlineReach {
    rise: f32,
    below: f32,
    /// See [`Facts::holds`].
    holds: bool,
}

impl InlineReach {
    /// `None` if no such box is in the inline-level box or placeholder `b`.
    /// `positioned` is true in a positioned inline box of the same lines, and
    /// `atomic` in an inline-block, inline-flex or another box that moves with
    /// its line. The recursion depth is bounded by the depth of the box tree.
    fn of(b: &BoxFragment, positioned: bool, atomic: bool) -> Option<Self> {
        if let BoxContent::Placeholder(p) = &b.content {
            let (rise, below) = p.reach();
            let holds = positioned;
            let is_known = rise > 0.0 || below > 0.0;
            return is_known.then_some(InlineReach { rise, below, holds });
        }
        let is_box = b.style.display == swb_style::Display::Inline;
        // An atomic box is not cut. The boxes whose containing block is the
        // atomic box, or a box or positioned inline box in it, move with it and
        // do not count (measured in Chromium 148). Those with a containing
        // block outside it do.
        let is_block = is_absolute_containing_block(b);
        let is_inside = !is_box || atomic;
        let is_whole = !is_box && is_solid(b);
        if is_whole || is_inside && is_block || atomic && b.in_positioned_inline {
            return None;
        }
        let positioned = positioned || is_block;
        let atomic = is_inside;
        let children = b.children.iter().filter_map(|child| match child {
            Fragment::Box(child) => {
                let inner = InlineReach::of(child, positioned, atomic)?;
                Some(InlineReach {
                    rise: inner.rise - child.border_rect.y,
                    below: inner.below + child.border_rect.y,
                    ..inner
                })
            }
            Fragment::Text(_) => None,
        });
        children.reduce(|a, b| InlineReach {
            rise: a.rise.max(b.rise),
            below: a.below.max(b.below),
            holds: a.holds || b.holds,
        })
    }
}

/// The facts of the boxes of a strip, by the address of the fragment (the
/// strip does not change while the map is in use).
#[derive(Debug, Default)]
pub(super) struct FactMap {
    boxes: HashMap<usize, Facts>,
}

impl FactMap {
    /// The facts of `root` and the boxes in it.
    pub(super) fn of(root: &BoxFragment) -> Self {
        let mut map = FactMap::default();
        map.visit(root);
        map
    }

    pub(super) fn get(&self, b: &BoxFragment) -> Facts {
        if self.boxes.is_empty() {
            return Facts::default();
        }
        self.boxes.get(&address(b)).copied().unwrap_or_default()
    }

    /// The recursion depth is bounded by the depth of the box tree.
    fn visit(&mut self, b: &BoxFragment) -> Facts {
        let rare = b.style.rare();
        let mut facts = Facts {
            before: rare.break_before.into(),
            after: rare.break_after.into(),
            spanners: b.flow().is_some_and(|f| f.spanner.is_some()).into(),
            ..Facts::default()
        };
        // The columns in a nested container have their own facts.
        let nested = b.strip().is_some();
        if !is_solid(b) && facts.spanners == 0 && !nested {
            self.visit_children(b, &mut facts);
        }
        // The columns to the side of a nested container go to the next
        // column of the outer one.
        if let Some(strip) = b.strip() {
            facts.forced |= strip.wraps;
            facts.slack = strip.slack();
        }
        if avoids_breaks(b) && facts.reach > facts.overflow {
            facts.least = facts.least.max(b.border_rect.height + facts.reach);
        }
        if facts != Facts::default() {
            self.boxes.insert(address(b), facts);
        }
        facts
    }

    fn visit_children(&mut self, b: &BoxFragment, facts: &mut Facts) {
        let mut bottom = b.border_rect.height;
        let mut reach = bottom;
        let mut previous: Option<Break> = None;
        // The boxes of a row break together.
        let items = Items::of(b);
        let rows = matches!(items, Items::Line | Items::Grid);
        let beside = rows || b.style.display == swb_style::Display::TableRow;
        let mut row = (f32::NEG_INFINITY, true);
        for child in b.children.iter() {
            let Fragment::Box(child) = child else {
                continue;
            };
            let kind = ChildKind::of(b, child);
            if matches!(kind, ChildKind::Positioned | ChildKind::Inline)
                && let Some(inline) = InlineReach::of(child, false, false)
            {
                facts.rise = facts.rise.max(inline.rise - child.border_rect.y);
                reach = reach.max(child.border_rect.y + inline.below);
                facts.holds |= inline.holds;
            }
            if !matches!(kind, ChildKind::Flow | ChildKind::Float) {
                continue;
            }
            let inner = self.visit(child);
            facts.forced |= inner.forced;
            facts.spanners += inner.spanners;
            facts.least = facts.least.max(inner.least);
            if !beside && kind == ChildKind::Flow {
                facts.slack += inner.slack;
            }
            let top = strip_top(b, child);
            let own_bottom = top + child.border_rect.height;
            let margin = if kind == ChildKind::Float {
                float_margin(b, child)
            } else {
                0.0
            };
            bottom = bottom.max(own_bottom + inner.overflow.max(margin));
            reach = reach.max(own_bottom + inner.reach);
            facts.rise = facts.rise.max(inner.rise - top);
            // An anonymous block and a block in an inline box are parts of the
            // inline content of the box.
            let is_part = child.node.is_none() || child.in_positioned_inline;
            facts.holds |=
                is_part && (inner.holds || child.in_positioned_inline && inner.reaches());
            if kind == ChildKind::Float {
                continue;
            }
            if rows && top + super::EPSILON < row.0 {
                if row.1 {
                    facts.before = facts.before.max(inner.before);
                }
                previous = previous.max(Some(inner.after));
                row.0 = row.0.max(own_bottom);
                continue;
            }
            row = (own_bottom, previous.is_none());
            match previous {
                None => facts.before = facts.before.max(inner.before),
                Some(after) => {
                    facts.forced |= after.max(inner.before) == Break::Forced;
                }
            }
            previous = Some(inner.after);
        }
        facts.after = facts.after.max(previous.unwrap_or_default());
        let top_edge = b.top_edge();
        // A forced break before the first row acts twice, before the container
        // and below its top edge (measured in Chromium 148).
        if top_edge > 0.0
            && facts.before == Break::Forced
            && matches!(items, Items::Column | Items::Grid)
        {
            facts.forced = true;
        }
        let overflow = bottom - b.border_rect.height;
        if overflow > super::EPSILON {
            facts.overflow = overflow;
        }
        let reach = reach - b.border_rect.height;
        if reach > super::EPSILON {
            facts.reach = reach;
        }
    }
}

fn address(b: &BoxFragment) -> usize {
    std::ptr::from_ref(b).addr()
}

/// The part of a child in the fragmentation of its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChildKind {
    /// In flow: block-level boxes, items, table parts.
    Flow,
    Float,
    /// An absolutely positioned box, or its placeholder.
    Positioned,
    /// A box that only has geometry: the part of an inline box around the
    /// next block, or a table column.
    Geometry,
    /// Inline content: it moves with its line.
    Inline,
}

impl ChildKind {
    pub(super) fn of(parent: &BoxFragment, child: &BoxFragment) -> Self {
        if child.style.is_absolutely_positioned() {
            ChildKind::Positioned
        } else if child.content == BoxContent::GeometryOnly {
            ChildKind::Geometry
        } else if child.style.float != Float::None && !has_items(parent) {
            ChildKind::Float
        } else if child.is_inline || parent.flow().is_some_and(|f| !f.lines.is_empty()) {
            ChildKind::Inline
        } else {
            ChildKind::Flow
        }
    }
}

/// True for the boxes whose children can be next to each other: flex and
/// grid containers.
pub(super) fn has_items(b: &BoxFragment) -> bool {
    use swb_style::Display;
    b.content == BoxContent::None
        && matches!(
            b.style.display,
            Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid
        )
}

/// How the children of a box are arranged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Items {
    /// They are no flex or grid items.
    None,
    /// The lines of a flex container.
    Line,
    /// Flex items that are all below each other. They can overlap by negative
    /// margins.
    Column,
    /// The rows of a grid.
    Grid,
}

impl Items {
    pub(super) fn of(b: &BoxFragment) -> Self {
        use swb_style::{Display, FlexDirection, FlexWrap};
        if !has_items(b) {
            return Items::None;
        }
        let column = matches!(
            b.style.flex_direction,
            FlexDirection::Column | FlexDirection::ColumnReverse
        );
        match b.style.display {
            Display::Grid | Display::InlineGrid => Items::Grid,
            _ if column && b.style.flex_wrap == FlexWrap::Nowrap => Items::Column,
            _ => Items::Line,
        }
    }
}

/// True if a column break cannot go through the box: replaced elements,
/// controls, scroll containers and boxes with size containment (CSS
/// Fragmentation 3 §4.1, "monolithic"). `overflow: clip` does not count
/// (measured in Chromium 148).
pub(super) fn is_solid(b: &BoxFragment) -> bool {
    matches!(
        b.content,
        BoxContent::Image(_)
            | BoxContent::Media(_)
            | BoxContent::Svg(_)
            | BoxContent::Frame(_)
            | BoxContent::MissingIcon
            | BoxContent::MissingOutline
            | BoxContent::Control(_)
            | BoxContent::Part(_)
    ) || crate::scroll::is_scroll_container(&b.style)
        || b.style.has_size_containment()
}

/// True if the box avoids breaks inside.
pub(super) fn avoids_breaks(b: &BoxFragment) -> bool {
    matches!(
        b.style.rare().break_inside,
        BreakInside::Avoid | BreakInside::AvoidColumn
    )
}

/// The bottom margin of the float `child` of `parent`, at least 0.
pub(super) fn float_margin(parent: &BoxFragment, child: &BoxFragment) -> f32 {
    margin_or_zero(&child.style.margin_bottom, parent.content_rect().width).max(0.0)
}

/// The top margin of the float `child` of `parent`.
pub(super) fn float_top_margin(parent: &BoxFragment, child: &BoxFragment) -> f32 {
    margin_or_zero(&child.style.margin_top, parent.content_rect().width)
}

/// The offset of a relatively positioned child from its place in the
/// strip. The content height of the parent is known for an exact height
/// only.
pub(super) fn relative_shift(parent: &BoxFragment, child: &BoxFragment) -> f32 {
    if child.style.position != swb_style::Position::Relative {
        return 0.0;
    }
    let content = parent.content_rect();
    let exact = parent
        .flow()
        .is_some_and(|f| f.height == super::flow::HeightRule::Exact);
    let cb = ContainingBlock {
        width: content.width,
        height: exact.then_some(content.height),
    };
    relative_offset(&child.style, cb).1
}

/// The top of `child` in the strip, relative to the border box of
/// `parent`, without its relative offset.
pub(super) fn strip_top(parent: &BoxFragment, child: &BoxFragment) -> f32 {
    child.border_rect.y - relative_shift(parent, child)
}
