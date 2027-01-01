//! The places of the fragments of a text: SVG 2 §11.5
//! (<https://svgwg.org/svg2-draft/text.html#TextLayoutAlgorithm>) as Chrome 159 does
//! it (measured, `tests/data/svg_text/`).
//!
//! The steps act on the starts of the fragments, one after the other: the shifts
//! `dx` and `dy`; `textLength`, the innermost element first; the absolute `x` and
//! `y`; `text-anchor`; the baselines; the path of a `<textPath>`.

use std::ops::Range;
use std::sync::Arc;

use swb_style::{
    AlignmentBaseline, BaselineShift, ComputedStyle, DecorationThickness, Direction,
    DominantBaseline, LengthPercentage, TextAnchor, TextDecorationLine, TextDecorationStyle,
};
use swb_text::{FontMetrics, OutlineSegment, columns_in_band};

use super::shape::{Fragment, GlyphRun, Shaped};
use super::{Span, TextBlock, TextPath, line_extents};
use crate::decoration::{MAX_SPACE, between, is_ideograph};
use crate::geom::{Matrix, Point, Rect};
use crate::svg::draw::Viewport;
use crate::svg::path::{PathSegment, SvgPath};

/// Layout units: positions in a line are multiples of 1/64 px.
const UNITS: f64 = 64.0;

/// What the decorations of one text can still cost.
struct LinesLeft {
    lines: usize,
    /// The segments of glyph outlines that are read for the gaps.
    segments: usize,
}

impl Default for LinesLeft {
    fn default() -> Self {
        LinesLeft {
            lines: 100_000,
            segments: 4_000_000,
        }
    }
}

/// A text with its places for one viewport and scale.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::svg) struct PlacedText {
    pub(in crate::svg) fragments: Vec<PlacedFragment>,
    /// The boxes of the characters as one path: the area that events find.
    pub(in crate::svg) hit: Option<Arc<SvgPath>>,
    /// The union of the boxes of the characters.
    pub(in crate::svg) bbox: Option<Rect>,
}

/// Characters to draw.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::svg) struct PlacedFragment {
    pub(in crate::svg) style: Arc<ComputedStyle>,
    /// From the space of `path` and `runs` to the user space of the text.
    pub(in crate::svg) matrix: Matrix,
    /// The outlines; `None` for white space and pictures.
    pub(in crate::svg) path: Option<Arc<SvgPath>>,
    pub(in crate::svg) runs: Arc<[GlyphRun]>,
    /// The decoration lines, in the space of `path`, in painting order.
    pub(in crate::svg) lines: Vec<DecorationLine>,
}

/// An underline, an overline or a line through a fragment.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::svg) struct DecorationLine {
    /// The element with the `text-decoration`, whose paints the line has.
    pub(in crate::svg) style: Arc<ComputedStyle>,
    pub(in crate::svg) path: Arc<SvgPath>,
    /// True for a line over the glyphs.
    pub(in crate::svg) over: bool,
}

/// Where a fragment is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spot {
    /// The start of the fragment on the line that scripts see.
    pub(super) at: (f64, f64),
    /// The angle in degrees.
    pub(super) angle: f64,
    /// The width of the glyphs as a multiple of their natural width.
    pub(super) stretch: f64,
    /// The width before `stretch`.
    pub(super) width: f64,
    /// How far the alphabetic baseline of the glyphs is below the line.
    pub(super) drop: f64,
    pub(super) ascent: f64,
    pub(super) descent: f64,
    /// True for characters outside of their path and on a path that does not exist,
    /// which draw nothing.
    pub(super) hidden: bool,
}

impl Spot {
    /// From the space of the glyphs, before `stretch`, to the user space.
    pub(super) fn matrix(&self) -> Matrix {
        let (sin, cos) = match self.angle {
            0.0 => (0.0, 1.0),
            angle => angle.to_radians().sin_cos(),
        };
        let (x, y) = self.at;
        Matrix::new(
            (cos * self.stretch) as f32,
            (sin * self.stretch) as f32,
            -sin as f32,
            cos as f32,
            (x - sin * self.drop) as f32,
            (y + cos * self.drop) as f32,
        )
    }

    /// The bounding box of the fragment in the user space: its characters and the
    /// bounds `ink` of its glyphs.
    pub(super) fn bounds(&self, ink: Option<Rect>) -> Rect {
        let area = self.area(0.0..self.width);
        let area = ink.map_or(area, |ink| area.union(&ink));
        self.matrix().map_rect(&area)
    }

    /// The box of the part `x` of the fragment, in the space of the glyphs.
    pub(super) fn area(&self, x: Range<f64>) -> Rect {
        Rect::new(
            x.start as f32,
            -self.ascent as f32,
            (x.end - x.start) as f32,
            (self.ascent + self.descent) as f32,
        )
    }
}

/// Places the text `block` in a viewport whose user space has `scale` CSS px for
/// each unit.
pub(in crate::svg) fn place(block: &TextBlock, viewport: Viewport, scale: f32) -> PlacedText {
    let mut placed = PlacedText {
        fragments: Vec::new(),
        hit: None,
        bbox: None,
    };
    let Some(shaped) = &block.shaped else {
        return placed;
    };
    let pixels = pixels_per_unit(shaped, scale);
    let mut boxes = Vec::new();
    let mut lines_left = LinesLeft::default();
    for (fragment, spot) in shaped.fragments.iter().zip(spots(block, viewport, scale)) {
        let (matrix, area) = (spot.matrix(), spot.area(0.0..spot.width));
        let bounds = spot.bounds(fragment.ink());
        placed.bbox = Some(placed.bbox.map_or(bounds, |b| b.union(&bounds)));
        let Some(span) = block.span(fragment.span).filter(|_| !spot.hidden) else {
            continue;
        };
        add_quad(&mut boxes, &matrix, &area);
        let size = f64::from(span.style.font_size);
        let screen = (pixels, f64::from(shaped.scale));
        let text = (block, &**shaped);
        let lines = decorations(text, fragment, (&spot, size), screen, &mut lines_left);
        placed.fragments.push(PlacedFragment {
            style: Arc::clone(&span.style),
            matrix,
            path: fragment.path.clone(),
            runs: Arc::clone(&fragment.runs),
            lines,
        });
    }
    placed.hit = SvgPath::from_segments(&boxes).map(Arc::new);
    placed
}

/// The pixels of the screen for a user unit that is `scale` CSS px.
pub(super) fn pixels_per_unit(shaped: &Shaped, scale: f32) -> f64 {
    let pixels = f64::from(shaped.scale) * f64::from(scale);
    if pixels.is_finite() && pixels > 1e-6 {
        pixels
    } else {
        1.0
    }
}

/// `length` rounded up to a layout unit on a screen with `pixels` per unit.
pub(super) fn round_up(length: f64, pixels: f64) -> f64 {
    // The advances are sums of `f32` values: not every excess is one.
    (length * pixels * UNITS - 0.01).ceil() / UNITS / pixels
}

/// `length` rounded down to a layout unit.
pub(super) fn round_down(length: f64, pixels: f64) -> f64 {
    (length * pixels * UNITS + 0.01).floor() / UNITS / pixels
}

/// The places of the fragments of a shaped text, in text order.
pub(super) fn spots(block: &TextBlock, viewport: Viewport, scale: f32) -> Vec<Spot> {
    let Some(shaped) = &block.shaped else {
        return Vec::new();
    };
    let pixels = pixels_per_unit(shaped, scale);
    let mut placing = Placing::new(block, shaped, viewport, pixels);
    placing.stretch_lengths();
    let chunks = placing.absolute();
    placing.anchor(&chunks);
    placing.spots(pixels)
}

/// The fragments while the steps move them.
struct Placing<'a> {
    block: &'a TextBlock,
    shaped: &'a Shaped,
    viewport: Viewport,
    /// For each fragment in text order.
    cells: Vec<Cell>,
}

#[derive(Clone, Copy, Default)]
struct Cell {
    x: f64,
    y: f64,
    width: f64,
    stretch: f64,
    /// What `dx` and `dy` of its first character are.
    moved: (f64, f64),
}

impl Cell {
    fn end(&self) -> f64 {
        self.x + self.width * self.stretch
    }
}

/// Fragments that `text-anchor` moves together.
struct Chunk {
    fragments: Range<usize>,
    /// False for text after a `<textPath>`, which starts where the path ends.
    anchored: bool,
}

/// The line of text that a fragment is on.
fn path_of<'a>(block: &'a TextBlock, fragment: &Fragment) -> Option<&'a Arc<TextPath>> {
    block.span(fragment.span)?.on_path.as_ref()
}

impl<'a> Placing<'a> {
    /// The fragments one after the other, moved by `dx` and `dy`.
    fn new(block: &'a TextBlock, shaped: &'a Shaped, viewport: Viewport, pixels: f64) -> Self {
        let mut cells: Vec<Cell> = (shaped.fragments.iter())
            .map(|f| Cell {
                width: round_up(f.advance, pixels),
                stretch: 1.0,
                ..Cell::default()
            })
            .collect();
        let mut pen = 0.0;
        let mut next = |cell: &mut Cell| {
            cell.x = pen;
            pen += cell.width;
        };
        match &shaped.visual {
            Some(order) => order.iter().for_each(|&i| {
                if let Some(cell) = cells.get_mut(i as usize) {
                    next(cell);
                }
            }),
            None => cells.iter_mut().for_each(next),
        }
        let mut placing = Placing {
            block,
            shaped,
            viewport,
            cells,
        };
        placing.shift();
        placing
    }

    fn across(&self, length: &LengthPercentage) -> f64 {
        finite(length.resolve(self.viewport.width))
    }

    fn down(&self, length: &LengthPercentage) -> f64 {
        finite(length.resolve(self.viewport.height))
    }

    /// Adds `dx` and `dy`.
    fn shift(&mut self) {
        let (mut x, mut y) = (0.0, 0.0);
        for (i, fragment) in self.shaped.fragments.iter().enumerate() {
            let moves = self.block.moves.get(self.block.moves_in(&fragment.text));
            let (mut first, mut rest) = ((0.0, 0.0), (0.0, 0.0));
            for entry in moves.unwrap_or_default() {
                let dx = entry.dx.as_ref().map_or(0.0, |v| self.across(v));
                let dy = entry.dy.as_ref().map_or(0.0, |v| self.down(v));
                if entry.at == fragment.text.start {
                    first = (dx, dy);
                } else {
                    // A character in a ligature: what comes after it moves.
                    rest = (rest.0 + dx, rest.1 + dy);
                }
            }
            (x, y) = (x + first.0, y + first.1);
            if let Some(cell) = self.cells.get_mut(i) {
                cell.x += x;
                cell.y += y;
                cell.moved = first;
            }
            (x, y) = (x + rest.0, y + rest.1);
        }
    }

    /// The fragments with the characters of `range`.
    fn fragments_in(&self, range: &Range<usize>) -> Range<usize> {
        let index = |at: usize| (self.shaped.fragments).partition_point(|f| f.text.start < at);
        index(range.start)..index(range.end)
    }

    /// `textLength`, the innermost elements first.
    fn stretch_lengths(&mut self) {
        if self.block.spans.iter().all(|s| s.length.is_none()) {
            return;
        }
        // The outermost element done so far that holds the fragment.
        let mut done: Vec<Option<usize>> = vec![None; self.cells.len()];
        // How much the fragments from an index on move. An element around it or
        // the last step applies that.
        let mut after: Vec<f64> = vec![0.0; self.cells.len() + 1];
        for (i, span) in self.block.spans.iter().enumerate().rev() {
            let Some((length, glyphs)) = &span.length else {
                continue;
            };
            let length = self.across(length);
            let range = self.fragments_in(&span.range);
            if length <= 0.0 || range.is_empty() {
                continue;
            }
            self.apply(range.clone(), &mut after);
            let moved = if *glyphs {
                self.stretch(range.clone(), length, &done)
            } else {
                self.space(range.clone(), length, &done)
            };
            if let Some(after) = after.get_mut(range.end) {
                *after += moved;
            }
            if let Some(done) = done.get_mut(range) {
                done.fill(Some(i));
            }
        }
        self.apply(0..self.cells.len(), &mut after);
    }

    /// Applies the moves `all` in `range`. What comes after it has them too.
    fn apply(&mut self, range: Range<usize>, all: &mut [f64]) {
        let mut shift = 0.0;
        let end = range.end;
        let after = all.get_mut(range.clone()).unwrap_or_default();
        let cells = self.cells.get_mut(range).unwrap_or_default();
        for (cell, after) in cells.iter_mut().zip(after) {
            shift += std::mem::take(after);
            cell.x += shift;
        }
        if let Some(after) = all.get_mut(end) {
            *after += shift;
        }
    }

    /// The start and the end of the fragments `range` on the line.
    fn extent(&self, range: Range<usize>) -> (f64, f64) {
        let cells = self.cells.get(range).unwrap_or_default().iter();
        cells.fold((f64::INFINITY, f64::NEG_INFINITY), |(start, end), cell| {
            (start.min(cell.x), end.max(cell.end()))
        })
    }

    /// `lengthAdjust="spacingAndGlyphs"`: returns how much the text after it moves.
    fn stretch(&mut self, range: Range<usize>, length: f64, done: &[Option<usize>]) -> f64 {
        let (start, end) = self.extent(range.clone());
        let factor = length / (end - start);
        if !factor.is_finite() {
            return 0.0;
        }
        for i in range {
            let inner = done.get(i).is_some_and(Option::is_some);
            if let Some(cell) = self.cells.get_mut(i) {
                cell.x = start + (cell.x - start) * factor;
                if !inner {
                    cell.stretch = factor;
                }
            }
        }
        length - (end - start)
    }

    /// `lengthAdjust="spacing"`. An element in it that has a length counts as one
    /// character.
    fn space(&mut self, range: Range<usize>, length: f64, done: &[Option<usize>]) -> f64 {
        let (start, end) = self.extent(range.clone());
        let counts = |i: usize| match done.get(i).copied().flatten() {
            None => true,
            Some(inner) => i == range.start || done.get(i - 1).copied().flatten() != Some(inner),
        };
        let count = range.clone().filter(|&i| counts(i)).count();
        if count < 2 {
            return 0.0;
        }
        let step = (length - (end - start)) / (count - 1) as f64;
        let mut shift = 0.0;
        for i in range.clone() {
            if let Some(cell) = self.cells.get_mut(i) {
                cell.x += shift;
            }
            if counts(i) {
                shift += step;
            }
        }
        shift
    }

    /// The absolute positions, and the chunks that they make.
    fn absolute(&mut self) -> Vec<Chunk> {
        let mut chunks: Vec<Chunk> = Vec::new();
        let (mut x, mut y) = (0.0, 0.0);
        let mut before: Option<&Arc<TextPath>> = None;
        for (i, fragment) in self.shaped.fragments.iter().enumerate() {
            let path = path_of(self.block, fragment);
            let same = match (before, path) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (a, b) => a.is_none() && b.is_none(),
            };
            let moves = self.block.moves.get(self.block.moves_in(&fragment.text));
            let entry = moves
                .and_then(|m| m.first())
                .filter(|m| m.at == fragment.text.start);
            let to_x = entry.and_then(|m| m.x.as_ref()).map(|v| self.across(v));
            let to_y = entry.and_then(|m| m.y.as_ref()).map(|v| self.down(v));
            let Some(cell) = self.cells.get_mut(i) else {
                break;
            };
            let (dx, dy) = cell.moved;
            let end_of_path = before
                .filter(|_| !same)
                .and_then(|p| p.line.as_ref()?.end());
            let mut anchored = true;
            let starts = if path.is_some() && !same {
                x = to_x.unwrap_or(0.0) + dx - cell.x;
                y = dy - cell.y;
                true
            } else if let Some(end) = end_of_path {
                let to = match to_x {
                    Some(to_x) => (to_x + dx, to_y.unwrap_or(0.0) + dy),
                    None => end,
                };
                (x, y) = (to.0 - cell.x, to.1 - cell.y);
                anchored = to_x.is_some();
                true
            } else {
                if let Some(to) = to_x {
                    x = to + dx - cell.x;
                }
                if let Some(to) = to_y.filter(|_| path.is_none()) {
                    y = to + dy - cell.y;
                }
                to_x.is_some() || to_y.is_some()
            };
            cell.x += x;
            cell.y += y;
            before = path;
            if starts || chunks.is_empty() {
                chunks.push(Chunk {
                    fragments: i..i,
                    anchored,
                });
            }
            if let Some(chunk) = chunks.last_mut() {
                chunk.fragments.end = i + 1;
            }
        }
        chunks
    }

    /// `text-anchor`: the style of the first character decides.
    fn anchor(&mut self, chunks: &[Chunk]) {
        for chunk in chunks.iter().filter(|c| c.anchored) {
            let first = self.shaped.fragments.get(chunk.fragments.start);
            let Some(span) = first.and_then(|f| self.block.span(f.span)) else {
                continue;
            };
            let Some(reference) = self.cells.get(chunk.fragments.start).map(|c| c.x) else {
                continue;
            };
            let (start, end) = self.extent(chunk.fragments.clone());
            let ltr = span.style.direction == Direction::Ltr;
            let at = match span.style.text_anchor {
                TextAnchor::Middle => f64::midpoint(start, end),
                TextAnchor::Start if ltr => start,
                TextAnchor::End if !ltr => start,
                TextAnchor::Start | TextAnchor::End => end,
            };
            let shift = reference - at;
            for cell in self
                .cells
                .get_mut(chunk.fragments.clone())
                .unwrap_or_default()
            {
                cell.x += shift;
            }
        }
    }

    /// The final places: the baselines and the paths.
    fn spots(&self, pixels: f64) -> Vec<Spot> {
        let baselines: Vec<Baseline> = (0..self.block.spans.len())
            .map(|i| Baseline::of(self.block, self.shaped, i, pixels))
            .collect();
        let fragments = self.shaped.fragments.iter().zip(&self.cells);
        fragments
            .map(|(fragment, cell)| {
                let baseline = baselines.get(fragment.span as usize);
                let baseline = baseline.copied().unwrap_or_default();
                let turned = self.block.rotation(fragment.text.start);
                let angle = f64::from(turned.unwrap_or(0.0));
                let on_path = path_of(self.block, fragment);
                // The characters turn about their alphabetic baseline; on a path
                // about their middle on the line.
                let (sin, cos) = match on_path {
                    Some(_) => (0.0, 1.0),
                    None => angle.to_radians().sin_cos(),
                };
                let (x, y) = (cell.x, cell.y + baseline.shift);
                let mut spot = Spot {
                    at: (x + baseline.drop * sin, y + baseline.drop * (1.0 - cos)),
                    angle,
                    stretch: cell.stretch,
                    width: cell.width,
                    drop: baseline.drop,
                    ascent: baseline.ascent,
                    descent: baseline.descent,
                    hidden: false,
                };
                if let Some(path) = on_path {
                    put_on_path(&mut spot, path);
                }
                spot
            })
            .collect()
    }
}

/// Moves `spot`, whose place counts from the start of `path`, to its place on it.
fn put_on_path(spot: &mut Spot, path: &TextPath) {
    let Some(line) = &path.line else {
        spot.hidden = true;
        return;
    };
    // `pathLength` scales `startOffset`, also its percentages.
    let author = path.author_length.map_or(line.length(), f64::from);
    let mut offset = finite(path.offset.resolve(author as f32));
    // (With a `pathLength` of 0 every other offset is past the end of the path.)
    if offset != 0.0 {
        offset *= line.length() / author;
    }
    let half = spot.width * spot.stretch / 2.0;
    let Some(on) = line.at(offset + spot.at.0 + half) else {
        spot.hidden = true;
        spot.at = (-half, 0.0);
        spot.angle = 0.0;
        return;
    };
    spot.angle += on.degrees();
    let (ay, ax) = spot.angle.to_radians().sin_cos();
    let down = spot.at.1;
    spot.at = (
        on.point.0 - half * ax - down * ay,
        on.point.1 - half * ay + down * ax,
    );
}

/// Where the characters of an element are around the line.
#[derive(Clone, Copy, Default)]
struct Baseline {
    /// How far the line that scripts see moves down.
    shift: f64,
    /// How far the alphabetic baseline is below that line.
    drop: f64,
    ascent: f64,
    descent: f64,
}

impl Baseline {
    /// For the element with the index `index`.
    ///
    /// Measured in Chrome 159: the characters hang from their own
    /// `dominant-baseline`, without a move of the line, except in an element with
    /// the value `auto`, which takes that of the `<text>`. `alignment-baseline` puts
    /// another baseline there. `baseline-shift` adds up.
    fn of(block: &TextBlock, shaped: &Shaped, index: usize, pixels: f64) -> Baseline {
        let zero = Baseline::default();
        let root = block.root as usize;
        if index < root {
            return zero;
        }
        let (Some(span), Some(m)) = (block.spans.get(index), shaped.metrics.get(index)) else {
            return zero;
        };
        let (ascent, descent) = line_extents(m, pixels as f32);
        let of = |baseline| baseline_offset(baseline, m, (ascent, descent));
        let own = span.style.dominant_baseline;
        let drop = of(own);
        let mut shift = 0.0;
        if index > root && own == DominantBaseline::Auto {
            let text = block.spans.get(root).map(|s| s.style.dominant_baseline);
            shift += text.map_or(0.0, of);
        }
        if let Some(aligned) = aligned_baseline(span.style.rare().alignment_baseline) {
            shift += of(aligned) - drop;
        }
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        let around = block.around(index);
        for (i, span) in around.take_while(|(i, _)| *i as usize >= root) {
            shift += baseline_shift(span, shaped.metrics.get(i as usize), pixels);
        }
        Baseline {
            shift,
            drop,
            ascent: f64::from(ascent),
            descent: f64::from(descent),
        }
    }
}

/// How far `baseline` of a font is above its alphabetic baseline.
fn baseline_offset(
    baseline: DominantBaseline,
    metrics: &FontMetrics,
    (ascent, descent): (f32, f32),
) -> f64 {
    f64::from(match baseline {
        DominantBaseline::Middle => metrics.x_height / 2.0,
        DominantBaseline::Central => (ascent - descent) / 2.0,
        DominantBaseline::Hanging => 0.8 * ascent,
        DominantBaseline::TextBeforeEdge => ascent,
        DominantBaseline::TextAfterEdge | DominantBaseline::Ideographic => -descent,
        DominantBaseline::Mathematical => ascent / 2.0,
        DominantBaseline::Auto
        | DominantBaseline::Alphabetic
        | DominantBaseline::UseScript
        | DominantBaseline::NoChange
        | DominantBaseline::ResetSize => 0.0,
    })
}

/// The baseline that `alignment-baseline` names, if it names one.
fn aligned_baseline(value: AlignmentBaseline) -> Option<DominantBaseline> {
    Some(match value {
        AlignmentBaseline::Auto | AlignmentBaseline::Baseline => return None,
        AlignmentBaseline::BeforeEdge | AlignmentBaseline::TextBeforeEdge => {
            DominantBaseline::TextBeforeEdge
        }
        AlignmentBaseline::Middle => DominantBaseline::Middle,
        AlignmentBaseline::Central => DominantBaseline::Central,
        AlignmentBaseline::AfterEdge | AlignmentBaseline::TextAfterEdge => {
            DominantBaseline::TextAfterEdge
        }
        AlignmentBaseline::Ideographic => DominantBaseline::Ideographic,
        AlignmentBaseline::Alphabetic => DominantBaseline::Alphabetic,
        AlignmentBaseline::Hanging => DominantBaseline::Hanging,
        AlignmentBaseline::Mathematical => DominantBaseline::Mathematical,
    })
}

/// How far `baseline-shift` of an element moves its text down.
fn baseline_shift(span: &Span, metrics: Option<&FontMetrics>, pixels: f64) -> f64 {
    let half = || {
        let (ascent, descent) = metrics.map_or((0.0, 0.0), |m| line_extents(m, pixels as f32));
        f64::from(ascent + descent) / 2.0
    };
    match &span.style.rare().baseline_shift {
        BaselineShift::Sub => half(),
        BaselineShift::Super => -half(),
        BaselineShift::Length(length) => -finite(length.resolve(span.style.font_size)),
    }
}

/// The decoration lines of a fragment, in the space of its glyphs. `size` is its font size,
/// `pixels` are those of a user unit, and `screen` those of a CSS px.
///
/// Measured in Chrome 159 at many sizes: a line is a tenth of the font size thick;
/// an underline and an overline are a whole number of pixels from the baseline, and
/// the middle of a line through the text is at a third of the ascent. The gaps around the
/// glyphs are those of HTML text; `text-decoration-skip-ink`, `text-underline-offset` and
/// `text-underline-position` do not act. (Dotted, dashed and wavy lines are solid here.)
fn decorations(
    (block, shaped): (&TextBlock, &Shaped),
    fragment: &Fragment,
    (spot, size): (&Spot, f64),
    (pixels, screen): (f64, f64),
    left: &mut LinesLeft,
) -> Vec<DecorationLine> {
    let mut lines = Vec::new();
    if spot.width <= 0.0 || size <= 0.0 {
        return lines;
    }
    for line in [
        TextDecorationLine::UNDERLINE,
        TextDecorationLine::OVERLINE,
        TextDecorationLine::LINE_THROUGH,
    ] {
        // The lines of the elements outside are below.
        let first = lines.len();
        for (index, around) in block.around(fragment.span) {
            if !around.style.text_decoration_line.contains(line) || left.lines == 0 {
                continue;
            }
            left.lines -= 1;
            let thickness = match &around.style.rare().text_decoration_thickness {
                // A length is not scaled with the text.
                DecorationThickness::Length(length) => {
                    (finite(length.resolve(around.style.font_size)).max(0.0) * screen).round()
                }
                DecorationThickness::FromFont => (shaped.metrics.get(index as usize))
                    .map_or(0.0, |m| finite(m.underline_thickness) * pixels),
                DecorationThickness::Auto => size * pixels / 10.0,
            };
            let rows = decoration_rows((line, &around.style), spot.ascent * pixels, thickness);
            let gaps = if line == TextDecorationLine::LINE_THROUGH {
                Vec::new()
            } else {
                line_gaps((block, shaped), fragment, &rows, pixels, left)
            };
            let mut quads = Vec::new();
            for (top, bottom) in rows {
                for (from, to) in between(&gaps, (0.0, (spot.width * pixels) as f32)) {
                    let unit = |v: f32| (f64::from(v) / pixels) as f32;
                    let area =
                        Rect::new(unit(from), unit(top), unit(to - from), unit(bottom - top));
                    add_quad(&mut quads, &Matrix::IDENTITY, &area);
                }
            }
            if let Some(path) = SvgPath::from_segments(&quads) {
                lines.push(DecorationLine {
                    style: Arc::clone(&around.style),
                    path: Arc::new(path),
                    over: line == TextDecorationLine::LINE_THROUGH,
                });
            }
        }
        lines.get_mut(first..).unwrap_or_default().reverse();
    }
    lines
}

/// The tops and the bottoms of the decoration line `line` of an element with `style` (two for
/// `double`), in pixels below the baseline, as `ascent` and `thickness`.
fn decoration_rows(
    (line, style): (TextDecorationLine, &ComputedStyle),
    ascent: f64,
    thickness: f64,
) -> Vec<(f32, f32)> {
    let next = thickness + 1.0;
    let (top, next) = if line == TextDecorationLine::UNDERLINE {
        ((thickness / 2.0).ceil(), next)
    } else if line == TextDecorationLine::OVERLINE {
        (-ascent - thickness.floor(), -next)
    } else {
        (-ascent / 3.0 - thickness / 2.0, next.floor())
    };
    let row = |top: f64| (top as f32, (top + thickness) as f32);
    if thickness <= 0.0 {
        Vec::new()
    } else if style.text_decoration_style == TextDecorationStyle::Double {
        vec![row(top), row(top + next)]
    } else {
        vec![row(top)]
    }
}

/// The gaps of a line with the rows `rows` around the glyphs of `fragment`, in pixels from its
/// start, from left to right.
fn line_gaps(
    (block, shaped): (&TextBlock, &Shaped),
    fragment: &Fragment,
    rows: &[(f32, f32)],
    pixels: f64,
    left: &mut LinesLeft,
) -> Vec<(f32, f32)> {
    let mut gaps = Vec::new();
    let text = block.text.get(fragment.text.clone()).unwrap_or_default();
    let (Some(path), Some(&(first, end))) = (&fragment.path, rows.first()) else {
        return gaps;
    };
    let count = path.segments().len();
    if count > left.segments {
        return gaps;
    }
    let clusters = shaped.clusters.get(fragment.clusters.clone());
    let clusters = clusters.filter(|_| text.contains(is_ideograph));
    let clusters = clusters.unwrap_or_default();
    // Lines go through ideographs.
    let is_cut = |x: f32| {
        let at = clusters.partition_point(|c| c.end <= f64::from(x));
        let text = clusters.get(at).map(|c| c.text.clone());
        !(text.and_then(|t| block.text.get(t))).is_some_and(|t| t.contains(is_ideograph))
    };
    left.segments -= count;
    let top = rows.iter().map(|r| r.0).fold(f32::INFINITY, f32::min);
    let bottom = rows.iter().map(|r| r.1).fold(f32::NEG_INFINITY, f32::max);
    let space = (end - first).min(MAX_SPACE);
    let unit = |row: f32| (f64::from(row) / pixels) as f32;
    let band = (unit(top + 0.5), unit(bottom - 0.5));
    for contour in (path.segments()).chunk_by(|_, next| !matches!(next, PathSegment::MoveTo(_))) {
        let contour: Vec<OutlineSegment> = contour.iter().map(outline_segment).collect();
        let columns = columns_in_band(&contour, band);
        if let Some((from, to)) = columns.filter(|(from, to)| is_cut((from + to) / 2.0)) {
            let at = |x: f32| (f64::from(x) * pixels) as f32;
            gaps.push(((at(from) - space).round(), (at(to) + space).round()));
        }
    }
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    gaps
}

fn outline_segment(segment: &PathSegment) -> OutlineSegment {
    match *segment {
        PathSegment::MoveTo(p) => OutlineSegment::MoveTo(p.x, p.y),
        PathSegment::LineTo(p) => OutlineSegment::LineTo(p.x, p.y),
        PathSegment::QuadTo(c, p) => OutlineSegment::QuadTo(c.x, c.y, p.x, p.y),
        PathSegment::CubicTo(a, b, p) => OutlineSegment::CubicTo(a.x, a.y, b.x, b.y, p.x, p.y),
        PathSegment::Close => OutlineSegment::Close,
    }
}

/// Appends the image of the rectangle `r` under `matrix` to a path.
fn add_quad(out: &mut Vec<PathSegment>, matrix: &Matrix, r: &Rect) {
    let at = |x: f32, y: f32| matrix.apply(Point::new(x, y));
    out.extend([
        PathSegment::MoveTo(at(r.x, r.y)),
        PathSegment::LineTo(at(r.right(), r.y)),
        PathSegment::LineTo(at(r.right(), r.bottom())),
        PathSegment::LineTo(at(r.x, r.bottom())),
        PathSegment::Close,
    ]);
}

fn finite(v: f32) -> f64 {
    if v.is_finite() { f64::from(v) } else { 0.0 }
}
