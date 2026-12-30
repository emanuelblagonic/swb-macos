//! The drawing commands of inline SVG content for a content box of a given
//! size: transforms composed into one matrix per shape, percentages
//! resolved, paints resolved to colors, gradients and patterns, clip paths
//! resolved to regions, masks to the commands of their content. The
//! same pass gives the bounding boxes of the elements (for the box dump).
//!
//! Painting follows SVG 2 §13 (<https://svgwg.org/svg2-draft/painting.html>):
//! a shape fills, then strokes. `fill-opacity` and `stroke-opacity` apply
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
//! origin of the user space.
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
    CompositeOperator, ComputedStyle, FillRule, LengthPercentage, MaskImage, MaskMode,
    MixBlendMode, PointerEvents, Rgba, ShapeRendering, StrokeLinecap, StrokeLinejoin, SvgPaint,
    VectorEffect, Visibility,
};

use super::clip::{ClipEnv, ClipRegion, MAX_CLIP_SHAPES, rect_region, resolve};
use super::home::{Home, Outer};
use super::path::{self, SvgPath};
use super::references::{DrawPaint, MaskDef, ServerKind, Target, Used};
use super::text::{PlacedText, place};
use super::{
    Geometry, Group, GroupKind, MAX_COPIES, Node, Shape, SvgContent, SymbolView, resolve_point,
    view_box_transform,
};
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
    /// The area of a shape that mouse events find (no pixels).
    Hit(Box<HitShape>),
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
    /// The commands of the content of a pattern, by its address and the size of
    /// its viewport.
    patterns: HashMap<(*const SvgContent, [u32; 2]), Arc<[SvgDrawItem]>>,
}

impl Pass {
    fn new(outer: Outer) -> Self {
        Pass {
            outer,
            clip_shapes_left: MAX_CLIP_SHAPES,
            warned: false,
            copies_left: MAX_COPIES,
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
        let Some(left) = self.copies_left.checked_sub(content.weight) else {
            log::debug!("inline SVG: the masks and patterns of an <svg> draw too much");
            return out;
        };
        self.copies_left = left;
        let space = Space {
            base: matrix,
            viewport,
            reference: Rect::new(0.0, 0.0, viewport.width, viewport.height),
        };
        content.shaped().draw_in(&space, self, &mut out);
        out
    }

    /// The commands of the content of a pattern, in its own space.
    fn pattern(&mut self, content: &Arc<SvgContent>, viewport: Viewport) -> Arc<[SvgDrawItem]> {
        let size = [viewport.width, viewport.height].map(f32::to_bits);
        let key = (Arc::as_ptr(content), size);
        if let Some(items) = self.patterns.get(&key) {
            return Arc::clone(items);
        }
        let items = self.copy(content, Matrix::IDENTITY, viewport);
        let items: Arc<[SvgDrawItem]> = Arc::from(items);
        self.patterns.insert(key, Arc::clone(&items));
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
    /// For a `<text>`: its pieces placed in the viewport.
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
    /// The basis of the percentages of the node and the reference box of
    /// its `transform`: those of the nearest viewport around it.
    viewport: Viewport,
    reference: Rect,
    /// For the instance of a `symbol`: the matrix of the space around the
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
    /// The matrix of the group around it.
    outer: Matrix,
    /// The translation of the `use` element inside, once it is known.
    offset: Option<Matrix>,
    /// For the instance of a `symbol`: the viewport and reference box
    /// around it, which apply again after it.
    outer_space: Option<(Viewport, Rect)>,
}

/// The viewport, the matrix of the user space of the `<svg>` and the
/// reference box of `transform`.
#[derive(Clone, Copy)]
struct Space {
    base: Matrix,
    viewport: Viewport,
    reference: Rect,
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
        Space {
            base,
            viewport: Viewport::of(reference.width, reference.height),
            reference: Rect::new(0.0, 0.0, reference.width, reference.height),
        }
    }

    /// The matrices, geometry and bounding box of every node, for a
    /// content box of `size`; one entry per node, in the same order.
    fn resolve(&self, space: &Space) -> Vec<Resolved> {
        let mut out: Vec<Resolved> = Vec::with_capacity(self.nodes.len());
        let mut open: Vec<Open> = Vec::new();
        let mut parent = space.base;
        // The viewport that applies at the node: the `<svg>` element's, or
        // that of the innermost symbol instance.
        let mut cur = *space;
        for node in &self.nodes {
            match node {
                Node::BeginGroup(group) => {
                    let (own, view) = group_transform(group, &cur);
                    let total = parent.multiply(&own);
                    let mut frame = Open {
                        index: out.len(),
                        acc: None,
                        stroke_acc: None,
                        outer: parent,
                        offset: None,
                        outer_space: None,
                    };
                    out.push(Resolved {
                        own,
                        total,
                        viewport: cur.viewport,
                        reference: cur.reference,
                        view_rect: view.as_ref().map(|v| (parent.multiply(&v.space), v.rect)),
                        ..Resolved::none()
                    });
                    if let Some(SymbolSpace {
                        viewport: inner, ..
                    }) = view
                    {
                        frame.outer_space = Some((cur.viewport, cur.reference));
                        cur.viewport = inner;
                        cur.reference = Rect::new(0.0, 0.0, inner.width, inner.height);
                    }
                    open.push(frame);
                    parent = total;
                }
                Node::EndGroup => {
                    out.push(Resolved::none());
                    let Some(frame) = open.pop() else {
                        continue;
                    };
                    parent = frame.outer;
                    if let Some((viewport, reference)) = frame.outer_space {
                        cur.viewport = viewport;
                        cur.reference = reference;
                    }
                    close_group(&mut out, &mut open, &frame, self);
                }
                Node::Shape(shape) => {
                    let own = own_transform(&Matrix::IDENTITY, &shape.style, cur.reference);
                    let total = parent.multiply(&own);
                    let geometry = match &shape.geometry {
                        Geometry::Text(block) => text_geometry(block, &shape.style, cur.viewport),
                        other => shape_geometry(other, cur.viewport),
                    };
                    let contribution = geometry.contributes.then(|| own.map_rect(&geometry.bbox));
                    let stroke_bbox = self.stroke_box(&shape.style, cur.viewport, geometry.bbox);
                    let stroke_contribution =
                        geometry.contributes.then(|| own.map_rect(&stroke_bbox));
                    if let Some(top) = open.last_mut() {
                        top.acc = union(top.acc, contribution);
                        top.stroke_acc = union(top.stroke_acc, stroke_contribution);
                    }
                    out.push(Resolved {
                        own,
                        total,
                        bbox: Some(geometry.bbox),
                        stroke_bbox: Some(stroke_bbox),
                        geometry: Some(Arc::new(geometry)),
                        viewport: cur.viewport,
                        reference: cur.reference,
                        ..Resolved::none()
                    });
                }
            }
        }
        out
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
        let mut folded = 1.0_f32;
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
                        folded,
                    };
                    if layer {
                        out.push(SvgDrawItem::PushOpacity(opacity, blend));
                    } else if opacity < 1.0 {
                        folded *= opacity.max(0.0);
                    }
                    if let (Some(style), GroupKind::Plain) = (&group.style, &group.kind) {
                        open.masked = self.push_mask(style, r, pass, out);
                    }
                    stack.push(open);
                }
                Node::EndGroup => {
                    if let Some(open) = stack.pop() {
                        folded = open.folded;
                        open.end(out);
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
            open.end(out);
        }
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
        paint
            .used_color(style.color)
            .is_some_and(|c| !with_alpha(c, opacity).is_transparent())
    }

    /// The fill box `bbox` of a shape grown by half its stroke width, if it
    /// strokes. (The exact stroke box of a slanted line is tighter at its
    /// ends; a rectangle's is exact.)
    fn stroke_box(&self, style: &ComputedStyle, viewport: Viewport, bbox: Rect) -> Rect {
        let strokes = self.paints(&style.stroke, style, 1.0);
        match stroke_style(style, viewport).filter(|_| strokes) {
            Some(s) => {
                let half = s.width / 2.0;
                Rect::new(
                    bbox.x - half,
                    bbox.y - half,
                    bbox.width + s.width,
                    bbox.height + s.width,
                )
            }
            None => bbox,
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
        let Some(hit_path) = hit_path else {
            return;
        };
        if let Some(node) = shape.node.or(shape.hit) {
            hit_shape(node, style, hit_path, r.total, viewport, out);
        }
        let parts = parts_of(shape, geometry, r.total);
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
                || self.paints(&style.fill, style, style.fill_opacity)
                    && self.paints(&style.stroke, style, style.stroke_opacity)
                    && stroke_style(style, viewport).is_some());
        let layer = shape.layered && (two || blend != MixBlendMode::Normal);
        let paint_opacity = if layer { folded } else { opacity * folded };
        let mut inner = Vec::new();
        for part in &parts {
            self.paint_part(
                &mut inner,
                (part, shape),
                r,
                (paint_opacity, anti_alias),
                pass,
            );
        }
        if inner.is_empty() {
            return;
        }
        if layer {
            out.push(SvgDrawItem::PushOpacity(opacity, blend));
        }
        let masked = self.push_mask(style, r, pass, out);
        out.append(&mut inner);
        if masked {
            out.push(SvgDrawItem::PopMask);
        }
        if layer {
            out.push(SvgDrawItem::PopOpacity);
        }
    }

    /// The fill and the stroke of one part, with `paint_opacity` folded into
    /// the paint.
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
        let fill = (style.fill_opacity, paint_opacity);
        let fill_paint = (&style.fill, style);
        if let Some(paint) = self.draw_paint(fill_paint, (r, &part.transform), fill, pass) {
            out.push(SvgDrawItem::Fill {
                path: Arc::clone(&part.path),
                transform: part.transform,
                paint,
                rule: style.fill_rule,
                anti_alias,
            });
        }
        let Some(mut stroke) = stroke_style(style, r.viewport) else {
            return;
        };
        if let Some(scale) = dash_scale(shape.path_length, &part.path) {
            stroke.scale_dashes(scale);
        }
        let (path, transform) = if style.vector_effect == VectorEffect::NonScalingStroke {
            // The stroke is made in the space of the content box (SVG 2
            // §13.8): the path goes there, and the width and dashes stay.
            match part.path.transformed(&part.transform) {
                Some(path) => (Arc::new(path), Matrix::IDENTITY),
                None => return,
            }
        } else {
            (Arc::clone(&part.path), part.transform)
        };
        let opacity = (style.stroke_opacity, paint_opacity);
        let stroke_paint = (&style.stroke, style);
        let Some(paint) = self.draw_paint(stroke_paint, (r, &transform), opacity, pass) else {
            return;
        };
        out.push(SvgDrawItem::Stroke {
            path,
            transform,
            paint,
            stroke: Arc::new(stroke),
            anti_alias,
        });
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

    /// For scripts (`getBBox`, `getTotalLength`): for each element that
    /// draws here, the fill bounding box in its user space (without its own
    /// transform) and, for a shape, the length of its path; under `None`,
    /// the box of the content in the user space of the `<svg>`. One call
    /// serves all the elements of the `<svg>`, so a script that asks for
    /// many of them resolves the content once.
    pub fn script_geometry(&self, size: Size) -> HashMap<Option<NodeId>, (Rect, f32)> {
        let space = self.space(size);
        let resolved = self.resolve(&space);
        let mut all = HashMap::new();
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
                all.entry(Some(id))
                    .or_insert((r.bbox.unwrap_or_default(), length));
            }
        }
        all.insert(None, (union_box.unwrap_or_default(), 0.0));
        all
    }
}

/// What a group of [`SvgContent::draw_in`] pushed.
struct OpenGroup {
    layer: bool,
    clips: usize,
    masked: bool,
    /// The opacity that applied to the paints before it.
    folded: f32,
}

impl OpenGroup {
    fn end(self, out: &mut Vec<SvgDrawItem>) {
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

/// Ends the group `frame`: stores its box and adds it to the group around.
fn close_group(out: &mut [Resolved], open: &mut [Open], frame: &Open, content: &SvgContent) {
    let Some(Node::BeginGroup(group)) = content.nodes.get(frame.index) else {
        return;
    };
    let Some(r) = out.get_mut(frame.index) else {
        return;
    };
    r.bbox = frame.acc;
    r.stroke_bbox = frame.stroke_acc;
    r.empty_offset = frame.offset;
    let Some(top) = open.last_mut() else {
        return;
    };
    // The translation group of a `use` tells the `use` where it is.
    if matches!(group.kind, GroupKind::UseOffset(_)) {
        top.offset = Some(r.own);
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

/// The viewport of a symbol instance, from [`symbol_transform`].
struct SymbolSpace {
    /// The matrix of the space of the viewport, in the space around the
    /// group: the `transform` of the symbol, then the translation by its
    /// `x` and `y`.
    space: Matrix,
    /// The viewport rectangle at the origin of that space.
    rect: Rect,
    /// The viewport that the content sees.
    viewport: Viewport,
}

/// The matrix of a group's own `transform`, or the translation of a
/// `use` element, or the `transform`, position and `viewBox` transform of
/// a symbol instance; for the last, also its [`SymbolSpace`].
fn group_transform(group: &Group, space: &Space) -> (Matrix, Option<SymbolSpace>) {
    match &group.kind {
        GroupKind::UseOffset((x, y)) => {
            let m = Matrix::translate(
                x.resolve(space.viewport.width),
                y.resolve(space.viewport.height),
            );
            return (m, None);
        }
        GroupKind::Symbol(view) => {
            let transform = group
                .style
                .as_ref()
                .map(|style| own_transform(&Matrix::IDENTITY, style, space.reference));
            return symbol_transform(view, transform.unwrap_or(Matrix::IDENTITY), space);
        }
        GroupKind::Plain => {}
    }
    let m = match &group.style {
        Some(style) => own_transform(&Matrix::IDENTITY, style, space.reference),
        None => Matrix::IDENTITY,
    };
    (m, None)
}

/// The viewport of a symbol instance: its rectangle at the origin of the
/// space that the `transform` of the symbol and its `x` and `y` make, the
/// `viewBox` transform into it, and the viewport that the content sees:
/// the `viewBox` size, else the viewport size (SVG 2 §8.2, §8.9). Chromium
/// applies the `transform` of the symbol and shifts the viewport by `x` and
/// `y` (measured, `tools/probes/svg-symbol.json`, cases `sym-xy-*`,
/// `sym-transform-*`).
fn symbol_transform(
    view: &SymbolView,
    transform: Matrix,
    space: &Space,
) -> (Matrix, Option<SymbolSpace>) {
    let width = clamp_length(view.width.resolve(space.viewport.width));
    let height = clamp_length(view.height.resolve(space.viewport.height));
    let rect = Rect::new(0.0, 0.0, width, height);
    let shift = Matrix::translate(
        view.x.resolve(space.viewport.width),
        view.y.resolve(space.viewport.height),
    );
    let placed = transform.multiply(&shift);
    let (m, inner) = match view.view_box {
        Some(vb) if width > 0.0 && height > 0.0 => (
            view_box_transform(vb, view.preserve_aspect_ratio, Size::new(width, height)),
            (vb.width, vb.height),
        ),
        _ => (Matrix::IDENTITY, (width, height)),
    };
    let viewport = Viewport::of(inner.0, inner.1);
    (
        placed.multiply(&m),
        Some(SymbolSpace {
            space: placed,
            rect,
            viewport,
        }),
    )
}

/// The clip to the viewport of a symbol instance: the viewport rectangle if
/// the content is clipped; an empty one hides the content whatever the
/// `overflow` (a size of zero disables rendering, SVG 2 §5.6).
fn view_clip(group: &Group, r: &Resolved) -> Option<ClipRegion> {
    let GroupKind::Symbol(view) = &group.kind else {
        return None;
    };
    let (matrix, rect) = r.view_rect.as_ref()?;
    let empty = !(rect.width > 0.0 && rect.height > 0.0);
    (view.clip || empty).then(|| rect_region(matrix, *rect))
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

/// `outer` followed by the element's own `transform`.
fn own_transform(outer: &Matrix, style: &ComputedStyle, reference: Rect) -> Matrix {
    if style.transform.is_empty() {
        *outer
    } else {
        outer.multiply(&style_transform(style, reference))
    }
}

/// A path to paint with its transform and style: the path of a shape, or a
/// piece of a text.
struct Part {
    path: Arc<SvgPath>,
    transform: Matrix,
    style: Arc<ComputedStyle>,
}

/// What `shape` paints: its path, or the pieces of its text.
fn parts_of(shape: &Shape, geometry: &ShapeGeometry, total: Matrix) -> Vec<Part> {
    if let Some(text) = &geometry.text {
        return text
            .pieces
            .iter()
            .filter_map(|piece| {
                Some(Part {
                    path: Arc::clone(piece.path.as_ref()?),
                    transform: total.multiply(&Matrix::translate(piece.offset.x, piece.offset.y)),
                    style: Arc::clone(&piece.style),
                })
            })
            .collect();
    }
    geometry
        .path
        .iter()
        .map(|path| Part {
            path: Arc::clone(path),
            transform: total,
            style: Arc::clone(&shape.style),
        })
        .collect()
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
        _ if style.modal_inert => (false, false),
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

/// The places of the pieces of a `<text>` with `style` and the box of the
/// text, for a viewport.
pub(super) fn text_geometry(
    block: &super::text::TextBlock,
    style: &ComputedStyle,
    viewport: Viewport,
) -> ShapeGeometry {
    let placed = place(block, style, viewport);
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
        // The pieces of a text are placed by `text_geometry`.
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
        return ShapeGeometry::nothing(Rect::new(c.x, c.y, 0.0, 0.0));
    }
    ShapeGeometry::shape(
        path::ellipse_path(c.x, c.y, rx, ry, budget).map(Arc::new),
        bbox,
    )
}
