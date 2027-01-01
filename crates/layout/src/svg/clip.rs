//! Clip paths: `clip-path: url(#id)` on SVG elements (CSS Masking 1 §5,
//! <https://drafts.fxtf.org/css-masking/#the-clip-path>; SVG 2 §14.3).
//!
//! A reference is resolved when the content is built ([`ClipDef`]); the
//! geometry is resolved when the drawing commands are made
//! ([`resolve`]), because the matrices, the viewport and the bounding box
//! of the clipped element are known only then. What Chromium 148 does
//! where the specifications leave room (`tools/probes/inline-svg.json`,
//! cases `clip-*`):
//!
//! - The reference is looked up in the whole document (also a `clipPath` in
//!   another `<svg>`; the first element with the `id` wins). A missing
//!   element, an element that is not a `clipPath`, a `clipPath` that has
//!   `display: none` or lies inside a `display: none` subtree, `url(x)`
//!   without `#`, and a list of two `url()` values all leave the element
//!   unclipped. A reference cycle is cut where it closes.
//! - The user space of the clip is the user space of the clipped element,
//!   including its own `transform`. `clipPathUnits="objectBoundingBox"`
//!   maps the unit square to the fill bounding box of the element (a group's
//!   box is the union of its children's); an empty box clips everything.
//!   The `transform` of the `clipPath` applies in the user space, outside
//!   the bounding box mapping.
//! - The clip is the union of the fill geometry of the children `path`,
//!   `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon` and `use`
//!   that refers directly to one of these, and the glyphs of `text` (the
//!   `visible` ones); `g` and the rest are ignored. A child with `display: none` or a `visibility` other than
//!   `visible` is skipped. `fill`, `stroke` and `opacity` do not matter.
//!   The fill rule is `clip-rule`, inherited from the `clipPath`'s own
//!   ancestors. An empty clip path clips everything.
//! - `clip-path` on a `clipPath` and on a child intersect.
//!
//! A basic shape (`clip-path: circle(50%)`, a presentation attribute
//! too) is placed in the reference box of the element (CSS Masking 1 §5.1;
//! Chromium 148, `tools/probes/clip-path.json`, case `cp-svg`): `fill-box`,
//! `content-box`, `padding-box` and the default (`border-box`,
//! `stroke-box`, `margin-box`: the fill box, without the stroke) are the
//! fill bounding box of the element in its user space (a group's box is
//! the union of its children's), `view-box` is the viewport of the
//! outermost `<svg>`. The shape is in the user space of the element,
//! with its `transform`.
//!
//! A clip that is one axis-aligned rectangle becomes a plain clip
//! rectangle ([`ClipRegion::Rect`]); any other clip needs a layer.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use swb_dom::{ElementData, NodeId, ns};
use swb_style::{
    BasicShape, ClipPath as ClipPathValue, ComputedStyle, Display, FillRule, GeometryBox,
    InstanceId, ShapeClip, Visibility,
};

use super::draw::{OwnBoxes, Viewport, grown_box, own_transform, shape_geometry, text_geometry};
use super::home::{Home, Outer};
use super::path::{PathSegment, SvgPath};
use super::text::TextBlock;
use super::{Builder, Geometry, MAX_CLIP_DEPTH, conditions, rotates};
use crate::geom::{Matrix, Point, Rect};
use crate::shape::{ShapeGeometry, shape_geometry as basic_shape_geometry};

/// The most clip shapes that the commands of one `<svg>` hold.
pub(super) const MAX_CLIP_SHAPES: usize = 20_000;

/// A `clipPath` element, ready to be resolved against an element.
#[derive(Debug)]
pub(crate) struct ClipDef {
    /// True for `clipPathUnits="objectBoundingBox"`.
    units_bbox: bool,
    /// The style of the `clipPath` element (its `transform`); `None` for
    /// a basic shape.
    style: Option<Arc<ComputedStyle>>,
    /// The basic shape or geometry box of a `clip-path` that is not a
    /// reference: `shapes` and `outer` are empty then.
    basic: Option<Arc<ShapeClip>>,
    shapes: Vec<ClipShapeDef>,
    /// The `clip-path` of the `clipPath` element.
    outer: Option<Arc<ClipDef>>,
    /// The `<svg>` that it is in, for the percentages.
    home: Home,
    /// True if the clip can be one axis-aligned rectangle, if the matrix of
    /// the clipped element does not rotate: it then needs no layer.
    pub(super) maybe_rect: bool,
    /// The most clip paths behind each other in it, with itself.
    pub(super) depth: usize,
    /// The shapes in it and in the clip paths that it refers to, each as often
    /// as it is used, and one.
    pub(super) cost: usize,
    /// The bytes of the texts in it that each use places anew: those with a
    /// position in percentages. Counted as `cost`.
    pub(super) placed: usize,
    /// True if a shape is a `<text>`, also in the clip paths of the clip path.
    pub(super) has_text: bool,
    /// Set by the first [`ClipDef::shape_text`].
    text_shaped: OnceLock<()>,
}

/// A child of a `clipPath`.
#[derive(Debug)]
struct ClipShapeDef {
    /// The style of the shape (`transform`, `clip-rule`).
    style: Arc<ComputedStyle>,
    /// The `use` element that refers to the shape, if it does.
    use_element: Option<UseDef>,
    geometry: Geometry,
    /// The `clip-path` of the child (of the `use`, for a `use`).
    clip: Option<Arc<ClipDef>>,
    /// For a `use` child: the `clip-path` of the shape that it refers to.
    target_clip: Option<Arc<ClipDef>>,
    /// For a `<text>`: its text with the glyphs ([`ClipDef::shape_text`]).
    shaped: OnceLock<TextBlock>,
    /// For a `<text>` that no viewport moves: its place, found by the first use.
    fixed: OnceLock<TextOutline>,
}

/// The visible glyphs of a text in one path, and its bounding box.
type TextOutline = (Option<Arc<SvgPath>>, Rect);

/// The `use` element of a `use` child of a `clipPath`.
#[derive(Debug)]
struct UseDef {
    style: Arc<ComputedStyle>,
    x: swb_style::LengthPercentage,
    y: swb_style::LengthPercentage,
}

/// Compares the clip paths, paint servers and masks of two box trees. Each
/// pair is compared once: many elements can use one clip path, and the
/// children of a clip path can have clip paths, so that a few elements describe
/// a very large tree.
#[derive(Debug, Default)]
pub(crate) struct SameClips {
    pairs: HashMap<(*const (), *const ()), bool>,
    /// True to take equal styles for the same, false for the same objects
    /// only (see `same.rs`).
    by_value: bool,
}

impl SameClips {
    /// For a comparison of styles by value.
    pub(super) fn by_value() -> Self {
        SameClips {
            by_value: true,
            ..SameClips::default()
        }
    }

    /// True if `new` and `old` are the same style.
    pub(super) fn style(&self, new: &Arc<ComputedStyle>, old: &Arc<ComputedStyle>) -> bool {
        Arc::ptr_eq(new, old) || self.by_value && **new == **old
    }

    /// [`SameClips::style`] for parts that can have none.
    pub(super) fn optional_style(
        &self,
        new: Option<&Arc<ComputedStyle>>,
        old: Option<&Arc<ComputedStyle>>,
    ) -> bool {
        match (new, old) {
            (Some(new), Some(old)) => self.style(new, old),
            (None, None) => true,
            _ => false,
        }
    }

    /// The answer of `compare` for two definitions, asked once for each pair.
    pub(super) fn compared<T>(
        &mut self,
        new: Option<&Arc<T>>,
        old: Option<&Arc<T>>,
        compare: impl FnOnce(&mut Self, &T, &T) -> bool,
    ) -> bool {
        let (new, old) = match (new, old) {
            (Some(new), Some(old)) => (new, old),
            (None, None) => return true,
            _ => return false,
        };
        let pair = (Arc::as_ptr(new).cast(), Arc::as_ptr(old).cast());
        if let Some(&same) = self.pairs.get(&pair) {
            return same;
        }
        let same = compare(self, new, old);
        self.pairs.insert(pair, same);
        same
    }

    /// True if two shapes have the same geometry, with the same styles.
    pub(super) fn same_geometry(&self, new: &Geometry, old: &Geometry) -> bool {
        match (new, old) {
            (Geometry::Text(new), Geometry::Text(old)) => {
                let mut styles = new.styles().zip(old.styles());
                styles.all(|(new, old)| self.style(new.1, old.1)) && new == old
            }
            (new, old) => new == old,
        }
    }

    /// True if `new` and `old` clip the same way, with the same styles.
    pub(crate) fn same(&mut self, new: Option<&Arc<ClipDef>>, old: Option<&Arc<ClipDef>>) -> bool {
        self.compared(new, old, |this, new, old| {
            let ClipDef {
                units_bbox,
                style,
                basic,
                shapes,
                outer,
                home,
                maybe_rect,
                depth,
                cost,
                placed,
                has_text,
                text_shaped: _,
            } = new;
            *units_bbox == old.units_bbox
                && *home == old.home
                && *maybe_rect == old.maybe_rect
                && *depth == old.depth
                && *cost == old.cost
                && *placed == old.placed
                && *has_text == old.has_text
                && this.optional_style(style.as_ref(), old.style.as_ref())
                && *basic == old.basic
                && shapes.len() == old.shapes.len()
                && shapes.iter().zip(&old.shapes).all(|s| this.same_shape(s))
                && this.same(outer.as_ref(), old.outer.as_ref())
        })
    }

    fn same_shape(&mut self, (new, old): (&ClipShapeDef, &ClipShapeDef)) -> bool {
        let ClipShapeDef {
            style,
            use_element,
            geometry,
            clip,
            target_clip,
            shaped: _,
            fixed: _,
        } = new;
        let same_use = match (use_element, &old.use_element) {
            (Some(new), Some(old)) => {
                let UseDef { style, x, y } = new;
                self.style(style, &old.style) && *x == old.x && *y == old.y
            }
            (None, None) => true,
            _ => false,
        };
        same_use
            && self.style(style, &old.style)
            && self.same_geometry(geometry, &old.geometry)
            && self.same(clip.as_ref(), old.clip.as_ref())
            && self.same(target_clip.as_ref(), old.target_clip.as_ref())
    }
}

/// The area that remains visible, in the coordinates of the content box.
#[derive(Clone, Debug, PartialEq)]
pub enum ClipRegion {
    /// A rectangle; an empty one hides everything.
    Rect(Rect),
    /// Anything else.
    Path(Arc<ClipPath>),
}

/// A resolved clip path: the union of the shapes, intersected with the
/// `outer` region.
#[derive(Debug, PartialEq)]
pub struct ClipPath {
    /// The shapes; their union is visible.
    pub shapes: Vec<ClipShape>,
    /// The region of the `clip-path` of the `clipPath` element, if it has
    /// one.
    pub outer: Option<ClipRegion>,
}

/// One shape of a [`ClipPath`].
#[derive(Debug, PartialEq)]
pub struct ClipShape {
    /// The path in user units.
    pub path: Arc<SvgPath>,
    /// From user units to the content box.
    pub transform: Matrix,
    /// The fill rule (`clip-rule`).
    pub rule: FillRule,
    /// The region of the shape's own `clip-path`.
    pub clip: Option<ClipRegion>,
}

const SHAPE_NAMES: [&str; 7] = [
    "path", "rect", "circle", "ellipse", "line", "polyline", "polygon",
];

impl Builder<'_> {
    /// The clip path that the `clip-path` of `style` refers to, if it
    /// refers to a valid one.
    pub(super) fn clip_reference(&mut self, style: &ComputedStyle) -> Option<Arc<ClipDef>> {
        let url = match &style.clip_path {
            ClipPathValue::Url(url) => url,
            ClipPathValue::Shape(shape) => return Some(Arc::new(ClipDef::basic(shape))),
            ClipPathValue::None => return None,
        };
        let node = self.budget.referenced(self.doc, url)?;
        self.clip_def(node)
    }

    /// The clip path for an element with `style`. A clip that may need a
    /// layer takes one from the document's budget; without one left, the
    /// element is not clipped.
    pub(super) fn clip_for(&mut self, style: &ComputedStyle) -> Option<Arc<ClipDef>> {
        let def = self.clip_reference(style)?;
        if (!def.maybe_rect || self.rotated) && !self.budget.take_clip_layer() {
            return None;
        }
        if def.placed > 0 && !self.budget.take_copies(def.placed) {
            return None;
        }
        Some(def)
    }

    /// The clip path `node`, built once per document.
    fn clip_def(&mut self, node: NodeId) -> Option<Arc<ClipDef>> {
        if let Some(def) = self.budget.clips.get(&node) {
            // A chain that was built from its end grows with each new clip
            // path. It ends where [`resolve`] stops, so that no recursion
            // over clip paths gets deeper.
            let inside = !self.budget.clip_stack.is_empty();
            return def
                .clone()
                .filter(|def| !inside || def.depth < 2 * MAX_CLIP_DEPTH);
        }
        if self.budget.clip_stack.contains(&node) || self.budget.clip_stack.len() >= MAX_CLIP_DEPTH
        {
            return None;
        }
        self.budget.clip_stack.push(node);
        let def = self.build_clip(node).map(Arc::new);
        self.budget.clip_stack.pop();
        self.budget.clips.insert(node, def.clone());
        def
    }

    /// Reads the `clipPath` element `node`; `None` if it is not one, or has
    /// no style (it is in a `display: none` subtree) or `display: none`.
    fn build_clip(&mut self, node: NodeId) -> Option<ClipDef> {
        let (doc, styles) = (self.doc, self.styles);
        let e = doc
            .element(node)
            .filter(|e| e.name.ns == ns!(svg) && &**e.local_name() == "clipPath")?;
        let style = styles.get(node)?;
        if style.display == Display::None {
            return None;
        }
        let outer = self.clip_reference(style);
        let mut shapes = Vec::new();
        for child in doc.element_children(node) {
            if let Some(shape) = self.clip_shape(child) {
                shapes.push(shape);
            }
        }
        let maybe_rect =
            outer.is_none() && !rotates(style) && matches!(&shapes[..], [one] if one.maybe_rect());
        let inner = shapes.iter().flat_map(|s| [&s.clip, &s.target_clip]);
        let inner = inner.chain([&outer]).flatten();
        let start = (0, (shapes.len() + 1, 0), false);
        let (depth, cost, inner_text) = inner.fold(start, |(depth, cost, text), def| {
            let cost = (
                def.cost.saturating_add(cost.0),
                def.placed.saturating_add(cost.1),
            );
            (depth.max(def.depth), cost, text || def.has_text)
        });
        let (cost, inner_placed) = cost;
        let placed = shapes.iter().map(|s| match &s.geometry {
            Geometry::Text(block) if !block.is_fixed() => block.len(),
            _ => 0,
        });
        let placed = placed.fold(inner_placed, usize::saturating_add);
        let is_text = |s: &ClipShapeDef| matches!(s.geometry, Geometry::Text(_));
        Some(ClipDef {
            has_text: inner_text || shapes.iter().any(is_text),
            text_shaped: OnceLock::new(),
            units_bbox: e.attr("clipPathUnits") == Some("objectBoundingBox"),
            style: Some(Arc::clone(style)),
            basic: None,
            shapes,
            outer,
            home: self.home(node),
            maybe_rect,
            depth: depth + 1,
            cost,
            placed,
        })
    }

    /// The child `child` of a `clipPath`, if it takes part in the clip.
    fn clip_shape(&mut self, child: NodeId) -> Option<ClipShapeDef> {
        let (doc, styles) = (self.doc, self.styles);
        let e = doc.element(child).filter(|e| e.name.ns == ns!(svg))?;
        let style = styles.get(child)?;
        if !paints_clip(style) || !conditions::pass(e) {
            return None;
        }
        if clips(e) {
            let geometry = self.clip_geometry(child, e, style, None)?;
            return Some(ClipShapeDef {
                style: Arc::clone(style),
                use_element: None,
                geometry,
                clip: self.clip_reference(style),
                target_clip: None,
                shaped: OnceLock::new(),
                fixed: OnceLock::new(),
            });
        }
        if &**e.local_name() != "use" {
            return None;
        }
        // A `use` refers to a shape directly (not to a group).
        let instance = styles.use_instance(None, child)?;
        let target = styles.instance_target(instance)?;
        let target_element = doc
            .element(target)
            .filter(|t| t.name.ns == ns!(svg) && clips(t) && conditions::pass(t))?;
        let target_style = styles.style_in(Some(instance), target)?;
        if !paints_clip(target_style) {
            return None;
        }
        let geometry = self.clip_geometry(target, target_element, target_style, Some(instance))?;
        let offset = style.svg_geometry();
        Some(ClipShapeDef {
            style: Arc::clone(target_style),
            use_element: Some(UseDef {
                style: Arc::clone(style),
                x: offset.x.clone(),
                y: offset.y.clone(),
            }),
            geometry,
            clip: self.clip_reference(style),
            target_clip: self.clip_reference(target_style),
            shaped: OnceLock::new(),
            fixed: OnceLock::new(),
        })
    }

    /// The geometry of a shape in a clip path, counted against the shape
    /// and segment limits of the document. `scope` is the copy of a `use` that
    /// the shape is in.
    fn clip_geometry(
        &mut self,
        node: NodeId,
        e: &ElementData,
        style: &Arc<ComputedStyle>,
        scope: Option<InstanceId>,
    ) -> Option<Geometry> {
        if self.budget.shapes.left == 0 {
            return None;
        }
        let geometry = if &**e.local_name() == "text" {
            // The text is no content of the `<svg>` that the element is in.
            let saved = (self.scope, self.copy);
            (self.scope, self.copy) = (scope, true);
            let block = self.text_geometry(node, e, style);
            (self.scope, self.copy) = saved;
            Geometry::Text(Arc::new(block))
        } else {
            self.geometry(node, e, style)?
        };
        self.budget.shapes.left -= 1;
        Some(geometry)
    }
}

/// True if the SVG element `e` has a geometry that a clip path takes.
fn clips(e: &ElementData) -> bool {
    let name = &**e.local_name();
    name == "text" || SHAPE_NAMES.contains(&name)
}

/// True if a child of a `clipPath` with `style` takes part in the clip.
fn paints_clip(style: &ComputedStyle) -> bool {
    style.display != Display::None && style.visibility == Visibility::Visible
}

impl ClipDef {
    /// The clip of a `clip-path` that is a basic shape or a geometry box.
    fn basic(shape: &Arc<ShapeClip>) -> ClipDef {
        // An `inset()` without radii is a rectangle (a plain clip if the
        // matrix keeps the axes), and so is a box alone.
        let rectangular = match &shape.shape {
            None => true,
            Some(BasicShape::Inset(inset)) => inset.radii.is_none(),
            Some(_) => false,
        };
        ClipDef {
            units_bbox: false,
            style: None,
            basic: Some(Arc::clone(shape)),
            shapes: Vec::new(),
            outer: None,
            home: Home::default(),
            maybe_rect: rectangular,
            depth: 1,
            cost: 1,
            placed: 0,
            has_text: false,
            text_shaped: OnceLock::new(),
        }
    }

    /// The styles of the clip path and of its shapes, without those of the clip
    /// paths that it refers to.
    pub(super) fn styles(&self) -> impl Iterator<Item = &Arc<ComputedStyle>> {
        let shapes = self.shapes.iter().flat_map(|shape| {
            let text = match &shape.geometry {
                Geometry::Text(block) => {
                    let styles = block.styles().map(|(_, style)| style);
                    Some(styles.chain(block.path_styles()))
                }
                _ => None,
            };
            [&shape.style]
                .into_iter()
                .chain(shape.use_element.as_ref().map(|u| &u.style))
                .chain(text.into_iter().flatten())
        });
        self.style.iter().chain(shapes)
    }

    /// The clip paths that the clip path and its shapes refer to.
    pub(super) fn inner(&self) -> impl Iterator<Item = &Arc<ClipDef>> {
        let shapes = self.shapes.iter().flat_map(|s| [&s.clip, &s.target_clip]);
        shapes.chain([&self.outer]).flatten()
    }

    /// Shapes the characters of the `<text>` elements, the first time.
    pub(super) fn shape_text(
        &self,
        fonts: &mut swb_text::FontContext,
        scale: f32,
        segments: &mut usize,
    ) {
        if !self.has_text || self.text_shaped.set(()).is_err() {
            return;
        }
        for shape in &self.shapes {
            if let Geometry::Text(block) = &shape.geometry {
                shape.shaped.get_or_init(|| {
                    let mut block = TextBlock::clone(block);
                    block.shape(fonts, scale, segments);
                    block
                });
            }
        }
        for clip in self.inner() {
            clip.shape_text(fonts, scale, segments);
        }
    }
}

/// The region of the basic shape `clip` for an element whose user space is
/// `matrix` (to the content box) and whose fill and stroke bounding boxes
/// are `boxes`.
fn resolve_basic(
    clip: &ShapeClip,
    matrix: &Matrix,
    (fill, stroke): (Option<Rect>, Option<Rect>),
    viewport: Viewport,
) -> ClipRegion {
    let reference = match clip.reference_box() {
        GeometryBox::ViewBox => Rect::new(0.0, 0.0, viewport.width, viewport.height),
        GeometryBox::FillBox | GeometryBox::ContentBox | GeometryBox::PaddingBox => {
            fill.unwrap_or_default()
        }
        GeometryBox::StrokeBox | GeometryBox::BorderBox | GeometryBox::MarginBox => {
            stroke.unwrap_or_default()
        }
    };
    let geometry = match &clip.shape {
        Some(shape) => basic_shape_geometry(shape, reference),
        None => crate::shape::box_geometry(reference, None),
    };
    let shape = match geometry {
        ShapeGeometry::Empty => return ClipRegion::Rect(Rect::default()),
        ShapeGeometry::Rect(rect) => {
            let zero = [(0.0, 0.0); 4];
            match crate::shape::rounded_path(rect, &zero) {
                Some(path) => ClipShape {
                    path: Arc::new(path),
                    transform: *matrix,
                    rule: FillRule::NonZero,
                    clip: None,
                },
                None => return ClipRegion::Rect(Rect::default()),
            }
        }
        ShapeGeometry::Path {
            path,
            rule,
            transform,
            ..
        } => ClipShape {
            path: Arc::new(path),
            transform: matrix.multiply(&transform),
            rule,
            clip: None,
        },
    };
    region(vec![shape], None)
}

impl ClipShapeDef {
    /// True if the shape is an axis-aligned rectangle when the matrix of
    /// the clipped element does not rotate.
    fn maybe_rect(&self) -> bool {
        let transforms_keep_axes =
            !rotates(&self.style) && self.use_element.as_ref().is_none_or(|u| !rotates(&u.style));
        let rectangular = match &self.geometry {
            Geometry::Rect { rx, ry, .. } => {
                let zero = |v: &Option<swb_style::LengthPercentage>| {
                    v.as_ref()
                        .is_none_or(|v| *v == swb_style::LengthPercentage::ZERO)
                };
                zero(rx) && zero(ry)
            }
            Geometry::Path(path) => path.as_rect().is_some(),
            _ => false,
        };
        self.clip.is_none() && self.target_clip.is_none() && transforms_keep_axes && rectangular
    }

    /// The path and the bounding box in a viewport: for a `<text>`, the visible
    /// glyphs in one path.
    fn place(&self, viewport: Viewport) -> TextOutline {
        if !matches!(self.geometry, Geometry::Text(_)) {
            let placed = shape_geometry(&self.geometry, viewport);
            return (placed.path, placed.bbox);
        }
        match self.shaped.get() {
            // Many elements can use one long text.
            Some(block) if block.is_fixed() => {
                let outline = self.fixed.get_or_init(|| outline(block, viewport));
                outline.clone()
            }
            Some(block) => outline(block, viewport),
            None => (None, Rect::default()),
        }
    }
}

/// The visible glyphs of `block`, the text of the shape, in one path.
fn outline(block: &TextBlock, viewport: Viewport) -> TextOutline {
    // The size on the screen is not known here: many elements can share the clip.
    let placed = text_geometry(block, viewport, 1.0);
    let fragments = placed.text.iter().flat_map(|text| &text.fragments);
    let mut segments: Vec<PathSegment> = Vec::new();
    for fragment in fragments.filter(|f| f.style.visibility == Visibility::Visible) {
        let path = fragment.path.as_ref();
        if let Some(path) = path.and_then(|p| p.transformed(&fragment.matrix)) {
            segments.extend_from_slice(path.segments());
        }
    }
    let path = SvgPath::from_segments(&segments).map(Arc::new);
    (path, placed.bbox)
}

/// What [`resolve`] needs from the drawing pass.
pub(super) struct ClipEnv<'a> {
    pub(super) outer: Outer,
    /// The viewport of the element that is clipped.
    pub(super) viewport: Viewport,
    /// The reference box of percentages in `transform`.
    pub(super) reference: Rect,
    /// The shapes that may still be resolved in this pass.
    pub(super) shapes_left: &'a mut usize,
    /// Whether the shape limit was reported (once per `<svg>`).
    pub(super) warned: &'a mut bool,
}

/// True if `m` keeps axes parallel (no rotation or skew).
fn axis_aligned(m: &Matrix) -> bool {
    m.is_finite() && m.keeps_axes()
}

/// The visible region of clip path `def` for an element whose user space
/// is `matrix` (to the content box) and whose fill and stroke bounding
/// boxes are `boxes` (in that user space). `None` if the clip cannot be
/// resolved (a limit): the element is then not clipped.
pub(super) fn resolve(
    def: &ClipDef,
    matrix: &Matrix,
    boxes: (Option<Rect>, Option<Rect>),
    env: &mut ClipEnv<'_>,
    depth: usize,
) -> Option<ClipRegion> {
    if depth > 2 * MAX_CLIP_DEPTH {
        return None;
    }
    if let Some(basic) = &def.basic {
        if *env.shapes_left == 0 {
            return None;
        }
        *env.shapes_left -= 1;
        return Some(resolve_basic(basic, matrix, boxes, env.viewport));
    }
    // The percentages of the clip path refer to the `<svg>` that it is in.
    let used_in = (env.viewport, env.reference);
    env.viewport = def.home.viewport(&env.outer);
    env.reference = Rect::new(0.0, 0.0, env.viewport.width, env.viewport.height);
    let shapes = resolve_reference(def, matrix, boxes.0, env, depth);
    (env.viewport, env.reference) = used_in;
    let shapes = shapes?;
    let outer = def
        .outer
        .as_ref()
        .and_then(|o| resolve(o, matrix, boxes, env, depth + 1));
    Some(region(shapes, outer))
}

/// The shapes of the `clipPath` element `def` for an element with the fill
/// bounding box `bbox`: none clip everything. `None` is a limit: the clip path is
/// ignored.
fn resolve_reference(
    def: &ClipDef,
    matrix: &Matrix,
    bbox: Option<Rect>,
    env: &mut ClipEnv<'_>,
    depth: usize,
) -> Option<Vec<ClipShape>> {
    let mut space = *matrix;
    if let Some(style) = &def.style {
        // The clip path itself has no box.
        space = space.multiply(&own_transform(style, env.reference, &OwnBoxes::default()));
    }
    if def.units_bbox {
        let Some(b) = bbox.filter(|b| b.width > 0.0 && b.height > 0.0) else {
            return Some(Vec::new());
        };
        space = space.multiply(&Matrix::new(b.width, 0.0, 0.0, b.height, b.x, b.y));
    }
    let mut shapes = Vec::new();
    for shape in &def.shapes {
        if *env.shapes_left == 0 {
            if !*env.warned {
                *env.warned = true;
                log::warn!(
                    "inline SVG: too many clip path shapes in one <svg>; clip paths ignored"
                );
            }
            return None;
        }
        *env.shapes_left -= 1;
        if let Some(resolved) = resolve_shape(shape, &space, env, depth) {
            shapes.push(resolved);
        }
    }
    Some(shapes)
}

/// Resolves one child of a clip path in user space `space`.
fn resolve_shape(
    shape: &ClipShapeDef,
    space: &Matrix,
    env: &mut ClipEnv<'_>,
    depth: usize,
) -> Option<ClipShape> {
    let mut m = *space;
    let mut clip_space = *space;
    let (path, bbox) = shape.place(env.viewport);
    let path = path?;
    let boxes = OwnBoxes {
        fill: bbox,
        stroke: grown_box(&shape.style, env.viewport, bbox),
    };
    let own = own_transform(&shape.style, env.reference, &boxes);
    if let Some(u) = &shape.use_element {
        let (w, h) = (env.viewport.width, env.viewport.height);
        let offset = Matrix::translate(u.x.resolve(w), u.y.resolve(h));
        let boxes = OwnBoxes {
            fill: own.map_rect(&boxes.fill),
            stroke: own.map_rect(&boxes.stroke),
        };
        m = m.multiply(&own_transform(&u.style, env.reference, &boxes));
        clip_space = m;
        m = m.multiply(&offset);
    }
    m = m.multiply(&own);
    if shape.use_element.is_none() {
        clip_space = m;
    }
    let rule = match &shape.geometry {
        // Glyphs that overlap do not make holes.
        Geometry::Text(_) => FillRule::NonZero,
        _ => shape.style.clip_rule,
    };
    let own_box = Some(bbox);
    let mut resolve_in =
        |c: &Arc<ClipDef>, space: &Matrix| resolve(c, space, (own_box, own_box), env, depth + 1);
    let own = shape.clip.as_ref().and_then(|c| resolve_in(c, &clip_space));
    let target = shape.target_clip.as_ref().and_then(|c| resolve_in(c, &m));
    let clip = match (own, target) {
        (Some(own), Some(target)) => Some(both(&path, m, rule, own, target)),
        (own, target) => own.or(target),
    };
    Some(ClipShape {
        path,
        transform: m,
        rule,
        clip,
    })
}

/// The intersection of regions `a` and `b` as a region, for the shape
/// `path` that both clip: the region of the shape clipped by `b`, inside
/// `a`. (The shape's anti-aliased edge counts twice where the shape is
/// clipped again; this happens only for a `use` in a `clipPath` where both
/// the `use` and the shape it refers to have a `clip-path`.)
fn both(
    path: &Arc<SvgPath>,
    transform: Matrix,
    rule: FillRule,
    a: ClipRegion,
    b: ClipRegion,
) -> ClipRegion {
    let inner = ClipShape {
        path: Arc::clone(path),
        transform,
        rule,
        clip: Some(b),
    };
    ClipRegion::Path(Arc::new(ClipPath {
        shapes: vec![inner],
        outer: Some(a),
    }))
}

/// The region of the rectangle `rect` in the space with matrix `matrix`
/// (to the content box): a clip rectangle if the matrix keeps the axes, else
/// a path. An empty rectangle hides everything.
pub(super) fn rect_region(matrix: &Matrix, rect: Rect) -> ClipRegion {
    // (Written so that a NaN size is empty too.)
    let drawable = rect.width > 0.0 && rect.height > 0.0 && matrix.is_finite();
    if !drawable {
        return ClipRegion::Rect(Rect::default());
    }
    if axis_aligned(matrix) {
        return ClipRegion::Rect(matrix.map_rect(&rect));
    }
    let path = SvgPath::from_segments(&[
        PathSegment::MoveTo(Point::new(rect.x, rect.y)),
        PathSegment::LineTo(Point::new(rect.right(), rect.y)),
        PathSegment::LineTo(Point::new(rect.right(), rect.bottom())),
        PathSegment::LineTo(Point::new(rect.x, rect.bottom())),
        PathSegment::Close,
    ]);
    match path {
        Some(path) => ClipRegion::Path(Arc::new(ClipPath {
            shapes: vec![ClipShape {
                path: Arc::new(path),
                transform: *matrix,
                rule: FillRule::NonZero,
                clip: None,
            }],
            outer: None,
        })),
        None => ClipRegion::Rect(Rect::default()),
    }
}

/// The region of `shapes` (their union) inside `outer`.
fn region(shapes: Vec<ClipShape>, outer: Option<ClipRegion>) -> ClipRegion {
    let rect_of = |shape: &ClipShape| {
        (shape.clip.is_none() && axis_aligned(&shape.transform))
            .then(|| shape.path.as_rect().map(|r| shape.transform.map_rect(&r)))
            .flatten()
    };
    let empty = ClipRegion::Rect(Rect::default());
    match (&shapes[..], &outer) {
        ([], _) => empty,
        ([one], None) if rect_of(one).is_some() => {
            ClipRegion::Rect(rect_of(one).unwrap_or_default())
        }
        ([one], Some(ClipRegion::Rect(o))) if rect_of(one).is_some() => {
            match rect_of(one).and_then(|r| r.intersection(o)) {
                Some(r) => ClipRegion::Rect(r),
                None => empty,
            }
        }
        (_, Some(ClipRegion::Rect(o))) if o.width <= 0.0 || o.height <= 0.0 => empty,
        _ => ClipRegion::Path(Arc::new(ClipPath { shapes, outer })),
    }
}
