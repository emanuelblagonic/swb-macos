//! Rasterization of the path items of inline SVG (ADR 0023) with tiny-skia,
//! within a work budget per strip.
//!
//! The estimate uses the weights of `crate::path_cost` (the cost model that
//! the estimate for SVG images shares, measured with tiny-skia): a fixed
//! cost per path and per segment,
//! the device pixels that the path's bounds cover inside the visible area (for
//! a stroke at most those along the path), a
//! cost per dash, and the cost of the edges (`crate::path_cost::edges`: the rows
//! that they cross and the pairs of edges whose boxes overlap, so a dense
//! path takes time in proportion to the square of its segments; a stroke of
//! one pixel or less takes time in proportion to its length), and for an
//! anti-aliased fill the groups of spans narrower than a pixel
//! (`crate::path_cost::spans`).
//!
//! Opaque and translucent pixels cost the same: tiny-skia's anti-aliased
//! path fill takes 2.6 ns per pixel of either, measured on the hostile-page
//! machine (release build, 100 and 200 viewport-size rects, circles, rotated
//! rects and wide strokes: 1.5 to 2.7 ms per 1280 x 800 viewport). The
//! weight for opaque pixels in `crate::path_cost` (1 unit, about 0.3 ns,
//! rounded up from 0.125 ns measured) is for resvg's cached rendering of
//! images and is too low here.
//!
//! SVG images are rendered once into a cache at a resolution that their
//! estimate allows. Inline paths are drawn directly for every frame, so a
//! path whose work does not fit into the rest of the strip's budget is not
//! drawn instead. A stroke with more than [`MAX_DASHES`] dashes is drawn
//! solid.

use std::sync::Arc;

use swb_layout::bezier::at_f32;
use swb_layout::svg::{DrawPaint, StrokeStyle, SvgPath};
use swb_layout::{Matrix, Point, Rect};
use swb_style::{FillRule, StrokeLinecap, StrokeLinejoin};
use swb_text::Glyphs;
use tiny_skia::{LineCap, LineJoin, Path, PathBuilder, Stroke, StrokeDash, Transform};

use super::{
    ImageSource, LayerKind, NewLayer, REGION_SLACK, Rasterizer, SvgClipLayer, cull, far, svg_paint,
};
use crate::display_list::{DisplayItem, path_bounds, stroke_extent};
use crate::path_cost::edges::{Draw, EdgeSweep, Segment, flat_steps};
use crate::path_cost::spans::{self, Rule};
use crate::path_cost::{BLEND, DASH, MAX_DASHES, PATH, SEGMENT, dash_outline, outline_charge};

/// The path work of one strip (the default of `Budget::max_path_work`),
/// in the units of `crate::path_cost` (about 0.3 ns each): about 0.6 s.
/// The 459 icon paths of Ars Technica need about 0.1 % of it.
pub(super) const MAX_PATH_WORK: f64 = 2.0e9;

/// The segments of the outline of a stroke per segment of its path.
const STROKE_SEGMENTS: f64 = 4.0;

/// How tiny-skia scan-converts a path: what the work of the edges depends
/// on.
#[derive(Clone, Copy, Debug)]
pub(super) struct Scan {
    /// Whether the edges are anti-aliased.
    pub(super) anti_alias: bool,
    /// The fill rule of a fill (the spans of an anti-aliased fill have a
    /// cost of their own, `crate::path_cost::spans`).
    rule: Option<Rule>,
    /// The width of the stroke, in path units, if the path is stroked (its
    /// outline has more edges).
    stroke_width: Option<f32>,
    /// How far the outline reaches beyond the points of the path, in path
    /// units.
    pub(super) grow: f32,
}

impl Scan {
    /// A fill with `rule`.
    pub(super) fn fill(anti_alias: bool, rule: FillRule) -> Scan {
        Scan {
            anti_alias,
            rule: Some(rule.into()),
            stroke_width: None,
            grow: 0.0,
        }
    }

    /// A stroke of `width` whose outline reaches `grow` beyond the path.
    fn stroke(anti_alias: bool, width: f32, grow: f32) -> Scan {
        Scan {
            anti_alias,
            rule: None,
            stroke_width: Some(width),
            grow,
        }
    }
}

impl Scan {
    /// The pixels that a path with `device` can draw of the `visible` ones inside its
    /// bounds. A stroke draws only along the path: a thin line across the page has large
    /// bounds and few pixels.
    fn pixels(&self, path: &SvgPath, device: &Matrix, visible: Rect) -> f64 {
        let inside = f64::from(visible.width) * f64::from(visible.height);
        if self.stroke_width.is_none() {
            return inside;
        }
        let stretch = f64::from(matrix_stretch(device));
        let across = 2.0 * f64::from(self.grow) * stretch;
        // Each segment has an end that reaches over its points, and an edge a pixel more.
        let along = f64::from(path.length_bound()) * stretch;
        let along = along + path.segments().len() as f64 * (across + 2.0);
        // (`min` ignores NaN.)
        (along * (across + 2.0)).min(inside)
    }
}

/// The work of a stroke of `path` but for its pixels and its edges, and its dashes; the
/// latter are an error if they are too many.
fn stroke_work(path: &SvgPath, stroke: &StrokeStyle) -> (f64, Result<Option<StrokeDash>, TooMany>) {
    let work = SEGMENT * (STROKE_SEGMENTS - 1.0) * path.segments().len() as f64;
    let Some(dashes) = &stroke.dashes else {
        return (work, Ok(None));
    };
    let period: f32 = dashes.iter().sum();
    let count = path.length_bound() / period * dashes.len() as f32;
    if !(count.is_finite() && count <= MAX_DASHES) {
        return (work, Err(TooMany));
    }
    let dash = StrokeDash::new(dashes.to_vec(), stroke.dash_offset);
    (work + DASH * f64::from(count), Ok(dash))
}

/// A stroke has more than [`MAX_DASHES`] dashes.
struct TooMany;

/// The work of the fill or the stroke `item` but for its pixels, and the number of these, if
/// `device` maps its coordinates to a target whose `area` is visible: what the rasterizer
/// charges. Stops counting when the work is more than `room`.
pub(crate) fn outline_work(
    item: &DisplayItem,
    device: &Matrix,
    area: Rect,
    room: f64,
) -> (f64, f64) {
    let (path, device, stroke, scan) = match item {
        DisplayItem::FillPath {
            path,
            transform,
            rule,
            anti_alias,
            ..
        } => {
            let scan = Scan::fill(*anti_alias, *rule);
            (path, device.multiply(transform), None, scan)
        }
        DisplayItem::StrokePath {
            path,
            transform,
            stroke,
            anti_alias,
            ..
        } => {
            let scan = Scan::stroke(*anti_alias, stroke.width, stroke_extent(stroke));
            (path, device.multiply(transform), Some(stroke), scan)
        }
        _ => return (0.0, 0.0),
    };
    let seen = PATH + outline_charge(path.segments().len());
    let bounds = path_bounds(path, &device, scan.grow);
    let Some(visible) = area.intersection(&bounds).filter(|_| seen <= room) else {
        return (seen, 0.0);
    };
    let window = (
        (visible.y, visible.y + visible.height),
        (visible.x, visible.x + visible.width),
    );
    let mut work = seen + edge_work(path, &device, window, scan, room - seen);
    if let Some(stroke) = stroke {
        let (more, dash) = stroke_work(path, stroke);
        work += more;
        if let (Ok(Some(dash)), true) = (dash, work <= room)
            && let Some(path) = skia_path(path)
        {
            work += dashed_span_work(&path, (stroke, &dash), &device, visible, room - work);
        }
    }
    (work, scan.pixels(path, &device, visible))
}

impl Rasterizer<'_> {
    /// Draws an item of inline SVG content: a fill, a stroke, or the start
    /// of a clip group.
    pub(super) fn svg_item(
        &mut self,
        item: &DisplayItem,
        fonts: &Glyphs<'_>,
        images: &dyn ImageSource,
    ) {
        match item {
            DisplayItem::FillPath {
                path,
                transform,
                paint,
                rule,
                anti_alias,
            } => {
                let paint = (paint, *anti_alias);
                self.fill_svg_path(path, transform, paint, *rule, (fonts, images));
            }
            DisplayItem::StrokePath {
                path,
                transform,
                paint,
                stroke,
                anti_alias,
            } => {
                let paint = (paint, *anti_alias);
                self.stroke_svg_path(path, transform, paint, stroke, (fonts, images));
            }
            DisplayItem::PushSvgClip {
                clip,
                transform,
                bounds,
                rect_fallback,
                backdrop_root,
            } => {
                let kind = LayerKind::SvgClip(SvgClipLayer {
                    clip: Arc::clone(clip),
                    transform: *transform,
                    rect_fallback: *rect_fallback,
                    backdrop_root: *backdrop_root,
                });
                self.push_layer(NewLayer::new(*bounds, kind));
            }
            _ => {}
        }
    }

    /// Fills `path` (drawn with `transform`, list coordinates).
    pub(super) fn fill_svg_path(
        &mut self,
        path: &SvgPath,
        transform: &Matrix,
        (paint, anti_alias): (&DrawPaint, bool),
        rule: FillRule,
        (fonts, images): (&Glyphs<'_>, &dyn ImageSource),
    ) {
        let Some((device, bounds, work)) =
            self.plan_path(path, transform, paint, Scan::fill(anti_alias, rule))
        else {
            return;
        };
        // A fill without area draws nothing (and tiny-skia logs a warning).
        let area = device.map_rect(&path.bounds());
        if area.width < 1e-6 || area.height < 1e-6 {
            return;
        }
        if !self.path_work_fits(work) {
            return;
        }
        if self.outside_region(path, &device, bounds, cull::Shape::Fill(rule)) {
            return;
        }
        let rule = skia_rule(rule);
        let Some(paint) = self.path_paint(paint, &device, fonts, images) else {
            return;
        };
        if !anti_alias {
            // Without anti-aliasing, a pixel is in if its center is
            // inside the outline (what Chromium does: a circle covers
            // exactly the pixels whose centers are inside). tiny-skia
            // cuts curves coarsely in this mode and loses edge pixels, so
            // the curves are cut into lines here.
            let Some(flat) = flat_device_path(path, &device) else {
                return;
            };
            let Some(paint) = paint.paint(&device, anti_alias) else {
                return;
            };
            self.draw(bounds, |p, t, m| {
                cull::count_drawn();
                far::fill_path(p, &flat, &paint, rule, t, m);
            });
            return;
        }
        let Some(sk_path) = skia_path(path) else {
            return;
        };
        let Some(paint) = paint.paint(&Matrix::IDENTITY, anti_alias) else {
            return;
        };
        let ts = skia_transform(&device);
        self.draw(bounds, |p, t, m| {
            cull::count_drawn();
            far::fill_path(p, &sk_path, &paint, rule, t.pre_concat(ts), m);
        });
    }

    /// True if a raster of parts can skip the path: its outline (with
    /// `shape`) touches no part of the region inside `bounds` (see
    /// [`cull`]). Always false for a raster of everything.
    fn outside_region(
        &self,
        path: &SvgPath,
        device: &Matrix,
        bounds: Rect,
        shape: cull::Shape,
    ) -> bool {
        let Some(region) = &self.region else {
            return false;
        };
        if path.segments().len() > cull::MAX_SEGMENTS {
            return false;
        }
        let pieces = region.pieces(bounds.outset(REGION_SLACK));
        let skip = cull::misses(device_segments(path, device), &pieces, shape);
        if skip {
            cull::count_culled();
        }
        skip
    }

    /// Strokes `path` (drawn with `transform`, list coordinates).
    pub(super) fn stroke_svg_path(
        &mut self,
        path: &SvgPath,
        transform: &Matrix,
        (paint, anti_alias): (&DrawPaint, bool),
        stroke: &StrokeStyle,
        (fonts, images): (&Glyphs<'_>, &dyn ImageSource),
    ) {
        let scan = Scan::stroke(anti_alias, stroke.width, stroke_extent(stroke));
        let Some((device, bounds, mut work)) = self.plan_path(path, transform, paint, scan) else {
            return;
        };
        let (more, dash) = stroke_work(path, stroke);
        work += more;
        let dash = dash.unwrap_or_else(|TooMany| {
            self.budget.skipped.dashes = true;
            None
        });
        if !self.path_work_fits(work) {
            return;
        }
        let Some(sk_path) = skia_path(path) else {
            return;
        };
        if let Some(dash) = &dash {
            // The dashes are separate shapes: charge the spans of the
            // outline, and the work of making it.
            let window = self.visible_area().and_then(|v| v.intersection(&bounds));
            let room = self.budget.max_path_work - self.budget.path_work;
            let extra =
                window.map(|v| dashed_span_work(&sk_path, (stroke, dash), &device, v, room));
            if !self.path_work_fits(extra.unwrap_or(0.0)) {
                return;
            }
        }
        let scale = matrix_scale(&device);
        // The stroke (also with dashes, caps and joins) stays within
        // `scan.grow` of the path in path units, so within `scan.grow`
        // times the largest stretch of the transform in device px.
        let shape = cull::Shape::Stroke {
            reach: scan.grow * matrix_stretch(&device),
        };
        if self.outside_region(path, &device, bounds, shape) {
            return;
        }
        let Some(paint) = self.path_paint(paint, &device, fonts, images) else {
            return;
        };
        let Some(paint) = paint.paint(&Matrix::IDENTITY, anti_alias) else {
            return;
        };
        let ts = skia_transform(&device);
        // A stroke wider than a pixel is made with finer offset curves than
        // tiny-skia's own (see [`STROKE_RESOLUTION`]); a hairline is left to
        // tiny-skia.
        let outline = (stroke.width * scale > 1.0)
            .then(|| stroke_outline(&sk_path, dash.as_ref(), stroke, scale))
            .flatten();
        if let Some(outline) = outline {
            self.draw(bounds, |p, t, m| {
                cull::count_drawn();
                far::fill_path(
                    p,
                    &outline,
                    &paint,
                    tiny_skia::FillRule::Winding,
                    t.pre_concat(ts),
                    m,
                );
            });
            return;
        }
        let sk_stroke = skia_stroke(stroke, dash);
        self.draw(bounds, |p, t, m| {
            cull::count_drawn();
            far::stroke_path(p, &sk_path, &paint, &sk_stroke, t.pre_concat(ts), m);
        });
    }

    /// The transform from the path to target device px, the device bounds
    /// of what the path draws (with `scan.grow` around its points, in path
    /// units), and the work of a fill; `None` if nothing is visible, the
    /// geometry is not finite or the work does not fit. The cost of looking
    /// at the segments is charged at once, also for a path that does not
    /// fit, so that many references to a path that is too expensive cannot
    /// repeat the estimate for free.
    fn plan_path(
        &mut self,
        path: &SvgPath,
        transform: &Matrix,
        paint: &DrawPaint,
        scan: Scan,
    ) -> Option<(Matrix, Rect, f64)> {
        if svg_paint::is_transparent(paint) {
            return None;
        }
        let device = self.device_matrix(transform);
        if !device.is_finite() {
            return None;
        }
        let bounds = path_bounds(path, &device, scan.grow);
        if ![bounds.x, bounds.y, bounds.width, bounds.height]
            .iter()
            .all(|v| v.is_finite())
        {
            return None;
        }
        let visible = self.visible_area()?.intersection(&bounds)?;
        let rows = (visible.y, visible.y + visible.height);
        let columns = (visible.x, visible.x + visible.width);
        let work = self.fill_work(path, &device, visible, (rows, columns), scan)?;
        let pixels = scan.pixels(path, &device, visible);
        let shading = BLEND * pixels * (svg_paint::pixel_work(paint) - 1.0);
        Some((device, bounds, work + shading))
    }

    /// The work of a path with `visible` device px of area (its bounds
    /// inside the visible area), whose edges are counted inside the `rows`
    /// and `columns` of the target: the path, its pixels and the edges. The
    /// cost of looking at the segments is charged at once, also for a path
    /// that does not fit, so that many references to a path that is too
    /// expensive cannot repeat the estimate for free; `None` if even that
    /// does not fit. The rest is returned, not charged.
    pub(super) fn fill_work(
        &mut self,
        path: &SvgPath,
        device: &Matrix,
        visible: Rect,
        window: ((f32, f32), (f32, f32)),
        scan: Scan,
    ) -> Option<f64> {
        let pixels = scan.pixels(path, device, visible);
        if !self.path_work_fits(outline_charge(path.segments().len())) {
            return None;
        }
        let base = PATH + BLEND * pixels;
        let room = self.budget.max_path_work - self.budget.path_work - base;
        let edges = edge_work(path, device, window, scan, room);
        Some(base + edges)
    }

    /// The matrix from list coordinates through `m` to target device px.
    pub(super) fn device_matrix(&self, m: &Matrix) -> Matrix {
        let s = self.params.scale;
        let origin = self.to_device_point(Point::default());
        let to_device = Matrix::new(s, 0.0, 0.0, s, origin.x, origin.y);
        to_device.multiply(m)
    }

    /// True if `work` fits into the rest of the path budget of the strip
    /// (and charges it). A path that does not fit is not drawn.
    pub(super) fn path_work_fits(&mut self, work: f64) -> bool {
        let total = self.budget.path_work + work;
        if total.is_nan() || total > self.budget.max_path_work {
            self.budget.skipped.paths = true;
            return false;
        }
        self.budget.path_work = total;
        if let Some(log) = &mut self.budget.path_log {
            log.push(work);
        }
        true
    }
}

/// The work of tiny-skia's scan conversion of `path` drawn with `device`,
/// inside the `rows` and `columns` of the target: the edges' rows and the
/// pairs of edges whose boxes overlap (see [`crate::path_cost::edges`]), and for
/// an anti-aliased fill the spans narrower than a pixel
/// ([`crate::path_cost::spans`]). Linear in the number of segments. The spans are
/// counted only if the count fits into `room` (the rest of the budget).
pub(super) fn edge_work(
    path: &SvgPath,
    device: &Matrix,
    (rows, columns): ((f32, f32), (f32, f32)),
    scan: Scan,
    room: f64,
) -> f64 {
    use swb_layout::svg::PathSegment as S;
    let scale = matrix_scale(device);
    // A stroke of one device pixel or less is a hairline: it has no outline.
    let draw = match scan.stroke_width {
        None => Draw::Fill,
        Some(width) if width * scale <= 1.0 => Draw::Hairline,
        Some(_) => Draw::Stroke,
    };
    let grow = if draw == Draw::Hairline {
        0.0
    } else {
        scan.grow * scale
    };
    let mut sweep = EdgeSweep::new(rows, columns, grow, path.segments().len() + 1);
    let point = |p: Point| {
        let q = device.apply(p);
        (q.x, q.y)
    };
    let segments = || {
        path.segments().iter().map(move |segment| match *segment {
            S::MoveTo(p) => Segment::Move(point(p)),
            S::LineTo(p) => Segment::Line(point(p)),
            S::QuadTo(c, p) => Segment::Quad(point(c), point(p)),
            S::CubicTo(c1, c2, p) => Segment::Cubic(point(c1), point(c2), point(p)),
            S::Close => Segment::Close,
        })
    };
    sweep.path(segments(), draw == Draw::Fill);
    let edges = sweep.finish();
    let work = edges.work(scan.anti_alias, draw).total();
    match scan.rule {
        // Without anti-aliasing, the spans cost nothing extra (measured).
        Some(rule) if scan.anti_alias => {
            let room = room - work;
            work + spans::device_work(&edges, (rows, columns), rule, room, segments)
        }
        _ => work,
    }
}

/// The stroke parameters of tiny-skia for `stroke` (with `dash`).
fn skia_stroke(stroke: &StrokeStyle, dash: Option<StrokeDash>) -> Stroke {
    Stroke {
        width: stroke.width,
        miter_limit: stroke.miter_limit,
        line_cap: match stroke.cap {
            StrokeLinecap::Butt => LineCap::Butt,
            StrokeLinecap::Round => LineCap::Round,
            StrokeLinecap::Square => LineCap::Square,
        },
        line_join: match stroke.join {
            StrokeLinejoin::Miter => LineJoin::Miter,
            StrokeLinejoin::Round => LineJoin::Round,
            StrokeLinejoin::Bevel => LineJoin::Bevel,
        },
        dash,
    }
}

/// The lowest resolution scale for the offset curves of a stroke. tiny-skia
/// uses the scale of the transform (1 at the usual size), which approximates
/// the offset curves with an error of up to a quarter pixel: a ring of
/// radius 85 and width 3.5 had 3 % less ink than the exact one (Chromium
/// 0.5 % less). With at least 4 the error is 0.06 % (measured,
/// `tools/probes/svg-dash.json`, the clock's rings). A larger scale of the
/// transform is used as it is, with no upper limit, so that a small
/// `viewBox` drawn large keeps the detail that tiny-skia gives it. The
/// dashes are cut at the scale of the transform: a finer measure of the
/// curves moves the ends of the dashes away from Chromium's, which measures
/// coarsely too (a circle of radius 110 is 0.1 % shorter).
const STROKE_RESOLUTION: f32 = 4.0;

/// The outline of the stroke of `path` (with `dash`), made as tiny-skia
/// makes it but with the offset curves at the scale of the transform or
/// [`STROKE_RESOLUTION`] if that is larger. `scale` is the largest scale of
/// the transform. `None` if tiny-skia rejects the stroke.
fn stroke_outline(
    path: &Path,
    dash: Option<&StrokeDash>,
    stroke: &StrokeStyle,
    scale: f32,
) -> Option<Path> {
    let measure = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let detail = measure.max(STROKE_RESOLUTION);
    let plain = skia_stroke(stroke, None);
    match dash {
        Some(dash) => path.dash(dash, measure)?.stroke(&plain, detail),
        None => path.stroke(&plain, detail),
    }
}

/// The largest scale of `device`, to turn path units into device px.
fn matrix_scale(device: &Matrix) -> f32 {
    device.a.hypot(device.b).max(device.c.hypot(device.d))
}

/// The largest stretch of `device` (its largest singular value): no
/// distance of path units grows by more than this factor in device px.
/// Under a shear, or a rotation with a non-uniform scale, it is up to
/// sqrt(2) times [`matrix_scale`]. For the matrix with the columns (a, b)
/// and (c, d), it is |(a + d, b - c)| / 2 + |(a - d, b + c)| / 2.
fn matrix_stretch(device: &Matrix) -> f32 {
    f32::midpoint(
        (device.a + device.d).hypot(device.b - device.c),
        (device.a - device.d).hypot(device.b + device.c),
    )
}

/// The work of the dashes of a stroke as separate spans: the dashes of
/// `path` are made into the outline of the stroke (as tiny-skia does when
/// it draws), and the outline is charged as a non-zero fill, with the work
/// of making it. Dashes are the one way that a stroke of more than one
/// pixel has spans narrower than a pixel (measured: parallel strokes
/// wider than a pixel, with gaps of 0.15 px, 800 to 900 of them, take
/// 40 ms; a dashed line 780 wide with dashes of 0.2 px, 6 s). A hairline
/// has no outline and is not charged. `window` is the visible part of the
/// stroke in device px; the result is infinite if it does not fit into
/// `room`.
fn dashed_span_work(
    path: &Path,
    (stroke, dash): (&StrokeStyle, &StrokeDash),
    device: &Matrix,
    window: Rect,
    room: f64,
) -> f64 {
    let scale = matrix_scale(device);
    if stroke.width * scale <= 1.0 {
        return 0.0;
    }
    // The curves of the outline do not need more detail than this.
    let outline = dash_outline(path, dash, &skia_stroke(stroke, None), scale);
    let Some(outline) = outline else {
        return 0.0;
    };
    let made = outline_charge(outline.len());
    if made > room {
        return f64::INFINITY;
    }
    let point = |p: tiny_skia::Point| {
        let q = device.apply(Point { x: p.x, y: p.y });
        (q.x, q.y)
    };
    let segments = || {
        outline
            .segments()
            .map(move |segment| Segment::from_skia(segment, point))
    };
    let rows = (window.y, window.y + window.height);
    let columns = (window.x, window.x + window.width);
    let mut sweep = EdgeSweep::new(rows, columns, 0.0, outline.len() + 1);
    sweep.path(segments(), true);
    let edges = sweep.finish();
    made + spans::device_work(
        &edges,
        (rows, columns),
        Rule::NonZero,
        room - made,
        segments,
    )
}

/// The path as a tiny-skia path, or `None` if tiny-skia rejects it.
pub(super) fn skia_path(path: &SvgPath) -> Option<Path> {
    use swb_layout::svg::PathSegment as S;
    let mut pb = PathBuilder::with_capacity(path.segments().len(), path.segments().len() * 3);
    for segment in path.segments() {
        match *segment {
            S::MoveTo(p) => pb.move_to(p.x, p.y),
            S::LineTo(p) => pb.line_to(p.x, p.y),
            S::QuadTo(c, p) => pb.quad_to(c.x, c.y, p.x, p.y),
            S::CubicTo(c1, c2, p) => pb.cubic_to(c1.x, c1.y, c2.x, c2.y, p.x, p.y),
            S::Close => pb.close(),
        }
    }
    pb.finish()
}

/// The path in device px (`device` maps its coordinates there), with each
/// curve cut into lines a pixel or less long (see [`flat_steps`]).
fn flat_device_path(path: &SvgPath, device: &Matrix) -> Option<Path> {
    use swb_layout::svg::PathSegment as S;
    let mut pb = PathBuilder::with_capacity(path.segments().len() * 4, path.segments().len() * 8);
    let mut current = Point::default();
    let steps = |points: &[Point]| {
        let mut xy = [(0.0, 0.0); 4];
        for (slot, p) in xy.iter_mut().zip(points) {
            *slot = (p.x, p.y);
        }
        flat_steps(&xy[..points.len().min(4)])
    };
    for segment in path.segments() {
        match *segment {
            S::MoveTo(p) => {
                current = device.apply(p);
                pb.move_to(current.x, current.y);
            }
            S::LineTo(p) => {
                current = device.apply(p);
                pb.line_to(current.x, current.y);
            }
            S::QuadTo(c, p) => {
                let (c, p) = (device.apply(c), device.apply(p));
                let n = steps(&[current, c, p]);
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    pb.line_to(
                        at_f32(&[current.x, c.x, p.x], t),
                        at_f32(&[current.y, c.y, p.y], t),
                    );
                }
                current = p;
            }
            S::CubicTo(c1, c2, p) => {
                let (c1, c2, p) = (device.apply(c1), device.apply(c2), device.apply(p));
                let n = steps(&[current, c1, c2, p]);
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    pb.line_to(
                        at_f32(&[current.x, c1.x, c2.x, p.x], t),
                        at_f32(&[current.y, c1.y, c2.y, p.y], t),
                    );
                }
                current = p;
            }
            S::Close => pb.close(),
        }
    }
    pb.finish()
}

/// The segments of `path` in device px.
fn device_segments<'a>(
    path: &'a SvgPath,
    device: &'a Matrix,
) -> impl Iterator<Item = Segment> + 'a {
    use swb_layout::svg::PathSegment as S;
    let point = move |p: Point| {
        let q = device.apply(p);
        (q.x, q.y)
    };
    path.segments().iter().map(move |segment| match *segment {
        S::MoveTo(p) => Segment::Move(point(p)),
        S::LineTo(p) => Segment::Line(point(p)),
        S::QuadTo(c, p) => Segment::Quad(point(c), point(p)),
        S::CubicTo(c1, c2, p) => Segment::Cubic(point(c1), point(c2), point(p)),
        S::Close => Segment::Close,
    })
}

/// The tiny-skia fill rule.
pub(super) fn skia_rule(rule: FillRule) -> tiny_skia::FillRule {
    match rule {
        FillRule::NonZero => tiny_skia::FillRule::Winding,
        FillRule::EvenOdd => tiny_skia::FillRule::EvenOdd,
    }
}

pub(super) fn skia_transform(m: &Matrix) -> Transform {
    Transform::from_row(m.a, m.b, m.c, m.d, m.e, m.f)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The largest distance, in device px at `scale`, between the middle
    /// of a segment of the outline and the nearer edge of the exact ring
    /// (radius `r`, width `w`, centered at the origin).
    fn ring_error(outline: &Path, radius: f32, width: f32, scale: f32) -> f32 {
        let off_ring = |px: f32, py: f32| {
            let dist = px.hypot(py);
            let outer = (dist - (radius + width / 2.0)).abs();
            let inner = (dist - (radius - width / 2.0)).abs();
            outer.min(inner)
        };
        // The point at t = 0.5 of a quadratic and of a cubic Bézier.
        let quad_mid = |p0: f32, c: f32, p1: f32| 0.25 * p0 + 0.5 * c + 0.25 * p1;
        let cubic_mid =
            |p0: f32, c1: f32, c2: f32, p1: f32| 0.125 * p0 + 0.375 * c1 + 0.375 * c2 + 0.125 * p1;
        let mut cur = tiny_skia::Point::zero();
        let mut worst = 0.0f32;
        for segment in outline.segments() {
            use tiny_skia::PathSegment as Seg;
            let (mid, end) = match segment {
                Seg::MoveTo(to) => (None, Some(to)),
                Seg::LineTo(to) => (
                    Some((f32::midpoint(cur.x, to.x), f32::midpoint(cur.y, to.y))),
                    Some(to),
                ),
                Seg::QuadTo(ctrl, to) => (
                    Some((quad_mid(cur.x, ctrl.x, to.x), quad_mid(cur.y, ctrl.y, to.y))),
                    Some(to),
                ),
                Seg::CubicTo(c1, c2, to) => (
                    Some((
                        cubic_mid(cur.x, c1.x, c2.x, to.x),
                        cubic_mid(cur.y, c1.y, c2.y, to.y),
                    )),
                    Some(to),
                ),
                Seg::Close => (None, None),
            };
            if let Some((mx, my)) = mid {
                worst = worst.max(off_ring(mx, my));
            }
            if let Some(to) = end {
                cur = to;
            }
        }
        worst * scale
    }

    /// A circle of four cubic Béziers (about 0.03 % of `r` from the exact
    /// circle at most), so that the test measures the stroke and not the
    /// circle: `PathBuilder::from_circle` approximates the circle with a
    /// tolerance in path units, which is coarse for a small circle drawn
    /// large.
    fn circle(r: f32) -> Path {
        let k = 0.552_284_8 * r;
        let mut b = PathBuilder::new();
        b.move_to(r, 0.0);
        b.cubic_to(r, k, k, r, 0.0, r);
        b.cubic_to(-k, r, -r, k, -r, 0.0);
        b.cubic_to(-r, -k, -k, -r, 0.0, -r);
        b.cubic_to(k, -r, r, -k, r, 0.0);
        b.close();
        b.finish().expect("a circle")
    }

    fn ring_outline(r: f32, w: f32, scale: f32) -> Path {
        let circle = circle(r);
        let style = StrokeStyle {
            width: w,
            cap: StrokeLinecap::Butt,
            join: StrokeLinejoin::Miter,
            miter_limit: 4.0,
            dashes: None,
            dash_offset: 0.0,
        };
        stroke_outline(&circle, None, &style, scale).expect("an outline")
    }

    /// A ring in a small `viewBox` drawn large (review of M17 step 2): the
    /// outline keeps the detail of the transform's scale at any size, and
    /// at least that of [`STROKE_RESOLUTION`] at the usual size.
    #[test]
    fn stroke_outlines_keep_their_detail_at_every_scale() {
        for scale in [1.0, 4.0, 100.0, 1000.0] {
            let outline = ring_outline(0.4 * 500.0 / scale, 0.02 * 500.0 / scale, scale);
            let error = ring_error(&outline, 0.4 * 500.0 / scale, 0.02 * 500.0 / scale, scale);
            assert!(
                error < 0.1,
                "scale {scale}: the outline is {error} px off the ring"
            );
        }
    }
}
