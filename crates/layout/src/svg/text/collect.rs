//! The characters of a `<text>` element (SVG 2 §11.7.2,
//! <https://svgwg.org/svg2-draft/text.html#WhiteSpace>) and what the attributes say
//! about them: the lists `x`, `y`, `dx`, `dy` and `rotate`, `textLength` and
//! `<textPath>`.
//!
//! Measured in Chrome 159: each character of a list is a code point after white
//! space is collapsed; `rotate` repeats its last value, and the list of an element
//! wins for its characters while that of its parent counts on; a `<textPath>` acts
//! only as a child of the `<text>` or of an `<a>` in it, and only with a `<path>`;
//! its attribute `path` wins over `href` if it is valid.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::ops::{Bound, Range};
use std::sync::Arc;

use swb_dom::{ElementData, NodeId, ns};
use swb_style::{ComputedStyle, LengthPercentage, SpaceCollapse};

use super::line::TextLine;
use super::{MAX_TEXT_CHARS, Move, Span, TextBlock, TextPath};
use crate::box_tree::transform_text;
use crate::geom::{Matrix, Rect};
use crate::svg::draw::{OwnBoxes, own_transform};
use crate::svg::path::SvgPath;
use crate::svg::{Builder, Geometry, animated_attr, conditions, parse_length};

/// The most entries of one list (`x`, `y`, `dx`, `dy`, `rotate`).
const MAX_LIST: usize = 10_000;

/// The bytes of list attributes that count as one character of [`MAX_TEXT_READ`].
const LIST_BYTES: usize = 4;

/// The deepest nesting of `<tspan>` elements.
const MAX_TSPAN_DEPTH: usize = 32;

/// What the collection of the characters of one `<text>` element needs.
#[derive(Default)]
struct Collector {
    text: String,
    spans: Vec<Span>,
    runs: Vec<(usize, u32)>,
    /// The lists of the elements that have some, in tree order.
    lists: Vec<Lists>,
    /// True if a space at this place is dropped: at the start and after a space.
    after_space: bool,
    /// True if the last character is a collapsed space, which the end of the
    /// text removes.
    trailing_space: bool,
    /// How many more characters the document allows, and how many it may still read: those that
    /// collapse, and the entries of lists.
    left: usize,
    unread: usize,
    /// True if the limit cut the text.
    cut: bool,
}

/// The lists of one element; they count from its first character.
struct Lists {
    span: u32,
    /// `x`, `y`, `dx` and `dy`.
    lengths: [Vec<LengthPercentage>; 4],
    rotate: Vec<f32>,
}

/// An element that [`Builder::collect`] reads.
struct Source<'a> {
    node: NodeId,
    e: &'a ElementData,
    style: Arc<ComputedStyle>,
    parent: Option<u32>,
    on_path: Option<Arc<TextPath>>,
    /// True for the `<text>` and for an `<a>` directly in it.
    takes_paths: bool,
    depth: usize,
}

/// The first `most` entries of a list attribute (`x="10 20, 30"`), which adds the bytes that
/// it looks at to `read` and stops at `most_bytes`.
fn entries<'v>(
    value: &'v str,
    most: usize,
    (read, most_bytes): (&Cell<usize>, usize),
) -> impl Iterator<Item = &'v str> {
    value
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .take_while(move |s| {
            read.set(read.get() + s.len() + 1);
            read.get() <= most_bytes
        })
        .filter(|s| !s.is_empty())
        .take(most)
}

impl Collector {
    /// Takes `count` from what may still be read; false, and the text is cut, if it is too much.
    fn read(&mut self, count: usize) -> bool {
        let rest = self.unread.checked_sub(count);
        self.unread = rest.unwrap_or(0);
        self.cut |= rest.is_none();
        rest.is_some()
    }

    /// Adds the characters of a text node in the element `span`.
    fn text_node(&mut self, data: &str, span: u32, style: &ComputedStyle) {
        let preserve = matches!(
            style.white_space.collapse(),
            SpaceCollapse::Preserve | SpaceCollapse::BreakSpaces
        );
        let mut out = String::new();
        let mut kept = 0;
        for c in data.chars() {
            // One more than fits shows that the text is cut.
            if kept > self.left || !self.read(1) {
                break;
            }
            let space = matches!(c, ' ' | '\t' | '\n' | '\r');
            if space && !preserve {
                if !self.after_space {
                    out.push(' ');
                    kept += 1;
                    self.trailing_space = true;
                }
                self.after_space = true;
            } else {
                out.push(if space { ' ' } else { c });
                kept += 1;
                self.after_space = false;
                self.trailing_space = false;
            }
        }
        let out = transform_text(&out, style.text_transform, self.text.chars().next_back());
        let room = out.char_indices().nth(self.left).map(|(at, _)| at);
        let out = out.get(..room.unwrap_or(out.len())).unwrap_or("");
        if room.is_some() {
            self.cut = true;
            self.trailing_space = false;
        }
        if out.is_empty() {
            return;
        }
        self.left -= out.chars().count();
        if self.runs.last().is_none_or(|&(_, last)| last != span) {
            self.runs.push((self.text.len(), span));
        }
        self.text.push_str(out);
    }

    /// The collected text, without the space that the end removes.
    fn finish(mut self, element: NodeId, root: u32) -> TextBlock {
        if self.trailing_space {
            self.text.pop();
        }
        let end = self.text.len();
        self.runs.retain(|&(start, _)| start < end);
        for span in &mut self.spans {
            span.range = span.range.start.min(end)..span.range.end.min(end);
        }
        // The list of an element replaces the values of those around it.
        let mut moves = BTreeMap::new();
        let mut rotations = BTreeMap::new();
        for lists in &self.lists {
            let Some(range) = self.spans.get(lists.span as usize).map(|s| s.range.clone()) else {
                continue;
            };
            let text = self.text.get(range.clone()).unwrap_or("");
            add_moves(&mut moves, &lists.lengths, (text, range.start));
            let chars = text.char_indices().map(|(at, _)| range.start + at);
            for (at, angle) in chars.zip(&lists.rotate) {
                // Up to the end: the next entry replaces the rest.
                rotate(&mut rotations, at..range.end, *angle);
            }
        }
        TextBlock {
            element,
            spans: self.spans,
            root,
            runs: self.runs,
            moves: moves.into_values().collect(),
            rotations: rotations.into_iter().collect(),
            text: self.text,
            shaped: None,
        }
    }
}

/// Sets the moves that the lists of an element with the characters `text` from
/// `start` give.
fn add_moves(
    moves: &mut BTreeMap<usize, Move>,
    lengths: &[Vec<LengthPercentage>; 4],
    (text, start): (&str, usize),
) {
    for (i, list) in lengths.iter().enumerate() {
        for ((at, _), value) in text.char_indices().zip(list) {
            let at = start + at;
            let entry = moves.entry(at).or_insert_with(|| Move {
                at,
                ..Move::default()
            });
            let field = match i {
                0 => &mut entry.x,
                1 => &mut entry.y,
                2 => &mut entry.dx,
                _ => &mut entry.dy,
            };
            *field = Some(value.clone());
        }
    }
}

/// Sets the angle of the characters in `range`; `rotations` has the places where
/// the angle changes.
fn rotate(rotations: &mut BTreeMap<usize, Option<f32>>, range: Range<usize>, angle: f32) {
    let until = (Bound::Unbounded, Bound::Included(range.end));
    let after = rotations.range(until).next_back().and_then(|(_, a)| *a);
    let inside: Vec<usize> = rotations.range(range.clone()).map(|(&at, _)| at).collect();
    for at in inside {
        rotations.remove(&at);
    }
    rotations.insert(range.start, Some(angle));
    rotations.entry(range.end).or_insert(after);
}

impl<'a> Builder<'a> {
    /// The text of the `<text>` element `node`. Nothing, or a part of it, if the
    /// limits of the document leave no room.
    pub(in crate::svg) fn text_geometry(
        &mut self,
        node: NodeId,
        e: &ElementData,
        style: &Arc<ComputedStyle>,
    ) -> TextBlock {
        let mut collector = Collector {
            after_space: true,
            left: self.budget.text_chars.left,
            unread: self.budget.text_read,
            ..Collector::default()
        };
        self.decorating_spans(node, &mut collector);
        let root = u32::try_from(collector.spans.len()).unwrap_or(0);
        let source = Source {
            node,
            e,
            style: Arc::clone(style),
            parent: root.checked_sub(1),
            on_path: None,
            takes_paths: true,
            depth: 0,
        };
        self.collect(&source, &mut collector);
        if collector.cut {
            self.budget.text_chars.warn(format_args!(
                "inline SVG: more than {MAX_TEXT_CHARS} characters of text in the document; \
                 the rest is not drawn"
            ));
        }
        self.budget.text_chars.left = collector.left;
        self.budget.text_read = collector.unread;
        collector.finish(node, root)
    }

    /// Adds the SVG elements around `node` whose `text-decoration` its text gets,
    /// the outermost first.
    fn decorating_spans(&self, node: NodeId, out: &mut Collector) {
        let doc = self.doc;
        let in_svg = |n: &NodeId| doc.element(*n).is_some_and(|e| e.name.ns == ns!(svg));
        let mut around: Vec<(NodeId, &Arc<ComputedStyle>)> = doc
            .ancestors(node)
            .take_while(in_svg)
            .filter_map(|n| Some((n, self.styles.style_in(self.scope, n)?)))
            .filter(|(_, style)| !style.text_decoration_line.is_empty())
            .collect();
        // Each counts as a character: a text can have as many as the depth of its element.
        let Some(left) = out.left.checked_sub(around.len()) else {
            out.cut = true;
            return;
        };
        out.left = left;
        around.reverse();
        for (i, (node, style)) in around.into_iter().enumerate() {
            out.spans.push(Span {
                style: Arc::clone(style),
                node: self.dom_node(node),
                parent: i.checked_sub(1).and_then(|p| u32::try_from(p).ok()),
                range: 0..0,
                length: None,
                on_path: None,
            });
        }
    }

    /// Adds the characters of an element and its descendants.
    fn collect(&mut self, source: &Source<'_>, out: &mut Collector) {
        let (node, e, style) = (source.node, source.e, &source.style);
        let Ok(span) = u32::try_from(out.spans.len()) else {
            return;
        };
        let start = out.text.len();
        // An `<a>` has no such attribute.
        let length = animated_attr(self.smil, node, e, "textLength")
            .filter(|_| &**e.local_name() != "a")
            .and_then(|length| parse_length(length, style.font_size));
        let stretches = e.attr("lengthAdjust") == Some("spacingAndGlyphs");
        out.spans.push(Span {
            style: Arc::clone(style),
            node: self.dom_node(node),
            parent: source.parent,
            range: start..start,
            length: length.map(|length| (length, stretches)),
            on_path: source.on_path.clone(),
        });
        let bytes = Cell::new(0);
        let lists = self.lists(source, span, (&bytes, LIST_BYTES * out.unread));
        if out.read(bytes.get().div_ceil(LIST_BYTES))
            && let Some(lists) = lists
        {
            out.lists.push(lists);
        }
        let doc = self.doc;
        for child in doc.children(node) {
            if out.cut {
                break;
            }
            if let Some(data) = doc.node(child).as_text() {
                out.text_node(data, span, style);
            } else if let Some(child) = self.child(source, span, child) {
                self.collect(&child, out);
                // Text after the child belongs to this element again.
            }
        }
        let end = out.text.len();
        if let Some(span) = out.spans.get_mut(span as usize) {
            span.range.end = end;
        }
    }

    /// The child `node` of `parent` if it holds characters of the text.
    fn child(&mut self, parent: &Source<'_>, span: u32, node: NodeId) -> Option<Source<'a>> {
        let doc = self.doc;
        let e = doc.element(node).filter(|c| c.name.ns == ns!(svg))?;
        let name = &**e.local_name();
        let known = matches!(name, "tspan" | "a") || (name == "textPath" && parent.takes_paths);
        if !known || parent.depth >= MAX_TSPAN_DEPTH || !conditions::pass(e) {
            return None;
        }
        let style = Arc::clone(self.styles.style_in(self.scope, node)?);
        if style.display == swb_style::Display::None {
            return None;
        }
        let on_path = if name == "textPath" {
            Some(Arc::new(self.text_path(node, e, &style)))
        } else {
            parent.on_path.clone()
        };
        Some(Source {
            node,
            e,
            style,
            parent: Some(span),
            on_path,
            takes_paths: name == "a" && parent.takes_paths,
            depth: parent.depth + 1,
        })
    }

    /// The list attributes of `source`, if it has any, with at most [`MAX_LIST`] entries
    /// each; `read` counts their bytes ([`entries`]).
    fn lists(&self, source: &Source<'_>, span: u32, read: (&Cell<usize>, usize)) -> Option<Lists> {
        let value = |name| animated_attr(self.smil, source.node, source.e, name).unwrap_or("");
        // SVG 2 §11.5.2: an entry that is no length counts as 0.
        let lengths = ["x", "y", "dx", "dy"].map(|name| {
            let lengths = entries(value(name), MAX_LIST, read)
                .map(|s| parse_length(s, source.style.font_size));
            lengths
                .map(|l| l.unwrap_or(LengthPercentage::ZERO))
                .collect()
        });
        let angles = entries(value("rotate"), MAX_LIST, read).map_while(|s| s.parse::<f32>().ok());
        let rotate: Vec<f32> = angles.take_while(|angle| angle.is_finite()).collect();
        let empty = rotate.is_empty() && lengths.iter().all(Vec::is_empty);
        (!empty).then_some(Lists {
            span,
            lengths,
            rotate,
        })
    }

    /// What the `<textPath>` element `node` puts its text on.
    fn text_path(&mut self, node: NodeId, e: &ElementData, style: &ComputedStyle) -> TextPath {
        let smil = self.smil;
        let attribute = |name| animated_attr(smil, node, e, name);
        let offset = attribute("startOffset").and_then(|v| parse_length(v, style.font_size));
        let reversed = e.attr("side") == Some("right");
        let mut found = TextPath {
            line: None,
            offset: offset.unwrap_or(LengthPercentage::ZERO),
            author_length: None,
            style: None,
        };
        if let Some(Geometry::Path(path)) = attribute("path").map(|data| self.budget.path(data)) {
            found.line = TextLine::new(path, &Matrix::IDENTITY, reversed);
        }
        if found.line.is_none()
            && let Some((path, style, author_length)) = self.referenced_path(node, e)
        {
            let boxes = OwnBoxes {
                fill: Rect::default(),
                stroke: Rect::default(),
            };
            let matrix = own_transform(&style, Rect::default(), &boxes);
            found.line = TextLine::new(path, &matrix, reversed);
            found.author_length = author_length;
            found.style = Some(style);
        }
        found
    }

    /// The path of the `<path>` that the `<textPath>` `node` refers to, its style and its
    /// `pathLength`.
    fn referenced_path(
        &mut self,
        node: NodeId,
        e: &ElementData,
    ) -> Option<(Arc<SvgPath>, Arc<ComputedStyle>, Option<f32>)> {
        let doc = self.doc;
        let id = e.svg_href()?.trim().strip_prefix('#')?;
        let target = self.budget.element_by_id(doc, doc.root(node), id)?;
        let path = doc.element(target)?;
        if path.name.ns != ns!(svg) || &**path.local_name() != "path" {
            return None;
        }
        let style = self.styles.get(target).map(Arc::clone);
        let style = style.unwrap_or_else(ComputedStyle::initial);
        let Some(Geometry::Path(data)) = self.geometry(target, path, &style) else {
            return None;
        };
        let author_length = path
            .attr("pathLength")
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0);
        Some((data, style, author_length))
    }
}
