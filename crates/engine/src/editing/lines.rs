//! The lines of a paragraph in the layout: where the caret is, the place on a
//! line at a horizontal position, the ends of a line.

use std::collections::{HashMap, HashSet};

use swb_dom::NodeId;
use swb_layout::{FragmentRef, FragmentTree, Rect, ScrollOffsets, TextFragment};

use super::flow::{Kind, Paragraph, Place, View};
use crate::selection::walk_block;

/// The width of the caret in px.
pub(crate) const CARET_WIDTH: f32 = 1.0;

/// The place of the caret in the layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CaretMark {
    /// The node of the fragment that shows it.
    pub(crate) node: NodeId,
    /// For a fragment of a text: its first offset in the node.
    pub(crate) from: Option<u32>,
    /// The caret, relative to the fragment.
    pub(crate) local: Rect,
    /// The caret in document coordinates.
    pub(crate) rect: Rect,
}

/// A text fragment, or the box of an object or a line break.
struct Item<'a> {
    rect: Rect,
    text: Option<&'a TextFragment>,
    node: NodeId,
    /// The offsets in the text of the paragraph.
    from: usize,
    to: usize,
    /// The line box.
    top: f32,
    bottom: f32,
}

/// `x` moved from a column that is `from` right of the first one to a column that is `to`
/// right of it ([`Lines::column_x`]).
pub(crate) fn move_x(x: f32, from: f32, to: f32) -> f32 {
    x - from + to
}

/// The lines of one paragraph.
pub(crate) struct Lines<'a> {
    items: Vec<Item<'a>>,
    /// The first item of each line.
    starts: Vec<usize>,
    /// For a block that goes on in the next column: the first item of each
    /// further piece of it, and how far right of the first one it is.
    columns: Vec<(usize, f32)>,
}

/// The runs of a paragraph by text node, to find offsets.
struct Offsets<'a> {
    paragraph: &'a Paragraph,
    runs: HashMap<NodeId, (usize, usize)>,
}

impl Offsets<'_> {
    fn new(paragraph: &Paragraph) -> Offsets<'_> {
        let mut runs: HashMap<NodeId, (usize, usize)> = HashMap::new();
        for (i, piece) in paragraph.pieces.iter().enumerate() {
            runs.entry(piece.node)
                .and_modify(|r| r.1 = i + 1)
                .or_insert((i, i + 1));
        }
        Offsets { paragraph, runs }
    }

    /// The offset in the paragraph of `offset` in `node`; `None` outside of
    /// the part of the node that is in the paragraph.
    fn of(&self, node: NodeId, offset: usize) -> Option<usize> {
        let &(first, last) = self.runs.get(&node)?;
        let pieces = self.paragraph.pieces.get(first..last)?;
        let i = pieces.partition_point(|p| p.offset + p.len < offset);
        match pieces.get(i) {
            Some(p) => Some(p.at + offset.saturating_sub(p.offset)),
            None => pieces.last().map(|p| p.at + p.len),
        }
    }

    /// True if the paragraph has a part of `node` from `from` to `to`.
    fn meets(&self, node: NodeId, from: usize, to: usize) -> bool {
        let Some(&(first, last)) = self.runs.get(&node) else {
            return false;
        };
        let pieces = self.paragraph.pieces.get(first..last).unwrap_or_default();
        let (Some(a), Some(b)) = (pieces.first(), pieces.last()) else {
            return false;
        };
        from < b.offset + b.len && to > a.offset
    }
}

impl<'a> Lines<'a> {
    /// The lines of `paragraph` in `tree`.
    pub(crate) fn of(
        view: &View<'_>,
        tree: &'a FragmentTree,
        offsets: &dyn ScrollOffsets,
        paragraph: &Paragraph,
    ) -> Lines<'a> {
        let above: HashSet<NodeId> = view.dom.flat_ancestors(paragraph.block).collect();
        let places = Offsets::new(paragraph);
        let br = paragraph.br();
        let mut items: Vec<Item<'a>> = Vec::new();
        // The items after which the block goes on in the next column, and where the
        // column starts.
        let mut columns: Vec<(usize, f32)> = Vec::new();
        let enter = |b: &swb_layout::BoxFragment| {
            b.is_inline || b.node.is_none_or(|n| view.kind(n) == Kind::Inline)
        };
        walk_block(
            tree,
            offsets,
            paragraph.block,
            &above,
            &enter,
            &mut |fragment, rect| match fragment {
                FragmentRef::Text(t) => {
                    let Some((from, to)) = t.node_range() else {
                        return;
                    };
                    let (from, to) = (from as usize, to as usize);
                    if t.ellipsized || !places.meets(t.node, from, to.max(from + 1)) {
                        return;
                    }
                    let top = rect.y + t.line_top;
                    items.push(Item {
                        rect,
                        text: Some(t),
                        node: t.node,
                        from: places.of(t.node, from).unwrap_or(0),
                        to: places.of(t.node, to).unwrap_or(0),
                        top,
                        bottom: top + t.line_height,
                    });
                }
                FragmentRef::Box(b) => {
                    if b.node == Some(paragraph.block)
                        && let Some(slice) = b.slice()
                        && let Some(piece) = slice.pieces.get(slice.index)
                        && slice.index > 0
                    {
                        columns.push((items.len(), piece.origin.x));
                    }
                    let Some(node) = b.node.filter(|_| b.pseudo.is_none()) else {
                        return;
                    };
                    let range = if br == Some(node) {
                        (paragraph.text.len(), paragraph.text.len())
                    } else if let Some(&(first, _)) = places.runs.get(&node)
                        && let Some(p) = paragraph.pieces.get(first)
                        && p.kind != Kind::Text
                    {
                        (p.at, p.at + p.len)
                    } else {
                        return;
                    };
                    items.push(Item {
                        rect,
                        text: None,
                        node,
                        from: range.0,
                        to: range.1,
                        top: rect.y,
                        bottom: rect.y + rect.height,
                    });
                }
            },
        );
        let mut starts: Vec<usize> = Vec::new();
        let mut line = (0.0f32, 0.0f32);
        for (i, item) in items.iter().enumerate() {
            let overlap = item.bottom.min(line.1) - item.top.max(line.0);
            let least = (item.bottom - item.top).min(line.1 - line.0);
            // An object without a height is on the line that it touches.
            let apart = if least > 0.0 {
                overlap < 0.5 * least || overlap <= 0.0
            } else {
                overlap < 0.0
            };
            // Lines side by side in two columns are two lines.
            if starts.is_empty() || apart || columns.binary_search_by_key(&i, |c| c.0).is_ok() {
                starts.push(i);
                line = (item.top, item.bottom);
            } else {
                line = (line.0.min(item.top), line.1.max(item.bottom));
            }
        }
        Lines {
            items,
            starts,
            columns,
        }
    }

    /// How far right of its first column the column of line `line` is. A
    /// caret that goes up or down in a block over several columns keeps its
    /// place in the column (Chromium 148).
    pub(crate) fn column_x(&self, line: usize) -> f32 {
        let Some(&first) = self.starts.get(line) else {
            return 0.0;
        };
        let after = self.columns.partition_point(|c| c.0 <= first);
        after
            .checked_sub(1)
            .and_then(|i| self.columns.get(i))
            .map_or(0.0, |c| c.1)
    }

    pub(crate) fn len(&self) -> usize {
        self.starts.len()
    }

    fn items(&self, line: usize) -> &[Item<'a>] {
        let from = self.starts.get(line).copied().unwrap_or(self.items.len());
        let to = self
            .starts
            .get(line + 1)
            .copied()
            .unwrap_or(self.items.len());
        self.items.get(from..to).unwrap_or_default()
    }

    /// The item that shows the caret at offset `at`: at the end of a line that
    /// wraps, the start of the next one.
    fn item_at(&self, at: usize) -> Option<(usize, &Item<'a>)> {
        let mut best: Option<(usize, &Item<'a>)> = None;
        for line in 0..self.len() {
            for item in self.items(line) {
                let better = match best {
                    _ if item.from > at => false,
                    None => true,
                    Some((old, b)) => {
                        let (inside, was) = (item.to >= at, b.to >= at);
                        if inside && was {
                            old != line || (b.from == b.to && item.to > item.from)
                        } else {
                            inside || (!was && item.to >= b.to)
                        }
                    }
                };
                if better {
                    best = Some((line, item));
                }
            }
        }
        best.or_else(|| self.items.first().map(|i| (0, i)))
    }

    /// The line of offset `at`.
    pub(crate) fn line_of(&self, at: usize) -> Option<usize> {
        self.item_at(at).map(|(line, _)| line)
    }

    /// The caret at offset `at`.
    pub(crate) fn caret(&self, places: &Paragraph, at: usize) -> Option<CaretMark> {
        let (_, item) = self.item_at(at)?;
        let (x, from) = match item.text {
            Some(t) => {
                let offsets = Offsets::new(places);
                let x = t
                    .carets
                    .iter()
                    .find(|c| {
                        offsets
                            .of(t.node, c.offset as usize)
                            .is_some_and(|o| o >= at)
                    })
                    .or(t.carets.last())
                    .map_or(0.0, |c| c.x);
                (x, t.node_range().map(|r| r.0))
            }
            None if at > item.from => (item.rect.width, None),
            None => (0.0, None),
        };
        // The box of a line break has the height of the line.
        let local = Rect::new(x, 0.0, CARET_WIDTH, item.rect.height);
        Some(CaretMark {
            node: item.node,
            from,
            local,
            rect: Rect::new(item.rect.x + x, item.rect.y, CARET_WIDTH, item.rect.height),
        })
    }

    /// The offsets of the ends of line `line`.
    pub(crate) fn ends(&self, line: usize) -> Option<(usize, usize)> {
        let items = self.items(line);
        let from = items.iter().map(|i| i.from).min()?;
        let to = items.iter().map(|i| i.to).max()?;
        Some((from, to))
    }

    /// The offset on line `line` that is nearest to `x`.
    pub(crate) fn offset_at(&self, paragraph: &Paragraph, line: usize, x: f32) -> Option<usize> {
        let distance = |r: &Rect| (r.x - x).max(x - r.x - r.width).max(0.0);
        let item = self
            .items(line)
            .iter()
            .min_by(|a, b| distance(&a.rect).total_cmp(&distance(&b.rect)))?;
        match item.text {
            Some(t) => {
                let offset = t.offset_at(x - item.rect.x)?;
                Offsets::new(paragraph).of(t.node, offset as usize)
            }
            None if x > item.rect.x + item.rect.width / 2.0 => Some(item.to),
            None => Some(item.from),
        }
    }
}

/// The caret for a place, in document coordinates with the scroll offsets
/// applied. A line without fragments (an empty block, the line after a
/// preserved line break at the end) gets it from its element or from the line
/// before it.
pub(crate) fn caret_mark(
    view: &View<'_>,
    tree: &FragmentTree,
    offsets: &dyn ScrollOffsets,
    place: &Place,
) -> Option<CaretMark> {
    let paragraph = &place.paragraph;
    let lines = Lines::of(view, tree, offsets, paragraph);
    if let Some(mark) = lines.caret(paragraph, place.at) {
        return Some(mark);
    }
    if let Some(previous) = view.previous_paragraph(paragraph)
        && previous.block == paragraph.block
        && matches!(previous.end, super::flow::Break::Newline(..))
    {
        let lines = Lines::of(view, tree, offsets, &previous);
        let line = lines.len().checked_sub(1)?;
        let first = lines.ends(line)?.0;
        let mut mark = lines.caret(&previous, first)?;
        let height = lines
            .items(line)
            .first()
            .map_or(mark.rect.height, |i| i.bottom - i.top);
        mark.local.y += height;
        mark.rect.y += height;
        return Some(mark);
    }
    let node = place.boundary(view.dom).node;
    box_mark(view, tree, offsets, node)
}

/// The caret in the box of an element without content.
fn box_mark(
    view: &View<'_>,
    tree: &FragmentTree,
    offsets: &dyn ScrollOffsets,
    node: NodeId,
) -> Option<CaretMark> {
    let above: HashSet<NodeId> = view.dom.flat_ancestors(node).collect();
    let mut mark = None;
    walk_block(
        tree,
        offsets,
        node,
        &above,
        &|_| false,
        &mut |fragment, rect| {
            if let FragmentRef::Box(b) = fragment
                && b.node == Some(node)
                && mark.is_none()
            {
                let (x, y) = (b.border.left + b.padding.left, b.border.top + b.padding.top);
                let height = 1.2 * b.style.font_size;
                mark = Some(CaretMark {
                    node,
                    from: None,
                    local: Rect::new(x, y, CARET_WIDTH, height),
                    rect: Rect::new(rect.x + x, rect.y + y, CARET_WIDTH, height),
                });
            }
        },
    );
    mark
}

/// The caret of an empty editing host.
pub(crate) fn host_mark(
    view: &View<'_>,
    tree: &FragmentTree,
    offsets: &dyn ScrollOffsets,
) -> Option<CaretMark> {
    box_mark(view, tree, offsets, view.root)
}
