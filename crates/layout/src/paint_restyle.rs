//! The paint-only refresh of a fragment tree (ADR 0044 section 9).
//!
//! When a restyle changed paint properties only, the layout stays and the
//! styles in the fragments are replaced ([`FragmentTree::apply_paint_changes`]).
//! Elements can share one style object (equal computed values), so a
//! fragment is matched to a changed style by its owner (the element and
//! pseudo-element that made it) and the object together:
//!
//! - A box fragment of a changed element or pseudo-element that holds the
//!   old style object gets the new object. The fragments of the root and
//!   body elements can hold a modified copy (the `overflow` of the
//!   viewport propagation): the paint properties are copied into the copy.
//! - A text fragment belongs to the element that contains its text node
//!   (the element of generated text), or to the anonymous or generated box
//!   around it, and follows that owner.
//! - Anonymous boxes and the text of controls derive their styles from the
//!   parent box: when an inherited paint property of the parent changed,
//!   they get the inherited paint properties of the new parent style.
//! - Where layout baked a value of a style into the fragments (the
//!   native look of a control, the backgrounds of table parts in the
//!   cells, collapsed borders, the content of inline SVG, the canvas
//!   background), the refresh derives it again or, where that is not
//!   cheap, reports [`Unsupported`], and the caller lays out again.
//! - Where a transform changed, the scrollable overflow of the scroll
//!   containers above it and the scroll size of the viewport are computed
//!   again.
//!
//! The check mode of the engine compares the result with a full layout
//! ([`FragmentTree::first_difference`], in `paint_restyle/difference.rs`).

use std::cell::OnceCell;
use std::collections::HashSet;
use std::sync::Arc;

use swb_dom::{Document, NodeId, ns};
use swb_style::{
    ComputedStyle, Display, PaintChanges, PseudoKind, StyleMap, StylePair,
    copy_inherited_paint_properties, copy_paint_properties,
};

use crate::control::ControlKind;
use crate::fragment::{
    BoxContent, BoxFragment, CellPaint, Fragment, FragmentTree, PartBackground, TextFragment,
};
use crate::geom::Rect;
use crate::{canvas_background, has_background, scroll};

mod difference;

/// The refresh cannot keep the layout: the reason, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unsupported(pub &'static str);

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

/// The old and new style of the parent box of the fragments being
/// visited (the parent changed).
struct Parent {
    old: Arc<ComputedStyle>,
    new: Arc<ComputedStyle>,
    /// An inherited paint property changed: derived styles derive again.
    inherited: bool,
    /// The parent is a form control: its text holds a style derived from
    /// the control's.
    control: bool,
    /// The parent is a text field or a select: the anonymous box in it that clips a
    /// long text and the text of a number holds such text too.
    clips_text: bool,
    /// The parent is an anonymous or a generated box: its own style object
    /// belongs to it alone, so the text that holds it follows it.
    own_style: bool,
}

/// What the walk did in a fragment and its descendants.
struct Visited<T> {
    /// The fragment with the new styles; `None` if none changed.
    changed: Option<T>,
    /// True if a transform changed.
    moved: bool,
}

/// The replaced styles, indexed for the walk.
struct Refresh<'a> {
    doc: &'a Document,
    pairs: &'a [StylePair],
    /// The index of each pair by its element, sorted by node (the order of
    /// the pairs for one node is kept).
    owners: Vec<(NodeId, u32)>,
    /// The root and body elements, whose fragments can hold a modified
    /// copy of the style (the propagation of `overflow`).
    special: [Option<NodeId>; 2],
    /// A color of a table or a part of a table changed.
    table_colors: bool,
    /// The addresses of the old styles, for the definitions of inline SVG,
    /// which do not know their elements.
    old_styles: OnceCell<HashSet<*const ComputedStyle>>,
}

impl<'a> Refresh<'a> {
    fn new(changes: &'a PaintChanges, doc: &'a Document) -> Result<Refresh<'a>, Unsupported> {
        let pairs = &changes.styles[..];
        let mut owners = Vec::with_capacity(pairs.len());
        let mut table_colors = false;
        for (i, pair) in pairs.iter().enumerate() {
            if pair.pseudo == Some(PseudoKind::Placeholder) {
                // The text of the control derives its style from this one.
                return Err(Unsupported("the style of a placeholder changed"));
            }
            if pair.pseudo.is_none()
                && is_table_part(pair.new.display)
                && pair.new.display != Display::TableRow
                && has_background(&pair.old) != has_background(&pair.new)
            {
                // The cells of the table hold the backgrounds of the parts
                // that have one; a background of a row is added or taken
                // out in `toggle_row_background`, the others are not.
                return Err(Unsupported(
                    "the background of a table part appeared or went",
                ));
            }
            let decorated = |style: &ComputedStyle| !style.text_decoration_line.is_empty();
            let in_svg = |node| doc.element(node).is_some_and(|e| e.name.ns == ns!(svg));
            if decorated(&pair.old) != decorated(&pair.new) && in_svg(pair.node) {
                // The text in it holds the styles of the elements that decorate it.
                return Err(Unsupported(
                    "the lines of the text of an SVG element changed",
                ));
            }
            let index = u32::try_from(i).map_err(|_| Unsupported("too many styles"))?;
            owners.push((pair.node, index));
            table_colors |= pair.delta.colors && is_table_internal(pair.new.display);
        }
        owners.sort_by_key(|&(node, _)| node);
        Ok(Refresh {
            doc,
            pairs,
            owners,
            special: [doc.document_element(), doc.body()],
            table_colors,
            old_styles: OnceCell::new(),
        })
    }

    /// The pairs of the element `node` and its pseudo-elements.
    fn pairs_of(&self, node: NodeId) -> impl Iterator<Item = &'a StylePair> + '_ {
        let start = self.owners.partition_point(|&(n, _)| n < node);
        self.owners
            .iter()
            .skip(start)
            .take_while(move |&&(n, _)| n == node)
            .filter_map(|&(_, i)| self.pairs.get(i as usize))
    }

    /// The pair of a box fragment of `node` and `pseudo` that holds
    /// `style`: the pair whose old style is the object, or for the root and
    /// body elements, the pair of the element (the fragment can hold a
    /// modified copy).
    fn pair_of_box(
        &self,
        node: Option<NodeId>,
        pseudo: Option<PseudoKind>,
        style: &Arc<ComputedStyle>,
    ) -> Option<&'a StylePair> {
        let node = node?;
        let special = pseudo.is_none() && self.special.contains(&Some(node));
        self.pairs_of(node)
            .find(|pair| pair.pseudo == pseudo && (special || Arc::ptr_eq(&pair.old, style)))
    }

    /// True if `node` is an image element whose own style changed.
    fn is_restyled_image(&self, node: Option<NodeId>) -> bool {
        node.is_some_and(|node| {
            self.pairs_of(node).any(|pair| pair.pseudo.is_none())
                && (self.doc.element(node)).is_some_and(crate::missing::is_image)
        })
    }

    /// The pair of an element (`node` is one) or pseudo-element of the
    /// owner of a text fragment (or of a shape of inline SVG) that holds
    /// `style`. The owner of a text node is its flat parent element.
    fn pair_of_text(&self, node: NodeId, style: &Arc<ComputedStyle>) -> Option<&'a StylePair> {
        let owner = if self.doc.node(node).is_element() {
            node
        } else {
            self.doc.flat_parent_element(node)?
        };
        self.pairs_of(owner)
            .find(|pair| Arc::ptr_eq(&pair.old, style))
    }

    /// Visits a box and its subtree. The kept fragments of the layout (ADR
    /// 0190) share their children with the tree, so the walk copies what
    /// changes and nothing else.
    fn visit_box(
        &self,
        b: &BoxFragment,
        parent: Option<&Parent>,
    ) -> Result<Visited<BoxFragment>, Unsupported> {
        let old = &b.style;
        let mut own_geometry = false;
        let mut inherited = false;
        // Whether a row got or lost a background: the cells hold them.
        let mut row_background = None;
        let pair = self.pair_of_box(b.node, b.pseudo, old);
        if pair.is_none() && b.pseudo.is_none() && self.is_restyled_image(b.node) {
            // The boxes of a missing image have modified copies of its style.
            return Err(Unsupported("the style of a missing image changed"));
        }
        let new = match pair {
            Some(pair) => {
                own_geometry = pair.delta.geometry;
                inherited = pair.delta.inherited;
                if pair.pseudo.is_none()
                    && pair.new.display == Display::TableRow
                    && has_background(&pair.old) != has_background(&pair.new)
                {
                    row_background = Some(has_background(&pair.new));
                }
                Some(if Arc::ptr_eq(old, &pair.old) {
                    Arc::clone(&pair.new)
                } else {
                    let mut copy = (**old).clone();
                    copy_paint_properties(&pair.new, &mut copy);
                    Arc::new(copy)
                })
            }
            None => match parent {
                Some(p) if b.node.is_none() && p.inherited => {
                    if old.display == Display::InlineTable {
                        // Its style derives from an inline box that is not
                        // its parent in the fragment tree.
                        return Err(Unsupported("an anonymous inline table inherits"));
                    }
                    inherited = true;
                    Some(derived(old, &p.new))
                }
                _ => None,
            },
        };
        if let BoxContent::Table(table) = &b.content
            && table.collapsed.is_some()
            && self.table_colors
        {
            return Err(Unsupported("a color of a collapsed table changed"));
        }
        let mut changed = None;
        let child_parent = new.map(|new| {
            let copy: &mut BoxFragment = changed.get_or_insert_with(|| b.clone());
            copy.style = Arc::clone(&new);
            if let BoxContent::Control(control) = &mut copy.content {
                control.native = crate::control::has_native_look(control.kind, &new);
            }
            // The box around the text of a long value or label.
            let clips_text = matches!(
                &b.content,
                BoxContent::Control(c)
                    if matches!(c.kind, ControlKind::TextField { .. } | ControlKind::Select)
            );
            let in_field = b.node.is_none() && parent.is_some_and(|p| p.clips_text);
            Parent {
                old: Arc::clone(old),
                new,
                inherited,
                control: in_field || matches!(b.content, BoxContent::Control(_)),
                clips_text,
                own_style: b.node.is_none() || b.pseudo.is_some(),
            }
        });
        if let (Some(on), Some(row)) = (row_background, &mut changed) {
            toggle_row_background(row, on)?;
        }
        if let Some(content) = self.refreshed_content(b)? {
            changed.get_or_insert_with(|| b.clone()).content = content;
        }
        let shown = &changed.as_ref().unwrap_or(b).children;
        let children = self.visit_children(shown, child_parent.as_ref())?;
        let mut below = children.moved;
        if let Some(children) = children.changed {
            changed.get_or_insert_with(|| b.clone()).children = children;
        }
        if let Some(hidden) = &b.hidden {
            let hidden = self.visit_children(hidden, child_parent.as_ref())?;
            below |= hidden.moved;
            if hidden.changed.is_some() {
                changed.get_or_insert_with(|| b.clone()).hidden = hidden.changed;
            }
        }
        if below && b.scrollable_overflow.is_some() {
            scroll::refresh_scrollable_overflow(changed.get_or_insert_with(|| b.clone()));
        }
        Ok(Visited {
            changed,
            moved: own_geometry || below,
        })
    }

    fn visit_children(
        &self,
        children: &Arc<Vec<Fragment>>,
        parent: Option<&Parent>,
    ) -> Result<Visited<Arc<Vec<Fragment>>>, Unsupported> {
        let mut changed: Option<Vec<Fragment>> = None;
        let mut moved = false;
        for (i, child) in children.iter().enumerate() {
            let child = match child {
                Fragment::Box(b) => {
                    let visited = self.visit_box(b, parent)?;
                    moved |= visited.moved;
                    visited.changed.map(Fragment::Box)
                }
                Fragment::Text(t) => self
                    .new_text_style(t, parent)
                    .map(|style| Fragment::Text(TextFragment { style, ..t.clone() })),
            };
            if let Some(child) = child
                && let Some(place) = changed
                    .get_or_insert_with(|| Vec::clone(children))
                    .get_mut(i)
            {
                *place = child;
            }
        }
        Ok(Visited {
            changed: changed.map(Arc::new),
            moved,
        })
    }

    /// The new style of a text fragment: by its owner, or as the anonymous
    /// or generated box around it, or derived for a control.
    fn new_text_style(
        &self,
        t: &TextFragment,
        parent: Option<&Parent>,
    ) -> Option<Arc<ComputedStyle>> {
        if let Some(pair) = self.pair_of_text(t.node, &t.style) {
            return Some(Arc::clone(&pair.new));
        }
        let p = parent?;
        if p.own_style && Arc::ptr_eq(&t.style, &p.old) {
            Some(Arc::clone(&p.new))
        } else if p.control && p.inherited {
            Some(derived(&t.style, &p.new))
        } else {
            None
        }
    }

    /// True if a changed element had `style`.
    fn is_old(&self, style: &Arc<ComputedStyle>) -> bool {
        let old = self.old_styles.get_or_init(|| {
            let old = self.pairs.iter().map(|pair| Arc::as_ptr(&pair.old));
            old.collect()
        });
        old.contains(&Arc::as_ptr(style))
    }

    /// The content of a box with the replaced styles that it holds; `None`
    /// if it holds none.
    fn refreshed_content(&self, b: &BoxFragment) -> Result<Option<BoxContent>, Unsupported> {
        let pair_of =
            |node: Option<NodeId>, style: &Arc<ComputedStyle>| self.pair_of_text(node?, style);
        if let BoxContent::Svg(svg) = &b.content
            && svg.any_definition_style(|style| self.is_old(style))
        {
            return Err(Unsupported(
                "a clip path, a mask or a paint server of inline SVG changed",
            ));
        }
        match &b.content {
            BoxContent::TableCell(cell) => {
                if !cell
                    .backgrounds
                    .iter()
                    .any(|part| pair_of(part.node, &part.style).is_some())
                {
                    return Ok(None);
                }
                let mut cell = Arc::clone(cell);
                for part in &mut Arc::make_mut(&mut cell).backgrounds {
                    if let Some(pair) = pair_of(part.node, &part.style) {
                        part.style = Arc::clone(&pair.new);
                    }
                }
                Ok(Some(BoxContent::TableCell(cell)))
            }
            BoxContent::Svg(svg) if svg.any_style(|node, style| pair_of(node, style).is_some()) => {
                let mut svg = Arc::clone(svg);
                Arc::make_mut(&mut svg)
                    .replace_styles(&mut |node, style| {
                        pair_of(node, style).map(|pair| Arc::clone(&pair.new))
                    })
                    .map_err(Unsupported)?;
                Ok(Some(BoxContent::Svg(svg)))
            }
            _ => Ok(None),
        }
    }
}

/// Adds the background of row `b` (its new style is in `b.style`) to the
/// cells of the row, or takes it out (`on` false): the cells hold the
/// backgrounds of their row, row group and columns, with the rectangle of the
/// part relative to the cell (`table/fragments.rs`: the row is the last
/// part, painted over the whole cell).
fn toggle_row_background(b: &mut BoxFragment, on: bool) -> Result<(), Unsupported> {
    if b.slice().is_some() {
        return Err(Unsupported("a row is in several columns"));
    }
    let (style, node) = (Arc::clone(&b.style), b.node);
    let (width, height) = (b.border_rect.width, b.border_rect.height);
    for child in Arc::make_mut(&mut b.children).iter_mut() {
        let Fragment::Box(cell) = child else {
            return Err(Unsupported("a row has a child that is not a cell"));
        };
        if on {
            let part = PartBackground {
                node,
                style: Arc::clone(&style),
                area: Rect::new(-cell.border_rect.x, 0.0, width, height),
                clip: Rect::new(0.0, 0.0, cell.border_rect.width, cell.border_rect.height),
            };
            match &mut cell.content {
                BoxContent::TableCell(paint) => Arc::make_mut(paint).backgrounds.push(part),
                BoxContent::None => {
                    cell.content = BoxContent::TableCell(Arc::new(CellPaint {
                        backgrounds: vec![part],
                        hidden: false,
                        collapsed_borders: false,
                    }));
                }
                _ => return Err(Unsupported("a table cell has other content")),
            }
        } else if let BoxContent::TableCell(paint) = &mut cell.content {
            let paint = Arc::make_mut(paint);
            paint.backgrounds.retain(|part| part.node != node);
            if paint.backgrounds.is_empty() && !paint.hidden && !paint.collapsed_borders {
                cell.content = BoxContent::None;
            }
        }
    }
    Ok(())
}

/// `style` with the inherited paint properties of `parent`: what
/// `ComputedStyle::anonymous_from(parent)` made again for a changed
/// parent.
fn derived(style: &Arc<ComputedStyle>, parent: &ComputedStyle) -> Arc<ComputedStyle> {
    let mut copy = (**style).clone();
    copy_inherited_paint_properties(parent, &mut copy);
    if copy == **style {
        Arc::clone(style)
    } else {
        Arc::new(copy)
    }
}

/// True for the boxes that paint their background inside the cells of a
/// table (`table/fragments.rs`).
fn is_table_part(display: Display) -> bool {
    matches!(
        display,
        Display::TableRowGroup
            | Display::TableHeaderGroup
            | Display::TableFooterGroup
            | Display::TableRow
            | Display::TableColumnGroup
            | Display::TableColumn
    )
}

/// True for a table and the boxes that take part in its borders.
fn is_table_internal(display: Display) -> bool {
    is_table_part(display)
        || matches!(
            display,
            Display::Table | Display::InlineTable | Display::TableCell
        )
}

impl FragmentTree {
    /// Replaces the styles of the fragments after a restyle that changed
    /// paint properties only (`changes`, ADR 0044 section 9), and computes
    /// the scrollable overflow again where a transform changed. `doc` and
    /// `styles` are those of the new styles. Returns true if a transform
    /// changed (the geometry that scripts read, hit testing and the scroll
    /// size can differ). On [`Unsupported`] the tree is in an unspecified
    /// state: lay out again.
    pub fn apply_paint_changes(
        &mut self,
        changes: &PaintChanges,
        doc: &Document,
        styles: &StyleMap,
    ) -> Result<bool, Unsupported> {
        let refresh = Refresh::new(changes, doc)?;
        let mut new_boxes = changes.styles.iter().filter(|p| {
            // Inline SVG has its own references (`SvgContent::replace_styles`).
            p.pseudo.is_some() || !crate::svg::is_inside_svg(doc, p.node)
        });
        if new_boxes.any(|p| !self.svg_effects.cover(&p.new)) {
            return Err(Unsupported("a new reference to a clip path or a mask"));
        }
        if self.svg_effects.any_style(|style| refresh.is_old(style)) {
            return Err(Unsupported("a clip path or a mask of a box changed"));
        }
        let mut moved = false;
        for b in self.root.iter_mut().chain(&mut self.top_layer) {
            let visited = refresh.visit_box(b, None)?;
            moved |= visited.moved;
            if let Some(changed) = visited.changed {
                *b = changed;
            }
        }
        self.canvas_background = canvas_background(doc, styles);
        if moved {
            self.scroll_size = scroll::viewport_scroll_size(self.roots(), self.viewport);
        }
        Ok(changes.styles.iter().any(|pair| pair.delta.geometry))
    }
}
