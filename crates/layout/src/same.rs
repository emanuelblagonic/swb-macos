//! Which boxes of a new box tree are the same as in the tree of the layout
//! before (ADR 0190).
//!
//! [`Matcher::adopt_numbers`] pairs the boxes of both trees by their elements and
//! compares them from the leaves up. A box whose whole subtree is the same
//! takes over the number of its old box; every other box keeps its new
//! number. So a number stands for one state of a subtree, and what was
//! computed for the old box holds for the new one ([`crate::memory`]).
//!
//! The comparison names every field of every box type, so a new field does
//! not compile until someone decides how it compares.
//!
//! Styles compare by object, not by value: the paint-only refresh
//! (`paint_restyle.rs`) finds a fragment by the style object that its element
//! had, so a kept fragment must hold the object of the current style map.
//! The engine keeps the objects of styles that stay equal. Only the styles
//! that box construction makes itself (of anonymous boxes, of the element
//! whose `overflow` goes to the viewport, of the text of a control) compare
//! by value: the refresh does not look for them by object.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::Arc;

use swb_dom::NodeId;
use swb_style::{AspectRatio, ComputedStyle, PseudoKind};

use crate::box_tree::{
    BlockContainer, BlockInInline, BlockLevelBox, BoxBase, BoxTree, IndependentBox,
    IndependentContents, InlineFormattingContext, InlineItem, Marker, Replaced,
};
use crate::control::{ControlBox, ControlContents, DateCell};
use crate::svg::SameClips;

/// The kind of a box, its element (of an anonymous box, the first element or
/// text in it) and its pseudo-element: what pairs a box with its old one.
type Key = (u8, Option<NodeId>, Option<PseudoKind>);

/// A box, or another part of a box tree that is in a list.
pub(crate) trait Matched {
    /// The variant of an enum.
    fn kind(&self) -> u8 {
        0
    }

    /// The element and the pseudo-element of the [`Key`].
    fn owner(&self) -> (Option<NodeId>, Option<PseudoKind>);

    /// Compares `self` with `old`, and gives the boxes in it that are the
    /// same their old numbers. True if all of it is the same.
    fn adopt(&mut self, old: &Self, m: &mut Matcher) -> bool;

    /// Adds the numbers of the boxes and the inline formatting contexts in
    /// it to `ids`.
    fn ids(&self, ids: &mut Vec<usize>);
}

/// The comparison of a box tree with the one before.
pub(crate) struct Matcher {
    /// The element whose `overflow` goes to the viewport: its box has a
    /// changed copy of its style.
    overflow_source: Option<NodeId>,
    /// True while the items of the inline formatting context being compared
    /// give the same shaped text.
    same_text: bool,
    /// The numbers of the old tree that no box took over, each at least once.
    gone: Vec<usize>,
    clips: SameClips,
}

impl Matcher {
    /// Gives the boxes of `new` that are the same as in `old` their numbers.
    /// Returns the numbers of `old` that are not in `new` then (some of them
    /// more than once).
    pub(crate) fn adopt_numbers(new: &mut BoxTree, old: &BoxTree) -> Vec<usize> {
        let mut matcher = Matcher {
            overflow_source: new.overflow_source,
            same_text: false,
            gone: Vec::new(),
            clips: SameClips::default(),
        };
        matcher.tree(new, old);
        matcher.gone
    }

    fn tree(&mut self, new: &mut BoxTree, old: &BoxTree) {
        let BoxTree {
            root,
            top_layer,
            overflow_source: _,
            last_id: _,
            text_cut: _,
            svg_paths: _,
            made: _,
            svg_effects: _,
        } = new;
        match (root, &old.root) {
            (Some(root), Some(old)) if root.owner() == old.owner() => {
                root.adopt(old, self);
            }
            (_, Some(old)) => old.ids(&mut self.gone),
            (_, None) => {}
        }
        self.list(top_layer, &old.top_layer);
    }

    /// Compares two lists. Entries are paired from both ends, and by their
    /// keys in between: a child that was added or removed does not hide the
    /// others. An old entry is paired once, so a number stays with one box.
    pub(crate) fn list<T: Matched>(&mut self, new: &mut [T], old: &[T]) -> bool {
        let key = |t: &T| -> Key {
            let (node, pseudo) = t.owner();
            (t.kind(), node, pseudo)
        };
        let mut same = true;
        let mut start = 0;
        while let (Some(a), Some(b)) = (new.get_mut(start), old.get(start))
            && key(a) == key(b)
        {
            same &= a.adopt(b, self);
            start += 1;
        }
        let (new, old) = (
            new.get_mut(start..).unwrap_or_default(),
            old.get(start..).unwrap_or_default(),
        );
        if new.is_empty() && old.is_empty() {
            return same;
        }
        self.same_text = false;
        let mut ends = (new.len(), old.len());
        while let (Some(i), Some(j)) = (ends.0.checked_sub(1), ends.1.checked_sub(1))
            && let (Some(a), Some(b)) = (new.get_mut(i), old.get(j))
            && key(a) == key(b)
        {
            a.adopt(b, self);
            ends = (i, j);
        }
        let mut by_key: HashMap<Key, &T> = HashMap::new();
        for entry in old.iter().take(ends.1) {
            match by_key.entry(key(entry)) {
                Entry::Vacant(place) => {
                    place.insert(entry);
                }
                Entry::Occupied(_) => entry.ids(&mut self.gone),
            }
        }
        if !by_key.is_empty() {
            for entry in new.iter_mut().take(ends.0) {
                if let Some(old) = by_key.remove(&key(entry)) {
                    entry.adopt(old, self);
                }
            }
        }
        for entry in by_key.values() {
            entry.ids(&mut self.gone);
        }
        false
    }

    /// Compares the contents of two block containers.
    fn container(&mut self, new: &mut BlockContainer, old: &BlockContainer) -> bool {
        match (new, old) {
            (BlockContainer::Blocks(new), BlockContainer::Blocks(old)) => self.list(new, old),
            (BlockContainer::Inline(new), BlockContainer::Inline(old)) => self.inline(new, old),
            (_, old) => {
                container_ids(old, &mut self.gone);
                false
            }
        }
    }

    /// Compares two inline formatting contexts. The number of a context is
    /// the key of its shaped text, which does not depend on what is in the
    /// atomic inlines, the floats and the absolutely positioned boxes: the
    /// context can keep its number when the box around it does not.
    fn inline(&mut self, new: &mut InlineFormattingContext, old: &InlineFormattingContext) -> bool {
        let InlineFormattingContext { id, items, text } = new;
        let outer = std::mem::replace(&mut self.same_text, true);
        let same = self.list(items, &old.items);
        let same_text = std::mem::replace(&mut self.same_text, outer) && *text == old.text;
        self.number(id, old.id, same_text);
        same && same_text
    }

    /// Gives a box that is the same the number of the old one, `old`.
    fn number(&mut self, id: &mut usize, old: usize, same: bool) {
        if same {
            *id = old;
        } else {
            self.gone.push(old);
        }
    }

    /// [`Matched::adopt`] for a box in an inline formatting context that does
    /// not change its shaped text.
    fn inside(&mut self, new: &mut IndependentBox, old: &IndependentBox) -> bool {
        let same_text = self.same_text;
        let same = new.adopt(old, self);
        self.same_text = same_text;
        same
    }

    /// True if two bases are of the same box in the same style.
    pub(crate) fn base(&self, new: &BoxBase, old: &BoxBase) -> bool {
        let BoxBase {
            node,
            pseudo,
            style,
            id: _,
        } = new;
        // Box construction made the style: see the module documentation.
        let made = node.is_none() || pseudo.is_none() && *node == self.overflow_source;
        *node == old.node
            && *pseudo == old.pseudo
            && (Arc::ptr_eq(style, &old.style) || made && **style == *old.style)
    }

    /// Compares two list item markers.
    fn marker(&self, new: Option<&Marker>, old: Option<&Marker>) -> bool {
        match (new, old) {
            (None, None) => true,
            (Some(new), Some(old)) => {
                let Marker {
                    base,
                    text,
                    outside,
                } = new;
                self.base(base, &old.base) && *text == old.text && *outside == old.outside
            }
            _ => false,
        }
    }
}

impl Matched for IndependentBox {
    fn owner(&self) -> (Option<NodeId>, Option<PseudoKind>) {
        let node = self.base.node.or_else(|| match &self.contents {
            IndependentContents::Flow(container) => container_owner(container),
            IndependentContents::Flex(items) | IndependentContents::Grid(items) => {
                items.first().and_then(|item| item.owner().0)
            }
            IndependentContents::Replaced(replaced) => Some(replaced.node),
            IndependentContents::Table(table) => table.owner().0,
            IndependentContents::Control(_) => None,
        });
        (node, self.base.pseudo)
    }

    fn adopt(&mut self, old: &Self, m: &mut Matcher) -> bool {
        let IndependentBox {
            base,
            contents,
            marker,
        } = self;
        let inside = match (contents, &old.contents) {
            (IndependentContents::Flow(new), IndependentContents::Flow(old)) => {
                m.container(new, old)
            }
            (IndependentContents::Flex(new), IndependentContents::Flex(old))
            | (IndependentContents::Grid(new), IndependentContents::Grid(old)) => m.list(new, old),
            (IndependentContents::Replaced(new), IndependentContents::Replaced(old)) => {
                let html = m.list(&mut new.html, &old.html);
                same_replaced(new, old, base.style.aspect_ratio, &mut m.clips) && html
            }
            (IndependentContents::Table(new), IndependentContents::Table(old)) => new.adopt(old, m),
            (IndependentContents::Control(new), IndependentContents::Control(old)) => {
                control(new, old, m)
            }
            (_, old) => {
                old.ids(&mut m.gone);
                false
            }
        };
        let same =
            inside && m.marker(marker.as_ref(), old.marker.as_ref()) && m.base(base, &old.base);
        m.number(&mut base.id, old.base.id, same);
        same
    }

    fn ids(&self, ids: &mut Vec<usize>) {
        ids.push(self.base.id);
        self.contents.ids(ids);
    }
}

impl IndependentContents {
    fn ids(&self, ids: &mut Vec<usize>) {
        match self {
            IndependentContents::Flow(container) => container_ids(container, ids),
            IndependentContents::Flex(items) | IndependentContents::Grid(items) => {
                for item in items {
                    item.ids(ids);
                }
            }
            IndependentContents::Table(table) => table.ids(ids),
            IndependentContents::Control(control) => control.contents.ids(ids),
            IndependentContents::Replaced(replaced) => {
                for html in &replaced.html {
                    html.ids(ids);
                }
            }
        }
    }
}

impl ControlContents {
    fn ids(&self, ids: &mut Vec<usize>) {
        match self {
            ControlContents::None => {}
            ControlContents::Text { ifc, .. } => ids.push(ifc.id),
            ControlContents::Date { cells, .. } => ids.extend(cells.iter().map(|c| c.ifc.id)),
            ControlContents::Flow(container) | ControlContents::File { container, .. } => {
                container_ids(container, ids);
            }
            ControlContents::Flex(items) | ControlContents::Grid(items) => {
                for item in items {
                    item.ids(ids);
                }
            }
        }
    }
}

impl Matched for BlockLevelBox {
    fn kind(&self) -> u8 {
        match self {
            BlockLevelBox::Block { .. } => 0,
            BlockLevelBox::Independent(_) => 1,
            BlockLevelBox::Float(_) => 2,
            BlockLevelBox::AbsolutelyPositioned(_) => 3,
            BlockLevelBox::InInline(_) => 4,
        }
    }

    fn owner(&self) -> (Option<NodeId>, Option<PseudoKind>) {
        match self {
            BlockLevelBox::Block { base, contents, .. } => {
                let node = base.node.or_else(|| container_owner(contents));
                (node, base.pseudo)
            }
            BlockLevelBox::Independent(ib)
            | BlockLevelBox::Float(ib)
            | BlockLevelBox::AbsolutelyPositioned(ib) => ib.owner(),
            BlockLevelBox::InInline(b) => b.block.owner(),
        }
    }

    fn adopt(&mut self, old: &Self, m: &mut Matcher) -> bool {
        match (self, old) {
            (
                BlockLevelBox::Block {
                    base,
                    contents,
                    marker,
                },
                BlockLevelBox::Block {
                    base: old_base,
                    contents: old_contents,
                    marker: old_marker,
                },
            ) => {
                let same = m.container(contents, old_contents)
                    && m.marker(marker.as_ref(), old_marker.as_ref())
                    && m.base(base, old_base);
                m.number(&mut base.id, old_base.id, same);
                same
            }
            (BlockLevelBox::Independent(new), BlockLevelBox::Independent(old))
            | (BlockLevelBox::Float(new), BlockLevelBox::Float(old))
            | (
                BlockLevelBox::AbsolutelyPositioned(new),
                BlockLevelBox::AbsolutelyPositioned(old),
            ) => new.adopt(old, m),
            (BlockLevelBox::InInline(new), BlockLevelBox::InInline(old)) => {
                let BlockInInline {
                    inline_boxes,
                    block,
                    in_positioned_inline,
                } = &mut **new;
                block.adopt(&old.block, m)
                    && *in_positioned_inline == old.in_positioned_inline
                    && inline_boxes.len() == old.inline_boxes.len()
                    && inline_boxes
                        .iter()
                        .zip(&old.inline_boxes)
                        .all(|(a, b)| m.base(a, b))
            }
            (_, old) => {
                old.ids(&mut m.gone);
                false
            }
        }
    }

    fn ids(&self, ids: &mut Vec<usize>) {
        match self {
            BlockLevelBox::Block { base, contents, .. } => {
                ids.push(base.id);
                container_ids(contents, ids);
            }
            BlockLevelBox::Independent(ib)
            | BlockLevelBox::Float(ib)
            | BlockLevelBox::AbsolutelyPositioned(ib) => ib.ids(ids),
            BlockLevelBox::InInline(b) => b.block.ids(ids),
        }
    }
}

impl Matched for InlineItem {
    fn kind(&self) -> u8 {
        match self {
            InlineItem::StartBox { .. } => 0,
            InlineItem::EndBox { .. } => 1,
            InlineItem::Text { .. } => 2,
            InlineItem::Atomic { .. } => 3,
            InlineItem::LineBreak(_) => 4,
            InlineItem::Float(_) => 5,
            InlineItem::AbsolutelyPositioned(_) => 6,
        }
    }

    fn owner(&self) -> (Option<NodeId>, Option<PseudoKind>) {
        match self {
            InlineItem::StartBox { base, .. } | InlineItem::LineBreak(Some(base)) => {
                (base.node, base.pseudo)
            }
            InlineItem::Text { node, .. } => (Some(*node), None),
            InlineItem::Atomic { inner, .. } => inner.owner(),
            InlineItem::Float(ib) | InlineItem::AbsolutelyPositioned(ib) => ib.owner(),
            InlineItem::EndBox { .. } | InlineItem::LineBreak(None) => (None, None),
        }
    }

    fn adopt(&mut self, old: &Self, m: &mut Matcher) -> bool {
        // What decides the shaped text, then what is in a box.
        let (text, inside) = match (self, old) {
            (
                InlineItem::StartBox { base, continued },
                InlineItem::StartBox {
                    base: old_base,
                    continued: old_continued,
                },
            ) => (m.base(base, old_base) && continued == old_continued, true),
            (InlineItem::EndBox { split }, InlineItem::EndBox { split: old }) => {
                (split == old, true)
            }
            (
                InlineItem::Text {
                    node,
                    style,
                    range,
                    source,
                },
                InlineItem::Text {
                    node: old_node,
                    style: old_style,
                    range: old_range,
                    source: old_source,
                },
            ) => (
                node == old_node
                    && Arc::ptr_eq(style, old_style)
                    && range == old_range
                    && source == old_source,
                true,
            ),
            (
                InlineItem::Atomic { inner, offset },
                InlineItem::Atomic {
                    inner: old_inner,
                    offset: old_offset,
                },
            ) => (offset == old_offset, m.inside(inner, old_inner)),
            (InlineItem::LineBreak(new), InlineItem::LineBreak(old)) => {
                let same = match (new, old) {
                    (Some(new), Some(old)) => m.base(new, old),
                    (None, None) => true,
                    _ => false,
                };
                (same, true)
            }
            (InlineItem::Float(new), InlineItem::Float(old))
            | (InlineItem::AbsolutelyPositioned(new), InlineItem::AbsolutelyPositioned(old)) => {
                (true, m.inside(new, old))
            }
            (_, old) => {
                old.ids(&mut m.gone);
                (false, false)
            }
        };
        m.same_text &= text;
        text && inside
    }

    fn ids(&self, ids: &mut Vec<usize>) {
        match self {
            InlineItem::Atomic { inner: ib, .. }
            | InlineItem::Float(ib)
            | InlineItem::AbsolutelyPositioned(ib) => ib.ids(ids),
            InlineItem::StartBox { .. }
            | InlineItem::EndBox { .. }
            | InlineItem::Text { .. }
            | InlineItem::LineBreak(_) => {}
        }
    }
}

/// The element or text that the first content of `container` comes from.
fn container_owner(container: &BlockContainer) -> Option<NodeId> {
    match container {
        BlockContainer::Blocks(children) => children.first().and_then(|child| child.owner().0),
        BlockContainer::Inline(ifc) => ifc.items.iter().find_map(|item| item.owner().0),
    }
}

/// [`Matched::ids`] for the contents of a block container.
fn container_ids(container: &BlockContainer, ids: &mut Vec<usize>) {
    match container {
        BlockContainer::Blocks(children) => children.iter().for_each(|child| child.ids(ids)),
        BlockContainer::Inline(ifc) => {
            ids.push(ifc.id);
            ifc.items.iter().for_each(|item| item.ids(ids));
        }
    }
}

/// Compares two replaced boxes. Of the natural size counts only what the
/// layouts so far read of it (ADR 0189); a kept layout read it once, so the
/// new box takes over what was read of the old one.
fn same_replaced(
    new: &Replaced,
    old: &Replaced,
    aspect: AspectRatio,
    clips: &mut SameClips,
) -> bool {
    let Replaced {
        node,
        natural,
        media,
        svg,
        // `Matched::adopt` compares them.
        html: _,
        kind,
    } = new;
    let same = *node == old.node
        && *media == old.media
        && *kind == old.kind
        && match (svg, &old.svg) {
            (None, None) => true,
            (Some(new), Some(old)) => Arc::ptr_eq(new, old) || new.same(old, clips),
            _ => false,
        };
    same && natural.adopt(&old.natural, aspect)
}

/// Compares two form controls.
fn control(new: &mut ControlBox, old: &ControlBox, m: &mut Matcher) -> bool {
    let ControlBox {
        control,
        contents,
        parts,
    } = new;
    let inside = match (contents, &old.contents) {
        (ControlContents::None, ControlContents::None) => true,
        (
            ControlContents::Text { ifc, style },
            ControlContents::Text {
                ifc: old_ifc,
                style: old_style,
            },
        ) => {
            let same = same_made_style(style, old_style) && same_control_text(ifc, old_ifc);
            m.number(&mut ifc.id, old_ifc.id, same);
            same
        }
        (
            ControlContents::Date { cells, area },
            ControlContents::Date {
                cells: old_cells,
                area: old_area,
            },
        ) => {
            let mut same = cells.len() == old_cells.len() && same_made_style(area, old_area);
            for (new, old) in cells.iter_mut().zip(old_cells) {
                let DateCell { ifc, style } = new;
                let same_cell =
                    same_made_style(style, &old.style) && same_control_text(ifc, &old.ifc);
                m.number(&mut ifc.id, old.ifc.id, same_cell);
                same &= same_cell;
            }
            let rest = old_cells.iter().skip(cells.len());
            m.gone.extend(rest.map(|cell| cell.ifc.id));
            same
        }
        (ControlContents::Flow(new), ControlContents::Flow(old)) => m.container(new, old),
        (
            ControlContents::File { container, style },
            ControlContents::File {
                container: old,
                style: old_style,
            },
        ) => {
            // Also with another style, the numbers of the content are compared.
            let same = m.container(container, old);
            same && same_made_style(style, old_style)
        }
        (ControlContents::Flex(new), ControlContents::Flex(old))
        | (ControlContents::Grid(new), ControlContents::Grid(old)) => m.list(new, old),
        (_, old) => {
            old.ids(&mut m.gone);
            false
        }
    };
    inside && *control == old.control && parts.same(&old.parts)
}

/// Compares the styles of the text of two controls: each is an object of its own.
fn same_made_style(new: &Arc<ComputedStyle>, old: &Arc<ComputedStyle>) -> bool {
    Arc::ptr_eq(new, old) || **new == **old
}

/// Compares the generated text of two controls: text items and line breaks
/// in styles that box construction made.
fn same_control_text(new: &InlineFormattingContext, old: &InlineFormattingContext) -> bool {
    new.text == old.text
        && new.items.len() == old.items.len()
        && new.items.iter().zip(&old.items).all(|items| match items {
            (
                InlineItem::Text {
                    node,
                    style,
                    range,
                    source,
                },
                InlineItem::Text {
                    node: old_node,
                    style: old_style,
                    range: old_range,
                    source: old_source,
                },
            ) => {
                node == old_node
                    && range == old_range
                    && source == old_source
                    && (Arc::ptr_eq(style, old_style) || **style == **old_style)
            }
            (InlineItem::LineBreak(None), InlineItem::LineBreak(None)) => true,
            _ => false,
        })
}

#[cfg(test)]
impl BoxTree {
    /// The numbers of all boxes and inline formatting contexts.
    pub(crate) fn ids(&self, ids: &mut Vec<usize>) {
        for b in self.root.iter().chain(&self.top_layer) {
            b.ids(ids);
        }
    }
}
