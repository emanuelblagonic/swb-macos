//! The drawing commands of inline SVG content for a content box of a given
//! size: transforms composed into one matrix per shape, percentages
//! resolved, paints resolved to colors, gradients and patterns, clip paths
//! resolved to regions, masks to the commands of their content. The
//! same pass gives the bounding boxes of the elements (for the box dump).
//!
//! Painting follows SVG 2 §13 (<https://svgwg.org/svg2-draft/painting.html>):
//! a shape fills, then strokes, then draws its markers, or in the order of
//! `paint-order`. `fill-opacity` and `stroke-opacity` apply
//! to each paint on its own; `opacity` applies to the shape or group as a
//! whole (a layer), except for a shape with only one paint, where it is
//! the same as multiplying the paint's alpha. Shapes with `visibility`
//! other than `visible` draw nothing; their descendants can.
//!
//! Percentages (SVG 2 §8.9, <https://svgwg.org/svg2-draft/coords.html#Units>)
//! refer to the width, the height or the normalized diagonal
//! (`sqrt((w² + h²) / 2)`) of the `viewBox` if there is one, else of the
//! content box. `transform` uses the view box as the reference box
//! (`transform-box: view-box`, the initial value) with its origin at the
//! origin of the user space, or a bounding box of the element
//! ([`own_transform`]).
//!
//! Bounding boxes (measured in Chromium 148, `tools/probes/inline-svg.json`,
//! cases `box-*`): the box of an element is its fill bounding box (curves
//! by their extrema, no stroke, no clip, no `visibility`) under the
//! element's full matrix. A group's box is its matrix applied to the union
//! of its children's boxes in the group's user space. Shapes that draw
//! nothing still have a box (a `rect` with a zero or negative size keeps
//! its position and a zero size), but only shapes with a real extent
//! take part in the union: a `rect`, `circle` or `ellipse` of size zero,
//! a path without data and an empty group do not; a path of one point and a
//! `line` do (also of length zero).

use std::collections::HashMap;
use std::sync::Arc;

use swb_dom::NodeId;
use swb_style::{
    CompositeOperator, ComputedStyle, FillRule, FilterFunction, FontSmoothing, LengthPercentage,
    MaskImage, MaskMode, MixBlendMode, PointerEvents, Rgba, ShapePart, ShapeRendering,
    StrokeLinecap, StrokeLinejoin, SvgPaint, TextShadow, TransformBox, VectorEffect, Visibility,
};

use swb_text::{FontId, StrokeJoin};

use super::clip::{ClipEnv, ClipRegion, MAX_CLIP_SHAPES, rect_region, resolve};
use super::filter;
use super::home::{Home, Outer};
use super::html::HtmlPlace;
use super::image::{self, SvgImage};
use super::marker::{self, Place, Vertex};
use super::path::{self, SvgPath};
use super::references::{DrawPaint, MaskDef, ServerKind, Target, Used};
use super::text::{GlyphRun, PlacedFragment, PlacedText, TextChars, place};
use super::{
    Geometry, Group, GroupKind, InnerView, MAX_COPIES, Node, Shape, SvgContent, UseOffset,
    resolve_point, view_box_transform,
};
use crate::fragment::PositionedGlyph;
use crate::geom::{Matrix, Point, Rect, Size, clamp_length};
use crate::positioned::style_transform;

/// The stroke of a shape, in user units.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeStyle {
    /// The stroke width (positive).
    pub width: f32,
    /// The line cap.
    pub cap: StrokeLinecap,
    /// The line join.
    pub join: StrokeLinejoin,
    /// The miter limit (at least 1).
    pub miter_limit: f32,
    /// The dash lengths (an even number, not all zero), or `None` for a
    /// solid stroke.
    pub dashes: Option<Arc<[f32]>>,
    /// The distance into the dash pattern at the start of the path.
    pub dash_offset: f32,
}

impl StrokeStyle {
    /// Multiplies the dash lengths and the offset by `scale`.
    fn scale_dashes(&mut self, scale: f32) {
        if let Some(dashes) = &self.dashes {
            self.dashes = Some(dashes.iter().map(|d| d * scale).collect());
        }
        self.dash_offset *= scale;
    }
}

/// What a shape reacts to at a point: its fill, its stroke, or both
/// (`pointer-events`, SVG 2 §16.4).
#[derive(Clone, Debug, PartialEq)]
pub struct HitShape {
    /// The shape element.
    pub node: NodeId,
    /// The path in user units.
    pub path: Arc<SvgPath>,
    /// From user units to the content box.
    pub transform: Matrix,
    /// The fill rule if the fill takes part.
    pub fill: Option<FillRule>,
    /// The stroke width in user units if the stroke takes part.
    pub stroke_width: Option<f32>,
}

/// One drawing command of SVG content.
#[derive(Clone, Debug, PartialEq)]
pub enum SvgDrawItem {
    /// Start a group that is composited with the opacity and the blend
    /// mode (`mix-blend-mode`).
    PushOpacity(f32, MixBlendMode),
    /// End the innermost opacity group.
    PopOpacity,
    /// Start clipping to a region.
    PushClip(ClipRegion),
    /// End the innermost clip.
    PopClip,
    /// Start a group that `mask` elements hide in part: the layers of the mask,
    /// the top one first.
    PushMask(Arc<[SvgMaskLayer]>),
    /// End the innermost masked group.
    PopMask,
    /// Start a group that `filter` changes when it ends.
    PushFilter(Arc<SvgFilter>),
    /// End the innermost filter group.
    PopFilter,
    /// Fill a path.
    Fill {
        /// The path in user units.
        path: Arc<SvgPath>,
        /// From user units to the content box (its top-left corner is the
        /// origin).
        transform: Matrix,
        /// The paint, with `fill-opacity` (and a folded `opacity`).
        paint: DrawPaint,
        /// The fill rule.
        rule: FillRule,
        /// False for `shape-rendering: optimizeSpeed` and `crispEdges`:
        /// the edges are not anti-aliased.
        anti_alias: bool,
    },
    /// Stroke a path.
    Stroke {
        /// The path in user units.
        path: Arc<SvgPath>,
        /// From user units to the content box.
        transform: Matrix,
        /// The paint, with `stroke-opacity` (and a folded `opacity`).
        paint: DrawPaint,
        /// The stroke in user units (the transform applies to it).
        stroke: Arc<StrokeStyle>,
        /// See `Fill`.
        anti_alias: bool,
    },
    /// Draw glyphs of one font.
    Text(Box<SvgGlyphs>),
    /// Draw the picture of an `image` element.
    Image(Box<SvgImage>),
    /// Draw the box of a `foreignObject` element, a child of the box of the `<svg>`
    /// ([`crate::BoxContent::SvgHtml`]).
    Html(NodeId),
    /// The area of a shape that mouse events find (no pixels).
    Hit(Box<HitShape>),
}

/// Glyphs of a `<text>` that are drawn from masks, as HTML text is, and not as paths. So
/// they have the weight that the system gives to text. Glyphs that are pictures too.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgGlyphs {
    /// The font.
    pub font: FontId,
    /// The font size in the space of the glyphs.
    pub size: f32,
    /// The glyphs; their pen starts at the origin.
    pub glyphs: Arc<[PositionedGlyph]>,
    /// From the space of the glyphs to the content box.
    pub transform: Matrix,
    /// The color, with all opacities. Pictures take only its alpha.
    pub color: Rgba,
    /// The `-webkit-font-smoothing` of the element.
    pub smoothing: FontSmoothing,
    /// The width of the stroke around the glyphs and its corners; `None` for the fill.
    pub stroke: Option<(f32, StrokeJoin)>,
    /// True if the glyphs are pictures.
    pub pictures: bool,
    /// What the outlines of the glyphs and their stroke are in, in the space of the glyphs;
    /// `None` for pictures.
    pub ink: Option<Rect>,
}

/// The `filter` of an element.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgFilter {
    /// The functions, with their lengths in the user space of the element. The
    /// references are resolved.
    pub functions: Arc<[FilterFunction]>,
    /// The `color` of the element, for a `drop-shadow()` without a color.
    pub color: Rgba,
    /// From the user space to the content box.
    pub matrix: Matrix,
}

/// The mask that one `mask` element makes for an element.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgMaskLayer {
    /// True if the luminance of what `items` draw is the mask, false for its
    /// alpha.
    pub luminance: bool,
    /// How the layer combines with those below it.
    pub composite: CompositeOperator,
    /// The content of the mask with the clip to its area, in the coordinates of
    /// the content box. Empty for a mask that hides everything.
    pub items: Vec<SvgDrawItem>,
    /// The elements whose images `items` draw.
    pub images: Arc<[NodeId]>,
}

/// The basis of percentages: the width and height of the SVG viewport and
/// its normalized diagonal.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Viewport {
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) diagonal: f32,
}

impl Viewport {
    pub(super) fn of(width: f32, height: f32) -> Self {
        Viewport {
            width,
            height,
            diagonal: f32::midpoint(width.powi(2), height.powi(2)).sqrt(),
        }
    }

    /// The viewport as the reference box of transforms.
    fn rect(self) -> Rect {
        Rect::new(0.0, 0.0, self.width, self.height)
    }
}

/// What the commands of one `<svg>` share, also with those of the masks and
/// patterns in it.
struct Pass {
    /// The `<svg>` element and its viewport.
    outer: Outer,
    /// The clip shapes that may still be resolved.
    clip_shapes_left: usize,
    /// Whether the limit of the clip shapes was reported.
    warned: bool,
    /// The groups and shapes of masks and patterns that may still be drawn.
    copies_left: usize,
    /// The commands of the shadows of text that may still be drawn: characters with places
    /// of their own have each shadow for themselves.
    shadows_left: usize,
    /// What `context-fill` and `context-stroke` paint: none outside of markers and
    /// of the copies of `use` elements.
    context: Option<Arc<ContextPaints>>,
    /// The commands of the content of a pattern and the images in them, by its address
    /// and the size of its viewport.
    patterns: HashMap<(*const SvgContent, [u32; 2]), PatternItems>,
}

/// The commands of the content of a pattern and the elements whose images they draw.
type PatternItems = (Arc<[SvgDrawItem]>, Arc<[NodeId]>);

/// The paints of the element that `context-fill` and `context-stroke` refer to (SVG
/// 2 §13.2, <https://svgwg.org/svg2-draft/painting.html#context-paint>): the shape
/// that draws a marker, or the `use` element of a copy. They have the opacity of the
/// element that takes them, not of theirs (measured in Chrome 159).
struct ContextPaints {
    /// `None` paints nothing.
    fill: Option<DrawPaint>,
    stroke: Option<DrawPaint>,
    /// From the space that the paints are for to the content box.
    matrix: Matrix,
}

impl ContextPaints {
    /// The paint `context` for a path with `transform`.
    fn paint(&self, context: &SvgPaint, transform: &Matrix, opacity: f32) -> Option<DrawPaint> {
        let paint = match context {
            SvgPaint::ContextFill => self.fill.as_ref(),
            _ => self.stroke.as_ref(),
        };
        let space = if *transform == self.matrix {
            Matrix::IDENTITY
        } else {
            transform.invert()?.multiply(&self.matrix)
        };
        paint?.moved(&space, opacity)
    }
}

impl Pass {
    fn new(outer: Outer) -> Self {
        Pass {
            outer,
            context: None,
            clip_shapes_left: MAX_CLIP_SHAPES,
            warned: false,
            copies_left: MAX_COPIES,
            shadows_left: MAX_COPIES,
            patterns: HashMap::new(),
        }
    }

    fn env(&mut self, r: &Resolved) -> ClipEnv<'_> {
        ClipEnv {
            outer: self.outer,
            viewport: r.viewport,
            reference: r.reference,
            shapes_left: &mut self.clip_shapes_left,
            warned: &mut self.warned,
        }
    }

    /// The commands of `content`, which a mask or a pattern holds; none if it is
    /// too much.
    fn copy(
        &mut self,
        content: &SvgContent,
        matrix: Matrix,
        viewport: Viewport,
    ) -> Vec<SvgDrawItem> {
        let mut out = Vec::new();
        self.copy_with(content, &Space::of(matrix, viewport), None, &mut out);
        out
    }

    /// Appends the commands of `content`, which a definition holds, in `space`
    /// with the paints `context`; nothing if it is too much.
    fn copy_with(
        &mut self,
        content: &SvgContent,
        space: &Space,
        context: Option<Arc<ContextPaints>>,
        out: &mut Vec<SvgDrawItem>,
    ) {
        let Some(left) = self.copies_left.checked_sub(content.weight) else {
            log::debug!("inline SVG: the definitions that an <svg> uses draw too much");
            return;
        };
        self.copies_left = left;
        let around = std::mem::replace(&mut self.context, context);
        content.shaped().draw_in(space, self, out);
        self.context = around;
    }

    /// Takes a shadow of `parts` commands; false if the `<svg>` has too many.
    fn shadow(&mut self, parts: usize) -> bool {
        let left = self.shadows_left.checked_sub(parts);
        if left.is_none() {
            log::debug!("inline SVG: the text of an <svg> has too many shadows");
        }
        self.shadows_left = left.unwrap_or(0);
        left.is_some()
    }

    /// The commands of the content of a pattern, in its own space.
    fn pattern(&mut self, content: &Arc<SvgContent>, viewport: Viewport) -> PatternItems {
        let size = [viewport.width, viewport.height].map(f32::to_bits);
        let key = (Arc::as_ptr(content), size);
        if let Some(items) = self.patterns.get(&key) {
            return items.clone();
        }
        let items = self.copy(content, Matrix::IDENTITY, viewport);
        let images = image::images_in(&items);
        let items = (Arc::from(items), images);
        self.patterns.insert(key, items.clone());
        items
    }
}

/// The geometry of one shape for a viewport.
pub(super) struct ShapeGeometry {
    /// The path, if the shape draws.
    pub(super) path: Option<Arc<SvgPath>>,
    /// The fill bounding box (a point or a line for a degenerate shape).
    pub(super) bbox: Rect,
    /// True if the box takes part in the box of the parent group.
    pub(super) contributes: bool,
    /// For a `<text>`: its characters placed in the viewport.
    pub(super) text: Option<Arc<PlacedText>>,
}

impl ShapeGeometry {
    /// A shape with this `path` (if it draws) and fill box, which takes part
    /// in the box of the parent group.
    fn shape(path: Option<Arc<SvgPath>>, bbox: Rect) -> Self {
        ShapeGeometry {
            path,
            bbox,
            contributes: true,
            text: None,
        }
    }

    /// A shape that draws nothing and does not take part in the box of the
    /// parent group; `bbox` is its box.
    pub(super) fn nothing(bbox: Rect) -> Self {
        ShapeGeometry {
            path: None,
            bbox,
            contributes: false,
            text: None,
        }
    }
}

/// What the pass over the nodes found out about each node.
#[derive(Clone)]
struct Resolved {
    /// The element's own `transform` (the translation for the group of a
    /// `use`).
    own: Matrix,
    /// From the element's user space (after its own transform) to the
    /// content box.
    total: Matrix,
    /// The fill bounding box in the element's user space; for a group, the
    /// union of its children's boxes. `None` if there is none.
    bbox: Option<Rect>,
    /// The stroke bounding box in the element's user space: the fill box
    /// grown by half the stroke width of a shape that strokes (the reference
    /// box of the basic shapes of `clip-path`); for a group, the union of
    /// its children's.
    stroke_bbox: Option<Rect>,
    /// For a `use` element without content: where its box is.
    empty_offset: Option<Matrix>,
    /// For a shape.
    geometry: Option<Arc<ShapeGeometry>>,
    /// For a text: the CSS px of a unit of its user space ([`Space::scale_in`]).
    scale: f32,
    /// The basis of the percentages of the node and the reference box of
    /// its `transform`: those of the nearest viewport around it.
    viewport: Viewport,
    reference: Rect,
    /// For an element with a viewport: the matrix of the space of the
    /// viewport and the viewport rectangle in it.
    view_rect: Option<(Matrix, Rect)>,
}

impl Resolved {
    fn none() -> Self {
        Resolved {
            own: Matrix::IDENTITY,
            total: Matrix::IDENTITY,
            bbox: None,
            stroke_bbox: None,
            empty_offset: None,
            geometry: None,
            scale: 1.0,
            viewport: Viewport::default(),
            reference: Rect::default(),
            view_rect: None,
        }
    }

    /// The element as the target of a mask that is in the `<svg>` `home`: in
    /// the space of the content box.
    fn target(&self, home: &Home, outer: &Outer) -> Target {
        Target {
            matrix: self.total,
            bbox: self.bbox,
            viewport: home.viewport(outer),
        }
    }

    /// The element as the target of a paint server in `home` that paints a path
    /// which `transform` maps to the content box: in the space of the path.
    /// `None` if the path has no area there.
    fn path_target(&self, transform: &Matrix, home: &Home, outer: &Outer) -> Option<Target> {
        let matrix = if *transform == self.total {
            Matrix::IDENTITY
        } else {
            transform.invert()?.multiply(&self.total)
        };
        Some(Target {
            matrix,
            ..self.target(home, outer)
        })
    }
}

/// A group that the pass over the nodes has not left yet.
struct Open {
    index: usize,
    /// The union so far of the children's boxes, in the group's user space.
    acc: Option<Rect>,
    /// The same for the stroke boxes.
    stroke_acc: Option<Rect>,
    /// The translation of the `use` element inside, once it is known, and the
    /// boxes of the copy without it.
    offset: Option<(Matrix, OwnBoxes)>,
    /// For an element with a viewport: the viewport and reference box
    /// around it, which apply again after it.
    outer_space: Option<(Viewport, Rect)>,
    /// [`Space::linear`] around it.
    linear: Matrix,
    /// The `viewBox` transform of that element.
    content: Matrix,
}

/// The fill and the stroke bounding box of an element in its user space.
#[derive(Clone, Copy, Default)]
pub(super) struct OwnBoxes {
    pub(super) fill: Rect,
    pub(super) stroke: Rect,
}

/// The viewport, the matrix of the user space of the `<svg>` and the
/// reference box of `transform`.
#[derive(Clone, Copy)]
struct Space {
    base: Matrix,
    viewport: Viewport,
    reference: Rect,
    /// The opacity of the groups around that have no layer.
    folded: f32,
    /// The user space around the next node with respect to the content box, without
    /// the translation: the size of the text on the screen depends on it.
    linear: Matrix,
}

impl Space {
    fn of(base: Matrix, viewport: Viewport) -> Self {
        Space {
            base,
            viewport,
            reference: viewport.rect(),
            folded: 1.0,
            linear: base,
        }
    }

    /// How many CSS px a unit of the user space of an element with `style` is, on
    /// average over the directions.
    fn scale_in(&self, style: &ComputedStyle) -> f32 {
        mean_scale(&self.linear_with(style))
    }

    /// [`Space::linear`] in an element with `style`.
    fn linear_with(&self, style: &ComputedStyle) -> Matrix {
        // The boxes change only the translation, but for percentages of a
        // `transform-box`.
        let boxes = OwnBoxes {
            fill: Rect::default(),
            stroke: Rect::default(),
        };
        let own = own_transform(style, self.reference, &boxes);
        self.linear.multiply(&own)
    }

    /// [`Space::linear`] in `group`, without the `viewBox` of one.
    fn linear_in(&self, group: &Group) -> Matrix {
        match (&group.style, &group.kind) {
            (Some(style), GroupKind::Plain | GroupKind::View(_)) => self.linear_with(style),
            _ => self.linear,
        }
    }
}

/// How much longer `matrix` makes a line, on average over the directions.
fn mean_scale(matrix: &Matrix) -> f32 {
    let squares = [matrix.a, matrix.b, matrix.c, matrix.d].map(|v| v * v);
    (squares.iter().sum::<f32>() / 2.0).sqrt()
}

impl SvgContent {
    /// True if an element of the content has a `mix-blend-mode`: the
    /// element blends with what the `<svg>` element's stacking context
    /// painted below it.
    pub fn has_blend(&self) -> bool {
        self.nodes.iter().any(|node| match node {
            Node::BeginGroup(group) => group.style.as_ref().is_some_and(|s| s.has_blend_mode()),
            Node::Shape(shape) => shape.style.has_blend_mode(),
            Node::EndGroup => false,
        })
    }

    /// A viewport with a width or height of 0 has no `viewBox` transform:
    /// the user space is the viewport's (measured in Chromium 148, with
    /// `viewBox` origins and `preserveAspectRatio` values; the max-width
    /// of 100% of a player icon in a box of width 0 makes such a viewport).
    /// The percentages still refer to the `viewBox` size (`svg-percent-zero`
    /// in `tools/probes/css-videojs-2c.json`).
    fn space(&self, size: Size) -> Space {
        let (base, reference) = match self.view_box {
            Some(vb) => {
                let base = if size.width > 0.0 && size.height > 0.0 {
                    view_box_transform(vb, self.preserve_aspect_ratio, size)
                } else {
                    Matrix::IDENTITY
                };
                (base, Size::new(vb.width, vb.height))
            }
            None => (Matrix::IDENTITY, size),
        };
        Space::of(base, Viewport::of(reference.width, reference.height))
    }

    /// The matrices, geometry and bounding box of every node, for a
    /// content box of `size`; one entry per node, in the same order.
    fn resolve(&self, space: &Space) -> Vec<Resolved> {
        let mut out: Vec<Resolved> = Vec::with_capacity(self.nodes.len());
        let mut open: Vec<Open> = Vec::new();
        // The viewport that applies at the node: the `<svg>` element's, or
        // that of the innermost one inside.
        let mut cur = *space;
        for node in &self.nodes {
            match node {
                Node::BeginGroup(group) => {
                    let view = match &group.kind {
                        GroupKind::View(view) => Some(ViewSpace::of(view, &cur)),
                        _ => None,
                    };
                    let mut frame = Open {
                        index: out.len(),
                        acc: None,
                        stroke_acc: None,
                        offset: None,
                        outer_space: None,
                        linear: cur.linear,
                        content: Matrix::IDENTITY,
                    };
                    cur.linear = cur.linear_in(group);
                    out.push(Resolved {
                        viewport: cur.viewport,
                        reference: cur.reference,
                        view_rect: view.as_ref().map(|v| (v.shift, v.rect)),
                        ..Resolved::none()
                    });
                    if let Some(view) = view {
                        frame.content = view.content;
                        frame.outer_space = Some((cur.viewport, cur.reference));
                        cur.viewport = view.viewport;
                        cur.reference = view.viewport.rect();
                        cur.linear = cur.linear.multiply(&view.content);
                    }
                    open.push(frame);
                }
                Node::EndGroup => {
                    out.push(Resolved::none());
                    let Some(frame) = open.pop() else {
                        continue;
                    };
                    cur.linear = frame.linear;
                    if let Some((viewport, reference)) = frame.outer_space {
                        cur.viewport = viewport;
                        cur.reference = reference;
                    }
                    close_group(&mut out, &mut open, &frame, self);
                }
                Node::Shape(shape) => {
                    let r = self.resolve_shape(shape, &cur);
                    if let Some(top) = open.last_mut()
                        && r.geometry.as_ref().is_some_and(|g| g.contributes)
                    {
                        top.acc = union(top.acc, r.bbox.map(|b| r.own.map_rect(&b)));
                        let stroke = r.stroke_bbox.map(|b| r.own.map_rect(&b));
                        top.stroke_acc = union(top.stroke_acc, stroke);
                    }
                    out.push(r);
                }
            }
        }
        self.place(space.base, &mut out);
        out
    }

    /// [`SvgContent::resolve`] for a shape, without the matrices around it.
    fn resolve_shape(&self, shape: &Shape, space: &Space) -> Resolved {
        let scale = match shape.geometry {
            Geometry::Text(_) => space.scale_in(&shape.style),
            _ => 1.0,
        };
        let geometry = match &shape.geometry {
            Geometry::Text(block) => text_geometry(block, space.viewport, scale),
            other => shape_geometry(other, space.viewport),
        };
        let stroke = match shape.geometry {
            Geometry::Image(_) | Geometry::Html(_) => geometry.bbox,
            _ => self.stroke_box(&shape.style, space.viewport, geometry.bbox),
        };
        let boxes = OwnBoxes {
            fill: geometry.bbox,
            stroke,
        };
        Resolved {
            own: own_transform(&shape.style, space.reference, &boxes),
            bbox: Some(boxes.fill),
            stroke_bbox: Some(boxes.stroke),
            geometry: Some(Arc::new(geometry)),
            scale,
            viewport: space.viewport,
            reference: space.reference,
            ..Resolved::none()
        }
    }

    /// Sets the matrices to the content box in `resolved`: the transform of a
    /// group can depend on the boxes of its children, so they come last.
    fn place(&self, base: Matrix, resolved: &mut [Resolved]) {
        let mut around: Vec<Matrix> = Vec::new();
        let mut parent = base;
        for (node, r) in self.nodes.iter().zip(resolved) {
            match node {
                Node::BeginGroup(_) => {
                    r.total = parent.multiply(&r.own);
                    if let Some((matrix, _)) = &mut r.view_rect {
                        *matrix = parent.multiply(matrix);
                    }
                    around.push(parent);
                    parent = r.total;
                }
                Node::EndGroup => parent = around.pop().unwrap_or(base),
                Node::Shape(_) => r.total = parent.multiply(&r.own),
            }
        }
    }

    /// True if all that the content draws with `base` is in `area`, a rectangle of
    /// the space that `base` leads to. False too where that is not easy to
    /// say: a text, a marker.
    pub(super) fn draws_inside(&self, base: Matrix, viewport: Viewport, area: Rect) -> bool {
        let resolved = self.resolve(&Space::of(base, viewport));
        self.nodes.iter().zip(&resolved).all(|(node, r)| {
            let (Node::Shape(shape), Some(geometry)) = (node, &r.geometry) else {
                return true;
            };
            let style = &shape.style;
            let easy = !matches!(shape.geometry, Geometry::Text(_))
                && !shape.markers.draws
                && style.vector_effect != VectorEffect::NonScalingStroke;
            // How far a corner of the stroke is from the path, in half widths.
            let reach = match style.stroke_linejoin {
                StrokeLinejoin::Miter => style.stroke_miterlimit.max(1.5),
                _ => 1.5,
            };
            let stroke = stroke_style(style, r.viewport).filter(|_| style.stroke != SvgPaint::None);
            let out = stroke.map_or(0.0, |s| s.width / 2.0 * reach);
            let b = r.total.map_rect(&grow(geometry.bbox, out));
            let slack = 1e-3 * (area.width + area.height);
            easy && b.x >= area.x - slack
                && b.y >= area.y - slack
                && b.right() <= area.right() + slack
                && b.bottom() <= area.bottom() + slack
        })
    }

    /// The drawing commands of the content for a content box of `size`,
    /// appended to `out`. Groups are balanced.
    pub fn draw(&self, size: Size, out: &mut Vec<SvgDrawItem>) {
        let space = self.space(size);
        let mut pass = Pass::new(Outer {
            svg: self.svg,
            viewport: space.viewport,
        });
        self.draw_in(&space, &mut pass, out);
    }

    /// [`SvgContent::draw`] in the space `space`.
    fn draw_in(&self, space: &Space, pass: &mut Pass, out: &mut Vec<SvgDrawItem>) {
        let resolved = self.resolve(space);
        // What each open group pushed.
        let mut stack: Vec<OpenGroup> = Vec::new();
        // The opacity of the groups without a layer, which multiplies the
        // alpha of each paint.
        let mut folded = space.folded;
        // The style of the group before.
        let mut before: Option<&Arc<ComputedStyle>> = None;
        for (node, r) in self.nodes.iter().zip(&resolved) {
            match node {
                Node::BeginGroup(group) => {
                    let mut clips = usize::from(push_clip(group.clip.as_deref(), r, pass, out));
                    if let Some(region) = view_clip(group, r) {
                        out.push(SvgDrawItem::PushClip(region));
                        clips += 1;
                    }
                    let opacity = group.style.as_ref().map_or(1.0, |s| s.opacity);
                    let blend = group
                        .style
                        .as_ref()
                        .map_or(MixBlendMode::Normal, |s| s.mix_blend_mode);
                    let layer = group.layer && (opacity < 1.0 || blend != MixBlendMode::Normal);
                    let mut open = OpenGroup {
                        layer,
                        clips,
                        masked: false,
                        filtered: false,
                        folded,
                        context: None,
                    };
                    if layer {
                        out.push(SvgDrawItem::PushOpacity(opacity, blend));
                    } else if opacity < 1.0 {
                        folded *= opacity.max(0.0);
                    }
                    if let Some(style) = &group.style {
                        open.masked = self.push_mask(style, r, pass, out);
                        open.filtered = self.push_filter(style, r, out);
                    }
                    if let GroupKind::UseOffset(UseOffset { context: true, .. }) = group.kind
                        && let Some(style) = before
                    {
                        let context = self.context_paints(style, r, pass);
                        open.context = Some(AroundPaints(pass.context.replace(context)));
                    }
                    before = group.style.as_ref();
                    stack.push(open);
                }
                Node::EndGroup => {
                    if let Some(open) = stack.pop() {
                        folded = open.folded;
                        open.end(pass, out);
                    }
                }
                Node::Shape(shape) => {
                    let clipped = push_clip(shape.clip.as_deref(), r, pass, out);
                    self.draw_shape(shape, r, folded, pass, out);
                    if clipped {
                        out.push(SvgDrawItem::PopClip);
                    }
                }
            }
        }
        while let Some(open) = stack.pop() {
            open.end(pass, out);
        }
    }

    /// The paints that the element with `style` gives to the content that it draws.
    fn context_paints(
        &self,
        style: &ComputedStyle,
        r: &Resolved,
        pass: &mut Pass,
    ) -> Arc<ContextPaints> {
        let mut paint = |paint| self.draw_paint((paint, style), (r, &r.total), (1.0, 1.0), pass);
        Arc::new(ContextPaints {
            fill: paint(&style.fill),
            stroke: paint(&style.stroke),
            matrix: r.total,
        })
    }

    /// Pushes the masks of an element with `style`; false if it has none.
    fn push_mask(
        &self,
        style: &ComputedStyle,
        r: &Resolved,
        pass: &mut Pass,
        out: &mut Vec<SvgDrawItem>,
    ) -> bool {
        let mut layers = Vec::new();
        for (i, image) in style.mask_image.iter().enumerate() {
            if let MaskImage::Reference(id) = image
                && let Some(Some(mask)) = self.references.masks.get(id)
            {
                layers.push(mask_layer(mask, style, i, r, pass));
            }
        }
        if layers.is_empty() {
            return false;
        }
        out.push(SvgDrawItem::PushMask(Arc::from(layers)));
        true
    }

    /// Starts the filter group of an element with `style`; false if it has no filter.
    fn push_filter(&self, style: &ComputedStyle, r: &Resolved, out: &mut Vec<SvgDrawItem>) -> bool {
        let place = (r.bbox, r.viewport);
        let filters = &self.references.filters;
        let Some(functions) = filter::functions(&style.filter, filters, place, true) else {
            return false;
        };
        out.push(SvgDrawItem::PushFilter(Arc::new(SvgFilter {
            functions,
            color: style.color,
            matrix: r.total,
        })));
        true
    }

    /// What `paint` of an element with `style` gives for a path with
    /// `transform`, with the opacity of the paint (`own`) and of the groups
    /// (`folded`); `None` if it draws nothing.
    fn draw_paint(
        &self,
        (paint, style): (&SvgPaint, &ComputedStyle),
        (r, transform): (&Resolved, &Matrix),
        (own, folded): (f32, f32),
        pass: &mut Pass,
    ) -> Option<DrawPaint> {
        if let SvgPaint::Url { url, .. } = paint
            && let Some(Some(server)) = self.references.servers.get(url)
        {
            let opacity = (own * folded).clamp(0.0, 1.0);
            let target = r.path_target(transform, &server.home, &pass.outer)?;
            let used = match &server.kind {
                ServerKind::Nothing => Used::Nothing,
                ServerKind::Gradient(gradient) => gradient.resolve(&target, opacity),
                ServerKind::Pattern(pattern) => {
                    let items = |content: &Arc<_>, viewport| pass.pattern(content, viewport);
                    pattern.resolve(&target, opacity, items)
                }
            };
            match used {
                Used::Paint(paint) => return Some(paint),
                Used::Nothing => return None,
                Used::Fallback => {}
            }
        }
        if let SvgPaint::ContextFill | SvgPaint::ContextStroke = paint {
            let context = pass.context.as_ref()?;
            return context.paint(paint, transform, own * folded);
        }
        let color = with_alpha(paint.used_color(style.color)?, own);
        (!color.is_transparent()).then(|| DrawPaint::Color(with_alpha(color, folded)))
    }

    /// True if `paint` of an element with `style` can draw something.
    fn paints(&self, paint: &SvgPaint, style: &ComputedStyle, opacity: f32) -> bool {
        if let SvgPaint::Url { url, .. } = paint
            && let Some(Some(_)) = self.references.servers.get(url)
        {
            return opacity > 0.0;
        }
        if let SvgPaint::ContextFill | SvgPaint::ContextStroke = paint {
            return opacity > 0.0;
        }
        paint
            .used_color(style.color)
            .is_some_and(|c| !with_alpha(c, opacity).is_transparent())
    }

    /// The fill box `bbox` of a shape grown by half its stroke width, if it
    /// strokes. (The exact stroke box of a slanted line is tighter at its
    /// ends; a rectangle's is exact.)
    fn stroke_box(&self, style: &ComputedStyle, viewport: Viewport, bbox: Rect) -> Rect {
        if self.paints(&style.stroke, style, 1.0) {
            grown_box(style, viewport, bbox)
        } else {
            bbox
        }
    }

    /// The commands of one shape.
    ///
    /// `folded` is the opacity of the enclosing groups that have no layer.
    fn draw_shape(
        &self,
        shape: &Shape,
        r: &Resolved,
        folded: f32,
        pass: &mut Pass,
        out: &mut Vec<SvgDrawItem>,
    ) {
        let viewport = r.viewport;
        let style = &shape.style;
        let Some(geometry) = r.geometry.as_ref() else {
            return;
        };
        let hit_path = match &geometry.text {
            Some(text) => text.hit.as_ref(),
            None => geometry.path.as_ref(),
        };
        // A filter can draw without a source.
        let has_filter = style.has_filter();
        let html = (shape.node).filter(|_| matches!(shape.geometry, Geometry::Html(_)));
        if hit_path.is_none() && !shape.markers.draws && !has_filter && html.is_none() {
            return;
        }
        let image = match &shape.geometry {
            Geometry::Image(image) => Some(image),
            _ => None,
        };
        if let (Some(node), Some(path)) = (shape.node.or(shape.hit), hit_path) {
            if image.is_none() {
                hit_shape(node, style, path, r.total, viewport, out);
            } else if image::is_hit(style) {
                out.push(SvgDrawItem::Hit(Box::new(HitShape {
                    node,
                    path: Arc::clone(path),
                    transform: r.total,
                    fill: Some(FillRule::NonZero),
                    stroke_width: None,
                })));
            }
        }
        let part = part_of(shape, geometry, r.total);
        let anti_alias = !matches!(
            style.shape_rendering,
            ShapeRendering::OptimizeSpeed | ShapeRendering::CrispEdges
        );
        let opacity = style.opacity;
        // With one paint, the opacity multiplies its alpha; with two, the
        // shape is a group. A shape with a `mix-blend-mode` is a group too. A
        // text is a group whenever it is translucent: its pieces can have
        // their own paints and its glyphs can overlap.
        let blend = style.mix_blend_mode;
        let two = opacity < 1.0
            && (geometry.text.is_some()
                || image.is_some()
                || html.is_some()
                || shape.markers.draws
                || style.has_filter()
                || self.paints(&style.fill, style, style.fill_opacity)
                    && self.paints(&style.stroke, style, style.stroke_opacity)
                    && stroke_style(style, viewport).is_some());
        let layer = shape.layered && (two || blend != MixBlendMode::Normal);
        let paint_opacity = if layer { folded } else { opacity * folded };
        let mut inner = Vec::new();
        let look = (paint_opacity, anti_alias);
        if let Some(part) = &part {
            self.paint_part(&mut inner, (part, shape), r, look, pass);
        }
        for fragment in geometry.text.iter().flat_map(|text| &text.fragments) {
            self.draw_text(&mut inner, (fragment, shape), r, look, pass);
        }
        let picture = image.and_then(|image| image.picture(style, geometry.bbox, r.total));
        inner.extend(picture.map(|picture| SvgDrawItem::Image(Box::new(picture))));
        inner.extend(html.map(SvgDrawItem::Html));
        // A path that only moves has nothing else to draw.
        if part.is_none() && shape.markers.draws {
            self.draw_markers(shape, r, paint_opacity, pass, &mut inner);
        }
        if inner.is_empty() && !has_filter {
            return;
        }
        if layer {
            out.push(SvgDrawItem::PushOpacity(opacity, blend));
        }
        let masked = self.push_mask(style, r, pass, out);
        let filtered = self.push_filter(style, r, out);
        out.append(&mut inner);
        if filtered {
            out.push(SvgDrawItem::PopFilter);
        }
        if masked {
            out.push(SvgDrawItem::PopMask);
        }
        if layer {
            out.push(SvgDrawItem::PopOpacity);
        }
    }

    /// The fill, the stroke and the markers of one part, with `paint_opacity`
    /// folded into the paint.
    fn paint_part(
        &self,
        out: &mut Vec<SvgDrawItem>,
        (part, shape): (&Part, &Shape),
        r: &Resolved,
        (paint_opacity, anti_alias): (f32, bool),
        pass: &mut Pass,
    ) {
        let style = &*part.style;
        if style.visibility != Visibility::Visible {
            return;
        }
        for paints in style.rare_inherited().paint_order.parts() {
            match paints {
                ShapePart::Fill => {
                    let fill = (style.fill_opacity, paint_opacity);
                    let paint = (&style.fill, style);
                    if let Some(paint) = self.draw_paint(paint, (r, &part.transform), fill, pass) {
                        part.fill(out, (paint, fill.0 * fill.1), anti_alias);
                    }
                }
                ShapePart::Stroke => {
                    self.stroke_part(out, (part, shape), r, (paint_opacity, anti_alias), pass);
                }
                ShapePart::Markers if shape.markers.draws => {
                    self.draw_markers(shape, r, paint_opacity, pass, out);
                }
                ShapePart::Markers => {}
            }
        }
    }

    /// Characters of a text: their shadows, the lines below them, the glyphs and the
    /// lines over them.
    fn draw_text(
        &self,
        out: &mut Vec<SvgDrawItem>,
        (fragment, shape): (&PlacedFragment, &Shape),
        r: &Resolved,
        look: (f32, bool),
        pass: &mut Pass,
    ) {
        let style = &fragment.style;
        if style.visibility != Visibility::Visible {
            return;
        }
        let transform = r.total.multiply(&fragment.matrix);
        let glyphs = Part {
            path: fragment.path.clone(),
            glyphs: Arc::clone(&fragment.runs),
            transform,
            style: Arc::clone(style),
        };
        let lines = |over: bool| {
            let lines = fragment.lines.iter().filter(move |line| line.over == over);
            lines.map(|line| Part {
                path: Some(Arc::clone(&line.path)),
                glyphs: Arc::from([]),
                transform,
                style: Arc::clone(&line.style),
            })
        };
        // The first shadow is on top.
        for shadow in style.text_shadow.iter().rev() {
            if self.paints(&style.fill, style, 1.0) && pass.shadow(1 + fragment.lines.len()) {
                let lines = lines(false).chain(lines(true));
                let parts: Vec<Part> = lines.chain([glyphs.copy()]).collect();
                draw_shadow(out, &parts, shadow, (style, look), r.scale);
            }
        }
        let parts = lines(false).chain([glyphs]).chain(lines(true));
        for part in parts {
            self.paint_part(out, (&part, shape), r, look, pass);
        }
    }

    /// The stroke of one part.
    fn stroke_part(
        &self,
        out: &mut Vec<SvgDrawItem>,
        (part, shape): (&Part, &Shape),
        r: &Resolved,
        (paint_opacity, anti_alias): (f32, bool),
        pass: &mut Pass,
    ) {
        let style = &*part.style;
        let (Some(mut stroke), Some(path)) = (stroke_style(style, r.viewport), &part.path) else {
            return;
        };
        if let Some(scale) = dash_scale(shape.path_length, path) {
            stroke.scale_dashes(scale);
        }
        let (path, transform) = if style.vector_effect == VectorEffect::NonScalingStroke {
            // The stroke is made in the space of the content box (SVG 2
            // §13.8): the path goes there, and the width and dashes stay.
            match path.transformed(&part.transform) {
                Some(path) => (Arc::new(path), Matrix::IDENTITY),
                None => return,
            }
        } else {
            (Arc::clone(path), part.transform)
        };
        let opacity = (style.stroke_opacity, paint_opacity);
        let stroke_paint = (&style.stroke, style);
        let Some(paint) = self.draw_paint(stroke_paint, (r, &transform), opacity, pass) else {
            return;
        };
        let size = part.glyphs.iter().map(|run| run.size).fold(0.0, f32::max);
        if let Some(stroke) = glyph_stroke(&stroke, size)
            && part.has_masks()
            && style.vector_effect != VectorEffect::NonScalingStroke
        {
            part.glyph_masks(out, paint, Some(stroke));
            return;
        }
        out.push(SvgDrawItem::Stroke {
            path,
            transform,
            paint,
            stroke: Arc::new(stroke),
            anti_alias,
        });
    }

    /// The markers of `shape`, with `opacity`.
    fn draw_markers(
        &self,
        shape: &Shape,
        r: &Resolved,
        opacity: f32,
        pass: &mut Pass,
        out: &mut Vec<SvgDrawItem>,
    ) {
        let style = &shape.style;
        let (Some(geometry), Visibility::Visible) = (&r.geometry, style.visibility) else {
            return;
        };
        let vertices = match (&geometry.path, &shape.geometry) {
            (Some(path), _) => marker::vertices(path),
            (None, Geometry::Point(Some(point))) => vec![Vertex {
                point: *point,
                angle: 0.0,
                place: Place::End,
            }],
            _ => return,
        };
        let defs = style.rare_inherited().markers().map(|url| {
            let def = url.and_then(|url| self.references.markers.get(url));
            def.and_then(Option::as_ref)
        });
        let context = defs.iter().flatten().any(|def| def.content.uses_context());
        let context = context.then(|| self.context_paints(style, r, pass));
        let width = style.stroke_width.resolve(r.viewport.diagonal);
        for vertex in &vertices {
            let [start, mid, end] = defs;
            let def = match vertex.place {
                Place::Start => start,
                Place::Mid => mid,
                Place::End => end,
            };
            let Some(def) = def else {
                continue;
            };
            let viewport = def.home.viewport(&pass.outer);
            let Some(placed) = def.place(vertex, width, viewport) else {
                continue;
            };
            let clip = placed.clip.filter(|_| shape.markers.clips);
            if let Some((space, rect)) = clip {
                let region = rect_region(&r.total.multiply(&space), rect);
                out.push(SvgDrawItem::PushClip(region));
            }
            let space = Space {
                folded: opacity,
                ..Space::of(r.total.multiply(&placed.matrix), viewport)
            };
            pass.copy_with(&def.content, &space, context.clone(), out);
            if clip.is_some() {
                out.push(SvgDrawItem::PopClip);
            }
        }
    }

    /// True if something in the content has a paint of the context.
    fn uses_context(&self) -> bool {
        self.nodes.iter().any(Node::uses_context)
    }

    /// The bounding box of every element of the `<svg>` that has a box in
    /// Chromium (`g`, `a`, `use` and the shapes; not the elements in a
    /// copy that a `use` draws), in the coordinates of the content box of
    /// size `size`, for the box dump.
    pub fn element_boxes(&self, size: Size) -> Vec<(NodeId, Rect)> {
        let space = self.space(size);
        let resolved = self.resolve(&space);
        let mut boxes = Vec::new();
        for (node, r) in self.nodes.iter().zip(&resolved) {
            let id = match node {
                Node::BeginGroup(group) => group.node,
                // It has a box of its own in the tree.
                Node::Shape(shape) if matches!(shape.geometry, Geometry::Html(_)) => None,
                Node::Shape(shape) => shape.node,
                Node::EndGroup => None,
            };
            let Some(id) = id else {
                continue;
            };
            let local = r.bbox.unwrap_or_else(|| {
                r.empty_offset
                    .map_or_else(Rect::default, |m| m.map_rect(&Rect::default()))
            });
            boxes.push((id, r.total.map_rect(&local)));
        }
        boxes
    }

    /// The places of the `foreignObject` elements for a content box of `size`, in document
    /// order.
    pub(super) fn html_places(&self, size: Size) -> Vec<HtmlPlace> {
        let resolved = self.resolve(&self.space(size));
        let mut places = Vec::new();
        for (node, r) in self.nodes.iter().zip(&resolved) {
            if let Node::Shape(shape) = node
                && let (Geometry::Html(_), Some(node)) = (&shape.geometry, shape.node)
            {
                let area = r.bbox.unwrap_or_default();
                places.push(HtmlPlace {
                    node,
                    size: Size::new(area.width, area.height),
                    matrix: r.total.multiply(&Matrix::translate(area.x, area.y)),
                });
            }
        }
        places
    }

    /// For scripts (`getBBox`, `getTotalLength`): for each element that
    /// draws here, the fill bounding box in its user space (without its own
    /// transform) and, for a shape, the length of its path; under `None`,
    /// the box of the content in the user space of the `<svg>`. One call
    /// serves all the elements of the `<svg>`, so a script that asks for
    /// many of them resolves the content once.
    ///
    /// Also, for a `<text>` and the elements in it, the places of their characters.
    pub fn script_geometry(&self, size: Size) -> ScriptGeometry {
        let space = self.space(size);
        let resolved = self.resolve(&space);
        let mut all = ScriptGeometry::default();
        // The union of the top-level boxes.
        let mut depth = 0_usize;
        let mut union_box: Option<Rect> = None;
        for (n, r) in self.nodes.iter().zip(&resolved) {
            let id = match n {
                Node::BeginGroup(group) => {
                    if depth == 0 {
                        union_box = union(union_box, r.bbox.map(|b| r.own.map_rect(&b)));
                    }
                    depth += 1;
                    group.node
                }
                Node::EndGroup => {
                    depth = depth.saturating_sub(1);
                    None
                }
                Node::Shape(shape) => {
                    let contributes = r.geometry.as_ref().is_some_and(|g| g.contributes);
                    if depth == 0 && contributes {
                        union_box = union(union_box, r.bbox.map(|b| r.own.map_rect(&b)));
                    }
                    shape.node
                }
            };
            if let Some(id) = id {
                let length = r
                    .geometry
                    .as_ref()
                    .and_then(|g| g.path.as_ref())
                    .map_or(0.0, |p| p.length());
                // The first entry of an element wins.
                let boxes = &mut all.boxes;
                let entry = boxes.entry(Some(id));
                entry.or_insert((r.bbox.unwrap_or_default(), length));
            }
            if let Node::Shape(shape) = n
                && let Geometry::Text(block) = &shape.geometry
            {
                for (node, chars) in block.chars(r.viewport, r.scale) {
                    let bounds = chars.bounds().unwrap_or_default();
                    all.boxes.entry(Some(node)).or_insert((bounds, 0.0));
                    all.texts.entry(node).or_insert(chars);
                }
            }
        }
        (all.boxes).insert(None, (union_box.unwrap_or_default(), 0.0));
        all
    }
}

/// What scripts can ask about the elements of an `<svg>`
/// ([`SvgContent::script_geometry`]).
#[derive(Clone, Debug, Default)]
pub struct ScriptGeometry {
    /// The fill bounding box in the user space of each element that draws, and the
    /// length of the path of a shape; under `None` the box of the content.
    pub boxes: HashMap<Option<NodeId>, (Rect, f32)>,
    /// The characters of each `<text>` and of the elements in it.
    pub texts: HashMap<NodeId, TextChars>,
}

/// What a group of [`SvgContent::draw_in`] pushed.
struct OpenGroup {
    layer: bool,
    clips: usize,
    masked: bool,
    filtered: bool,
    /// The opacity that applied to the paints before it.
    folded: f32,
    /// The context paints around it, if it has its own.
    context: Option<AroundPaints>,
}

/// The context paints that apply again after a group with its own; there can be none.
struct AroundPaints(Option<Arc<ContextPaints>>);

impl OpenGroup {
    fn end(self, pass: &mut Pass, out: &mut Vec<SvgDrawItem>) {
        if let Some(AroundPaints(context)) = self.context {
            pass.context = context;
        }
        if self.filtered {
            out.push(SvgDrawItem::PopFilter);
        }
        if self.masked {
            out.push(SvgDrawItem::PopMask);
        }
        if self.layer {
            out.push(SvgDrawItem::PopOpacity);
        }
        out.extend((0..self.clips).map(|_| SvgDrawItem::PopClip));
    }
}

/// Layer `index` of the masks of the element with `style`: what `mask` shows.
fn mask_layer(
    mask: &MaskDef,
    style: &ComputedStyle,
    index: usize,
    r: &Resolved,
    pass: &mut Pass,
) -> SvgMaskLayer {
    let at = |len: usize| index.checked_rem(len);
    let mode = at(style.mask_mode.len()).and_then(|i| style.mask_mode.get(i));
    let composite = at(style.mask_composite.len()).and_then(|i| style.mask_composite.get(i));
    let mut items = Vec::new();
    let target = r.target(&mask.home, &pass.outer);
    if let Some(placed) = mask.place(&target) {
        let content = pass.copy(placed.content, placed.matrix, target.viewport);
        if !content.is_empty() {
            items.push(SvgDrawItem::PushClip(rect_region(&r.total, placed.area)));
            items.extend(content);
            items.push(SvgDrawItem::PopClip);
        }
    }
    SvgMaskLayer {
        luminance: match mode {
            Some(MaskMode::Alpha) => false,
            Some(MaskMode::Luminance) => true,
            _ => mask.luminance,
        },
        composite: composite.copied().unwrap_or_default(),
        images: image::images_in(&items),
        items,
    }
}

/// What [`Pass`] and [`Resolved`] are for a box outside of inline SVG with a
/// border box of `size`: the space is that of the border box.
fn box_target(size: Size) -> (Resolved, Pass) {
    let viewport = Viewport::of(size.width, size.height);
    let rect = Rect::new(0.0, 0.0, size.width, size.height);
    let resolved = Resolved {
        bbox: Some(rect),
        stroke_bbox: Some(rect),
        viewport,
        reference: rect,
        ..Resolved::none()
    };
    let outer = Outer {
        svg: None,
        viewport,
    };
    (resolved, Pass::new(outer))
}

/// The region of the clip path `clip` for a box with a border box of `size`.
pub(super) fn box_clip_region(clip: &super::ClipDef, size: Size) -> Option<ClipRegion> {
    let (r, mut pass) = box_target(size);
    let boxes = (r.bbox, r.stroke_bbox);
    resolve(clip, &r.total, boxes, &mut pass.env(&r), 0)
}

/// Layer `index` of the masks of a box with `style` and a border box of
/// `size`.
pub(super) fn box_mask_layer(
    mask: &MaskDef,
    style: &ComputedStyle,
    index: usize,
    size: Size,
) -> SvgMaskLayer {
    let (r, mut pass) = box_target(size);
    mask_layer(mask, style, index, &r, &mut pass)
}

/// Ends the group `frame`: stores its transform and its box, and adds the box to
/// the group around.
fn close_group(out: &mut [Resolved], open: &mut [Open], frame: &Open, content: &SvgContent) {
    let Some(Node::BeginGroup(group)) = content.nodes.get(frame.index) else {
        return;
    };
    let Some(r) = out.get_mut(frame.index) else {
        return;
    };
    r.bbox = frame.acc;
    r.stroke_bbox = frame.stroke_acc;
    r.empty_offset = frame.offset.map(|(offset, _)| offset);
    let own = OwnBoxes {
        fill: frame.acc.unwrap_or_default(),
        stroke: frame.stroke_acc.unwrap_or_default(),
    };
    // The box of a `use` for its transform is that of its copy before the
    // translation (measured in Chrome 159).
    let boxes = frame.offset.map_or(own, |(_, boxes)| boxes);
    let transform = match (&group.style, &group.kind) {
        (Some(style), GroupKind::Plain | GroupKind::View(_)) => {
            own_transform(style, r.reference, &boxes)
        }
        _ => Matrix::IDENTITY,
    };
    r.own = if let GroupKind::UseOffset(UseOffset { x, y, .. }) = &group.kind {
        Matrix::translate(x.resolve(r.viewport.width), y.resolve(r.viewport.height))
    } else if let Some((shift, _)) = &mut r.view_rect {
        *shift = transform.multiply(shift);
        shift.multiply(&frame.content)
    } else {
        transform
    };
    let Some(top) = open.last_mut() else {
        return;
    };
    // The translation group of a `use` tells the `use` where it is.
    if matches!(group.kind, GroupKind::UseOffset(_)) {
        top.offset = Some((r.own, own));
    }
    if let Some(b) = r.bbox {
        top.acc = union(top.acc, Some(r.own.map_rect(&b)));
    }
    if let Some(b) = r.stroke_bbox {
        top.stroke_acc = union(top.stroke_acc, Some(r.own.map_rect(&b)));
    }
}

fn union(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.union(&b)),
        (a, b) => a.or(b),
    }
}

/// The viewport of a symbol instance or of an `<svg>` in the content. Chromium
/// applies the `transform` of the element and shifts the viewport by its `x` and
/// `y` (measured, `tools/probes/svg-symbol.json`, cases `sym-xy-*`,
/// `sym-transform-*`).
struct ViewSpace {
    /// The translation by the `x` and `y`: the space of the viewport.
    shift: Matrix,
    /// The viewport rectangle at the origin of that space.
    rect: Rect,
    /// The `viewBox` transform into that space.
    content: Matrix,
    /// The viewport that the content sees: the `viewBox` size, else the viewport
    /// size (SVG 2 §8.2, §8.9).
    viewport: Viewport,
}

impl ViewSpace {
    /// The viewport `view` in `space`.
    fn of(view: &InnerView, space: &Space) -> Self {
        let width = clamp_length(view.width.resolve(space.viewport.width));
        let height = clamp_length(view.height.resolve(space.viewport.height));
        let (content, inner) = match view.view_box {
            Some(vb) if width > 0.0 && height > 0.0 => (
                view_box_transform(vb, view.preserve_aspect_ratio, Size::new(width, height)),
                (vb.width, vb.height),
            ),
            _ => (Matrix::IDENTITY, (width, height)),
        };
        ViewSpace {
            shift: Matrix::translate(
                view.x.resolve(space.viewport.width),
                view.y.resolve(space.viewport.height),
            ),
            rect: Rect::new(0.0, 0.0, width, height),
            content,
            viewport: Viewport::of(inner.0, inner.1),
        }
    }
}

/// The clip to the viewport of an element with one: the viewport rectangle if
/// the content is clipped. A size of zero disables rendering in SVG 2 §5.6, but
/// Chrome 159 draws the content (without the `viewBox`) if it is not clipped.
fn view_clip(group: &Group, r: &Resolved) -> Option<ClipRegion> {
    let GroupKind::View(view) = &group.kind else {
        return None;
    };
    let (matrix, rect) = r.view_rect.as_ref()?;
    view.clip.then(|| rect_region(matrix, *rect))
}

/// Resolves the clip path of the node with `r` and pushes the command;
/// true if it pushed one.
fn push_clip(
    clip: Option<&super::ClipDef>,
    r: &Resolved,
    pass: &mut Pass,
    out: &mut Vec<SvgDrawItem>,
) -> bool {
    let boxes = (r.bbox, r.stroke_bbox);
    let Some(region) = clip.and_then(|c| resolve(c, &r.total, boxes, &mut pass.env(r), 0)) else {
        return false;
    };
    out.push(SvgDrawItem::PushClip(region));
    true
}

/// The matrix of the transform properties of an element with `style`. Its
/// `transform-box` (CSS Transforms 1 §8,
/// <https://drafts.csswg.org/css-transforms-1/#transform-box>) refers to
/// `viewport` or to one of the `boxes` of the element.
pub(super) fn own_transform(style: &ComputedStyle, viewport: Rect, boxes: &OwnBoxes) -> Matrix {
    if !style.has_transform() {
        return Matrix::IDENTITY;
    }
    let reference = match style.rare().transform_box {
        TransformBox::ViewBox => viewport,
        TransformBox::FillBox | TransformBox::ContentBox => boxes.fill,
        TransformBox::StrokeBox | TransformBox::BorderBox => boxes.stroke,
    };
    style_transform(style, reference)
}

/// The fill box `bbox` of a shape with `style` with its stroke, if it has one.
pub(super) fn grown_box(style: &ComputedStyle, viewport: Viewport, bbox: Rect) -> Rect {
    let stroke = stroke_style(style, viewport).filter(|_| style.stroke != SvgPaint::None);
    grow(bbox, stroke.map_or(0.0, |s| s.width / 2.0))
}

/// `rect` with `by` more on each side.
fn grow(rect: Rect, by: f32) -> Rect {
    Rect::new(
        rect.x - by,
        rect.y - by,
        rect.width + 2.0 * by,
        rect.height + 2.0 * by,
    )
}

/// What a shape paints with one transform and style: its path, or characters of a
/// text.
struct Part {
    path: Option<Arc<SvgPath>>,
    /// The glyphs of characters, whose outlines are `path`.
    glyphs: Arc<[GlyphRun]>,
    transform: Matrix,
    style: Arc<ComputedStyle>,
}

impl Part {
    fn copy(&self) -> Part {
        Part {
            path: self.path.clone(),
            glyphs: Arc::clone(&self.glyphs),
            transform: self.transform,
            style: Arc::clone(&self.style),
        }
    }

    /// Fills the part with `paint`. Glyphs that are pictures take its opacity,
    /// `opacity` if it is no color.
    fn fill(
        &self,
        out: &mut Vec<SvgDrawItem>,
        (paint, opacity): (DrawPaint, f32),
        anti_alias: bool,
    ) {
        let pictures = match &paint {
            DrawPaint::Color(color) => *color,
            _ => with_alpha(Rgba::BLACK, opacity),
        };
        for run in self.glyphs.iter().filter(|run| run.pictures) {
            out.push(self.run(run, pictures, None));
        }
        let Some(path) = &self.path else {
            return;
        };
        if self.has_masks() {
            self.glyph_masks(out, paint, None);
        } else {
            out.push(SvgDrawItem::Fill {
                path: Arc::clone(path),
                transform: self.transform,
                paint,
                rule: self.style.fill_rule,
                anti_alias,
            });
        }
    }

    /// True if the part is glyphs of a size that is drawn from masks.
    fn has_masks(&self) -> bool {
        let Matrix { a, b, c, d, .. } = self.transform;
        let scale = (a * d - b * c).abs().sqrt();
        let fits = |run: &GlyphRun| run.size * scale <= MAX_MASK_SIZE;
        self.transform.is_affine()
            && scale > 0.0
            && scale.is_finite()
            && !self.glyphs.is_empty()
            && self.glyphs.iter().all(fits)
    }

    /// What the outlines of the glyphs with `stroke` are in: the corners of a stroke reach
    /// out by two widths.
    fn ink(&self, stroke: Option<(f32, StrokeJoin)>) -> Option<Rect> {
        let path = self.path.as_ref()?;
        Some(grow(
            path.bounds(),
            stroke.map_or(0.0, |(width, _)| 2.0 * width),
        ))
    }

    /// The command for the glyphs of `run` in one color.
    fn run(&self, run: &GlyphRun, color: Rgba, stroke: Option<(f32, StrokeJoin)>) -> SvgDrawItem {
        SvgDrawItem::Text(Box::new(SvgGlyphs {
            font: run.font,
            size: run.size,
            glyphs: Arc::clone(&run.glyphs),
            transform: self.transform,
            color,
            smoothing: self.style.used_font_smoothing(),
            stroke,
            pictures: run.pictures,
            ink: self.ink(stroke).filter(|_| !run.pictures),
        }))
    }

    /// The glyphs that are no pictures, or their stroke, in `paint`. They are a mask for a
    /// gradient or a pattern, as thick as black text (as in Chrome).
    fn glyph_masks(
        &self,
        out: &mut Vec<SvgDrawItem>,
        paint: DrawPaint,
        stroke: Option<(f32, StrokeJoin)>,
    ) {
        let runs = self.glyphs.iter().filter(|run| !run.pictures);
        if let DrawPaint::Color(color) = paint {
            out.extend(runs.map(|run| self.run(run, color, stroke)));
            return;
        }
        // The masks reach a little over the outlines.
        let Some(ink) = self.ink(stroke) else {
            return;
        };
        let size = self.glyphs.iter().map(|run| run.size).fold(0.0, f32::max);
        let area = ink.outset(size * 0.1);
        let Some(path) = path::rect_path(area, 0.0, 0.0, &mut 16) else {
            return;
        };
        let clip = SvgDrawItem::PushClip(rect_region(&self.transform, area));
        let runs = runs.map(|run| self.run(run, Rgba::BLACK, stroke));
        let items = std::iter::once(clip)
            .chain(runs)
            .chain([SvgDrawItem::PopClip]);
        out.push(SvgDrawItem::PushMask(Arc::from([SvgMaskLayer {
            luminance: false,
            composite: CompositeOperator::SourceOver,
            items: items.collect(),
            images: Arc::from([]),
        }])));
        out.push(SvgDrawItem::Fill {
            path: Arc::new(path),
            transform: self.transform,
            paint,
            rule: FillRule::NonZero,
            anti_alias: false,
        });
        out.push(SvgDrawItem::PopMask);
    }
}

/// The largest font size, in CSS px of the page, of glyphs that are drawn from masks.
const MAX_MASK_SIZE: f32 = 256.0;

/// The width and the corners of `stroke` around glyphs of the size `size`, if their masks
/// can have it: it has no dashes and the usual limit of miters.
fn glyph_stroke(stroke: &StrokeStyle, size: f32) -> Option<(f32, StrokeJoin)> {
    let join = match stroke.join {
        StrokeLinejoin::Miter => StrokeJoin::Miter,
        StrokeLinejoin::Round => StrokeJoin::Round,
        StrokeLinejoin::Bevel => StrokeJoin::Bevel,
    };
    let miter = join != StrokeJoin::Miter || stroke.miter_limit == 4.0;
    (stroke.dashes.is_none() && miter && stroke.width <= size).then_some((stroke.width, join))
}

/// Draws `parts` as one shadow of a text with `style`, where a unit is `scale` CSS
/// px. The lengths of the shadow are CSS px of the page, whatever the scale is
/// (measured in Chrome 159).
fn draw_shadow(
    out: &mut Vec<SvgDrawItem>,
    parts: &[Part],
    shadow: &TextShadow,
    (style, (opacity, anti_alias)): (&ComputedStyle, (f32, bool)),
    scale: f32,
) {
    let units = if scale > 0.0 { 1.0 / scale } else { 1.0 };
    let color = with_alpha(shadow.color.resolve(style.color), opacity);
    let Some(first) = parts.first().filter(|_| !color.is_transparent()) else {
        return;
    };
    let moved = Matrix::translate(shadow.x * units, shadow.y * units);
    let blurred = shadow.blur > 0.0;
    if blurred {
        out.push(SvgDrawItem::PushFilter(Arc::new(SvgFilter {
            functions: Arc::from([FilterFunction::Blur(shadow.blur / 2.0 * units)]),
            color: style.color,
            matrix: first.transform,
        })));
    }
    for part in parts {
        let part = Part {
            transform: part.transform.multiply(&moved),
            ..part.copy()
        };
        part.fill(out, (DrawPaint::Color(color), 1.0), anti_alias);
    }
    if blurred {
        out.push(SvgDrawItem::PopFilter);
    }
}

/// The path that `shape` paints; a text has its own way ([`SvgContent::draw_text`]).
fn part_of(shape: &Shape, geometry: &ShapeGeometry, total: Matrix) -> Option<Part> {
    if let Geometry::Image(_) | Geometry::Html(_) = shape.geometry {
        return None;
    }
    Some(Part {
        path: Some(Arc::clone(geometry.path.as_ref()?)),
        glyphs: Arc::from([]),
        transform: total,
        style: Arc::clone(&shape.style),
    })
}

/// The factor that `pathLength` gives to the dash lengths and the offset: the
/// length of the path over the author's length (SVG 2 §8.9.2).
fn dash_scale(path_length: Option<f32>, path: &SvgPath) -> Option<f32> {
    let author = path_length?;
    let length = path.length();
    let scale = length / author;
    (length > 0.0 && scale.is_finite() && scale > 0.0).then_some(scale)
}

/// The hit command of a shape element, if `pointer-events` lets its fill
/// or stroke take part (SVG 2 §16.4).
fn hit_shape(
    node: NodeId,
    style: &ComputedStyle,
    path: &Arc<SvgPath>,
    transform: Matrix,
    viewport: Viewport,
    out: &mut Vec<SvgDrawItem>,
) {
    let visible = style.visibility == Visibility::Visible;
    let fill_painted = !matches!(style.fill, SvgPaint::None);
    let stroke_painted = !matches!(style.stroke, SvgPaint::None);
    let (fill, stroke) = match style.pointer_events {
        // An element that a modal dialog makes inert gets no hit either.
        _ if style.is_inert => (false, false),
        PointerEvents::None => (false, false),
        PointerEvents::Auto | PointerEvents::VisiblePainted => {
            (visible && fill_painted, visible && stroke_painted)
        }
        PointerEvents::VisibleFill => (visible, false),
        PointerEvents::VisibleStroke => (false, visible),
        PointerEvents::Visible => (visible, visible),
        PointerEvents::Painted => (fill_painted, stroke_painted),
        PointerEvents::Fill => (true, false),
        PointerEvents::Stroke => (false, true),
        PointerEvents::All => (true, true),
    };
    let stroke_width = stroke
        .then(|| style.stroke_width.resolve(viewport.diagonal))
        .filter(|w| *w > 0.0 && w.is_finite());
    if !fill && stroke_width.is_none() {
        return;
    }
    out.push(SvgDrawItem::Hit(Box::new(HitShape {
        node,
        path: Arc::clone(path),
        transform,
        fill: fill.then_some(style.fill_rule),
        stroke_width,
    })));
}

/// `color` with its alpha multiplied by `alpha`.
pub(super) fn with_alpha(color: Rgba, alpha: f32) -> Rgba {
    if alpha >= 1.0 {
        return color;
    }
    Rgba {
        a: (f32::from(color.a) * alpha.max(0.0)).round() as u8,
        ..color
    }
}

/// The stroke of `style`, or `None` if its width is 0.
fn stroke_style(style: &ComputedStyle, viewport: Viewport) -> Option<StrokeStyle> {
    let width = style.stroke_width.resolve(viewport.diagonal);
    if !(width > 0.0 && width.is_finite()) {
        return None;
    }
    Some(StrokeStyle {
        width,
        cap: style.stroke_linecap,
        join: style.stroke_linejoin,
        miter_limit: style.stroke_miterlimit.max(1.0),
        dashes: dashes(&style.stroke_dasharray, viewport.diagonal),
        dash_offset: style.stroke_dashoffset.resolve(viewport.diagonal),
    })
    .filter(|s| s.dash_offset.is_finite())
}

/// The dash lengths of a `stroke-dasharray`, repeated to an even count
/// (SVG 2 §13.5.7); `None` for a solid stroke (`none`, or all zero).
fn dashes(array: &[LengthPercentage], diagonal: f32) -> Option<Arc<[f32]>> {
    let values: Vec<f32> = array.iter().map(|v| v.resolve(diagonal).max(0.0)).collect();
    let sum: f32 = values.iter().sum();
    if !(sum > 0.0 && sum.is_finite()) {
        return None;
    }
    let repeat = if values.len() % 2 == 1 { 2 } else { 1 };
    Some(
        values
            .iter()
            .cycle()
            .take(values.len() * repeat)
            .copied()
            .collect(),
    )
}

/// The places of the characters of a `<text>` and the box of the text, for a
/// viewport whose user space has `scale` CSS px for each unit.
pub(super) fn text_geometry(
    block: &super::text::TextBlock,
    viewport: Viewport,
    scale: f32,
) -> ShapeGeometry {
    let placed = place(block, viewport, scale);
    ShapeGeometry {
        path: None,
        bbox: placed.bbox.unwrap_or_default(),
        contributes: placed.bbox.is_some(),
        text: placed.bbox.is_some().then(|| Arc::new(placed)),
    }
}

/// The path and the bounding box of a shape, for a viewport.
pub(super) fn shape_geometry(geometry: &Geometry, viewport: Viewport) -> ShapeGeometry {
    let size = (viewport.width, viewport.height);
    // Basic shapes have at most 10 segments; their count was charged to
    // the document when the content was built.
    let mut budget = 16;
    let point_box = |p: Point| Rect::new(p.x, p.y, 0.0, 0.0);
    let finite = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    match geometry {
        Geometry::Path(p) => {
            ShapeGeometry::shape(Some(Arc::clone(p)), p.fill_bounds().unwrap_or_default())
        }
        Geometry::Point(Some(p)) => ShapeGeometry::shape(None, point_box(*p)),
        // The characters of a text are placed by `text_geometry`.
        Geometry::Text(_) | Geometry::Point(None) => ShapeGeometry::nothing(Rect::default()),
        Geometry::Rect {
            x,
            y,
            width,
            height,
            rx,
            ry,
        } => {
            let origin = resolve_point(x, y, size);
            let corner = resolve_point(width, height, size);
            let (w, h) = (finite(corner.x), finite(corner.y));
            let bbox = Rect::new(origin.x, origin.y, w, h);
            if !(w > 0.0 && h > 0.0) {
                return ShapeGeometry::nothing(bbox);
            }
            // SVG 2 §10.2: `auto` takes the other radius; both are
            // clamped to half the size.
            let (rx, ry) = radii(rx.as_ref(), ry.as_ref(), viewport);
            let (rx, ry) = (rx.min(w / 2.0), ry.min(h / 2.0));
            ShapeGeometry::shape(
                path::rect_path(bbox, rx, ry, &mut budget).map(Arc::new),
                bbox,
            )
        }
        // The path is the area for events.
        Geometry::Image(image) => {
            let bbox = image.area(viewport);
            ShapeGeometry::shape(
                path::rect_path(bbox, 0.0, 0.0, &mut budget).map(Arc::new),
                bbox,
            )
        }
        // Its box is found by events.
        Geometry::Html(html) => ShapeGeometry::shape(None, html.area(viewport)),
        Geometry::Circle { cx, cy, r } => {
            let c = resolve_point(cx, cy, size);
            let r = finite(r.resolve(viewport.diagonal));
            ellipse(c, r, r, &mut budget)
        }
        Geometry::Ellipse { cx, cy, rx, ry } => {
            let c = resolve_point(cx, cy, size);
            let (rx, ry) = radii(rx.as_ref(), ry.as_ref(), viewport);
            ellipse(c, finite(rx), finite(ry), &mut budget)
        }
        Geometry::Line { x1, y1, x2, y2 } => {
            let from = resolve_point(x1, y1, size);
            let to = resolve_point(x2, y2, size);
            let bbox = Rect::new(
                from.x.min(to.x),
                from.y.min(to.y),
                (to.x - from.x).abs(),
                (to.y - from.y).abs(),
            );
            ShapeGeometry::shape(path::line_path(from, to, &mut budget).map(Arc::new), bbox)
        }
    }
}

/// The resolved radii `rx`, `ry` of a `rect` or `ellipse`: `auto` takes
/// the other radius, both `auto` give 0 (SVG 2 §10.2).
fn radii(
    rx: Option<&LengthPercentage>,
    ry: Option<&LengthPercentage>,
    viewport: Viewport,
) -> (f32, f32) {
    let rx = rx.map(|v| v.resolve(viewport.width));
    let ry = ry.map(|v| v.resolve(viewport.height));
    match (rx, ry) {
        (Some(rx), Some(ry)) => (rx, ry),
        (Some(r), None) | (None, Some(r)) => (r, r),
        (None, None) => (0.0, 0.0),
    }
}

/// An ellipse (or circle) of radii `rx`, `ry` (not negative) around `c`.
fn ellipse(c: Point, rx: f32, ry: f32, budget: &mut usize) -> ShapeGeometry {
    let bbox = Rect::new(c.x - rx, c.y - ry, 2.0 * rx, 2.0 * ry);
    if !(rx > 0.0 && ry > 0.0) {
        // One radius of 0 leaves the other size (measured in Chrome 159).
        let known = rx >= 0.0 && ry >= 0.0;
        let nothing = Rect::new(c.x, c.y, 0.0, 0.0);
        return ShapeGeometry::nothing(if known { bbox } else { nothing });
    }
    ShapeGeometry::shape(
        path::ellipse_path(c.x, c.y, rx, ry, budget).map(Arc::new),
        bbox,
    )
}
