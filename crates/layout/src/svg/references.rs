//! What `fill`, `stroke`, `mask`, the markers and `filter` of inline SVG refer to with
//! `url(#id)` (ADR 0194; the filters are read in `filter.rs`): the paint servers `linearGradient`, `radialGradient` and
//! `pattern` (SVG 2 §14, <https://svgwg.org/svg2-draft/pservers.html>) and the
//! `mask` elements (CSS Masking 1 §8,
//! <https://drafts.fxtf.org/css-masking/#svg-masks>).
//!
//! Like a clip path (`clip.rs`), a reference is read when the content is
//! built ([`References`]) and resolved when the drawing commands are made,
//! because the bounding box and the matrix of the element that it paints are
//! known only then. An element is read once for each document; the content of
//! a pattern or of a mask is an [`SvgContent`] of its own, with its own
//! references.
//!
//! What Chrome 159 does where the specifications leave room (measured, among
//! others with `tools/probes/svg-paint-servers.json` and `svg-masks.json`):
//!
//! - The reference is looked up in the tree of the element that declares it, the
//!   document or one shadow tree (ADR 0204). A missing element, an
//!   element of another kind, and an element with `display: none` or inside a
//!   `display: none` subtree give the fallback color of the paint (none
//!   without one), and no mask.
//! - A gradient without stops and one whose `href` references form a cycle
//!   paint nothing, also with a fallback. A gradient with one stop, a linear
//!   gradient without a length and a radial gradient with a radius of 0 are
//!   the color of the last stop.
//! - With `objectBoundingBox` units, a shape whose bounding box has no width
//!   or no height (a horizontal line) has the fallback color.
//! - Percentages refer to the viewport of the `<svg>` that the definition is
//!   in ([`Home`]).
//! - Colors are interpolated without the alpha (not premultiplied).
//! - The bounding box of a text is that of the whole `<text>`, also for the
//!   paint of a `<tspan>`.
//! - `mask`, `clip-path`, `opacity` and `transform` of a `<mask>` element
//!   have no effect. A mask with a size of 0, and an `objectBoundingBox` mask
//!   on an element without an area, hide the element. A reference cycle is cut
//!   where it closes.
//!
//! Departures (backlog): `overflow` of a `pattern` (it always clips to the
//! tile), `color-interpolation`, and the mask layers of an SVG element that are
//! images.

use std::collections::{BTreeMap, HashMap};
use std::str::FromStr;
use std::sync::Arc;

use swb_dom::{Document, ElementData, NodeId, ns};
use swb_style::{
    ComputedStyle, Display, LengthPercentage, MaskImage, MaskType, Rgba, SvgPaint, TreeReference,
};

use super::clip::SameClips;
use super::draw::{Viewport, with_alpha};
use super::filter::{Filters, filter_ids};
use super::home::Home;
use super::marker::MarkerDef;
use super::viewport::{
    PreserveAspectRatio, preserve_aspect_ratio, view_box, view_box_disables_rendering,
    view_box_transform,
};
use super::{
    Builder, SvgBudget, SvgContent, SvgDrawItem, animated_attr, is_negative, parse_length,
};
use crate::geom::{Matrix, Point, Rect, Size, clamp_length};

/// The deepest nesting of references: a pattern in the content of a mask, and
/// so on. A cycle is cut where it closes.
pub(super) const MAX_REFERENCE_DEPTH: usize = 8;

/// The most elements of a chain of `href` references of gradients and
/// patterns.
const MAX_TEMPLATES: usize = 32;

/// The most stops of one gradient: the rasterizer looks through them for
/// each pixel.
const MAX_STOPS: usize = 256;

/// The references of the styles of an `<svg>` content, by the text of the
/// `url()`. The value is `None` for a reference that has no effect.
#[derive(Clone, Debug, Default)]
pub(super) struct References {
    pub(super) servers: BTreeMap<TreeReference, Option<Arc<Server>>>,
    /// By the `id`.
    pub(super) masks: BTreeMap<TreeReference, Option<Arc<MaskDef>>>,
    pub(super) markers: BTreeMap<TreeReference, Option<Arc<MarkerDef>>>,
    pub(super) filters: Filters,
    /// The groups and shapes that the masks (each use), the markers (each
    /// vertex) and the patterns (once) add when the content is drawn, with those
    /// of their own references, and the steps of the filters (each use).
    cost: usize,
}

impl References {
    /// True if everything that `style` refers to was read when the content
    /// was built. The markers are no question: another one changes the layout.
    pub(super) fn cover(&self, style: &ComputedStyle) -> bool {
        let paint = |paint: &SvgPaint| match paint {
            SvgPaint::Url { url, .. } => self.servers.contains_key(url),
            _ => true,
        };
        paint(&style.fill)
            && paint(&style.stroke)
            && mask_ids(style).all(|id| self.masks.contains_key(id))
            && filter_ids(style).all(|id| self.filters.contains_key(id))
    }

    /// The styles of the filter primitives.
    pub(super) fn filter_styles(&self) -> impl Iterator<Item = &Arc<ComputedStyle>> {
        self.filters.values().flatten().flat_map(|f| f.styles())
    }

    /// The paint servers.
    pub(super) fn servers(&self) -> impl Iterator<Item = &Arc<Server>> {
        self.servers.values().flatten()
    }

    /// The contents of the patterns, masks and markers.
    pub(super) fn contents(&self) -> impl Iterator<Item = &Arc<SvgContent>> {
        let patterns = self.servers().filter_map(|s| match &s.kind {
            ServerKind::Pattern(pattern) => Some(&pattern.content),
            _ => None,
        });
        let masks = self.masks.values().flatten().map(|m| &m.content);
        let markers = self.markers.values().flatten().map(|m| &m.content);
        patterns.chain(masks).chain(markers)
    }

    /// The deepest nesting of references in them.
    pub(super) fn depth(&self) -> usize {
        let servers = self.servers().map(|s| s.depth);
        let masks = self.masks.values().flatten().map(|m| m.depth);
        let markers = self.markers.values().flatten().map(|m| m.depth);
        servers.chain(masks).chain(markers).max().unwrap_or(0)
    }
}

/// An element that others refer to.
pub(super) trait Definition {
    /// The most references behind each other in it, with itself.
    fn depth(&self) -> usize;
}

impl Definition for Server {
    fn depth(&self) -> usize {
        self.depth
    }
}

impl Definition for MaskDef {
    fn depth(&self) -> usize {
        self.depth
    }
}

impl Definition for MarkerDef {
    fn depth(&self) -> usize {
        self.depth
    }
}

/// The definitions of one kind that were read, by element.
pub(super) type Definitions<T> = HashMap<NodeId, Option<Arc<T>>>;

/// The `id`s of the `mask` elements that `style` refers to.
pub(super) fn mask_ids(style: &ComputedStyle) -> impl Iterator<Item = &TreeReference> {
    style.mask_image.iter().filter_map(|image| match image {
        MaskImage::Reference(id) => Some(id),
        _ => None,
    })
}

/// A paint server element.
#[derive(Debug)]
pub(super) struct Server {
    pub(super) kind: ServerKind,
    /// The `<svg>` that it is in, for the percentages.
    pub(super) home: Home,
    /// The most references behind each other in it, with itself.
    depth: usize,
}

impl Server {
    /// The styles that it holds itself: those of the stops of a gradient.
    pub(super) fn styles(&self) -> impl Iterator<Item = &Arc<ComputedStyle>> {
        let stops: &[Stop] = match &self.kind {
            ServerKind::Gradient(gradient) => &gradient.stops,
            _ => &[],
        };
        stops.iter().map(|stop| &stop.style)
    }
}

#[derive(Debug)]
pub(super) enum ServerKind {
    /// It paints nothing (also instead of a fallback color).
    Nothing,
    Gradient(Gradient),
    Pattern(Pattern),
}

/// A `linearGradient` or `radialGradient` with what it takes from the
/// gradients that its `href` refers to.
#[derive(Debug)]
pub(super) struct Gradient {
    line: Line,
    /// True for `gradientUnits="objectBoundingBox"`.
    units_bbox: bool,
    transform: Matrix,
    spread: SpreadMethod,
    stops: Vec<Stop>,
}

/// The geometry attributes of a gradient.
#[derive(Debug, PartialEq)]
enum Line {
    Linear {
        x1: LengthPercentage,
        y1: LengthPercentage,
        x2: LengthPercentage,
        y2: LengthPercentage,
    },
    Radial {
        cx: LengthPercentage,
        cy: LengthPercentage,
        r: LengthPercentage,
        fx: LengthPercentage,
        fy: LengthPercentage,
        fr: LengthPercentage,
    },
}

/// A `stop`: the style has its color.
#[derive(Debug)]
struct Stop {
    offset: f32,
    style: Arc<ComputedStyle>,
}

/// A `pattern` with what it takes from the patterns that its `href` refers
/// to.
#[derive(Debug)]
pub(super) struct Pattern {
    area: Area,
    /// True for `patternContentUnits="objectBoundingBox"`.
    content_bbox: bool,
    transform: Matrix,
    view_box: Option<Rect>,
    preserve_aspect_ratio: PreserveAspectRatio,
    content: Arc<SvgContent>,
}

/// The `x`, `y`, `width` and `height` of a pattern, a mask or a filter.
#[derive(Debug, PartialEq)]
pub(super) struct Area {
    /// True if they are fractions of the bounding box.
    units_bbox: bool,
    x: LengthPercentage,
    y: LengthPercentage,
    width: LengthPercentage,
    height: LengthPercentage,
}

/// A `mask` element.
#[derive(Debug)]
pub(crate) struct MaskDef {
    area: Area,
    /// True for `maskContentUnits="objectBoundingBox"`.
    content_bbox: bool,
    /// True for `mask-type: luminance`, the initial value.
    pub(super) luminance: bool,
    /// The `<svg>` that it is in, for the percentages.
    pub(super) home: Home,
    content: Arc<SvgContent>,
    depth: usize,
}

/// How a gradient continues before its start and after its end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpreadMethod {
    /// `pad`: the color of the first and of the last stop.
    #[default]
    Pad,
    /// `reflect`: back and forth.
    Reflect,
    /// `repeat`.
    Repeat,
}

/// What fills or strokes a path.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawPaint {
    /// A color with its opacity.
    Color(Rgba),
    /// A gradient.
    Gradient(Arc<GradientPaint>),
    /// A pattern.
    Pattern(Arc<PatternPaint>),
}

impl DrawPaint {
    /// The paint for a path in another space: `matrix` is from the space of its path to
    /// that one. `opacity` multiplies its own. `None` if nothing is left of it.
    pub(super) fn moved(&self, matrix: &Matrix, opacity: f32) -> Option<DrawPaint> {
        let opacity = opacity.clamp(0.0, 1.0);
        let paint = match self {
            DrawPaint::Color(color) => {
                let color = with_alpha(*color, opacity);
                return (!color.is_transparent()).then_some(DrawPaint::Color(color));
            }
            DrawPaint::Gradient(paint) => DrawPaint::Gradient(Arc::new(GradientPaint {
                transform: matrix.multiply(&paint.transform),
                opacity: paint.opacity * opacity,
                ..GradientPaint::clone(paint)
            })),
            DrawPaint::Pattern(paint) => DrawPaint::Pattern(Arc::new(PatternPaint {
                transform: matrix.multiply(&paint.transform),
                opacity: paint.opacity * opacity,
                ..PatternPaint::clone(paint)
            })),
        };
        (opacity > 0.0 && matrix.is_finite()).then_some(paint)
    }
}

impl From<Rgba> for DrawPaint {
    fn from(color: Rgba) -> Self {
        DrawPaint::Color(color)
    }
}

/// A gradient, resolved for one path.
#[derive(Clone, Debug, PartialEq)]
pub struct GradientPaint {
    /// Where the colors are, in the space of the gradient.
    pub line: GradientLine,
    /// From the space of the gradient to that of the path.
    pub transform: Matrix,
    /// The stops, at least two: the offset (0 to 1, none before the one
    /// before) and the color with its `stop-opacity`.
    pub stops: Arc<[(f32, Rgba)]>,
    /// The colors outside.
    pub spread: SpreadMethod,
    /// The opacity of the paint, 0 to 1.
    pub opacity: f32,
}

/// The place of the offsets 0 and 1 of a gradient.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientLine {
    /// A linear gradient from the first point to the second.
    Linear(Point, Point),
    /// A radial gradient from the first circle (center and radius) to the
    /// second.
    Radial((Point, f32), (Point, f32)),
}

/// A pattern, resolved for one path.
#[derive(Clone, Debug)]
pub struct PatternPaint {
    /// The size of a tile. The tiles cover the plane; one has its corner at
    /// the origin.
    pub size: Size,
    /// From the space of the tiles to that of the path.
    pub transform: Matrix,
    /// From the space of `items` to that of the tiles: scales and translates.
    pub content: Matrix,
    /// What a tile shows inside its rectangle.
    pub items: Arc<[SvgDrawItem]>,
    /// The elements whose images `items` draw.
    pub images: Arc<[NodeId]>,
    /// The opacity of the paint, 0 to 1.
    pub opacity: f32,
    /// What `items` were made of: the content and the viewport of its
    /// percentages.
    pub(super) source: (Arc<SvgContent>, [f32; 2]),
}

/// The most commands of two patterns that are compared one by one.
const MAX_COMPARED_ITEMS: usize = 256;

/// Two patterns with the same content for the same viewport have the same
/// commands. The commands of others are compared if they are few: many shapes
/// can share one pattern, and a wrong "different" costs only a repaint.
impl PartialEq for PatternPaint {
    fn eq(&self, other: &Self) -> bool {
        let same_items = || {
            Arc::ptr_eq(&self.items, &other.items)
                || Arc::ptr_eq(&self.source.0, &other.source.0) && self.source.1 == other.source.1
                || self.items.len() <= MAX_COMPARED_ITEMS && self.items == other.items
        };
        self.size == other.size
            && self.transform == other.transform
            && self.content == other.content
            && self.opacity == other.opacity
            && same_items()
    }
}

/// What a reference to a paint server gives.
pub(super) enum Used {
    /// The fallback color of the paint.
    Fallback,
    /// No paint.
    Nothing,
    Paint(DrawPaint),
}

/// The element that a paint or a mask is resolved for.
#[derive(Clone, Copy)]
pub(super) struct Target {
    /// From the user space of the element to the space of the result.
    pub(super) matrix: Matrix,
    /// The fill bounding box in the user space.
    pub(super) bbox: Option<Rect>,
    /// The basis of the percentages of what paints or masks it.
    pub(super) viewport: Viewport,
}

impl Target {
    /// The bounding box, if it has an area.
    fn area(&self) -> Option<Rect> {
        self.bbox.filter(|b| b.width > 0.0 && b.height > 0.0)
    }
}

/// The matrix from the unit square to `b`.
fn unit_to(b: &Rect) -> Matrix {
    Matrix::new(b.width, 0.0, 0.0, b.height, b.x, b.y)
}

/// The viewport of lengths that are fractions of a bounding box.
const UNIT: Viewport = Viewport {
    width: 1.0,
    height: 1.0,
    diagonal: 1.0,
};

impl Area {
    /// True if the width and the height are above 0.
    pub(super) fn is_positive(&self, viewport: Viewport) -> bool {
        let v = if self.units_bbox { UNIT } else { viewport };
        self.width.resolve(v.width) > 0.0 && self.height.resolve(v.height) > 0.0
    }

    /// The rectangle in the user space of `target`; `None` for fractions of
    /// a bounding box without an area.
    pub(super) fn resolve(&self, target: &Target) -> Option<Rect> {
        let resolve = |v: Viewport| {
            let length = |l: &LengthPercentage, basis: f32| clamp_length(l.resolve(basis));
            Rect::new(
                length(&self.x, v.width),
                length(&self.y, v.height),
                length(&self.width, v.width),
                length(&self.height, v.height),
            )
        };
        if self.units_bbox {
            Some(unit_to(&target.area()?).map_rect(&resolve(UNIT)))
        } else {
            Some(resolve(target.viewport))
        }
    }
}

impl Gradient {
    /// The paint of `target`, with `opacity`.
    pub(super) fn resolve(&self, target: &Target, opacity: f32) -> Used {
        let mut stops: Vec<(f32, Rgba)> = Vec::with_capacity(self.stops.len());
        for stop in &self.stops {
            let rare = stop.style.rare();
            let color = rare.stop_color.resolve(stop.style.color);
            stops.push((stop.offset, with_alpha(color, rare.stop_opacity)));
        }
        let Some(&(_, last)) = stops.last() else {
            return Used::Nothing;
        };
        // The attributes themselves are fractions of the box in its units.
        let (space, viewport) = if self.units_bbox {
            let Some(bbox) = target.area() else {
                return Used::Fallback;
            };
            (target.matrix.multiply(&unit_to(&bbox)), UNIT)
        } else {
            (target.matrix, target.viewport)
        };
        let transform = space.multiply(&self.transform);
        let point = |x: &LengthPercentage, y: &LengthPercentage| {
            Point::new(x.resolve(viewport.width), y.resolve(viewport.height))
        };
        let line = match &self.line {
            Line::Linear { x1, y1, x2, y2 } => GradientLine::Linear(point(x1, y1), point(x2, y2)),
            Line::Radial {
                cx,
                cy,
                r,
                fx,
                fy,
                fr,
            } => {
                let radius = |r: &LengthPercentage| r.resolve(viewport.diagonal).max(0.0);
                GradientLine::Radial((point(fx, fy), radius(fr)), (point(cx, cy), radius(r)))
            }
        };
        let one_color = stops.len() == 1
            || match line {
                GradientLine::Linear(start, end) => start == end,
                GradientLine::Radial(_, (_, radius)) => radius <= 0.0,
            };
        if one_color || stops.iter().all(|s| s.1.is_transparent()) {
            let color = with_alpha(last, opacity);
            if color.is_transparent() {
                return Used::Nothing;
            }
            return Used::Paint(DrawPaint::Color(color));
        }
        if !transform.is_finite() || opacity <= 0.0 {
            return Used::Nothing;
        }
        Used::Paint(DrawPaint::Gradient(Arc::new(GradientPaint {
            line,
            transform,
            stops: Arc::from(stops),
            spread: self.spread,
            opacity: opacity.min(1.0),
        })))
    }
}

impl Pattern {
    /// The paint of `target`, with `opacity`. `items` gives the drawing
    /// commands of the content for a viewport and the elements whose images they draw.
    pub(super) fn resolve(
        &self,
        target: &Target,
        opacity: f32,
        items: impl FnOnce(&Arc<SvgContent>, Viewport) -> (Arc<[SvgDrawItem]>, Arc<[NodeId]>),
    ) -> Used {
        let Some(tile) = self.area.resolve(target) else {
            return Used::Fallback;
        };
        let content = match self.view_box {
            Some(view_box) => view_box_transform(
                view_box,
                self.preserve_aspect_ratio,
                Size::new(tile.width, tile.height),
            ),
            None if self.content_bbox => match target.area() {
                Some(bbox) => Matrix::new(bbox.width, 0.0, 0.0, bbox.height, 0.0, 0.0),
                None => return Used::Fallback,
            },
            None => Matrix::IDENTITY,
        };
        let transform = target
            .matrix
            .multiply(&self.transform)
            .multiply(&Matrix::translate(tile.x, tile.y));
        let drawable = tile.width > 0.0
            && tile.height > 0.0
            && opacity > 0.0
            && transform.is_finite()
            && content.is_finite();
        if !drawable {
            return Used::Nothing;
        }
        let viewport = target.viewport;
        let (items, images) = items(&self.content, viewport);
        if items.is_empty() {
            return Used::Nothing;
        }
        Used::Paint(DrawPaint::Pattern(Arc::new(PatternPaint {
            size: Size::new(tile.width, tile.height),
            transform,
            content,
            items,
            images,
            opacity: opacity.min(1.0),
            source: (Arc::clone(&self.content), [viewport.width, viewport.height]),
        })))
    }
}

/// A mask for one element.
pub(super) struct PlacedMask<'a> {
    /// What the mask shows, in the user space of the element.
    pub(super) area: Rect,
    pub(super) content: &'a SvgContent,
    /// From the space of the content to the content box.
    pub(super) matrix: Matrix,
}

impl MaskDef {
    /// What a drawing of the mask takes from the limits; 0 for one without
    /// content.
    pub(super) fn cost(&self) -> usize {
        self.content
            .weight
            .saturating_add(self.content.references.cost)
    }

    /// The mask for `target`; `None` if it hides the element.
    pub(super) fn place(&self, target: &Target) -> Option<PlacedMask<'_>> {
        let area = self.area.resolve(target)?;
        let matrix = if self.content_bbox {
            target.matrix.multiply(&unit_to(&target.area()?))
        } else {
            target.matrix
        };
        let drawable = area.width > 0.0 && area.height > 0.0 && matrix.is_finite();
        drawable.then_some(PlacedMask {
            area,
            content: &self.content,
            matrix,
        })
    }
}

/// The attributes of an element and of the elements that it takes missing
/// attributes from.
pub(super) struct Templates<'a> {
    chain: Vec<(NodeId, &'a ElementData)>,
    smil: Option<&'a swb_style::smil::SmilDocument>,
    font_size: f32,
}

impl<'a> Templates<'a> {
    /// The attributes of the element `e` of `node` alone.
    pub(super) fn of(
        node: NodeId,
        e: &'a ElementData,
        smil: Option<&'a swb_style::smil::SmilDocument>,
        font_size: f32,
    ) -> Self {
        Templates {
            chain: vec![(node, e)],
            smil,
            font_size,
        }
    }

    /// The value of `name` of the first element that has it, among those
    /// called `kind` (all of them for an empty one).
    pub(super) fn attr(&self, kind: &str, name: &str) -> Option<&'a str> {
        self.chain
            .iter()
            .filter(|(_, e)| kind.is_empty() || &**e.local_name() == kind)
            .find_map(|&(node, e)| animated_attr(self.smil, node, e, name))
    }

    /// The length `name`; `default` (a fraction) if it is missing or invalid.
    fn length(&self, kind: &str, name: &str, default: f32) -> LengthPercentage {
        self.attr(kind, name)
            .and_then(|text| parse_length(text, self.font_size))
            .unwrap_or(LengthPercentage::Percent(default))
    }

    /// The length `name`; `default` in px if it is missing or invalid.
    pub(super) fn length_or(&self, name: &str, default: f32) -> LengthPercentage {
        let length = self.attr("", name);
        length
            .and_then(|text| parse_length(text, self.font_size))
            .unwrap_or(LengthPercentage::Px(default))
    }

    /// [`Templates::length`] for a size or a radius: a negative one is
    /// invalid.
    fn size(&self, kind: &str, name: &str, default: f32) -> LengthPercentage {
        let length = self.length(kind, name, default);
        if is_negative(&length) {
            LengthPercentage::Percent(default)
        } else {
            length
        }
    }

    /// The area of a pattern or a mask whose units are the attribute
    /// `units`.
    fn area(&self, units: &str, (corner, size): (f32, f32)) -> Area {
        Area {
            units_bbox: self.attr("", units) != Some("userSpaceOnUse"),
            x: self.length("", "x", corner),
            y: self.length("", "y", corner),
            width: self.size("", "width", size),
            height: self.size("", "height", size),
        }
    }

    /// The region of a filter. A negative size stays: the filter has no region.
    pub(super) fn filter_area(&self) -> Area {
        Area {
            units_bbox: self.attr("", "filterUnits") != Some("userSpaceOnUse"),
            x: self.length("", "x", -0.1),
            y: self.length("", "y", -0.1),
            width: self.length("", "width", 1.2),
            height: self.length("", "height", 1.2),
        }
    }

    /// The matrix of the transform attribute `name`: the identity for a
    /// missing or an invalid one.
    fn transform(&self, name: &str) -> Matrix {
        let parsed = self
            .attr("", name)
            .and_then(|text| svgtypes::Transform::from_str(text).ok());
        parsed.map_or(Matrix::IDENTITY, |t| {
            let [m0, m1, m2, m3, m4, m5] = [t.a, t.b, t.c, t.d, t.e, t.f].map(|v| v as f32);
            Matrix::new(m0, m1, m2, m3, m4, m5)
        })
    }
}

/// The offset of a `stop`: a number or a percentage, 0 if it is neither.
fn parse_offset(text: &str) -> f32 {
    let text = text.trim();
    let (number, unit) = match text.strip_suffix('%') {
        Some(number) => (number, 0.01),
        None => (text, 1.0),
    };
    match number.trim().parse::<f32>() {
        Ok(v) if v.is_finite() => (v * unit).clamp(0.0, 1.0),
        _ => 0.0,
    }
}

/// The element of `doc` with the SVG name `name`.
pub(super) fn svg_element<'a>(
    doc: &'a Document,
    node: NodeId,
    names: &[&str],
) -> Option<&'a ElementData> {
    doc.element(node)
        .filter(|e| e.name.ns == ns!(svg) && names.contains(&&**e.local_name()))
}

const GRADIENTS: [&str; 2] = ["linearGradient", "radialGradient"];

impl Builder<'_> {
    /// Reads what the `fill` and the `stroke` of `style` refer to.
    pub(super) fn paint_references(&mut self, style: &ComputedStyle) {
        for paint in [&style.fill, &style.stroke] {
            let SvgPaint::Url { url, .. } = paint else {
                continue;
            };
            if self.references.servers.contains_key(url) {
                continue;
            }
            let node = self.budget.referenced(self.doc, url);
            let mut server = node.and_then(|node| self.server(node));
            if let Some(def) = &server
                && let ServerKind::Pattern(pattern) = &def.kind
                && !self.take_content(&pattern.content)
            {
                server = None;
            }
            self.references.servers.insert(url.clone(), server);
        }
    }

    /// Reads the `mask` elements that `style` refers to.
    pub(super) fn read_masks(&mut self, style: &ComputedStyle) {
        for id in mask_ids(style) {
            if self.references.masks.contains_key(id) {
                continue;
            }
            let node = self.budget.element_by_id(self.doc, id.tree(), id.text());
            let mask = node.and_then(|node| self.mask(node));
            self.references.masks.insert(id.clone(), mask);
        }
    }

    /// Reads the `mask` and `filter` elements that `style` of an SVG element refers to,
    /// and takes them from the budget. Past the limits, the `<svg>` is drawn without
    /// them.
    pub(super) fn effect_references(&mut self, style: &ComputedStyle) {
        self.filter_references(style);
        self.read_masks(style);
        for id in mask_ids(style) {
            if let Some(Some(def)) = self.references.masks.get(id).cloned()
                && !(self.budget.take_mask_layer() && self.take_content(&def.content))
            {
                self.references.masks.insert(id.clone(), None);
            }
        }
    }

    /// Takes one more drawing of `content` from the budget; false if there
    /// is not enough left.
    fn take_content(&mut self, content: &SvgContent) -> bool {
        self.take_contents(content, 1)
    }

    /// Takes `steps` more steps of filters from the budget; false if there are not
    /// enough left.
    pub(super) fn take_steps(&mut self, steps: usize) -> bool {
        self.references.cost = self.references.cost.saturating_add(steps);
        self.budget.take_copies(steps)
    }

    /// Takes `count` more drawings of `content` from the budget; false if
    /// there is not enough left.
    pub(super) fn take_contents(&mut self, content: &SvgContent, count: usize) -> bool {
        let cost = content
            .references
            .cost
            .saturating_add(content.weight)
            .saturating_add(1)
            .saturating_mul(count);
        self.references.cost = self.references.cost.saturating_add(cost);
        self.budget.take_copies(cost)
    }

    /// The paint server `node`, read once per document.
    fn server(&mut self, node: NodeId) -> Option<Arc<Server>> {
        self.definition(node, |budget| &mut budget.servers, Self::read_server)
    }

    /// The mask `node`, read once per document.
    fn mask(&mut self, node: NodeId) -> Option<Arc<MaskDef>> {
        self.definition(node, |budget| &mut budget.masks, Self::read_mask)
    }

    /// The definition `node`: that of `known`, or what `read` gives, once per
    /// document.
    pub(super) fn definition<T: Definition>(
        &mut self,
        node: NodeId,
        known: fn(&mut SvgBudget) -> &mut Definitions<T>,
        read: impl FnOnce(&mut Self, NodeId) -> Option<T>,
    ) -> Option<Arc<T>> {
        let inside = !self.budget.reference_stack.is_empty();
        if let Some(def) = known(self.budget).get(&node) {
            // As for clip paths: a chain that is read from its end grows with
            // each element, and ends here.
            return def
                .clone()
                .filter(|def| !inside || def.depth() < MAX_REFERENCE_DEPTH);
        }
        if !self.enter_reference(node) {
            return None;
        }
        let def = read(self, node).map(Arc::new);
        self.budget.reference_stack.pop();
        known(self.budget).insert(node, def.clone());
        def
    }

    /// Puts `node` on the stack of the elements being read; false in a cycle
    /// and beyond [`MAX_REFERENCE_DEPTH`].
    fn enter_reference(&mut self, node: NodeId) -> bool {
        let stack = &mut self.budget.reference_stack;
        if stack.contains(&node) || stack.len() >= MAX_REFERENCE_DEPTH {
            return false;
        }
        stack.push(node);
        true
    }

    /// `node` and the elements that its `href` references name, one after the
    /// other, while they are one of `names`; `None` for a cycle.
    fn templates<'b>(
        &mut self,
        doc: &'b Document,
        node: NodeId,
        names: &[&str],
    ) -> Option<Vec<(NodeId, &'b ElementData)>> {
        let tree = doc.root(node);
        let mut chain: Vec<(NodeId, &ElementData)> = Vec::new();
        let mut next = Some(node);
        while let Some(node) = next.filter(|_| chain.len() < MAX_TEMPLATES) {
            if chain.iter().any(|(n, _)| *n == node) {
                return None;
            }
            let Some(e) = svg_element(doc, node, names) else {
                break;
            };
            chain.push((node, e));
            next = e
                .svg_href()
                .and_then(|href| href.trim().strip_prefix('#'))
                .and_then(|id| self.budget.element_by_id(doc, tree, id));
        }
        Some(chain)
    }

    /// Reads the paint server element `node`; `None` if it is not one or is
    /// not rendered.
    fn read_server(&mut self, node: NodeId) -> Option<Server> {
        let (doc, styles) = (self.doc, self.styles);
        let e = svg_element(doc, node, &["linearGradient", "radialGradient", "pattern"])?;
        let style = styles.get(node).filter(|s| s.display != Display::None)?;
        let is_pattern = &**e.local_name() == "pattern";
        let names: &[&str] = if is_pattern { &["pattern"] } else { &GRADIENTS };
        let Some(chain) = self.templates(doc, node, names) else {
            return Some(Server {
                kind: ServerKind::Nothing,
                home: Home::default(),
                depth: 1,
            });
        };
        let templates = Templates {
            chain,
            smil: self.smil,
            font_size: style.font_size,
        };
        let home = self.home(node);
        if is_pattern {
            return Some(self.read_pattern(&templates, home));
        }
        let gradient = self.read_gradient(e, &templates);
        Some(Server {
            kind: gradient.map_or(ServerKind::Nothing, ServerKind::Gradient),
            home,
            depth: 1,
        })
    }

    /// Reads the gradient `e`; `None` if it has no stops.
    fn read_gradient(&mut self, e: &ElementData, from: &Templates<'_>) -> Option<Gradient> {
        let stops = from.chain.iter().map(|&(node, _)| self.stops(node));
        let stops = { stops }.find(|stops| !stops.is_empty())?;
        let line = if &**e.local_name() == "linearGradient" {
            let length = |name, default| from.length("linearGradient", name, default);
            Line::Linear {
                x1: length("x1", 0.0),
                y1: length("y1", 0.0),
                x2: length("x2", 1.0),
                y2: length("y2", 0.0),
            }
        } else {
            let kind = "radialGradient";
            let (cx, cy) = (from.length(kind, "cx", 0.5), from.length(kind, "cy", 0.5));
            // The focal point is the center where it is not given.
            let focal = |name, center: &LengthPercentage| match from.attr(kind, name) {
                Some(_) => from.length(kind, name, 0.5),
                None => center.clone(),
            };
            Line::Radial {
                fx: focal("fx", &cx),
                fy: focal("fy", &cy),
                fr: from.size(kind, "fr", 0.0),
                r: from.size(kind, "r", 0.5),
                cx,
                cy,
            }
        };
        Some(Gradient {
            line,
            units_bbox: from.attr("", "gradientUnits") != Some("userSpaceOnUse"),
            transform: from.transform("gradientTransform"),
            spread: match from.attr("", "spreadMethod") {
                Some("reflect") => SpreadMethod::Reflect,
                Some("repeat") => SpreadMethod::Repeat,
                _ => SpreadMethod::Pad,
            },
            stops,
        })
    }

    /// The `stop` children of the gradient `node`.
    fn stops(&mut self, node: NodeId) -> Vec<Stop> {
        let mut stops: Vec<Stop> = Vec::new();
        for child in self.doc.children(node) {
            // Many gradients can take their stops from one.
            if stops.len() >= MAX_STOPS || self.charge(1).is_none() {
                break;
            }
            let Some(e) = svg_element(self.doc, child, &["stop"]) else {
                continue;
            };
            if let Some(style) = self.styles.get(child) {
                let offset = animated_attr(self.smil, child, e, "offset").map_or(0.0, parse_offset);
                let before = stops.last().map_or(0.0, |s| s.offset);
                stops.push(Stop {
                    offset: offset.max(before),
                    style: Arc::clone(style),
                });
            }
        }
        stops
    }

    fn has_element_child(&mut self, node: NodeId) -> bool {
        for child in self.doc.children(node) {
            if self.charge(1).is_none() {
                return false;
            }
            if self.doc.element(child).is_some() {
                return true;
            }
        }
        false
    }

    fn read_pattern(&mut self, from: &Templates<'_>, home: Home) -> Server {
        // The content is that of the first pattern that has one.
        let mut chain = from.chain.iter();
        let with_content = chain.find(|(node, _)| self.has_element_child(*node));
        let with_view_box = from.chain.iter().find(|(_, e)| e.attr("viewBox").is_some());
        let with_ratio = from
            .chain
            .iter()
            .find(|(_, e)| e.attr("preserveAspectRatio").is_some());
        let disabled = with_view_box.is_some_and(|(_, e)| view_box_disables_rendering(e));
        let Some(&(parent, _)) = with_content.filter(|_| !disabled) else {
            return Server {
                kind: ServerKind::Nothing,
                home,
                depth: 1,
            };
        };
        let content = self.nested(parent);
        Server {
            depth: content.references.depth() + 1,
            home,
            kind: ServerKind::Pattern(Pattern {
                area: from.area("patternUnits", (0.0, 0.0)),
                content_bbox: from.attr("", "patternContentUnits") == Some("objectBoundingBox"),
                transform: from.transform("patternTransform"),
                view_box: with_view_box.and_then(|(_, e)| view_box(e)),
                preserve_aspect_ratio: with_ratio
                    .map(|(_, e)| preserve_aspect_ratio(e))
                    .unwrap_or_default(),
                content,
            }),
        }
    }

    /// Reads the `mask` element `node`; `None` if it is not one or is not
    /// rendered.
    fn read_mask(&mut self, node: NodeId) -> Option<MaskDef> {
        let (doc, styles) = (self.doc, self.styles);
        let e = svg_element(doc, node, &["mask"])?;
        let style = styles.get(node).filter(|s| s.display != Display::None)?;
        let from = Templates::of(node, e, self.smil, style.font_size);
        let content = self.nested(node);
        Some(MaskDef {
            area: from.area("maskUnits", (-0.1, 1.2)),
            content_bbox: from.attr("", "maskContentUnits") == Some("objectBoundingBox"),
            luminance: style.rare().mask_type == MaskType::Luminance,
            home: self.home(node),
            depth: content.references.depth() + 1,
            content,
        })
    }

    /// The children of `parent` as a content of their own. Its shapes are no
    /// elements of the `<svg>` that the reference is in: events do not find
    /// them.
    fn nested(&mut self, parent: NodeId) -> Arc<SvgContent> {
        self.nested_with(|inner| inner.children(parent, 0))
    }

    /// The content that `read` adds, as [`Builder::nested`].
    pub(super) fn nested_with(&mut self, read: impl FnOnce(&mut Builder<'_>)) -> Arc<SvgContent> {
        let mut content = SvgContent::empty();
        let mut inner = Builder {
            doc: self.doc,
            styles: self.styles,
            smil: self.smil,
            images: self.images,
            budget: &mut *self.budget,
            nodes: &mut content.nodes,
            references: &mut content.references,
            scope: None,
            copy: true,
            // The element that uses it can be rotated.
            rotated: true,
            hit: None,
        };
        read(&mut inner);
        content.weigh();
        content.find_text();
        Arc::new(content)
    }
}

impl SameClips {
    /// True if the references of two contents are the same, with the same
    /// styles.
    pub(super) fn same_references(&mut self, new: &References, old: &References) -> bool {
        let References {
            servers,
            masks,
            markers,
            filters,
            cost,
        } = new;
        *cost == old.cost
            && servers.len() == old.servers.len()
            && masks.len() == old.masks.len()
            && markers.len() == old.markers.len()
            && filters.len() == old.filters.len()
            && (filters.iter().zip(&old.filters)).all(|(new, old)| {
                new.0 == old.0 && self.same_filter(new.1.as_ref(), old.1.as_ref())
            })
            && (markers.iter().zip(&old.markers)).all(|(new, old)| {
                new.0 == old.0 && self.same_marker(new.1.as_ref(), old.1.as_ref())
            })
            && servers.iter().zip(&old.servers).all(|(new, old)| {
                new.0 == old.0 && self.same_server(new.1.as_ref(), old.1.as_ref())
            })
            && masks
                .iter()
                .zip(&old.masks)
                .all(|(new, old)| new.0 == old.0 && self.same_mask(new.1.as_ref(), old.1.as_ref()))
    }

    fn same_marker(&mut self, new: Option<&Arc<MarkerDef>>, old: Option<&Arc<MarkerDef>>) -> bool {
        self.compared(new, old, |this, new, old| {
            new.same_attributes(old) && new.content.same(&old.content, this)
        })
    }

    fn same_server(&mut self, new: Option<&Arc<Server>>, old: Option<&Arc<Server>>) -> bool {
        self.compared(new, old, |this, new, old| {
            new.depth == old.depth
                && new.home == old.home
                && match (&new.kind, &old.kind) {
                    (ServerKind::Nothing, ServerKind::Nothing) => true,
                    (ServerKind::Gradient(new), ServerKind::Gradient(old)) => {
                        this.same_gradient(new, old)
                    }
                    (ServerKind::Pattern(new), ServerKind::Pattern(old)) => {
                        let Pattern {
                            area,
                            content_bbox,
                            transform,
                            view_box,
                            preserve_aspect_ratio,
                            content,
                        } = new;
                        *area == old.area
                            && *content_bbox == old.content_bbox
                            && *transform == old.transform
                            && *view_box == old.view_box
                            && *preserve_aspect_ratio == old.preserve_aspect_ratio
                            && content.same(&old.content, this)
                    }
                    _ => false,
                }
        })
    }

    fn same_gradient(&self, new: &Gradient, old: &Gradient) -> bool {
        let Gradient {
            line,
            units_bbox,
            transform,
            spread,
            stops,
        } = new;
        *line == old.line
            && *units_bbox == old.units_bbox
            && *transform == old.transform
            && *spread == old.spread
            && stops.len() == old.stops.len()
            && stops
                .iter()
                .zip(&old.stops)
                .all(|(new, old)| new.offset == old.offset && self.style(&new.style, &old.style))
    }

    fn same_mask(&mut self, new: Option<&Arc<MaskDef>>, old: Option<&Arc<MaskDef>>) -> bool {
        self.compared(new, old, |this, new, old| {
            let MaskDef {
                area,
                content_bbox,
                luminance,
                home,
                content,
                depth,
            } = new;
            *area == old.area
                && *content_bbox == old.content_bbox
                && *luminance == old.luminance
                && *home == old.home
                && *depth == old.depth
                && content.same(&old.content, this)
        })
    }
}
