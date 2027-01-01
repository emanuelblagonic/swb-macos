//! SVG `<text>` in inline SVG (ADR 0050): text drawn as glyph outlines.
//!
//! A `<text>` element is a shape whose geometry is its text. Building
//! the content ([`Builder::text`]) reads the characters of the element and
//! of its `<tspan>` and `<a>` children (white space handled as in SVG 2
//! §11.7.2, <https://svgwg.org/svg2-draft/text.html#WhiteSpace>) and the
//! lists `x`, `y`, `dx` and `dy` (SVG 2 §11.5.2, "Text layout
//! attributes") into [`TextBlock`] pieces: runs of characters of one
//! element that no list moves. Layout shapes the pieces ([`TextBlock::shape`])
//! with the text stack of HTML text (itemization, fallback, shaping), once
//! for each layout, and keeps each piece as an outline path whose origin is
//! the pen position on the baseline. Percentages and the text chunks depend
//! on the viewport, so the positions come later ([`place`]), when the
//! commands are made: each piece is filled and stroked with its own path and
//! a translation, like any shape.
//!
//! Measured in Chromium 148 (`tools/probes/svg-text.json`):
//!
//! - A text chunk starts at the first character and at each character with
//!   an absolute `x` or `y`. `text-anchor` of its first character moves the
//!   chunk by 0, half or all of its advance width (including `dx`).
//! - `dominant-baseline` moves the baseline of the whole text down by: 0
//!   for `auto`, `alphabetic`, `use-script`, `no-change` and `reset-size`;
//!   half the x-height for `middle`; `(ascent - descent) / 2` for `central`;
//!   0.8 ascent for `hanging`; the ascent for `text-before-edge`; minus the
//!   descent for `text-after-edge` and `ideographic`; half the ascent for
//!   `mathematical`. Ascent and descent are the font's, rounded to whole
//!   pixels as in HTML.
//! - The box of a piece (`getBBox()`, hit testing) is its advance width by
//!   ascent plus descent, above and below the baseline.
//!
//! Departures (backlog): `rotate`, `textLength`, `<textPath>`, text
//! decoration, `paint-order`, `baseline-shift`, `alignment-baseline`, a
//! `direction` other than `ltr`, synthetic bold, per-element `dominant-baseline`
//! (the first piece's font gives the baseline of the whole text), color
//! glyphs, and the text API of `SVGTextContentElement`.

use std::collections::HashMap;
use std::sync::Arc;

use swb_dom::{ElementData, NodeId, ns};
use swb_style::{ComputedStyle, DominantBaseline, LengthPercentage, SpaceCollapse, TextAnchor};
use swb_text::{FontContext, FontId, GlyphId, OutlineSegment, ShapeOptions};

use super::draw::Viewport;
use super::path::{PathSegment, SvgPath};
use super::{Builder, conditions, parse_length};
use crate::fonts;
use crate::geom::{Point, Rect};
use crate::inline::style_features;

/// The most characters of the `<text>` elements of one document.
pub(crate) const MAX_TEXT_CHARS: usize = 50_000;

/// The most path segments of the glyph outlines of one document and one
/// layout (a glyph has 10 to 100).
pub(super) const MAX_OUTLINE_SEGMENTS: usize = 1_000_000;

/// The most entries of one position list (`x`, `y`, `dx`, `dy`).
const MAX_LIST: usize = 10_000;

/// The deepest nesting of `<tspan>` elements.
const MAX_TSPAN_DEPTH: usize = 32;

/// A run of characters of one element that no position list moves.
#[derive(Clone, Debug, PartialEq)]
struct Piece {
    text: String,
    /// The style of the element that holds the characters.
    style: Arc<ComputedStyle>,
    /// That element, for restyling; `None` in the copy of a `use`.
    node: Option<NodeId>,
    /// The absolute position of the first character, if a list gives one.
    x: Option<LengthPercentage>,
    y: Option<LengthPercentage>,
    /// The shift of the first character.
    dx: Option<LengthPercentage>,
    dy: Option<LengthPercentage>,
}

/// A piece after shaping.
#[derive(Clone, Debug, PartialEq)]
struct Shaped {
    /// The advance width of the piece.
    advance: f32,
    /// The glyph outlines with the origin at the pen position of the piece.
    path: Option<Arc<SvgPath>>,
    /// The font's ascent and descent (whole pixels) and x-height.
    ascent: f32,
    descent: f32,
    x_height: f32,
}

/// The text of one `<text>` element.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextBlock {
    pieces: Vec<Piece>,
    /// One entry for each piece after [`TextBlock::shape`]; empty before.
    shaped: Vec<Shaped>,
}

/// A piece with its position, for drawing.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PlacedPiece {
    /// The outline at the origin; `None` for white space.
    pub(super) path: Option<Arc<SvgPath>>,
    /// Where the origin is, in the user space of the text.
    pub(super) offset: Point,
    pub(super) style: Arc<ComputedStyle>,
}

/// The text with its places for one viewport.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PlacedText {
    pub(super) pieces: Vec<PlacedPiece>,
    /// The boxes of the pieces as one path: the area that events find.
    pub(super) hit: Option<Arc<SvgPath>>,
    /// The union of the boxes of the pieces.
    pub(super) bbox: Option<Rect>,
}

/// The outlines of the glyphs shaped so far in one layout, by font, glyph
/// and size.
type OutlineCache = HashMap<(FontId, GlyphId, u32), Option<Arc<[OutlineSegment]>>>;

impl TextBlock {
    /// The element and style of each piece that has an element, for
    /// restyling.
    pub(super) fn styles(&self) -> impl Iterator<Item = (Option<NodeId>, &Arc<ComputedStyle>)> {
        self.pieces.iter().map(|p| (p.node, &p.style))
    }

    /// True if the places of the characters do not depend on the viewport.
    pub(super) fn is_fixed(&self) -> bool {
        let fixed =
            |v: &Option<LengthPercentage>| matches!(v, None | Some(LengthPercentage::Px(_)));
        let mut pieces = self.pieces.iter();
        pieces.all(|p| [&p.x, &p.y, &p.dx, &p.dy].into_iter().all(fixed))
    }

    /// The bytes of the text.
    pub(super) fn len(&self) -> usize {
        self.pieces.iter().map(|p| p.text.len()).sum()
    }

    /// What one more drawing of the text costs, in shapes (`Node::weight`).
    pub(super) fn weight(&self) -> usize {
        let pieces = self.pieces.iter();
        let outlines = pieces.filter(|p| super::keeps_stroke_width(&p.style));
        let copied: usize = outlines.map(|p| p.text.len()).sum();
        self.pieces.len().saturating_add(copied)
    }

    /// Gives the pieces the styles of `new` where it has one, in the order
    /// of [`TextBlock::styles`]. The shaped glyphs stay: the caller changes
    /// only paint properties.
    pub(super) fn set_styles(&mut self, new: Vec<Option<Arc<ComputedStyle>>>) {
        for (piece, style) in self.pieces.iter_mut().zip(new) {
            if let Some(style) = style {
                piece.style = style;
            }
        }
    }

    /// Shapes the pieces with `fonts`. `segments` is the budget of outline
    /// segments, which the pieces use up.
    pub(super) fn shape(&mut self, fonts: &mut FontContext, segments: &mut usize) {
        let mut cache = OutlineCache::new();
        self.shaped = self
            .pieces
            .iter()
            .map(|piece| shape_piece(fonts, piece, segments, &mut cache))
            .collect();
    }
}

fn shape_piece(
    fonts: &mut FontContext,
    piece: &Piece,
    segments: &mut usize,
    cache: &mut OutlineCache,
) -> Shaped {
    let style = &piece.style;
    let size = if style.font_size.is_finite() {
        style.font_size.clamp(0.0, 16_384.0)
    } else {
        0.0
    };
    let families = fonts::family_names(&style.font_family);
    let query = fonts::query(style, &families);
    let primary = fonts.select(&query);
    let metrics = fonts::line_metrics(fonts, primary, size, 1.0);
    let x_height = fonts.metrics(primary, size).x_height;
    let mut shaped = Shaped {
        advance: 0.0,
        path: None,
        ascent: metrics.ascent,
        descent: metrics.descent,
        x_height,
    };
    if size <= 0.0 {
        return shaped;
    }
    let features = style_features(style);
    let options = ShapeOptions {
        features: &features,
        ..ShapeOptions::default()
    };
    let mut out: Vec<PathSegment> = Vec::new();
    let mut pen = 0.0_f32;
    for run in fonts.itemize(&piece.text, &query) {
        let Some(text) = piece.text.get(run.range.clone()) else {
            continue;
        };
        let glyphs = fonts.shape(run.font, size, text, &options);
        for g in &glyphs.glyphs {
            let at = Point::new(pen + g.x_offset, -g.y_offset);
            if *segments > 0 {
                let key = (run.font, g.glyph, size.to_bits());
                let outline = cache
                    .entry(key)
                    .or_insert_with(|| fonts.glyph_outline(run.font, g.glyph, size).map(Arc::from))
                    .clone();
                if let Some(outline) = outline {
                    add_outline(&mut out, &outline, at, segments);
                }
            }
            let mut advance = g.x_advance + style.letter_spacing;
            if text
                .get(g.cluster as usize..)
                .and_then(|rest| rest.chars().next())
                .is_some_and(|c| c == ' ' || c == '\u{a0}')
            {
                advance += style.word_spacing;
            }
            pen += advance;
        }
    }
    shaped.advance = if pen.is_finite() { pen } else { 0.0 };
    shaped.path = SvgPath::from_segments(&out).map(Arc::new);
    shaped
}

/// Appends `outline` moved by `at` to `out`, if the budget allows the
/// whole glyph.
fn add_outline(
    out: &mut Vec<PathSegment>,
    outline: &[OutlineSegment],
    at: Point,
    budget: &mut usize,
) {
    if outline.len() > *budget {
        *budget = 0;
        return;
    }
    *budget -= outline.len();
    let moved = |x: f32, y: f32| Point::new(x + at.x, y + at.y);
    out.extend(outline.iter().map(|segment| match *segment {
        OutlineSegment::MoveTo(x, y) => PathSegment::MoveTo(moved(x, y)),
        OutlineSegment::LineTo(x, y) => PathSegment::LineTo(moved(x, y)),
        OutlineSegment::QuadTo(cx, cy, x, y) => PathSegment::QuadTo(moved(cx, cy), moved(x, y)),
        OutlineSegment::CubicTo(ax, ay, bx, by, x, y) => {
            PathSegment::CubicTo(moved(ax, ay), moved(bx, by), moved(x, y))
        }
        OutlineSegment::Close => PathSegment::Close,
    }));
}

/// How far `dominant-baseline` moves the baseline down, for a piece.
fn dominant_baseline_offset(baseline: DominantBaseline, piece: &Shaped) -> f32 {
    match baseline {
        DominantBaseline::Middle => piece.x_height / 2.0,
        DominantBaseline::Central => (piece.ascent - piece.descent) / 2.0,
        DominantBaseline::Hanging => 0.8 * piece.ascent,
        DominantBaseline::TextBeforeEdge => piece.ascent,
        DominantBaseline::TextAfterEdge | DominantBaseline::Ideographic => -piece.descent,
        DominantBaseline::Mathematical => piece.ascent / 2.0,
        DominantBaseline::Auto
        | DominantBaseline::Alphabetic
        | DominantBaseline::UseScript
        | DominantBaseline::NoChange
        | DominantBaseline::ResetSize => 0.0,
    }
}

/// Places the pieces of `block`, the text of an element with style
/// `style`, in a viewport: the text chunks, `text-anchor` and
/// `dominant-baseline`.
pub(super) fn place(block: &TextBlock, style: &ComputedStyle, viewport: Viewport) -> PlacedText {
    let mut pieces: Vec<PlacedPiece> = Vec::new();
    let mut boxes: Vec<Rect> = Vec::new();
    let Some(first) = block.shaped.first() else {
        return PlacedText {
            pieces,
            hit: None,
            bbox: None,
        };
    };
    let shift = dominant_baseline_offset(style.dominant_baseline, first);
    let at = |v: &Option<LengthPercentage>, basis: f32| v.as_ref().map(|v| v.resolve(basis));
    let mut pen = Point::default();
    let mut chunk = (0_usize, 0.0_f32);
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    for (i, (piece, shaped)) in block.pieces.iter().zip(&block.shaped).enumerate() {
        let starts = i == 0 || piece.x.is_some() || piece.y.is_some();
        if starts && i > 0 {
            anchor_chunk(&mut pieces, &mut boxes, block, chunk, (i, pen.x));
        }
        if let Some(x) = at(&piece.x, viewport.width) {
            pen.x = finite(x);
        }
        if let Some(y) = at(&piece.y, viewport.height) {
            pen.y = finite(y);
        }
        if starts {
            chunk = (i, pen.x);
        }
        pen.x += finite(at(&piece.dx, viewport.width).unwrap_or(0.0));
        pen.y += finite(at(&piece.dy, viewport.height).unwrap_or(0.0));
        let baseline = pen.y + shift;
        pieces.push(PlacedPiece {
            path: shaped.path.clone(),
            offset: Point::new(pen.x, baseline),
            style: Arc::clone(&piece.style),
        });
        boxes.push(Rect::new(
            pen.x,
            baseline - shaped.ascent,
            shaped.advance,
            shaped.ascent + shaped.descent,
        ));
        pen.x += shaped.advance;
    }
    anchor_chunk(
        &mut pieces,
        &mut boxes,
        block,
        chunk,
        (block.pieces.len(), pen.x),
    );
    let bbox = boxes.iter().copied().reduce(|a, b| a.union(&b));
    PlacedText {
        hit: box_path(&boxes),
        pieces,
        bbox,
    }
}

/// Moves the pieces `chunk.0..end.0` (a text chunk that started at the pen
/// position `chunk.1` and ended at `end.1`) by the shift that `text-anchor`
/// of its first piece asks.
fn anchor_chunk(
    pieces: &mut [PlacedPiece],
    boxes: &mut [Rect],
    block: &TextBlock,
    chunk: (usize, f32),
    end: (usize, f32),
) {
    let Some(first) = block.pieces.get(chunk.0) else {
        return;
    };
    let extent = end.1 - chunk.1;
    let shift = match first.style.text_anchor {
        TextAnchor::Start => return,
        TextAnchor::Middle => -extent / 2.0,
        TextAnchor::End => -extent,
    };
    if !shift.is_finite() {
        return;
    }
    for (piece, rect) in pieces
        .iter_mut()
        .zip(boxes.iter_mut())
        .take(end.0)
        .skip(chunk.0)
    {
        piece.offset.x += shift;
        rect.x += shift;
    }
}

/// The boxes as one path of rectangles.
fn box_path(boxes: &[Rect]) -> Option<Arc<SvgPath>> {
    let mut segments = Vec::with_capacity(boxes.len() * 5);
    for r in boxes.iter().filter(|r| r.width > 0.0 && r.height > 0.0) {
        let pt = Point::new;
        segments.extend([
            PathSegment::MoveTo(pt(r.x, r.y)),
            PathSegment::LineTo(pt(r.right(), r.y)),
            PathSegment::LineTo(pt(r.right(), r.bottom())),
            PathSegment::LineTo(pt(r.x, r.bottom())),
            PathSegment::Close,
        ]);
    }
    SvgPath::from_segments(&segments).map(Arc::new)
}

/// What the collection of the characters of one `<text>` element needs.
struct Collector {
    /// The style of each element that holds characters.
    spans: Vec<(Arc<ComputedStyle>, Option<NodeId>)>,
    /// The characters, each with its span.
    chars: Vec<(char, u32)>,
    /// True if the last character is a space (or at the start): the next
    /// collapsible space is dropped.
    after_space: bool,
    /// True if the last character is a collapsed space that the end of the
    /// text removes.
    trailing_space: bool,
    /// The position lists of the elements that have some, in tree order.
    lists: Vec<Lists>,
    /// How many more characters the document allows.
    left: usize,
    /// True if the limit cut the text.
    cut: bool,
}

/// The position lists of one element, from the character `start`.
#[derive(Default)]
struct Lists {
    start: usize,
    end: usize,
    x: Vec<LengthPercentage>,
    y: Vec<LengthPercentage>,
    dx: Vec<LengthPercentage>,
    dy: Vec<LengthPercentage>,
}

/// The lengths of a list attribute (`x="10 20, 30"`); entries that are
/// not lengths count as 0 (SVG 2 §11.5.2).
fn length_list(e: &ElementData, name: &str, font_size: f32) -> Vec<LengthPercentage> {
    let Some(value) = e.attr(name) else {
        return Vec::new();
    };
    value
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .take(MAX_LIST)
        .map(|s| parse_length(s, font_size).unwrap_or(LengthPercentage::ZERO))
        .collect()
}

impl Collector {
    fn push(&mut self, c: char, span: u32) {
        if self.chars.len() >= self.left {
            self.cut = true;
            return;
        }
        self.chars.push((c, span));
    }

    /// Adds the characters of a text node. `preserve` keeps white space
    /// (`xml:space="preserve"`, `white-space: pre`): tabs and line feeds
    /// become spaces. Otherwise runs of white space become one space, and a
    /// space at the start is dropped.
    fn text(&mut self, data: &str, span: u32, preserve: bool) {
        for c in data.chars() {
            if preserve {
                let c = if matches!(c, '\n' | '\r' | '\t') {
                    ' '
                } else {
                    c
                };
                self.push(c, span);
                self.after_space = false;
                self.trailing_space = false;
            } else if matches!(c, ' ' | '\t' | '\n' | '\r') {
                if !self.after_space {
                    self.push(' ', span);
                    self.trailing_space = true;
                }
                self.after_space = true;
            } else {
                self.push(c, span);
                self.after_space = false;
                self.trailing_space = false;
            }
            if self.cut {
                return;
            }
        }
    }
}

impl Builder<'_> {
    /// Adds a `<text>` element as a shape. `None` if the document's limits
    /// leave no room.
    pub(super) fn text_geometry(
        &mut self,
        node: NodeId,
        e: &ElementData,
        style: &Arc<ComputedStyle>,
    ) -> TextBlock {
        let mut collector = Collector {
            spans: Vec::new(),
            chars: Vec::new(),
            after_space: true,
            trailing_space: false,
            lists: Vec::new(),
            left: self.budget.text_chars.left,
            cut: false,
        };
        self.collect(node, e, style, false, 0, &mut collector);
        if collector.trailing_space {
            collector.chars.pop();
        }
        if collector.cut {
            self.budget.text_chars.warn(format_args!(
                "inline SVG: more than {MAX_TEXT_CHARS} characters of text in the document; \
                 the rest is not drawn"
            ));
        }
        self.budget.text_chars.left -= collector.chars.len();
        pieces(&collector)
    }

    /// Adds the characters of the element `node` and its descendants.
    fn collect(
        &mut self,
        node: NodeId,
        e: &ElementData,
        style: &Arc<ComputedStyle>,
        inherited_preserve: bool,
        depth: usize,
        out: &mut Collector,
    ) {
        let span = u32::try_from(out.spans.len()).unwrap_or(u32::MAX);
        out.spans.push((Arc::clone(style), self.dom_node(node)));
        let preserve = inherited_preserve
            || e.attr_by_qualified_name("xml:space")
                .is_some_and(|a| a.value == "preserve")
            || style.white_space.collapse() == SpaceCollapse::Preserve;
        let font_size = style.font_size;
        let lists = Lists {
            start: out.chars.len(),
            end: 0,
            x: length_list(e, "x", font_size),
            y: length_list(e, "y", font_size),
            dx: length_list(e, "dx", font_size),
            dy: length_list(e, "dy", font_size),
        };
        let has_lists = !(lists.x.is_empty()
            && lists.y.is_empty()
            && lists.dx.is_empty()
            && lists.dy.is_empty());
        let slot = out.lists.len();
        if has_lists {
            out.lists.push(lists);
        }
        let doc = self.doc;
        for child in doc.children(node) {
            if out.cut {
                break;
            }
            if let Some(data) = doc.node(child).as_text() {
                out.text(data, span, preserve);
                continue;
            }
            let Some(child_e) = doc.element(child).filter(|c| c.name.ns == ns!(svg)) else {
                continue;
            };
            if !matches!(&**child_e.local_name(), "tspan" | "a") || depth >= MAX_TSPAN_DEPTH {
                continue;
            }
            if !conditions::pass(child_e) {
                continue;
            }
            let Some(child_style) = self.styles.style_in(self.scope, child) else {
                continue;
            };
            if child_style.display == swb_style::Display::None {
                continue;
            }
            let child_style = Arc::clone(child_style);
            self.collect(child, child_e, &child_style, preserve, depth + 1, out);
            // Text after the child belongs to this element again.
        }
        if has_lists && let Some(l) = out.lists.get_mut(slot) {
            l.end = out.chars.len();
        }
    }
}

/// The pieces of the collected characters.
fn pieces(c: &Collector) -> TextBlock {
    let n = c.chars.len();
    let mut x = vec![None; n];
    let mut y = vec![None; n];
    let mut dx = vec![None; n];
    let mut dy = vec![None; n];
    for l in &c.lists {
        let end = l.end.min(n);
        let spread = |list: &[LengthPercentage], into: &mut [Option<LengthPercentage>]| {
            for (i, v) in list.iter().enumerate() {
                if l.start + i < end
                    && let Some(slot) = into.get_mut(l.start + i)
                {
                    *slot = Some(v.clone());
                }
            }
        };
        spread(&l.x, &mut x);
        spread(&l.y, &mut y);
        spread(&l.dx, &mut dx);
        spread(&l.dy, &mut dy);
    }
    let mut pieces: Vec<Piece> = Vec::new();
    let mut previous_span = None;
    for (i, &(ch, span)) in c.chars.iter().enumerate() {
        let moved = x[i].is_some() || y[i].is_some() || dx[i].is_some() || dy[i].is_some();
        match pieces.last_mut() {
            Some(piece) if !moved && previous_span == Some(span) => piece.text.push(ch),
            _ => {
                let Some((style, node)) = c.spans.get(span as usize) else {
                    continue;
                };
                pieces.push(Piece {
                    text: ch.to_string(),
                    style: Arc::clone(style),
                    node: *node,
                    x: x[i].take(),
                    y: y[i].take(),
                    dx: dx[i].take(),
                    dy: dy[i].take(),
                });
            }
        }
        previous_span = Some(span);
    }
    TextBlock {
        pieces,
        shaped: Vec::new(),
    }
}
