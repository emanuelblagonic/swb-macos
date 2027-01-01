//! The lines of `text-decoration` (CSS Text Decoration 4 §2,
//! <https://drafts.csswg.org/css-text-decor-4/#line-decoration>): where they are, how thick
//! they are, and where they leave gaps around glyphs (ADR 0218). All rules are measured in
//! Chrome 159 on macOS.
//!
//! The lines are on whole device pixels. An underline belongs to the element that has the
//! decoration: it is straight under inner text of other sizes. An overline and a line through
//! the text follow each inner inline box.

use std::borrow::Cow;
use std::sync::Arc;

use swb_layout::decoration::{MAX_SPACE, between, is_ideograph};
use swb_layout::svg::{DrawPaint, PathSegment, StrokeStyle, SvgPath};
use swb_layout::{
    BoxContent, BoxFragment, DecorationBase, Fragment, Matrix, Point, Rect, TextFragment,
};
use swb_style::{
    ComputedStyle, DecorationThickness, FillRule, LengthPercentage, Rgba, StrokeLinecap,
    StrokeLinejoin, TextDecorationLine, TextDecorationSkipInk, TextDecorationStyle, UnderlinePlace,
};
use swb_text::FontContext;

use crate::display_list::DisplayItem;

/// The most waves of a part of a line; a part with more is straight.
const MAX_WAVES: f32 = 10_000.0;

/// How high a wave is, as a part of how far its control points are from the middle: the
/// extreme of `3 t (1 - t) (1 - 2 t)`.
const WAVE_HEIGHT: f32 = 0.288_675;

/// The number of lines that the next one is compared with.
const MAX_COMPARED: usize = 16;

/// The most lines of one place and color that are drawn over each other. (More change nothing:
/// only the ends of an opaque line are transparent.)
const MAX_COPIES: usize = 8;

/// The most lines of one kind at a text: those of its nearest ancestors.
const MAX_LINES: usize = 64;

/// The least share of a column that a line draws.
const LEAST_SHARE: f32 = 1.0 / 512.0;

/// What an inline box decides of the lines: its baseline in the coordinates of the list, and
/// what its font says.
#[derive(Clone, Copy)]
struct Place {
    baseline: f32,
    base: DecorationBase,
}

/// A text decoration that an element gives to its text.
#[derive(Clone)]
pub(super) struct Decoration {
    lines: TextDecorationLine,
    pub(super) color: Rgba,
    style: TextDecorationStyle,
    thickness: DecorationThickness,
    offset: Option<LengthPercentage>,
    place: UnderlinePlace,
    /// The font size that `auto` and percentages are of.
    font_size: f32,
    /// The inline box with the decoration; `None` for a block, whose lines are at the
    /// baselines of its lines of text.
    element: Option<Place>,
    /// The innermost inline box around the text.
    inner: Option<Place>,
}

/// The color of the lines of an element without `text-decoration-color`: that of the stroke of
/// its text, if it has one, or of the fill.
fn line_color(style: &ComputedStyle) -> Rgba {
    let stroke = style.text_stroke_color.resolve(style.color);
    if style.text_stroke_width > 0.0 && !stroke.is_transparent() {
        stroke
    } else {
        style.text_fill_color.resolve(style.color)
    }
}

/// The decorations of the content of `b`, which is at `rect`: those that come from its
/// ancestors, if `continues`, and its own. Decorations propagate to inline content and
/// in-flow blocks, but not into atomic inlines, floats or absolutely positioned boxes.
pub(super) fn child_decorations(
    b: &BoxFragment,
    rect: Rect,
    decorations: &[Decoration],
    continues: bool,
) -> Vec<Decoration> {
    let style = &b.style;
    let mut own = if continues {
        decorations.to_vec()
    } else {
        Vec::new()
    };
    let here = b.decoration_base.map(|base| Place {
        baseline: rect.y + base.baseline,
        base,
    });
    if !style.text_decoration_line.is_empty() {
        let inherited = style.rare_inherited();
        own.push(Decoration {
            lines: style.text_decoration_line,
            color: style.text_decoration_color.resolve(line_color(style)),
            style: style.text_decoration_style,
            thickness: style.rare().text_decoration_thickness.clone(),
            offset: inherited.text_underline_offset.clone(),
            place: inherited.text_underline_position.place,
            font_size: style.font_size,
            element: here,
            inner: None,
        });
    }
    for decoration in &mut own {
        decoration.inner = here;
        if !b.is_inline {
            decoration.element = None;
            decoration.font_size = style.font_size;
        }
    }
    own
}

/// The decorations of the child `index` of a box with `decorations` for its content. A block in
/// inline boxes is not inside their fragments: they are right before it ([`BoxContent`]'s
/// `GeometryOnly`), and their lines go through its text too.
pub(super) fn around_child<'a>(
    children: &[Fragment],
    index: usize,
    decorations: &'a [Decoration],
) -> Cow<'a, [Decoration]> {
    let is_block = matches!(children.get(index), Some(Fragment::Box(b)) if !b.is_inline);
    let before = children.get(..index).filter(|_| is_block).unwrap_or(&[]);
    let inline = |child: &&Fragment| match child {
        Fragment::Box(b) => b.is_inline && matches!(b.content, BoxContent::GeometryOnly),
        Fragment::Text(_) => false,
    };
    let count = before.iter().rev().take_while(inline).count();
    let mut all = Cow::Borrowed(decorations);
    for child in before.iter().skip(before.len() - count) {
        if let Fragment::Box(b) = child
            && !b.style.text_decoration_line.is_empty()
        {
            all = Cow::Owned(child_decorations(b, b.border_rect, &all, true));
        }
    }
    all
}

/// A line of a decoration in device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Band {
    /// Its top, and its thickness, before rounding.
    top: f32,
    thickness: f32,
    /// The number of rows of a solid line.
    rows: f32,
    /// From this line to the second one of a double line.
    second: f32,
    /// From the top of this line to the middle of a wave.
    wave: f32,
}

impl Band {
    /// The first row of a solid line.
    fn first_row(&self) -> f32 {
        (self.top + 0.5).floor()
    }
}

impl Decoration {
    /// True if it has the line `line`.
    pub(super) fn has(&self, line: TextDecorationLine) -> bool {
        self.lines.contains(line)
    }

    /// The line `line` for a text in a box with `root`, at `scale` device pixels for a CSS px.
    /// Baselines are on whole pixels, as those of the text.
    fn band(&self, line: TextDecorationLine, root: Place, scale: f32) -> Band {
        let element = self.element.unwrap_or(root);
        let inner = self.inner.unwrap_or(root);
        let size = self.font_size * scale;
        let (thickness, rows) = match &self.thickness {
            DecorationThickness::Auto => (size / 10.0, (size / 10.0).floor()),
            DecorationThickness::FromFont => {
                let thickness = element.base.thickness * scale;
                (thickness, thickness.floor())
            }
            DecorationThickness::Length(length) => {
                let thickness = (length.resolve(self.font_size) * scale).round().max(1.0);
                (thickness, thickness)
            }
        };
        let rows = rows.max(1.0);
        let baseline = |place: Place| (place.baseline * scale + 0.5).floor();
        let next = thickness + 1.0;
        let (top, second, wave) = if line == TextDecorationLine::UNDERLINE {
            let top = baseline(element) + self.underline_top(&element.base, thickness, scale);
            (top, next, next)
        } else {
            let text_top = baseline(inner) - inner.base.ascent * scale;
            if line == TextDecorationLine::OVERLINE {
                (text_top - rows, -next, -next)
            } else {
                // The ascent of the element decides how far below the top of the text it is.
                let middle = element.base.ascent * scale * 2.0 / 3.0;
                (text_top + middle - thickness / 2.0, next.floor(), 0.0)
            }
        };
        Band {
            top,
            thickness,
            rows,
            second,
            wave,
        }
    }

    /// From the baseline to the top of the underline, in device pixels.
    fn underline_top(&self, base: &DecorationBase, thickness: f32, scale: f32) -> f32 {
        let offset = (self.offset.as_ref()).map(|o| o.resolve(self.font_size) * scale);
        match self.place {
            UnderlinePlace::Auto => offset.unwrap_or_else(|| (thickness / 2.0).ceil()),
            UnderlinePlace::FromFont => base.underline * scale + offset.unwrap_or(0.0),
            UnderlinePlace::Under => (base.under * scale).floor() + 1.0 + offset.unwrap_or(0.0),
        }
    }
}

/// The fragments of one text on a line: the lines go through them as one.
#[derive(Clone, Copy)]
pub(super) struct Lined<'a> {
    /// The fragments whose glyphs make gaps.
    texts: &'a [Fragment],
    /// Where their coordinates start.
    origin: Point,
    /// The left and the right end of the whole text, in device pixels.
    ends: (f32, f32),
    /// The part of it to draw.
    part: (f32, f32),
    /// How far to move the lines, in device pixels: those of a shadow.
    shift: Point,
    /// Device pixels for a CSS px.
    scale: f32,
    /// The fonts, for the gaps.
    fonts: Option<&'a FontContext>,
}

/// The number of fragments at the start of `children` that are one text on one line. (Each
/// word is a fragment, and so is each part in another font.)
pub(super) fn text_length(children: &[Fragment]) -> usize {
    let texts = || {
        children.iter().map_while(|child| match child {
            Fragment::Text(t) => {
                Some(t).filter(|t| !t.ellipsized && t.symbol.is_none() && !t.glyphs.is_empty())
            }
            Fragment::Box(_) => None,
        })
    };
    let goes_on = |(before, t): &(&TextFragment, &TextFragment)| {
        t.node == before.node
            && Arc::ptr_eq(&t.style, &before.style)
            && t.rect.x >= before.rect.x
            && ((t.rect.y + t.line_top) - (before.rect.y + before.line_top)).abs() < 0.01
    };
    1 + texts().zip(texts().skip(1)).take_while(goes_on).count()
}

impl<'a> Lined<'a> {
    /// The text of the fragments `texts`.
    pub(super) fn new(
        texts: &'a [Fragment],
        origin: Point,
        scale: f32,
        fonts: Option<&'a FontContext>,
    ) -> Self {
        let x = |fragment: Option<&Fragment>, edge: fn(&Rect) -> f32| match fragment {
            Some(Fragment::Text(t)) => (origin.x + edge(&t.rect)) * scale,
            _ => 0.0,
        };
        let ends = (x(texts.first(), |r| r.x), x(texts.last(), Rect::right));
        Lined {
            texts,
            origin,
            ends,
            part: ends,
            shift: Point::default(),
            scale,
            fonts,
        }
    }

    /// Only the part between `from` and `to` (in the coordinates of the list), which is in
    /// the fragment `index`.
    pub(super) fn part(self, index: usize, from: f32, to: f32) -> Self {
        let near = index.saturating_sub(1)..self.texts.len().min(index + 2);
        Lined {
            texts: self.texts.get(near).unwrap_or(self.texts),
            part: (from * self.scale, to * self.scale),
            ..self
        }
    }

    /// The lines of a shadow: moved by `x` and `y` CSS px.
    pub(super) fn moved(self, x: f32, y: f32) -> Self {
        let shift = Point::new(x * self.scale, y * self.scale);
        Lined { shift, ..self }
    }

    /// The fragments with their baselines.
    pub(super) fn texts(&self) -> impl Iterator<Item = (&'a TextFragment, Point)> + use<'a> {
        let origin = self.origin;
        self.texts.iter().filter_map(move |child| match child {
            Fragment::Text(t) => {
                let rect = t.rect.translate(origin);
                Some((t, Point::new(rect.x, rect.y + t.baseline)))
            }
            Fragment::Box(_) => None,
        })
    }

    /// Adds the lines `line` of `decorations` to `out`, in their own colors or all in `color`.
    /// Lines all in one opaque color that cover each other are drawn once, others at most
    /// [`MAX_COPIES`] times (a text can have thousands of decorated ancestors).
    pub(super) fn draw(
        &self,
        line: TextDecorationLine,
        decorations: &[Decoration],
        color: Option<Rgba>,
        mut out: impl FnMut(DisplayItem),
    ) {
        let Some(Fragment::Text(text)) = self.texts.first() else {
            return;
        };
        let Some(base) = text.root else {
            return;
        };
        let baseline = self.origin.y + text.rect.y + base.baseline;
        let root = Place { baseline, base };
        let copies = if color.is_some_and(|c| c.a == 255) {
            1
        } else {
            MAX_COPIES
        };
        let mut drawn: Vec<(Band, TextDecorationStyle, Rgba)> = Vec::new();
        let mut gaps = Gaps::default();
        let lines = || decorations.iter().filter(|d| d.has(line));
        for decoration in lines().skip(lines().count().saturating_sub(MAX_LINES)) {
            let color = color.unwrap_or(decoration.color);
            if color.is_transparent() {
                continue;
            }
            let band = decoration.band(line, root, self.scale);
            if color.a == 255 {
                let drawing = (band, decoration.style, color);
                let near = drawn.iter().rev().take(MAX_COMPARED);
                if near.filter(|d| **d == drawing).count() >= copies {
                    continue;
                }
                drawn.push(drawing);
            }
            if let Some(pattern) = Pattern::new(decoration.style, &band, self.ends) {
                let gaps = gaps.of(self, line, pattern.rows(&band), band.thickness);
                self.draw_pattern(&pattern, gaps, color, &mut out);
                continue;
            }
            let first = band.first_row();
            let second = if decoration.style == TextDecorationStyle::Double {
                (band.top + band.second).round()
            } else {
                first
            };
            // Half a pixel at each side does not count.
            let rows = (first.min(second) + 0.5, first.max(second) + band.rows - 0.5);
            let gaps = gaps.of(self, line, rows, band.thickness);
            for (from, to) in between(gaps, self.part) {
                self.draw_solid((first, band.rows), (from, to), color, &mut out);
                if second != first {
                    self.draw_solid((second, band.rows), (from, to), color, &mut out);
                }
            }
        }
    }

    /// A rectangle in device pixels, moved by the shift, in the coordinates of the list.
    fn rect(&self, (from, to): (f32, f32), top: f32, rows: f32) -> Rect {
        let Point { x, y } = self.shift;
        let scale = self.scale;
        Rect::new(
            (from + x) / scale,
            (top + y) / scale,
            (to - from) / scale,
            rows / scale,
        )
    }

    /// From device pixels to the coordinates of the list, with the shift.
    fn list_matrix(&self) -> Matrix {
        let Point { x, y } = self.shift;
        let to_css = 1.0 / self.scale;
        Matrix::new(to_css, 0.0, 0.0, to_css, x * to_css, y * to_css)
    }

    /// Draws a part of a solid line from the row `top` on. A column of pixels that it covers
    /// in part gets a part of the color.
    fn draw_solid(
        &self,
        (top, rows): (f32, f32),
        (from, to): (f32, f32),
        color: Rgba,
        out: &mut impl FnMut(DisplayItem),
    ) {
        let is_whole = |v: f32| (v - v.round()).abs() < LEAST_SHARE;
        if !(is_whole(self.shift.x) && is_whole(self.shift.y)) {
            let area = Rect::new(from, top, to - from, rows);
            if let Some(path) = rect_path(area) {
                out(DisplayItem::FillPath {
                    path: Arc::new(path),
                    transform: self.list_matrix(),
                    paint: DrawPaint::Color(color),
                    rule: FillRule::NonZero,
                    anti_alias: true,
                });
            }
            return;
        }
        let whole = (from.ceil(), to.floor());
        let parts = if whole.0 > whole.1 {
            // Within one column.
            [
                ((to.floor(), from.ceil()), to - from),
                (whole, 0.0),
                (whole, 0.0),
            ]
        } else {
            [
                ((from.floor(), whole.0), whole.0 - from),
                (whole, if whole.0 < whole.1 { 1.0 } else { 0.0 }),
                ((whole.1, to.ceil()), to - whole.1),
            ]
        };
        for (columns, share) in parts {
            if share > LEAST_SHARE {
                out(DisplayItem::Rect {
                    rect: self.rect(columns, top, rows),
                    radii: [(0.0, 0.0); 4],
                    color: Rgba {
                        a: (f32::from(color.a) * share).round() as u8,
                        ..color
                    },
                });
            }
        }
    }

    /// Draws a dotted, dashed or wavy line.
    fn draw_pattern(
        &self,
        pattern: &Pattern,
        gaps: &[(f32, f32)],
        color: Rgba,
        out: &mut impl FnMut(DisplayItem),
    ) {
        for (from, to) in between(gaps, self.part) {
            let Some((path, offset)) = pattern.path((from, to)) else {
                continue;
            };
            let item = DisplayItem::StrokePath {
                path: Arc::new(path),
                transform: self.list_matrix(),
                paint: DrawPaint::Color(color),
                stroke: Arc::new(StrokeStyle {
                    dash_offset: offset,
                    ..pattern.stroke.clone()
                }),
                anti_alias: true,
            };
            if pattern.is_cut((from, to)) {
                let top = pattern.middle - pattern.reach;
                out(DisplayItem::PushClip(self.rect(
                    (from, to),
                    top,
                    2.0 * pattern.reach,
                )));
                out(item);
                out(DisplayItem::PopClip);
            } else {
                out(item);
            }
        }
    }

    /// The gaps of a line in the rows `rows` around the glyphs, in device pixels from left to
    /// right.
    fn gaps(&self, line: TextDecorationLine, rows: (f32, f32), thickness: f32) -> Vec<(f32, f32)> {
        let mut gaps = Vec::new();
        let Some(fonts) = self
            .fonts
            .filter(|_| line != TextDecorationLine::LINE_THROUGH)
        else {
            return gaps;
        };
        for text in self.texts {
            if let Fragment::Text(text) = text {
                self.text_gaps(text, fonts, rows, thickness.min(MAX_SPACE), &mut gaps);
            }
        }
        gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
        gaps
    }

    /// Adds the gaps around the glyphs of `text` that have ink between the rows `rows`, with
    /// `space` on both sides.
    fn text_gaps(
        &self,
        text: &TextFragment,
        fonts: &FontContext,
        rows: (f32, f32),
        space: f32,
        gaps: &mut Vec<(f32, f32)>,
    ) {
        let skips = text.style.rare_inherited().text_decoration_skip_ink;
        if skips == TextDecorationSkipInk::None || fonts.has_pictures(text.font) {
            return;
        }
        let scale = self.scale;
        let at = text.rect.translate(self.origin);
        let baseline = ((at.y + text.baseline) * scale + 0.5).floor();
        let size = text.font_size * scale;
        let mut is_wide = ideographs(text, skips);
        for glyph in text.glyphs.iter() {
            if is_wide() {
                continue;
            }
            let y = baseline + glyph.y * scale;
            let band = (rows.0 - y, rows.1 - y);
            if let Some((left, right)) = fonts.ink_in_band(text.font, glyph.id, size, band) {
                let x = (at.x + glyph.x) * scale;
                gaps.push(((x + left - space).round(), (x + right + space).round()));
            }
        }
    }
}

/// The gaps of the last line that was drawn: the next ancestor's line is often in the same rows.
#[derive(Default)]
struct Gaps {
    /// The rows and the thickness of that line.
    of: Option<((f32, f32), f32)>,
    gaps: Vec<(f32, f32)>,
}

impl Gaps {
    /// See [`Lined::gaps`].
    fn of(
        &mut self,
        text: &Lined<'_>,
        line: TextDecorationLine,
        rows: (f32, f32),
        thickness: f32,
    ) -> &[(f32, f32)] {
        if self.of != Some((rows, thickness)) {
            self.of = Some((rows, thickness));
            self.gaps = text.gaps(line, rows, thickness);
        }
        &self.gaps
    }
}

/// Tells for the glyphs of `text` in their order whether they are ideographs or the like:
/// lines go through them (`text-decoration-skip-ink: auto`).
fn ideographs(text: &TextFragment, skips: TextDecorationSkipInk) -> impl FnMut() -> bool {
    // (A font with ideographs has a glyph for each character, but for ligatures of its Latin
    // letters: then the first character decides.)
    let wide: Vec<bool> =
        if skips == TextDecorationSkipInk::Auto && text.text.contains(is_ideograph) {
            text.text.chars().map(is_ideograph).collect()
        } else {
            Vec::new()
        };
    let all = wide
        .iter()
        .copied()
        .find(|_| wide.len() != text.glyphs.len());
    let mut each = wide.into_iter();
    move || {
        let this = each.next().unwrap_or(false);
        all.unwrap_or(this)
    }
}

/// The outline of a rectangle.
fn rect_path(rect: Rect) -> Option<SvgPath> {
    SvgPath::from_segments(&[
        PathSegment::MoveTo(Point::new(rect.x, rect.y)),
        PathSegment::LineTo(Point::new(rect.right(), rect.y)),
        PathSegment::LineTo(Point::new(rect.right(), rect.bottom())),
        PathSegment::LineTo(Point::new(rect.x, rect.bottom())),
        PathSegment::Close,
    ])
}

/// A dotted, dashed or wavy line.
struct Pattern {
    /// Where it starts and ends.
    ends: (f32, f32),
    /// The row of its middle.
    middle: f32,
    /// The stroke; [`Pattern::path`] has the offset of its dashes.
    stroke: StrokeStyle,
    /// How far it can reach from its middle.
    reach: f32,
    /// What repeats, if the parts cannot start at any place.
    period: f32,
    /// How far the control points of the waves are from the middle, or 0.
    wave: f32,
}

impl Pattern {
    /// The line with `style` in `band` between `ends`; `None` for a solid or a double one.
    fn new(style: TextDecorationStyle, band: &Band, ends: (f32, f32)) -> Option<Pattern> {
        let Band { top, thickness, .. } = *band;
        let whole = thickness.round().max(1.0);
        let half = if whole % 2.0 == 1.0 { 0.5 } else { 0.0 };
        // They start and end at whole pixels; only waves go on to where the text ends.
        let (from, to) = (ends.0.floor(), ends.1.floor());
        let length = to - from;
        let mut pattern = Pattern {
            ends: (from, to),
            middle: (top + (thickness / 2.0).max(0.5)).floor() + half,
            stroke: StrokeStyle {
                width: thickness,
                cap: StrokeLinecap::Butt,
                join: StrokeLinejoin::Miter,
                miter_limit: 4.0,
                dashes: None,
                dash_offset: 0.0,
            },
            reach: thickness,
            period: 0.0,
            wave: 0.0,
        };
        let (on, off) = match style {
            TextDecorationStyle::Solid | TextDecorationStyle::Double => return None,
            TextDecorationStyle::Wavy => {
                pattern.ends = (from, ends.1);
                pattern.middle = (top + band.wave).round() + 0.5;
                pattern.period = 2.0 * (2.0 * thickness + 0.5).round() + 1.0;
                pattern.wave = 0.5 + (3.0 * thickness + 0.5).round();
                pattern.reach = pattern.wave + thickness;
                return Some(pattern);
            }
            TextDecorationStyle::Dotted if whole <= 3.0 => (whole, whole),
            TextDecorationStyle::Dotted => {
                // Round dots: dashes without a length, from the middle of the first to that of
                // the last.
                let gap = fitting_gap(length - whole, 0.0, 2.0 * whole);
                pattern.stroke.cap = StrokeLinecap::Round;
                pattern.period = gap;
                // The end is a bit behind the last one.
                pattern.ends = (from + whole / 2.0, to - whole / 2.0 + gap / 4.0);
                (0.0, gap)
            }
            TextDecorationStyle::Dashed if whole < 3.0 => {
                let on = 3.0 * whole;
                (on, fitting_gap(length, on, 2.0 * whole))
            }
            TextDecorationStyle::Dashed => {
                let on = 2.0 * whole;
                (on, fitting_gap(length, on, whole))
            }
        };
        pattern.stroke.dashes = Some(Arc::new([on, off]));
        Some(pattern)
    }

    /// The rows in which glyphs make gaps.
    fn rows(&self, band: &Band) -> (f32, f32) {
        if self.wave == 0.0 {
            let first = band.first_row();
            return (first + 0.5, first + band.rows - 0.5);
        }
        let height = WAVE_HEIGHT * self.wave + band.thickness / 2.0;
        (self.middle - height, self.middle + height)
    }

    /// True if the part between two columns needs a clip: waves end where the text ends, and
    /// dots can be cut in two.
    fn is_cut(&self, (from, to): (f32, f32)) -> bool {
        let half = self.stroke.width / 2.0;
        self.wave > 0.0
            || self.period > 0.0 && (from > self.ends.0 - half || to < self.ends.1 - half)
    }

    /// The path of the part between the columns `from` and `to`, and the offset of its
    /// dashes.
    fn path(&self, (from, to): (f32, f32)) -> Option<(SvgPath, f32)> {
        let (start, end) = self.ends;
        let y = self.middle;
        // Waves and round dots start where the whole line has one.
        let (first, last) = if self.period > 0.0 {
            let skipped = ((from - self.reach - start) / self.period).floor().max(0.0);
            (start + skipped * self.period, (to + self.reach).min(end))
        } else {
            (from.max(start), to.min(end))
        };
        if last <= first {
            return None;
        }
        let mut segments = vec![PathSegment::MoveTo(Point::new(first, y))];
        let count = ((last - first) / self.period).ceil();
        if self.wave == 0.0 || count > MAX_WAVES {
            segments.push(PathSegment::LineTo(Point::new(last, y)));
            return Some((SvgPath::from_segments(&segments)?, first - start));
        }
        let half = self.period / 2.0;
        for i in 0..count as u32 {
            let x = first + self.period * i as f32;
            segments.push(PathSegment::CubicTo(
                Point::new(x + half, y + self.wave),
                Point::new(x + half, y - self.wave),
                Point::new(x + self.period, y),
            ));
        }
        Some((SvgPath::from_segments(&segments)?, 0.0))
    }
}

/// The gap nearest to `gap` with which dashes of the length `dash` start and end a line.
fn fitting_gap(length: f32, dash: f32, gap: f32) -> f32 {
    let fewer = ((length + gap) / (dash + gap)).floor().max(1.0);
    let with = |count: f32| (length - count * dash) / (count - 1.0);
    let (wide, narrow) = (with(fewer), with(fewer + 1.0));
    if fewer >= 2.0 && (narrow <= 0.0 || (wide - gap).abs() < (narrow - gap).abs()) {
        wide
    } else if narrow > 0.0 {
        narrow
    } else {
        gap
    }
}
