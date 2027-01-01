//! Editable content as the user sees it: a sequence of paragraphs.
//!
//! A paragraph is the text between two breaks (the edge of a block, a
//! `<br>`, a preserved line break), over the inline elements in it. The
//! caret moves over its visible text: collapsed white space is not in it,
//! and an image, a control or an element with `contenteditable="false"` is
//! one character ([`OBJECT`]). [`View::paragraph_at`] finds the paragraph
//! of a boundary point by a walk to its ends, so its cost is that of the
//! paragraph and not of the document.
//!
//! The model comes from the DOM and the computed styles, not from the
//! layout: an edit reads it between its changes. An element without a
//! computed style (made by the edit) is a block or not by its type.
//!
//! The positions are Chromium's (measured): between two text nodes the caret
//! is at the end of the first ([`Paragraph::boundary`]).

use std::cmp::Ordering;
use std::collections::HashMap;
use std::ops::Range;

use swb_dom::{Boundary, Document, ElementData, NodeData, NodeId};
use swb_style::{ComputedStyle, Display, StyleMap};
use unicode_segmentation::UnicodeSegmentation;

/// The character of an inline object in the text of a paragraph.
pub(crate) const OBJECT: char = '\u{fffc}';

/// The no-break space.
pub(crate) const NBSP: char = '\u{a0}';

/// How a node takes part in the paragraphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Not rendered: comments, `display: none`.
    Skip,
    /// A text node.
    Text,
    /// An inline element; its content belongs to the paragraph around it.
    Inline,
    /// A block: its edges end paragraphs.
    Block,
    /// `<br>`: ends its paragraph.
    Br,
    /// One character: an image, a control, an inline element that is not
    /// editable.
    Atom,
    /// A paragraph of one character: `<hr>`.
    Rule,
    /// A block that is not editable: the caret steps over it.
    Island,
}

/// Elements that are blocks without a style of the page.
pub(crate) fn is_block_name(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "body"
            | "center"
            | "caption"
            | "dd"
            | "details"
            | "dialog"
            | "dir"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hgroup"
            | "html"
            | "legend"
            | "li"
            | "listing"
            | "main"
            | "menu"
            | "nav"
            | "ol"
            | "optgroup"
            | "p"
            | "plaintext"
            | "pre"
            | "search"
            | "section"
            | "summary"
            | "table"
            | "tbody"
            | "td"
            | "tfoot"
            | "th"
            | "thead"
            | "tr"
            | "ul"
            | "xmp"
    )
}

fn is_hidden_name(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "datalist"
            | "head"
            | "link"
            | "meta"
            | "noembed"
            | "noframes"
            | "param"
            | "rp"
            | "script"
            | "style"
            | "template"
            | "title"
    )
}

fn is_atom_name(name: &str) -> bool {
    matches!(
        name,
        "audio"
            | "button"
            | "canvas"
            | "embed"
            | "iframe"
            | "img"
            | "input"
            | "meter"
            | "object"
            | "progress"
            | "select"
            | "textarea"
            | "video"
    )
}

/// The editable tree that an edit reads.
#[derive(Clone, Copy)]
pub(crate) struct View<'a> {
    pub(crate) dom: &'a Document,
    pub(crate) styles: Option<&'a StyleMap>,
    /// The elements that the edit copied, with their originals
    /// ([`super::edits::Edits::copies`]).
    pub(crate) copies: Option<&'a HashMap<NodeId, NodeId>>,
    /// The editing host; for the caret of a page without one, the body.
    pub(crate) root: NodeId,
    /// True if `root` is editable: an element that is not editable is then
    /// one character.
    pub(crate) editable: bool,
}

/// A place between nodes: in `parent`, before `next` (at its end without). The deletions
/// of `delete.rs` name a place by the node before it (`delete::Point`) because they move
/// nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Gap {
    parent: NodeId,
    next: Option<NodeId>,
}

/// A step of a walk over the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// The start of an inline or a block element.
    Open(NodeId, Kind),
    /// Its end.
    Close(NodeId, Kind),
    /// A text, a `<br>`, an object, a node that is not rendered.
    Leaf(NodeId, Kind),
}

/// What ends a paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Break {
    /// A `<br>` element.
    Br(NodeId),
    /// The preserved line break at an offset of a text node.
    Newline(NodeId, usize),
    /// The edge of a block, a rule, or an object that is a block.
    Edge,
}

/// A run of visible text that is in one node without gaps, or an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    /// The text node, or the object.
    pub(crate) node: NodeId,
    /// The kind of `node`.
    pub(crate) kind: Kind,
    /// The offset of the run in the data of the text node.
    pub(crate) offset: usize,
    /// The offset of the run in [`Paragraph::text`].
    pub(crate) at: usize,
    /// Its length in the text of the paragraph (and in the node).
    pub(crate) len: usize,
    /// True for an object that is not editable content.
    fixed: bool,
}

impl Piece {
    fn end(&self) -> usize {
        self.at + self.len
    }
}

/// A place where a paragraph starts: a gap, or an offset in a text node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Start {
    Gap(Gap),
    Text(NodeId, usize),
}

/// One paragraph.
#[derive(Clone, Debug)]
pub(crate) struct Paragraph {
    /// The visible text.
    pub(crate) text: String,
    /// The nodes of the text, in order.
    pub(crate) pieces: Vec<Piece>,
    /// What ends it.
    pub(crate) end: Break,
    /// The innermost block that contains its start.
    pub(crate) block: NodeId,
    start: Start,
    /// Where the next paragraph starts.
    next: Start,
    /// The step that ended the search for its start was a `<br>` or a line
    /// break (not the edge of a block).
    after_break: bool,
    /// The place inside the innermost element at the start of an empty
    /// paragraph.
    inner: Start,
    /// The whole content of an empty table cell.
    cell: bool,
}

impl Paragraph {
    /// True if the caret can be in the paragraph: it has visible text, or
    /// it is an empty line with a break, or an empty table cell.
    pub(crate) fn exists(&self) -> bool {
        !self.text.is_empty() || self.end != Break::Edge || self.cell
    }

    /// True if the paragraph has no visible text.
    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// True if the paragraph is one `<hr>`.
    pub(crate) fn is_rule(&self) -> bool {
        matches!(self.pieces.as_slice(), [p] if p.kind == Kind::Rule)
    }

    /// The `<br>` that ends the paragraph.
    pub(crate) fn br(&self) -> Option<NodeId> {
        match self.end {
            Break::Br(br) => Some(br),
            _ => None,
        }
    }

    /// The place of the start, before every node of the paragraph.
    pub(crate) fn start_boundary(&self, dom: &Document) -> Boundary {
        self.start.boundary(dom)
    }

    /// The place after the paragraph and the line break that ends it.
    pub(crate) fn end_point(&self, dom: &Document) -> Boundary {
        match self.end {
            Break::Br(br) => around(dom, br, true),
            Break::Newline(node, at) => Boundary::new(node, to_u32(at + 1)),
            Break::Edge => self.boundary(dom, self.text.len()),
        }
    }

    /// The boundary point of the caret at offset `at` of the text: the end
    /// of the text before it, or the start of the text after it (Chromium,
    /// measured). After an element that is not editable, the text after it
    /// comes first.
    pub(crate) fn boundary(&self, dom: &Document, at: usize) -> Boundary {
        let before = self.pieces.iter().rev().find(|p| p.at < at);
        let after = self.pieces.iter().find(|p| p.end() > at);
        match (before, after) {
            (Some(p), Some(next)) if p.kind != Kind::Text && p.fixed && next.kind == Kind::Text => {
                Boundary::new(next.node, to_u32(next.offset + at.saturating_sub(next.at)))
            }
            (Some(p), _) if p.kind == Kind::Text => {
                Boundary::new(p.node, to_u32(p.offset + (at - p.at).min(p.len)))
            }
            (Some(p), _) => around(dom, p.node, true),
            (None, Some(p)) if p.kind == Kind::Text => Boundary::new(p.node, to_u32(p.offset)),
            (None, Some(p)) => around(dom, p.node, false),
            (None, None) => self.inner.boundary(dom),
        }
    }

    /// As [`Paragraph::boundary`], but at the start of the text after `at`,
    /// if there is one: the start of a selection.
    pub(crate) fn boundary_after(&self, dom: &Document, at: usize) -> Boundary {
        match self.pieces.iter().find(|p| p.end() > at && p.at <= at) {
            Some(p) if p.kind == Kind::Text => Boundary::new(p.node, to_u32(p.offset + at - p.at)),
            Some(p) => around(dom, p.node, false),
            None => self.boundary(dom, at),
        }
    }

    /// The offset in the text of boundary point `b`.
    pub(crate) fn offset_of(&self, dom: &Document, b: Boundary) -> usize {
        // The pieces of the node of a text point, then the tree order.
        let mut found = None;
        for p in &self.pieces {
            if p.node == b.node && p.kind == Kind::Text {
                let offset = b.offset as usize;
                if offset <= p.offset + p.len {
                    return p.at + offset.saturating_sub(p.offset);
                }
                found = Some(p.end());
            } else if found.is_some() {
                return found.unwrap_or_default();
            }
        }
        if let Some(end) = found {
            return end;
        }
        let index = self.pieces.partition_point(|p| {
            let place = if p.kind == Kind::Text {
                Boundary::new(p.node, 0)
            } else {
                around(dom, p.node, false)
            };
            dom.compare_boundaries(place, b) == Ordering::Less
        });
        self.pieces.get(index).map_or(self.text.len(), |p| p.at)
    }

    /// The start of the grapheme cluster before `at`.
    pub(crate) fn previous_character(&self, at: usize) -> Option<usize> {
        crate::edit::previous_grapheme(&self.text, at)
    }

    /// The end of the grapheme cluster after `at`.
    pub(crate) fn next_character(&self, at: usize) -> Option<usize> {
        crate::edit::next_grapheme(&self.text, at)
    }

    /// The end of the word after `at` (over the space before it).
    pub(crate) fn next_word(&self, at: usize) -> Option<usize> {
        self.words()
            .find(|w| w.end > at && !is_space(&self.text, w))
            .map(|w| w.end)
    }

    /// The start of the word before `at` (over the space after it).
    pub(crate) fn previous_word(&self, at: usize) -> Option<usize> {
        self.words()
            .take_while(|w| w.start < at)
            .filter(|w| !is_space(&self.text, w))
            .last()
            .map(|w| w.start)
    }

    /// The words, spaces and marks of the text. As UAX #29, but a full stop
    /// or a comma between letters is a boundary (Chromium, measured:
    /// `baz.qux` are three steps).
    fn words(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.text
            .split_word_bound_indices()
            .flat_map(|(start, word)| {
                let split = !word.starts_with(|c: char| c.is_ascii_digit());
                let mut parts = Vec::new();
                let mut from = 0;
                if split {
                    for (i, mark) in word.match_indices(['.', ':']) {
                        if i > from {
                            parts.push(start + from..start + i);
                        }
                        parts.push(start + i..start + i + mark.len());
                        from = i + mark.len();
                    }
                }
                if from < word.len() {
                    parts.push(start + from..start + word.len());
                }
                parts
            })
    }
}

fn is_space(text: &str, range: &Range<usize>) -> bool {
    text.get(range.clone())
        .is_some_and(|w| w.chars().all(char::is_whitespace))
}

pub(crate) fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// The boundary point before or after `node` in its parent.
pub(crate) fn around(dom: &Document, node: NodeId, after: bool) -> Boundary {
    match dom.parent(node) {
        Some(parent) => Boundary::new(
            parent,
            dom.index_in_parent(node).saturating_add(u32::from(after)),
        ),
        None => Boundary::new(node, 0),
    }
}

/// The root of the paragraphs around `from` and `to`, which are in `outer` (an editing
/// host or the body): the HTML of an SVG that both are in, or `outer`. For the text
/// around it, an `<svg>` is one character.
pub(crate) fn root_of(dom: &Document, outer: NodeId, from: NodeId, to: NodeId) -> NodeId {
    let has = |root: NodeId| root == to || dom.ancestors(to).any(|n| n == root);
    std::iter::once(from)
        .chain(dom.ancestors(from))
        .take_while(|&n| n != outer)
        .find(|&n| swb_layout::svg::is_foreign_object(dom, n) && has(n))
        .unwrap_or(outer)
}

/// The child of `b.node` at the offset, for a point that is not in a text.
pub(crate) fn child_at(dom: &Document, b: Boundary) -> Option<NodeId> {
    let count = dom.child_count(b.node);
    let offset = b.offset as usize;
    if offset >= count {
        return None;
    }
    if offset <= count / 2 {
        dom.children(b.node).nth(offset)
    } else {
        std::iter::successors(dom.node(b.node).last_child(), |&c| {
            dom.node(c).prev_sibling()
        })
        .nth(count - 1 - offset)
    }
}

impl Gap {
    fn boundary(self, dom: &Document) -> Boundary {
        match self.next {
            Some(next) => around(dom, next, false),
            None => Boundary::new(self.parent, to_u32(dom.child_count(self.parent))),
        }
    }
}

impl Start {
    fn boundary(self, dom: &Document) -> Boundary {
        match self {
            Start::Gap(gap) => gap.boundary(dom),
            Start::Text(node, offset) => Boundary::new(node, to_u32(offset)),
        }
    }

    /// The node of the boundary point.
    fn node(self) -> NodeId {
        match self {
            Start::Gap(gap) => gap.parent,
            Start::Text(node, _) => node,
        }
    }
}

impl<'a> View<'a> {
    /// The computed style of an element; for a copy that the edit made, that
    /// of its original.
    pub(crate) fn style(&self, node: NodeId) -> Option<&'a ComputedStyle> {
        let styles = self.styles?;
        styles
            .get(node)
            .or_else(|| styles.get(*self.copies?.get(&node)?))
            .map(|s| &**s)
    }

    /// How `node` takes part in the paragraphs.
    pub(crate) fn kind(&self, node: NodeId) -> Kind {
        match &self.dom.node(node).data {
            NodeData::Text(_) => Kind::Text,
            NodeData::Element(e) => self.element_kind(node, e),
            _ => Kind::Skip,
        }
    }

    fn element_kind(&self, node: NodeId, e: &ElementData) -> Kind {
        let name: &str = e.local_name();
        let display = self.style(node).map(|s| s.display);
        if display == Some(Display::None) || (e.is_html() && is_hidden_name(name)) {
            return Kind::Skip;
        }
        let block = match display {
            Some(Display::Contents) => false,
            Some(d) => !d.is_inline_level(),
            None => e.is_html() && is_block_name(name),
        };
        if !e.is_html() {
            return if block { Kind::Island } else { Kind::Atom };
        }
        if self.editable && node != self.root && self.dom.own_content_editable(node) == Some(false)
        {
            return if block { Kind::Island } else { Kind::Atom };
        }
        match name {
            "br" => Kind::Br,
            "hr" => Kind::Rule,
            _ if is_atom_name(name) => {
                if block {
                    Kind::Rule
                } else {
                    Kind::Atom
                }
            }
            _ if block => Kind::Block,
            _ => Kind::Inline,
        }
    }

    /// True if `node` is a block of the editable content.
    pub(crate) fn is_block(&self, node: NodeId) -> bool {
        node == self.root || self.kind(node) == Kind::Block
    }

    /// True if `node` is an inline element that the caret can be in.
    pub(crate) fn is_inline(&self, node: NodeId) -> bool {
        node != self.root && self.dom.element(node).is_some() && self.kind(node) == Kind::Inline
    }

    /// The nearest block from `node` up; the root at the latest.
    pub(crate) fn block_of(&self, node: NodeId) -> NodeId {
        std::iter::once(node)
            .chain(self.dom.ancestors(node))
            .find(|&n| n == self.root || self.is_block(n))
            .unwrap_or(self.root)
    }

    /// Whether spaces collapse, and whether line breaks end a line, in the
    /// text node `node`.
    pub(crate) fn white_space(&self, node: NodeId) -> (bool, bool) {
        let mut element = self.dom.parent_element(node);
        while let Some(e) = element {
            if let Some(style) = self.style(e) {
                let space = style.white_space;
                let collapses = space.collapses_spaces();
                return (collapses, !collapses || space.is_pre_line());
            }
            if self.is_named(e, "pre") {
                return (false, true);
            }
            if e == self.root {
                break;
            }
            element = self.dom.parent_element(e);
        }
        (true, false)
    }

    /// True if `text`, a part of the text node `node`, is only white space
    /// that shows nothing at the edge of a line. A preserved line break is
    /// not (`white-space: pre-line`).
    pub(crate) fn is_blank(&self, node: NodeId, text: &str) -> bool {
        let (collapses, breaks) = self.white_space(node);
        collapses
            && text
                .chars()
                .all(|c| swb_dom::is_html_whitespace(c) && !(breaks && c == '\n'))
    }

    /// True if `node` is an HTML element with the local name `name`.
    pub(crate) fn is_named(&self, node: NodeId, name: &str) -> bool {
        self.dom
            .element(node)
            .is_some_and(|e| e.is_html() && &**e.local_name() == name)
    }

    /// The step after `gap` and the gap after it; `None` at the end of the
    /// root.
    fn forward(&self, gap: Gap) -> Option<(Step, Gap)> {
        let Some(node) = gap.next else {
            if gap.parent == self.root {
                return None;
            }
            let parent = self.dom.parent(gap.parent)?;
            let next = self.dom.node(gap.parent).next_sibling();
            return Some((
                Step::Close(gap.parent, self.kind(gap.parent)),
                Gap { parent, next },
            ));
        };
        let kind = self.kind(node);
        if matches!(kind, Kind::Inline | Kind::Block) {
            let next = self.dom.node(node).first_child();
            return Some((Step::Open(node, kind), Gap { parent: node, next }));
        }
        let next = self.dom.node(node).next_sibling();
        Some((
            Step::Leaf(node, kind),
            Gap {
                parent: gap.parent,
                next,
            },
        ))
    }

    /// The step before `gap` (as it reads forward) and the gap before it;
    /// `None` at the start of the root.
    fn backward(&self, gap: Gap) -> Option<(Step, Gap)> {
        let previous = match gap.next {
            Some(next) => self.dom.node(next).prev_sibling(),
            None => self.dom.node(gap.parent).last_child(),
        };
        let Some(node) = previous else {
            if gap.parent == self.root {
                return None;
            }
            let parent = self.dom.parent(gap.parent)?;
            return Some((
                Step::Open(gap.parent, self.kind(gap.parent)),
                Gap {
                    parent,
                    next: Some(gap.parent),
                },
            ));
        };
        let kind = self.kind(node);
        if matches!(kind, Kind::Inline | Kind::Block) {
            return Some((
                Step::Close(node, kind),
                Gap {
                    parent: node,
                    next: None,
                },
            ));
        }
        Some((
            Step::Leaf(node, kind),
            Gap {
                parent: gap.parent,
                next: Some(node),
            },
        ))
    }

    /// The gap of a boundary point, and the offset if it is in a text. A
    /// point in a node that the caret cannot enter is before the node.
    fn gap_of(&self, b: Boundary) -> Start {
        let mut gap = match &self.dom.node(b.node).data {
            NodeData::Text(_) => {
                return match self.outermost_closed(b.node) {
                    Some(node) => self.gap_before(node),
                    None => Start::Text(b.node, b.offset as usize),
                };
            }
            NodeData::Element(_) | NodeData::Document | NodeData::DocumentFragment => Gap {
                parent: b.node,
                next: child_at(self.dom, b),
            },
            _ => return self.gap_before(b.node),
        };
        if let Some(node) = self.outermost_closed(b.node) {
            return self.gap_before(node);
        }
        if b.node != self.root && !matches!(self.kind(b.node), Kind::Inline | Kind::Block) {
            // Outside the root.
            gap = Gap {
                parent: self.root,
                next: self.dom.node(self.root).first_child(),
            };
        }
        Start::Gap(gap)
    }

    fn gap_before(&self, node: NodeId) -> Start {
        Start::Gap(Gap {
            parent: self.dom.parent(node).unwrap_or(self.root),
            next: Some(node),
        })
    }

    /// The outermost node from `node` up to the root that the caret cannot
    /// enter.
    pub(crate) fn outermost_closed(&self, node: NodeId) -> Option<NodeId> {
        let mut found = None;
        for n in std::iter::once(node).chain(self.dom.ancestors(node)) {
            if n == self.root {
                break;
            }
            if self.dom.element(n).is_some() && !matches!(self.kind(n), Kind::Inline | Kind::Block)
            {
                found = Some(n);
            }
        }
        found
    }

    /// The paragraph that contains boundary point `b` (it may not
    /// [exist](Paragraph::exists), for example between two blocks).
    pub(crate) fn raw_paragraph_at(&self, b: Boundary) -> Paragraph {
        let (start, after_break) = self.paragraph_start(self.gap_of(b));
        self.build(start, after_break)
    }

    /// The start of the paragraph around `from`, and whether a `<br>` or a
    /// line break is before it.
    fn paragraph_start(&self, from: Start) -> (Start, bool) {
        let mut gap = match from {
            Start::Gap(gap) => gap,
            Start::Text(node, offset) => {
                if let Some(start) = self.after_newline(node, offset) {
                    return (Start::Text(node, start), true);
                }
                Gap {
                    parent: self.dom.parent(node).unwrap_or(self.root),
                    next: Some(node),
                }
            }
        };
        loop {
            let Some((step, before)) = self.backward(gap) else {
                return (Start::Gap(gap), false);
            };
            match step {
                Step::Open(_, Kind::Block)
                | Step::Close(_, Kind::Block)
                | Step::Leaf(_, Kind::Rule | Kind::Island) => return (Start::Gap(gap), false),
                Step::Leaf(_, Kind::Br) => return (Start::Gap(gap), true),
                Step::Leaf(node, Kind::Text) => {
                    let len = self.dom.char_data(node).map_or(0, str::len);
                    if let Some(start) = self.after_newline(node, len) {
                        return (Start::Text(node, start), true);
                    }
                }
                _ => {}
            }
            gap = before;
        }
    }

    /// The offset after the last preserved line break before `offset`.
    fn after_newline(&self, node: NodeId, offset: usize) -> Option<usize> {
        let text = self.dom.char_data(node)?;
        let before = text.get(..offset.min(text.len()))?;
        let at = before.rfind('\n')?;
        self.white_space(node).1.then_some(at + 1)
    }

    /// Reads the paragraph that starts at `start`.
    fn build(&self, start: Start, after_break: bool) -> Paragraph {
        let mut text = Text::default();
        // Not a boundary point yet: its index costs a walk over the siblings.
        let mut inner = start;
        let mut inner_open = true;
        let (mut gap, mut offset) = match start {
            Start::Gap(gap) => (gap, 0),
            Start::Text(node, offset) => (
                Gap {
                    parent: self.dom.parent(node).unwrap_or(self.root),
                    next: Some(node),
                },
                offset,
            ),
        };
        let first_parent = gap.parent;
        let mut closed = None;
        let (end, next) = loop {
            let Some((step, after)) = self.forward(gap) else {
                break (Break::Edge, Start::Gap(gap));
            };
            match step {
                Step::Open(_, Kind::Block) | Step::Leaf(_, Kind::Island) => {
                    break (Break::Edge, Start::Gap(after));
                }
                Step::Close(node, Kind::Block) => {
                    closed = Some(node);
                    break (Break::Edge, Start::Gap(after));
                }
                Step::Leaf(node, Kind::Rule) if text.visible.is_empty() && !after_break => {
                    text.object(node, Kind::Rule, false);
                    break (Break::Edge, Start::Gap(after));
                }
                Step::Leaf(_, Kind::Rule) => break (Break::Edge, Start::Gap(gap)),
                Step::Leaf(node, Kind::Br) => {
                    if text.visible.is_empty() {
                        inner = Start::Gap(gap);
                    }
                    break (Break::Br(node), Start::Gap(after));
                }
                Step::Leaf(node, Kind::Atom) => {
                    let fixed = self.dom.own_content_editable(node) == Some(false);
                    text.object(node, Kind::Atom, fixed);
                }
                Step::Leaf(node, Kind::Text) => {
                    let data = self.dom.char_data(node).unwrap_or_default();
                    let (collapses, breaks) = self.white_space(node);
                    let rest = data.get(offset..).unwrap_or_default();
                    let line = breaks.then(|| rest.find('\n')).flatten();
                    let shown = line.map_or(rest, |i| rest.get(..i).unwrap_or(rest));
                    if collapses {
                        text.collapsed(node, offset, shown);
                    } else {
                        text.preserved(node, offset, shown);
                    }
                    if let Some(i) = line {
                        let at = offset + i;
                        if text.visible.is_empty() {
                            inner = Start::Text(node, at);
                        }
                        break (Break::Newline(node, at), Start::Text(node, at + 1));
                    }
                    offset = 0;
                }
                Step::Open(..) if inner_open && text.visible.is_empty() => {
                    inner = Start::Gap(after);
                }
                Step::Close(..) => inner_open = false,
                _ => {}
            }
            gap = after;
        };
        text.finish();
        let cell = closed.is_some_and(|cell| {
            text.visible.is_empty()
                && !after_break
                && (self.is_named(cell, "td") || self.is_named(cell, "th"))
                && matches!(start, Start::Gap(gap)
                    if gap.parent == cell && gap.next == self.dom.node(cell).first_child())
        });
        Paragraph {
            cell,
            text: text.visible,
            pieces: text.pieces,
            end,
            block: self.block_of(first_parent),
            start,
            next,
            after_break,
            inner,
        }
    }
}

/// The visible text of a paragraph while it is read.
#[derive(Default)]
struct Text {
    visible: String,
    pieces: Vec<Piece>,
    /// The last character is a space that collapses: it goes at the end of
    /// the paragraph.
    space: bool,
}

impl Text {
    fn push(&mut self, node: NodeId, offset: usize, text: &str) {
        if text.is_empty() {
            return;
        }
        let at = self.visible.len();
        self.visible.push_str(text);
        if let Some(last) = self.pieces.last_mut()
            && last.node == node
            && last.offset + last.len == offset
        {
            last.len += text.len();
            return;
        }
        self.pieces.push(Piece {
            node,
            kind: Kind::Text,
            offset,
            at,
            len: text.len(),
            fixed: false,
        });
    }

    fn object(&mut self, node: NodeId, kind: Kind, fixed: bool) {
        self.pieces.push(Piece {
            node,
            kind,
            offset: 0,
            at: self.visible.len(),
            len: OBJECT.len_utf8(),
            fixed,
        });
        self.visible.push(OBJECT);
        self.space = false;
    }

    fn preserved(&mut self, node: NodeId, offset: usize, text: &str) {
        self.push(node, offset, text);
        if !text.is_empty() {
            self.space = false;
        }
    }

    /// Adds text whose white space collapses: a run of it is one space, and
    /// none at the start of the paragraph.
    fn collapsed(&mut self, node: NodeId, offset: usize, text: &str) {
        let mut run = 0;
        for (i, c) in text.char_indices() {
            if !swb_dom::is_html_whitespace(c) {
                continue;
            }
            // `run` is where the visible characters before `i` start.
            if i > run {
                self.push(node, offset + run, text.get(run..i).unwrap_or_default());
                self.space = false;
            }
            run = i + 1;
            if !self.space && !self.visible.is_empty() {
                self.push(node, offset + i, " ");
                self.space = true;
            }
        }
        if text.len() > run {
            self.push(node, offset + run, text.get(run..).unwrap_or_default());
            self.space = false;
        }
    }

    /// Drops the space at the end.
    fn finish(&mut self) {
        if !self.space {
            return;
        }
        self.visible.pop();
        if let Some(last) = self.pieces.last_mut() {
            last.len -= 1;
            if last.len == 0 {
                self.pieces.pop();
            }
        }
    }
}

/// A paragraph and an offset in its text: a place of the caret.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    pub(crate) paragraph: Paragraph,
    pub(crate) at: usize,
}

impl Place {
    /// The boundary point of the caret.
    pub(crate) fn boundary(&self, dom: &Document) -> Boundary {
        self.paragraph.boundary(dom, self.at)
    }

    /// True at the start of the paragraph.
    pub(crate) fn at_start(&self) -> bool {
        self.at == 0
    }

    /// True at the end of the paragraph.
    pub(crate) fn at_end(&self) -> bool {
        self.at == self.paragraph.text.len()
    }
}

impl View<'_> {
    /// The place of the caret for boundary point `b`: in its paragraph; for
    /// a point between paragraphs at the start of the next one, or at the
    /// end of the last one (Chromium, measured). `None` if the root has no
    /// paragraph at all.
    pub(crate) fn place(&self, b: Boundary) -> Option<Place> {
        // A point in an object is before it.
        let b = self
            .outermost_closed(b.node)
            .map_or(b, |node| around(self.dom, node, false));
        if let Start::Gap(gap) = self.gap_of(b)
            && gap.next.is_some_and(|n| self.kind(n) == Kind::Rule)
        {
            // Right before a rule: not at the end of the text before it.
            let paragraph = self.build(Start::Gap(gap), false);
            return Some(Place { paragraph, at: 0 });
        }
        let paragraph = self.raw_paragraph_at(b);
        if paragraph.exists() {
            let at = paragraph.offset_of(self.dom, b);
            return Some(Place { paragraph, at });
        }
        if let Some(paragraph) = self.next_paragraph(&paragraph) {
            return Some(Place { paragraph, at: 0 });
        }
        let paragraph = self.previous_paragraph(&paragraph)?;
        let at = paragraph.text.len();
        Some(Place { paragraph, at })
    }

    /// The place of the end of a selection at `b`: a point between
    /// paragraphs is at the end of the previous one.
    pub(crate) fn place_of_end(&self, b: Boundary) -> Option<Place> {
        let paragraph = self.raw_paragraph_at(b);
        if !paragraph.exists()
            && let Some(paragraph) = self.previous_paragraph(&paragraph)
        {
            let at = paragraph.text.len();
            return Some(Place { paragraph, at });
        }
        self.place(b)
    }

    /// The blocks that are not editable between `from` and `to`, up to the
    /// first other thing that shows. `to` is not before `from`.
    pub(crate) fn islands_between(&self, from: Boundary, to: Boundary) -> Vec<NodeId> {
        let stop = match self.gap_of(to) {
            Start::Gap(gap) => gap,
            Start::Text(node, _) => Gap {
                parent: self.dom.parent(node).unwrap_or(self.root),
                next: Some(node),
            },
        };
        let mut gap = match self.gap_of(from) {
            Start::Gap(gap) => gap,
            Start::Text(node, offset) => {
                let rest = self.dom.char_data(node).and_then(|t| t.get(offset..));
                let blank = rest.is_some_and(|rest| rest.is_empty() || self.is_blank(node, rest));
                if !blank || to.node == node {
                    return Vec::new();
                }
                Gap {
                    parent: self.dom.parent(node).unwrap_or(self.root),
                    next: self.dom.node(node).next_sibling(),
                }
            }
        };
        let mut islands = Vec::new();
        while gap != stop
            && let Some((step, next)) = self.forward(gap)
        {
            match step {
                Step::Leaf(node, Kind::Island) => islands.push(node),
                Step::Leaf(node, Kind::Text) => {
                    let text = self.dom.char_data(node).unwrap_or_default();
                    if !text.is_empty() && !self.is_blank(node, text) {
                        break;
                    }
                }
                Step::Leaf(_, Kind::Skip) | Step::Open(..) | Step::Close(..) => {}
                Step::Leaf(..) => break,
            }
            gap = next;
        }
        islands
    }

    /// True if a paragraph that does not exist is the only content of its
    /// block or of the inline element at its start: `<p></p>`,
    /// `<p><b></b></p>`.
    pub(crate) fn is_bare(&self, paragraph: &Paragraph) -> bool {
        let block = paragraph.block;
        let inner = paragraph.inner.node();
        let only_inline = |node: NodeId| {
            self.dom
                .descendants(node)
                .skip(1)
                .all(|n| matches!(self.kind(n), Kind::Skip | Kind::Text | Kind::Inline))
        };
        !paragraph.after_break
            && self.dom.element(inner).is_some()
            && if block == self.root {
                inner != self.root && only_inline(inner)
            } else {
                only_inline(block)
            }
    }

    /// The next paragraph where the caret can be.
    pub(crate) fn next_paragraph(&self, from: &Paragraph) -> Option<Paragraph> {
        let mut next = from.next;
        let mut after_break = from.end != Break::Edge;
        loop {
            if let Start::Gap(gap) = next
                && gap.parent == self.root
                && gap.next.is_none()
            {
                return None;
            }
            let paragraph = self.build(next, after_break);
            if paragraph.exists() {
                return Some(paragraph);
            }
            if paragraph.next == next {
                // A rule after a line break: read it from its own start.
                if !after_break {
                    return None;
                }
                after_break = false;
                continue;
            }
            after_break = paragraph.end != Break::Edge;
            next = paragraph.next;
        }
    }

    /// The previous paragraph where the caret can be.
    pub(crate) fn previous_paragraph(&self, from: &Paragraph) -> Option<Paragraph> {
        let mut start = from.start;
        loop {
            let (found, after_break) = match start {
                Start::Text(node, offset) => {
                    self.paragraph_start(Start::Text(node, offset.saturating_sub(1)))
                }
                Start::Gap(gap) => {
                    let (step, before) = self.backward(gap)?;
                    match step {
                        Step::Leaf(_, Kind::Rule) => (Start::Gap(before), false),
                        _ => self.paragraph_start(Start::Gap(before)),
                    }
                }
            };
            let paragraph = self.build(found, after_break);
            if paragraph.exists() {
                return Some(paragraph);
            }
            start = found;
        }
    }

    /// The first (or the last) paragraph of the root.
    pub(crate) fn edge_paragraph(&self, last: bool) -> Option<Paragraph> {
        let next = if last {
            None
        } else {
            self.dom.node(self.root).first_child()
        };
        let gap = Gap {
            parent: self.root,
            next,
        };
        let (start, after_break) = self.paragraph_start(Start::Gap(gap));
        let paragraph = self.build(start, after_break);
        if paragraph.exists() {
            return Some(paragraph);
        }
        if last {
            self.previous_paragraph(&paragraph)
        } else {
            self.next_paragraph(&paragraph)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(html: &str) -> Vec<String> {
        let dom = swb_dom::parse_html(html);
        let root = dom.body().unwrap();
        let view = View {
            dom: &dom,
            styles: None,
            copies: None,
            root,
            editable: true,
        };
        let mut out = Vec::new();
        let mut next = view.edge_paragraph(false);
        while let Some(p) = next {
            out.push(p.text.clone());
            next = view.next_paragraph(&p);
        }
        let mut back = Vec::new();
        let mut previous = view.edge_paragraph(true);
        while let Some(p) = previous {
            back.push(p.text.clone());
            previous = view.previous_paragraph(&p);
        }
        back.reverse();
        assert_eq!(out, back, "{html}");
        out
    }

    #[test]
    fn paragraphs_of_blocks_and_breaks() {
        assert_eq!(texts("<p>a <b> b</b>  </p> <p></p><p>c"), ["a b", "c"]);
        assert_eq!(texts("a<br>b<br>"), ["a", "b"]);
        assert_eq!(texts("a<br><br>"), ["a", ""]);
        assert_eq!(
            texts("<p>a</p><p><br></p>b<div>c</div>d"),
            ["a", "", "b", "c", "d"]
        );
        assert_eq!(texts("<pre>a\n  b\n\nc\n</pre>"), ["a", "  b", "", "c"]);
        assert_eq!(texts("<ul> <li>a<ul><li>b</ul>c</ul>"), ["a", "b", "c"]);
        assert_eq!(texts(""), Vec::<String>::new());
    }

    #[test]
    fn objects_rules_and_islands() {
        assert_eq!(texts("a<img>b"), ["a\u{fffc}b"]);
        assert_eq!(texts("a<hr><hr>b"), ["a", "\u{fffc}", "\u{fffc}", "b"]);
        assert_eq!(texts("a<br><hr>"), ["a", "\u{fffc}"]);
        assert_eq!(
            texts("<p>a</p><div contenteditable=false>x</div><p>b"),
            ["a", "b"]
        );
        assert_eq!(
            texts("a<b contenteditable=false>x<i>y</i></b>"),
            ["a\u{fffc}"]
        );
        assert_eq!(texts("a<!-- c --><script>x</script>b"), ["ab"]);
    }

    #[test]
    fn a_deep_tree_is_read() {
        let html = "<div>".repeat(500) + "a" + &"</div>".repeat(500) + "b";
        assert_eq!(texts(&html), ["a", "b"]);
    }
}
