//! What the slicer must know about a box before it cuts the boxes around
//! it: the break values that propagate from its first and last children
//! (CSS Fragmentation 3 §3.1,
//! <https://www.w3.org/TR/css-break-3/#break-propagation>), forced breaks
//! inside, content that overflows its bottom edge, and spanners. One walk
//! over the strip collects it. Only boxes where something is special have
//! an entry.

use std::collections::HashMap;

use swb_style::{BreakBetween, BreakInside, Float};

use crate::block::{ContainingBlock, relative_offset};
use crate::fragment::{BoxContent, BoxFragment, Fragment};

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
    /// The number of spanners in the box (1 for a spanner).
    pub(super) spanners: usize,
    /// How much less height the box can take in columns than in the strip:
    /// where a nested container goes on in the next column, its content has
    /// less blank space at the end of its columns.
    pub(super) slack: f32,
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
        let nested = b.flow().is_some_and(|f| f.strip.is_some());
        if !is_solid(b) && facts.spanners == 0 && !nested {
            self.visit_children(b, &mut facts);
        }
        // The columns to the side of a nested container go to the next
        // column of the outer one.
        facts.forced |= b
            .flow()
            .and_then(|f| f.strip.as_deref())
            .is_some_and(|strip| strip.wraps);
        if let Some(strip) = b.flow().and_then(|f| f.strip.as_deref()) {
            facts.slack = strip.slack();
        }
        if facts != Facts::default() {
            self.boxes.insert(address(b), facts);
        }
        facts
    }

    fn visit_children(&mut self, b: &BoxFragment, facts: &mut Facts) {
        let mut bottom = b.border_rect.height;
        let mut previous: Option<Break> = None;
        // The boxes of a row break together.
        let rows = has_items(b);
        let beside = rows || b.style.display == swb_style::Display::TableRow;
        let mut row = (f32::NEG_INFINITY, true);
        for child in b.children.iter() {
            let Fragment::Box(child) = child else {
                continue;
            };
            let kind = ChildKind::of(b, child);
            if !matches!(kind, ChildKind::Flow | ChildKind::Float) {
                continue;
            }
            let inner = self.visit(child);
            facts.forced |= inner.forced;
            facts.spanners += inner.spanners;
            if !beside && kind == ChildKind::Flow {
                facts.slack += inner.slack;
            }
            let top = strip_top(b, child);
            let own_bottom = top + child.border_rect.height;
            bottom = bottom.max(own_bottom + inner.overflow);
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
        let overflow = bottom - b.border_rect.height;
        if overflow > super::EPSILON {
            facts.overflow = overflow;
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
            | BoxContent::Control(_)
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
