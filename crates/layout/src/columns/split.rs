//! Splits a column strip at the boxes with `column-span: all` (CSS
//! Multicol 1 §6.1, <https://www.w3.org/TR/css-multicol-1/#column-span>).
//! A spanner takes no height in the strip. The boxes around it get a part
//! before it and a part after it; the content before it is balanced on its
//! own.

use std::cell::Cell;
use std::sync::Arc;

use crate::fragment::{BoxFragment, Fragment, hold_placeholders};

use super::facts::{ChildKind, FactMap, strip_top};
use super::flow::{Fragmentation, HeightRule, Slice, SlicePiece};
use super::{FlowInfo, Point, SPLIT_COST, charge};

/// A part of a strip.
#[derive(Debug)]
pub(super) enum Part {
    /// Content for a row of columns, in a box without edges, with its facts.
    /// The facts are by address, so the box does not move.
    Columns(Arc<BoxFragment>, FactMap),
    /// A box across all columns. Its position is relative to the container,
    /// its top is 0.
    Spanner(BoxFragment),
}

/// The parts of the strip `root`; `None` if nothing in it spans the columns.
/// Without enough `steps` for a box around spanners, they stay in the
/// columns.
pub(super) fn split(root: &BoxFragment, facts: &FactMap, steps: &Cell<usize>) -> Option<Vec<Part>> {
    if facts.get(root).spanners == 0 {
        return None;
    }
    let parts = split_box(root, facts, steps).into_iter();
    let parts = parts.filter_map(|part| match part {
        // Nothing is before a spanner at the start or after one at the end.
        BoxPart::Piece(b) if b.children.is_empty() && b.border_rect.height <= 0.0 => None,
        BoxPart::Piece(b) => {
            let b = Arc::new(b);
            let facts = FactMap::of(&b);
            Some(Part::Columns(b, facts))
        }
        BoxPart::Spanner(b) => Some(Part::Spanner(b)),
    });
    Some(parts.collect())
}

/// A part of a box: a piece of it or a spanner.
enum BoxPart {
    Piece(BoxFragment),
    Spanner(BoxFragment),
}

/// The parts of the box `b`, which has a spanner in it: at least one part of
/// `b` before and one after each spanner. The recursion depth is bounded by
/// the depth of the box tree.
fn split_box(b: &BoxFragment, facts: &FactMap, steps: &Cell<usize>) -> Vec<BoxPart> {
    let mut parts = Vec::new();
    let mut builder = PartBuilder {
        b,
        top: 0.0,
        first: true,
        children: Vec::new(),
    };
    for child in b.children.iter() {
        let spanning = match child {
            Fragment::Box(c)
                if ChildKind::of(b, c) == ChildKind::Flow
                    && facts.get(c).spanners > 0
                    && charge(steps, SPLIT_COST * facts.get(c).spanners) =>
            {
                c
            }
            _ => {
                let mut child = child.clone();
                child.move_by(0.0, -builder.top);
                builder.children.push(child);
                continue;
            }
        };
        let top = strip_top(b, spanning);
        if let Some(left) = spanning.flow().and_then(|f| f.spanner) {
            parts.push(BoxPart::Piece(builder.end(top, false)));
            let mut spanner = spanning.clone();
            spanner.border_rect.y -= top;
            spanner.border_rect.x = left;
            parts.push(BoxPart::Spanner(spanner));
            continue;
        }
        let mut below = top;
        let relative = spanning.border_rect.y - top;
        let inner = split_box(spanning, facts, steps);
        let last = inner.len().saturating_sub(1);
        for (i, part) in inner.into_iter().enumerate() {
            match part {
                BoxPart::Piece(mut piece) => {
                    let height = piece.border_rect.height;
                    piece.border_rect.y = below - builder.top + relative;
                    below += height;
                    builder.children.push(Fragment::Box(piece));
                    if i != last {
                        parts.push(BoxPart::Piece(builder.end(below, false)));
                    }
                }
                BoxPart::Spanner(spanner) => parts.push(BoxPart::Spanner(spanner)),
            }
        }
    }
    parts.push(BoxPart::Piece(builder.end(b.border_rect.height, true)));
    parts
}

/// Collects the children of a part of the box `b`.
struct PartBuilder<'b> {
    b: &'b BoxFragment,
    /// The top of the part in `b`.
    top: f32,
    first: bool,
    children: Vec<Fragment>,
}

impl PartBuilder<'_> {
    /// Ends the part at `bottom` in the box and starts the next one there.
    fn end(&mut self, bottom: f32, last: bool) -> BoxFragment {
        let b = self.b;
        let mut part = b.clone();
        part.placeholders = hold_placeholders(&self.children);
        part.children = Arc::new(std::mem::take(&mut self.children));
        part.border_rect.height = (bottom - self.top).max(0.0);
        if !self.first {
            part.border.top = 0.0;
            part.padding.top = 0.0;
        }
        if !last {
            part.border.bottom = 0.0;
            part.padding.bottom = 0.0;
        }
        let height = match b.flow().map_or(HeightRule::Content, |f| f.height) {
            rule if last => rule,
            _ => HeightRule::Content,
        };
        part.fragmentation = Some(Arc::new(Fragmentation {
            slice: Some(Slice {
                index: 0,
                pieces: Arc::from([SlicePiece {
                    origin: Point::default(),
                    offset: 0.0,
                    height: part.border_rect.height,
                }]),
                around: None,
                before: self.top,
                after: (b.border_rect.height - bottom).max(0.0),
                border: (b.border.top, b.border.bottom),
                padding: (b.padding.top, b.padding.bottom),
            }),
            rules: Vec::new(),
            flow: Some(FlowInfo {
                height,
                ..FlowInfo::default()
            }),
        }));
        self.top = bottom;
        self.first = false;
        part
    }
}
