//! SVG `<text>` in inline SVG (ADR 0050, ADR 0217).
//!
//! A `<text>` element is a shape whose geometry is its text, a [`TextBlock`]. It
//! goes through three steps:
//!
//! 1. `collect.rs`, when the content is built: the characters of the element and
//!    of the elements in it, and what their attributes say about them;
//! 2. `shape.rs`, once for each layout: the glyphs, with the shaper of HTML
//!    text, in [`Fragment`]s: the longest pieces that move as one;
//! 3. `place.rs`, when the commands are made: the places of the fragments, as
//!    SVG 2 §11.5 (<https://svgwg.org/svg2-draft/text.html#TextLayoutAlgorithm>)
//!    says and Chrome does it. They depend on the viewport and on the scale.
//!
//! `chars.rs` answers the scripts that ask for the places of characters, and
//! `line.rs` is the path of a `<textPath>`.
//!
//! Measured in Chrome 159 (`tests/data/svg_text/`, `svg_text_*.rs`):
//!
//! - The width of a fragment is rounded up to 1/64 px, and the characters in it
//!   start and end at multiples of that. Ascent and descent are whole pixels. Both
//!   are pixels of the screen: the scale of the transforms around the text counts.
//! - Kerning and ligatures act between elements with the same font. An absolute
//!   `x` or `y` and the ends of a `<textPath>` stop them.
//! - A ligature counts as one character for `textLength`, `rotate` and the
//!   places; for a script its width is divided among its characters.
//!
//! Departures: vertical writing modes (swb has none), the order of right-to-left
//! text beside other text (no bidi), and a `letter-spacing` or a font size that a
//! `transform` makes larger does not choose other glyphs.

mod chars;
mod collect;
mod line;
mod place;
mod shape;

use std::ops::Range;
use std::sync::Arc;

use swb_dom::NodeId;
use swb_style::{ComputedStyle, LengthPercentage};
use swb_text::FontMetrics;

pub use chars::TextChars;
use line::TextLine;
pub(super) use place::{PlacedFragment, PlacedText, place};
pub(super) use shape::GlyphRun;
use shape::Shaped;

/// The most characters of the `<text>` elements of one document.
pub const MAX_TEXT_CHARS: usize = 50_000;

/// The most characters and list entries that are read for them, with those of copies and of
/// collapsed spaces.
pub(super) const MAX_TEXT_READ: usize = 2_000_000;

/// The most path segments of the glyph outlines of one document and one
/// layout (a glyph has 10 to 100).
pub(super) const MAX_OUTLINE_SEGMENTS: usize = 1_000_000;

/// The text of one `<text>` element. Places in the text are bytes of `text`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextBlock {
    /// The `<text>` element.
    element: NodeId,
    /// The characters, after white space and `text-transform`.
    text: String,
    /// The element, and the elements in it that hold characters, in tree order.
    /// The elements around it that decorate its text come first ([`Self::root`]).
    spans: Vec<Span>,
    /// The index of the `<text>` element in `spans`.
    root: u32,
    /// The runs of characters of one element: where they start, and the element.
    runs: Vec<(usize, u32)>,
    /// The characters that a position list moves, in text order.
    moves: Vec<Move>,
    /// Where the value of `rotate` changes: from there, the angle in degrees;
    /// `None` without `rotate`.
    rotations: Vec<(usize, Option<f32>)>,
    /// After [`TextBlock::shape`].
    shaped: Option<Arc<Shaped>>,
}

/// An element that holds characters of a text.
#[derive(Clone, Debug, PartialEq)]
struct Span {
    style: Arc<ComputedStyle>,
    /// The element, for restyling and for scripts; `None` in the copy of a `use`.
    node: Option<NodeId>,
    /// The element around it.
    parent: Option<u32>,
    /// Its characters.
    range: Range<usize>,
    /// Its `textLength`, if it is valid, and whether it stretches the glyphs.
    length: Option<(LengthPercentage, bool)>,
    /// The `<textPath>` that it is or that it is in.
    on_path: Option<Arc<TextPath>>,
}

/// What the lists `x`, `y`, `dx` and `dy` say about one character.
#[derive(Clone, Debug, Default, PartialEq)]
struct Move {
    at: usize,
    x: Option<LengthPercentage>,
    y: Option<LengthPercentage>,
    dx: Option<LengthPercentage>,
    dy: Option<LengthPercentage>,
}

impl Move {
    fn values(&self) -> impl Iterator<Item = &LengthPercentage> {
        [&self.x, &self.y, &self.dx, &self.dy].into_iter().flatten()
    }
}

/// A `<textPath>`.
#[derive(Clone, Debug, PartialEq)]
struct TextPath {
    /// The path; `None` if it refers to none, which hides the text.
    line: Option<TextLine>,
    /// `startOffset`; percentages are of the length of the path.
    offset: LengthPercentage,
    /// `pathLength` of the path.
    author_length: Option<f32>,
    /// The style of the `<path>` element, whose transform acts.
    style: Option<Arc<ComputedStyle>>,
}

impl TextBlock {
    /// The elements that hold characters or decorate them, and their styles, for
    /// restyling.
    pub(super) fn styles(&self) -> impl Iterator<Item = (Option<NodeId>, &Arc<ComputedStyle>)> {
        self.spans.iter().map(|s| (s.node, &s.style))
    }

    /// The styles of the `<path>` elements that the text is on.
    pub(super) fn path_styles(&self) -> impl Iterator<Item = &Arc<ComputedStyle>> {
        let paths = self.spans.iter().filter_map(|s| s.on_path.as_ref());
        paths.filter_map(|path| path.style.as_ref())
    }

    /// True if the places of the characters do not depend on the viewport.
    pub(super) fn is_fixed(&self) -> bool {
        let lengths = self.spans.iter().filter_map(|s| s.length.as_ref());
        lengths
            .map(|(length, _)| length)
            .chain(self.moves.iter().flat_map(Move::values))
            .all(|v| matches!(v, LengthPercentage::Px(_)))
    }

    /// The bytes of the text.
    pub(super) fn len(&self) -> usize {
        self.text.len()
    }

    /// What one more drawing of the text costs, in shapes (`Node::weight`).
    pub(super) fn weight(&self) -> usize {
        let copied = self.runs.iter().enumerate().map(|(i, &(start, span))| {
            let end = self.runs.get(i + 1).map_or(self.text.len(), |r| r.0);
            let copies = (self.spans.get(span as usize))
                .is_some_and(|span| super::keeps_stroke_width(&span.style));
            if copies { end - start } else { 0 }
        });
        let pieces = self.runs.len().saturating_add(self.moves.len());
        pieces.saturating_add(copied.sum())
    }

    /// Gives the elements the styles of `new` where it has one, in the order of
    /// [`TextBlock::styles`]. The glyphs stay: the caller changes only paint
    /// properties.
    pub(super) fn set_styles(&mut self, new: Vec<Option<Arc<ComputedStyle>>>) {
        for (span, style) in self.spans.iter_mut().zip(new) {
            if let Some(style) = style {
                span.style = style;
            }
        }
    }

    /// The span with the index `span`.
    fn span(&self, span: u32) -> Option<&Span> {
        self.spans.get(span as usize)
    }

    /// The span `span` and those around it, from the inside out.
    fn around(&self, span: u32) -> impl Iterator<Item = &Span> {
        self.around_with_index(span).map(|(_, span)| span)
    }

    /// [`TextBlock::around`] with the index of each span.
    fn around_with_index(&self, span: u32) -> impl Iterator<Item = (u32, &Span)> {
        let at = |index: u32| Some((index, self.span(index)?));
        std::iter::successors(at(span), move |(_, s)| at(s.parent?))
    }

    /// The angle of `rotate` at the character `at`.
    fn rotation(&self, at: usize) -> Option<f32> {
        let after = self.rotations.partition_point(|&(from, _)| from <= at);
        self.rotations.get(after.checked_sub(1)?)?.1
    }

    /// The moves of the characters in `range`, as indexes.
    fn moves_in(&self, range: &Range<usize>) -> Range<usize> {
        let index = |at: usize| self.moves.partition_point(|m| m.at < at);
        index(range.start)..index(range.end)
    }
}

/// The ascent and descent of a font with the metrics `m` on a screen with `scale`
/// pixels per unit: whole pixels there.
fn line_extents(m: &FontMetrics, scale: f32) -> (f32, f32) {
    let on_screen = FontMetrics {
        ascent: m.ascent * scale,
        descent: m.descent * scale,
        ..*m
    };
    (
        on_screen.line_ascent() / scale,
        on_screen.line_descent() / scale,
    )
}
