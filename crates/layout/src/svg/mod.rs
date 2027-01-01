//! Inline SVG: the content of an `<svg>` element in an HTML document
//! (ADR 0023).
//!
//! The outer `<svg>` element is a replaced box (`box_tree.rs`), sized by
//! the CSS rules for replaced elements with the natural size of
//! `viewport.rs`. Its descendants get no boxes. When the box tree is
//! built, [`build`] walks them once and keeps what they draw as an
//! [`SvgContent`]: groups and shapes with their computed styles, and the
//! paths of `path`, `polyline` and `polygon` elements, parsed into user
//! units (`path.rs`). Paint asks the content for its drawing commands
//! ([`SvgContent::draw`], `draw.rs`) with the size of the content box,
//! because percentages and the `viewBox` transform depend on it; the box
//! dump asks for the bounding boxes of the elements
//! ([`SvgContent::element_boxes`]).
//!
//! Elements: `g` and `a` (groups), `switch` (a group of its first child that
//! fits the language, `conditions.rs`), `path`, `rect`, `circle`, `ellipse`,
//! `line`, `polyline` and `polygon`, and `use` with a reference to one of
//! these (a copy of the referenced element inside two groups: the `use`
//! element and its `x`/`y` translation; the copy's styles come from
//! `StyleMap::use_instance`). A `use` of a `symbol` draws the symbol's
//! content in a new viewport ([`InnerView`], SVG 2 §5.6: its size is the
//! `width` and `height` of the `use`, else of the `symbol`, else 100 %; the
//! `x`, `y` and `transform` of the symbol place it; the
//! `viewBox` and `preserveAspectRatio` of the symbol; a clip to the viewport
//! unless `overflow` is `visible` or `auto`; a negative size and an
//! invalid `use` size are zero, which hides only what is clipped; a `viewBox`
//! of zero width or height draws nothing;
//! percentages inside refer to the `viewBox`, else to the viewport). An
//! `<svg>` in the content is the same viewport, with a `use` or without. The
//! shapes of a copy report the outermost `use` element for hit testing.
//! `defs`, `clipPath` and the elements that only they refer to draw nothing
//! themselves. A `text` is a shape that draws its characters as outlines
//! (`text.rs`, ADR 0050). Every other element draws nothing, with its
//! subtree: `title`, `desc`, `style`, `metadata`, an unused `symbol`,
//! `image`, `foreignObject` and unknown elements.
//!
//! The geometry comes from the style ([`swb_style::SvgGeometry`], ADR 0213):
//! the attributes `x`, `r`, `width` and so on are hints for the properties. The
//! points of lines, polygons and texts have no property, and `d` counts where
//! no rule sets the property. A nested `<svg>` and a `symbol` have the size of
//! their attributes, whatever the styles say (measured in Chrome 159).
//!
//! SMIL animations (ADR 0049): an animated geometry attribute with a property is
//! a declaration in the cascade. The document's `SmilDocument` (`LayoutInput::smil`)
//! has the values of the others: the points of lines and polygons, `d`, and the
//! attributes of an `<svg>` and a `symbol`. A
//! paint-only restyle ([`SvgContent::replace_styles`]) replaces the styles
//! of groups, shapes and the elements of texts; the shaped glyphs stay.
//!
//! `clip-path: url(#id)` (`clip.rs`) refers to a `clipPath` element of
//! the document, also in another `<svg>`. The references are resolved when
//! the content is built; the clip geometry is resolved with the matrices
//! when the commands are made. The paint servers of `fill` and `stroke` and
//! the `mask` elements (`references.rs`, ADR 0194) and the markers of the
//! shapes (`marker.rs`, ADR 0213) work the same way.
//!
//! Limits, for hostile documents: per box tree (document) at most
//! [`MAX_SHAPES`] shapes, [`MAX_GROUPS`] groups and [`MAX_SEGMENTS`] path
//! segments; groups nest at most [`MAX_DEPTH`] deep below the `<svg>`
//! element (a `use` is two groups); `clip-path` references nest at most
//! [`MAX_CLIP_DEPTH`] deep and a reference cycle is dropped; so do the
//! references of `fill`, `stroke`, `mask` and the markers, which draw at most
//! [`MAX_COPIES`] groups and shapes. Content beyond
//! a limit is not drawn and a warning is logged once per box tree. The
//! style crate bounds the copies of `use` (`MAX_INSTANCE_ELEMENTS`,
//! `MAX_USE_DEPTH`). Paint bounds the rasterization work (`swb_paint`).
//!
//! Opacity: a group (or a shape with a fill and a stroke) with `opacity`
//! below 1 is composited as a layer. Layers cost memory and time in
//! proportion to their area, so a document has at most [`MAX_LAYERS`] of
//! them. Past the limit, the opacity multiplies the alpha of each paint
//! inside instead, which differs where shapes overlap. An element with a
//! `mix-blend-mode` is a layer too, and has no blend past the limit. A
//! group that holds one shape with one paint needs no layer (the result
//! is the same) and does not count. Clips that need a layer have their own limit,
//! [`MAX_CLIP_LAYERS`].

mod clip;
mod conditions;
mod draw;
mod effects;
mod filter;
mod home;
mod html;
mod image;
mod marker;
mod path;
mod references;
mod text;
mod viewport;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use std::sync::Arc;

use swb_dom::{Document, ElementData, NodeId, local_name, ns};
use swb_style::smil::SmilDocument;
use swb_style::{
    ComputedStyle, Display, InstanceId, LengthPercentage, Overflow, PathValue, Size, StyleMap,
    SvgPaint, TreeReference, VectorEffect,
};

pub(crate) use clip::{ClipDef, SameClips};
pub use clip::{ClipPath, ClipRegion, ClipShape};
pub use conditions::chosen_child;
pub use draw::{
    HitShape, ScriptGeometry, StrokeStyle, SvgDrawItem, SvgFilter, SvgGlyphs, SvgMaskLayer,
};
pub use effects::{BoxEffects, BoxEffectsPass, BoxMask};
pub(crate) use effects::{box_effects, refers};
pub(crate) use html::lay_out as lay_out_html;
pub(crate) use html::{box_style as html_box_style, build_boxes as build_html_boxes};
pub use image::SvgImage;
pub use path::{PathSegment, SvgPath, path_from_data, path_segments};
pub(crate) use path::{ellipse_segments, rounded_rect_segments};
pub use references::{DrawPaint, GradientLine, GradientPaint, PatternPaint, SpreadMethod};
pub use text::{MAX_TEXT_CHARS, TextChars};
pub(crate) use viewport::natural_size;
pub(crate) use viewport::{PreserveAspectRatio, view_box_transform};

use crate::ReplacedSizes;
use crate::geom::Point;
use crate::replaced::NaturalUse;
use filter::FilterDef;
use html::HtmlGeometry;
use image::ImageGeometry;
use marker::{MarkerDef, MarkerUse};
use references::{Definitions, MaskDef, References, Server};

/// The most shapes that the inline SVG of one document draws.
pub(crate) const MAX_SHAPES: usize = 50_000;

/// The most groups (`g`, `a`, `use`) of the inline SVG of one document.
pub(crate) const MAX_GROUPS: usize = 50_000;

/// The most path segments of all shapes of one document (a basic shape
/// counts its segments too; an arc is up to four).
pub(crate) const MAX_SEGMENTS: usize = 1_000_000;

/// The deepest nesting of groups below an `<svg>` element. Real files
/// nest a few levels; the limit bounds the recursion of [`build`] and the
/// opacity layers of paint.
pub(crate) const MAX_DEPTH: usize = 64;

/// The most opacity layers (groups and shapes with a fill and a stroke
/// that need a layer) of the inline SVG of one document.
pub(crate) const MAX_LAYERS: usize = 256;

/// The most clip groups of one document that may need a layer: clips
/// that are not one axis-aligned rectangle (a rectangle is a plain clip
/// rectangle without a layer). A clip past the limit is ignored.
pub(crate) const MAX_CLIP_LAYERS: usize = 256;

/// The most uses of `mask` elements by the inline SVG of one document. A
/// mask past the limit is ignored.
pub(crate) const MAX_MASK_LAYERS: usize = 1024;

/// The most groups and shapes that the uses of the `mask`, `marker` and
/// `pattern` elements of one document draw besides the content itself (a marker
/// for each vertex): a few elements
/// that refer to each other can describe a very large drawing. The clip paths
/// and masks of the boxes outside of inline SVG have the same limit for each
/// display list ([`BoxEffectsPass`]).
pub(crate) const MAX_COPIES: usize = 100_000;

/// The segments of a path that count as one shape against [`MAX_COPIES`] if each
/// drawing has its own copy of the path: they take as much memory.
const COPIED_SEGMENTS: usize = 8;

/// The longest chain of `clip-path` references: an element's clip path,
/// the clip path of that clip path, and so on; also the nesting of
/// the `clip-path` of a shape inside a clip path. A cycle is cut where it
/// closes.
pub(crate) const MAX_CLIP_DEPTH: usize = 8;

/// What the descendants of one outer `<svg>` element draw, in the
/// element's user space.
#[derive(Clone, Debug)]
pub struct SvgContent {
    /// The `viewBox`, if valid.
    pub(crate) view_box: Option<crate::geom::Rect>,
    /// The `preserveAspectRatio`.
    pub(crate) preserve_aspect_ratio: PreserveAspectRatio,
    /// The groups and shapes in paint order.
    nodes: Vec<Node>,
    /// What the styles of the nodes refer to.
    references: References,
    /// For the content of a mask or a pattern: what each drawing of its nodes takes
    /// from [`MAX_COPIES`], without what its references draw.
    weight: usize,
    /// The `<svg>` element; `None` for the content of a mask or a pattern.
    svg: Option<NodeId>,
    /// True if a shape is a `<text>`, also in a clip path, a mask or a pattern:
    /// layout shapes its characters ([`SvgContent::with_text_shaped`]).
    has_text: bool,
    /// The content with its text shaped, made by the first
    /// [`SvgContent::with_text_shaped`] of a layout: the box of an `<svg>` is laid
    /// out more than once in some layouts (a flex item is measured, then
    /// placed), and its text is shaped once.
    shaped: ShapedCache,
}

/// [`SvgContent::same`] for a new and an old group or shape.
fn same_node(nodes: (&Node, &Node), clips: &mut SameClips) -> bool {
    match nodes {
        (Node::BeginGroup(new), Node::BeginGroup(old)) => {
            let Group {
                style,
                layer,
                node,
                clip,
                kind,
            } = &**new;
            clips.optional_style(style.as_ref(), old.style.as_ref())
                && *layer == old.layer
                && *node == old.node
                && *kind == old.kind
                && clips.same(clip.as_ref(), old.clip.as_ref())
        }
        (Node::Shape(new), Node::Shape(old)) => {
            let Shape {
                style,
                layered,
                geometry,
                path_length,
                node,
                clip,
                hit,
                markers,
            } = &**new;
            clips.style(style, &old.style)
                && *layered == old.layered
                && *path_length == old.path_length
                && *node == old.node
                && *hit == old.hit
                && *markers == old.markers
                && clips.same_geometry(geometry, &old.geometry)
                && clips.same(clip.as_ref(), old.clip.as_ref())
        }
        (Node::EndGroup, Node::EndGroup) => true,
        _ => false,
    }
}

/// By [`SvgContent::same`]: a derived comparison would follow each use of a
/// clip path.
impl PartialEq for SvgContent {
    fn eq(&self, other: &Self) -> bool {
        self.same(other, &mut SameClips::by_value())
    }
}

/// The cache of [`SvgContent::with_text_shaped`]: a copy of the content does not
/// copy it.
#[derive(Debug, Default)]
struct ShapedCache(std::sync::OnceLock<(f32, Arc<SvgContent>)>);

impl Clone for ShapedCache {
    fn clone(&self) -> Self {
        ShapedCache::default()
    }
}

/// A function that gives the new style of a group or shape of the content
/// (its element, `None` in the copy of a `use`, and its style), if it has one.
pub(crate) type StyleReplacer<'a> =
    dyn FnMut(Option<NodeId>, &Arc<ComputedStyle>) -> Option<Arc<ComputedStyle>> + 'a;

impl SvgContent {
    /// A content without a viewport of its own.
    fn empty() -> SvgContent {
        SvgContent {
            view_box: None,
            preserve_aspect_ratio: PreserveAspectRatio::default(),
            nodes: Vec::new(),
            references: References::default(),
            weight: 0,
            svg: None,
            has_text: false,
            shaped: ShapedCache::default(),
        }
    }

    /// Sets `has_text`, once the nodes are complete.
    fn find_text(&mut self) {
        self.has_text = self.nodes.iter().any(Node::has_text)
            || self.references.contents().any(|content| content.has_text);
    }

    /// Sets `weight`, once the nodes are complete.
    fn weigh(&mut self) {
        let weights = self.nodes.iter().map(Node::weight);
        self.weight = weights.fold(0, usize::saturating_add);
    }

    /// Calls `f` for the style of each group and shape; if it gives a new
    /// style, that replaces the old one (a paint-only restyle, ADR 0044
    /// section 9). Fails, with the content in an unspecified state, if a new
    /// style changes what [`build`] derived from the old one: the opacity
    /// layers, whether a shape has two paints, the clip path, a paint server or
    /// a mask that nothing referred to, whether the transform rotates.
    pub(crate) fn replace_styles(&mut self, f: &mut StyleReplacer<'_>) -> Result<(), &'static str> {
        let references = &self.references;
        for node in &mut self.nodes {
            // Layout makes the style of the box of a `foreignObject` from its own.
            let is_html =
                matches!(node, Node::Shape(shape) if matches!(shape.geometry, Geometry::Html(_)));
            let (element, slot) = match node {
                Node::BeginGroup(group) => (group.node, group.style.as_mut()),
                Node::Shape(shape) => (shape.node, Some(&mut shape.style)),
                Node::EndGroup => (None, None),
            };
            if let Some(slot) = slot
                && let Some(new) = f(element, slot)
            {
                if is_html
                    || structure(slot) != structure(&new)
                    || slot.clip_path != new.clip_path
                    || !references.cover(&new)
                {
                    return Err("an SVG style changes the structure of the content");
                }
                *slot = new;
            }
            if let Node::Shape(shape) = node
                && let Geometry::Text(block) = &mut shape.geometry
            {
                replace_text_styles(block, references, f)?;
            }
        }
        Ok(())
    }

    /// True if `old`, of the box tree before, gives the same drawing with
    /// the same styles. `clips` says what the same style is, and compares each
    /// pair of clip paths once: they are shared, also by each other.
    pub(crate) fn same(&self, old: &SvgContent, clips: &mut SameClips) -> bool {
        let SvgContent {
            view_box,
            preserve_aspect_ratio,
            nodes,
            references,
            // It follows from the nodes.
            weight: _,
            svg,
            has_text,
            shaped: _,
        } = self;
        *view_box == old.view_box
            && *svg == old.svg
            && *preserve_aspect_ratio == old.preserve_aspect_ratio
            && *has_text == old.has_text
            && nodes.len() == old.nodes.len()
            && nodes
                .iter()
                .zip(&old.nodes)
                .all(|nodes| same_node(nodes, clips))
            && clips.same_references(references, &old.references)
    }

    /// True if one of the styles of the content satisfies `pred`, which
    /// gets the element of the group or shape (`None` in the copy of a
    /// `use`) and its style.
    pub(crate) fn any_style(
        &self,
        mut pred: impl FnMut(Option<NodeId>, &Arc<ComputedStyle>) -> bool,
    ) -> bool {
        self.nodes.iter().any(|node| match node {
            Node::BeginGroup(group) => group
                .style
                .as_ref()
                .is_some_and(|style| pred(group.node, style)),
            Node::Shape(shape) => {
                pred(shape.node, &shape.style)
                    || match &shape.geometry {
                        Geometry::Text(block) => block.styles().any(|(n, s)| pred(n, s)),
                        _ => false,
                    }
            }
            Node::EndGroup => false,
        })
    }

    /// True if one of the styles of the clip paths, paint servers and masks
    /// that the content refers to satisfies `pred`. A paint-only restyle cannot
    /// replace them: they are shared.
    pub(crate) fn any_definition_style(
        &self,
        pred: impl FnMut(&Arc<ComputedStyle>) -> bool,
    ) -> bool {
        DefinitionStyles {
            pred,
            seen: HashSet::new(),
        }
        .around(self)
    }

    /// The content with the characters of its `<text>` elements shaped with
    /// `fonts` for a page with `scale` device pixels per px; `content` itself without text. Layout calls it for each
    /// layout of the box; the first call of a box tree shapes, the others
    /// get the same copy. Each layout builds a new box tree, so a new font
    /// gives new glyphs.
    pub(crate) fn with_text_shaped(
        content: &Arc<SvgContent>,
        fonts: &mut swb_text::FontContext,
        scale: f32,
    ) -> Arc<SvgContent> {
        if !content.has_text {
            return Arc::clone(content);
        }
        let mut shape = || {
            let mut copy = SvgContent::clone(content);
            let mut segments = text::MAX_OUTLINE_SEGMENTS;
            for node in &mut copy.nodes {
                if let Node::Shape(shape) = node
                    && let Geometry::Text(block) = &mut shape.geometry
                {
                    Arc::make_mut(block).shape(fonts, scale, &mut segments);
                }
                if let Some(clip) = node.clip() {
                    clip.shape_text(fonts, scale, &mut segments);
                }
            }
            for content in copy.references.contents() {
                SvgContent::with_text_shaped(content, fonts, scale);
            }
            Arc::new(copy)
        };
        let (shaped_for, shaped) = content.shaped.0.get_or_init(|| (scale, shape()));
        if *shaped_for == scale {
            Arc::clone(shaped)
        } else {
            // The same box tree at another page scale.
            shape()
        }
    }

    /// The copy of [`SvgContent::with_text_shaped`], if there is one: for a
    /// content that others refer to.
    fn shaped(&self) -> &SvgContent {
        self.shaped.0.get().map_or(self, |(_, shaped)| shaped)
    }
}

/// The walk of [`SvgContent::any_definition_style`]. It visits each
/// definition once: they are shared, also by each other.
struct DefinitionStyles<F> {
    pred: F,
    seen: HashSet<*const ()>,
}

impl<F: FnMut(&Arc<ComputedStyle>) -> bool> DefinitionStyles<F> {
    /// The definitions that `content` refers to.
    fn around(&mut self, content: &SvgContent) -> bool {
        let mut clips = content.nodes.iter().filter_map(Node::clip);
        clips.any(|clip| self.clip(clip))
            || content.nodes.iter().any(|node| self.text_paths(node))
            || self.references(&content.references)
    }

    /// The paths that the text of `node` is on.
    fn text_paths(&mut self, node: &Node) -> bool {
        match node {
            Node::Shape(shape) => match &shape.geometry {
                Geometry::Text(block) => block.path_styles().any(|style| (self.pred)(style)),
                _ => false,
            },
            _ => false,
        }
    }

    /// The paint servers, masks, markers and filters of `references`.
    fn references(&mut self, references: &References) -> bool {
        references
            .servers()
            .any(|server| self.first(server) && server.styles().any(|s| (self.pred)(s)))
            || references.filter_styles().any(|style| (self.pred)(style))
            || references.contents().any(|inner| {
                self.first(inner)
                    && (inner.any_style(|_, style| (self.pred)(style)) || self.around(inner))
            })
    }

    /// True for the first visit of `definition`.
    fn first<T>(&mut self, definition: &Arc<T>) -> bool {
        self.seen.insert(Arc::as_ptr(definition).cast())
    }

    fn clip(&mut self, clip: &Arc<ClipDef>) -> bool {
        self.first(clip)
            && (clip.styles().any(|style| (self.pred)(style))
                || clip.inner().any(|inner| self.clip(inner)))
    }
}

/// Replaces the styles of the elements of a text. A paint-only change keeps the shaped
/// glyphs: no paint property changes the fonts or the text (ADR 0049 section 6). Fails if a
/// new style changes the structure of the content.
fn replace_text_styles(
    block: &mut Arc<text::TextBlock>,
    references: &References,
    f: &mut StyleReplacer<'_>,
) -> Result<(), &'static str> {
    let new: Vec<Option<Arc<ComputedStyle>>> = block.styles().map(|(n, s)| f(n, s)).collect();
    if new.iter().all(Option::is_none) {
        return Ok(());
    }
    for ((_, old), new) in block.styles().zip(&new) {
        if let Some(new) = new
            && (structure(old) != structure(new) || !references.cover(new))
        {
            return Err("an SVG text style changes the structure of the content");
        }
    }
    Arc::make_mut(block).set_styles(new);
    Ok(())
}

/// What [`build`] derives from a style besides its drawing values: whether
/// the opacity needs a layer, whether a shape may have two paints, a blend
/// mode, a rotating transform, a paint of the context, a filter (the opacity applies to
/// its result).
fn structure(style: &ComputedStyle) -> [bool; 6] {
    [
        style.opacity < 1.0,
        has_two_paints(style),
        style.has_blend_mode(),
        rotates(style),
        uses_context(style),
        style.has_filter(),
    ]
}

/// True if `style` has the paint `context-fill` or `context-stroke`.
fn uses_context(style: &ComputedStyle) -> bool {
    [&style.fill, &style.stroke]
        .iter()
        .any(|paint| matches!(paint, SvgPaint::ContextFill | SvgPaint::ContextStroke))
}

/// One entry of [`SvgContent::nodes`].
#[derive(Clone, Debug)]
enum Node {
    /// The start of a group.
    BeginGroup(Box<Group>),
    /// The end of the innermost group.
    EndGroup,
    /// A shape.
    Shape(Box<Shape>),
}

impl Node {
    fn clip(&self) -> Option<&Arc<ClipDef>> {
        match self {
            Node::BeginGroup(group) => group.clip.as_ref(),
            Node::Shape(shape) => shape.clip.as_ref(),
            Node::EndGroup => None,
        }
    }

    /// True for a `<text>` and for a node with one in its clip path.
    fn has_text(&self) -> bool {
        let is_text =
            matches!(self, Node::Shape(shape) if matches!(shape.geometry, Geometry::Text(_)));
        is_text || self.clip().is_some_and(|clip| clip.has_text)
    }

    /// True if the node paints with a paint of its context.
    fn uses_context(&self) -> bool {
        match self {
            // The copy in a `use` has the context of the `use`, whose own paints can be of the
            // context.
            Node::BeginGroup(group) => group.style.as_deref().is_some_and(uses_context),
            Node::Shape(shape) => match &shape.geometry {
                Geometry::Text(block) => block.styles().any(|(_, style)| uses_context(style)),
                _ => uses_context(&shape.style),
            },
            Node::EndGroup => false,
        }
    }

    /// What one more drawing of the node costs, in groups and shapes: also the
    /// shapes of its clip path, and the parts of a path or a text that the
    /// drawings do not share.
    fn weight(&self) -> usize {
        let clip = self
            .clip()
            .map_or(0, |clip| clip.cost.saturating_add(clip.placed));
        let own = match self {
            Node::Shape(shape) => match &shape.geometry {
                Geometry::Text(block) => block.weight(),
                Geometry::Path(path) if keeps_stroke_width(&shape.style) => {
                    path.segments().len() / COPIED_SEGMENTS
                }
                _ => 0,
            },
            _ => 0,
        };
        clip.saturating_add(own).saturating_add(1)
    }
}

/// True if a drawing of a path with `style` has its own copy of the path, in the
/// space where the stroke is made.
fn keeps_stroke_width(style: &ComputedStyle) -> bool {
    style.vector_effect == VectorEffect::NonScalingStroke
}

/// A group: `g`, `a`, `use`, and the translation inside a `use`.
#[derive(Clone, Debug)]
struct Group {
    /// The style of the group (`opacity`, `transform`); `None` for the
    /// translation of a `use` element.
    style: Option<Arc<ComputedStyle>>,
    /// True if its `opacity` (below 1) is composited as a layer; false
    /// if it multiplies the alpha of the paints inside.
    layer: bool,
    /// The element, for the box dump; `None` for the translation of a `use`
    /// and for the elements of the copy that a `use` draws.
    node: Option<NodeId>,
    /// The clip path.
    clip: Option<Arc<ClipDef>>,
    /// What the group does besides its style.
    kind: GroupKind,
}

/// The special kinds of group: a group has at most one of them.
#[derive(Clone, Debug, PartialEq)]
enum GroupKind {
    /// A plain group (`g`, `a`, the copy of an element that a `use` draws).
    Plain,
    /// The translation inside a `use` element.
    UseOffset(UseOffset),
    /// The instance of a `symbol`, or an `<svg>` in the content: the viewport it
    /// establishes.
    View(InnerView),
    /// The content of a `marker`: the `transform` of the element does nothing.
    Marker,
}

/// The group inside of a `use` element.
#[derive(Clone, Debug, PartialEq)]
struct UseOffset {
    /// The `x` and `y` of the element.
    x: LengthPercentage,
    y: LengthPercentage,
    /// True if something in the copy has the paint `context-fill` or
    /// `context-stroke`, which is that of the `use` element.
    context: bool,
}

/// The viewport of the instance of a `symbol` (SVG 2 §5.6, "The `symbol`
/// element"; <https://svgwg.org/svg2-draft/struct.html#SymbolElement>) or of
/// an `<svg>` in the content: a
/// new viewport at the origin of its group (the translation by the `x` and
/// `y` of the `use` element is the group around it), with the `viewBox` and
/// `preserveAspectRatio` of the element.
#[derive(Clone, Debug, PartialEq)]
struct InnerView {
    /// The size of the viewport: the `width` and `height` of the `use`
    /// element, else those of the element, else `100%` (of the viewport
    /// around).
    width: LengthPercentage,
    height: LengthPercentage,
    /// The `x` and `y` of the element: the viewport's offset (0 if missing
    /// or invalid).
    x: LengthPercentage,
    y: LengthPercentage,
    /// The `viewBox` of the element, if valid.
    view_box: Option<crate::geom::Rect>,
    preserve_aspect_ratio: PreserveAspectRatio,
    /// True if the content is clipped to the viewport: `overflow` other
    /// than `visible` and `auto` (the user-agent style sheet gives both
    /// elements `overflow: hidden`).
    clip: bool,
}

/// A shape element.
#[derive(Clone, Debug)]
struct Shape {
    style: Arc<ComputedStyle>,
    /// False if the shape must not use a layer for its `opacity` (the
    /// document is out of layers): the opacity multiplies the alpha of
    /// each paint.
    layered: bool,
    geometry: Geometry,
    /// The `pathLength` attribute: the author's length of the path, which
    /// scales the dashes (SVG 2 §8.9.2).
    path_length: Option<f32>,
    /// The element, for the box dump and hit testing; `None` in the copy
    /// that a `use` draws.
    node: Option<NodeId>,
    /// The clip path.
    clip: Option<Arc<ClipDef>>,
    /// In the copy that a `use` draws: the outermost `use` element, which
    /// hit testing reports for the shape (in Chromium, the `use` is the
    /// target of events in its instance). `None` outside a copy.
    hit: Option<NodeId>,
    /// What it draws of the markers of its style.
    markers: MarkerUse,
}

/// The geometry of a shape, with lengths that can be percentages of the
/// SVG viewport.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Geometry {
    /// A parsed path (`path`, `polyline`, `polygon`).
    Path(Arc<SvgPath>),
    /// A path without a segment that draws: its one point (path data that
    /// only moves, a `polygon` of one point), or `None` for no point at all.
    /// It draws nothing but has a bounding box (at (0, 0) without a
    /// point). Only a point takes part in the bounding box of the group.
    Point(Option<Point>),
    /// `rect`: x, y, width, height (zero if missing or negative), and `rx`,
    /// `ry` (`None` for `auto`).
    Rect {
        x: LengthPercentage,
        y: LengthPercentage,
        width: LengthPercentage,
        height: LengthPercentage,
        rx: Option<LengthPercentage>,
        ry: Option<LengthPercentage>,
    },
    /// `circle`: center and radius (zero if missing or negative).
    Circle {
        cx: LengthPercentage,
        cy: LengthPercentage,
        r: LengthPercentage,
    },
    /// `ellipse`: center and radii (`None` for `auto`).
    Ellipse {
        cx: LengthPercentage,
        cy: LengthPercentage,
        rx: Option<LengthPercentage>,
        ry: Option<LengthPercentage>,
    },
    /// `line`.
    Line {
        x1: LengthPercentage,
        y1: LengthPercentage,
        x2: LengthPercentage,
        y2: LengthPercentage,
    },
    /// `image`: its rectangle and the fit of its picture (`image.rs`).
    Image(Box<ImageGeometry>),
    /// `foreignObject`: the rectangle of its HTML (`html.rs`).
    Html(Box<HtmlGeometry>),
    /// `text`: its characters (`text.rs`).
    Text(Arc<text::TextBlock>),
}

/// A limit that counts down and warns once when it acts.
#[derive(Debug)]
struct Counter {
    /// What may still be taken.
    left: usize,
    /// True once the warning was logged.
    warned: bool,
}

impl Counter {
    fn new(left: usize) -> Counter {
        Counter {
            left,
            warned: false,
        }
    }

    /// Takes `n` or nothing; false (with a warning, once) if fewer are
    /// left.
    fn take(&mut self, n: usize, message: std::fmt::Arguments<'_>) -> bool {
        if self.left >= n {
            self.left -= n;
            return true;
        }
        self.warn(message);
        false
    }

    /// Logs `message`, only the first time.
    fn warn(&mut self, message: std::fmt::Arguments<'_>) {
        if !self.warned {
            self.warned = true;
            log::warn!("{message}");
        }
    }
}

/// The limits of the inline SVG of one box tree, and whether they acted.
#[derive(Debug)]
pub(crate) struct SvgBudget {
    shapes: Counter,
    groups: Counter,
    segments: Counter,
    /// Only warns: the depth is a limit of one `<svg>`, not a budget.
    depth: Counter,
    layers: Counter,
    clip_layers: Counter,
    mask_layers: Counter,
    copies: Counter,
    /// The characters of `<text>` elements.
    text_chars: Counter,
    /// What may still be read for them ([`text::MAX_TEXT_READ`]).
    text_read: usize,
    /// The element for each `id` of a tree, by the root of the tree, built when
    /// the first reference needs it.
    ids: HashMap<NodeId, HashMap<Box<str>, NodeId>>,
    /// The clip paths built so far, by `clipPath` element (`None` if the
    /// element is not a valid clip path).
    clips: HashMap<NodeId, Option<Arc<ClipDef>>>,
    /// The `clipPath` elements being built (to cut cycles).
    clip_stack: Vec<NodeId>,
    /// The paint servers, masks and markers built so far, by element.
    servers: Definitions<Server>,
    masks: Definitions<MaskDef>,
    markers: Definitions<MarkerDef>,
    filters: Definitions<FilterDef>,
    /// The paint server, mask and marker elements being built (to cut cycles).
    reference_stack: Vec<NodeId>,
    paths: ParsedPaths,
}

/// The path data that was parsed for a box tree, by its text. Each layout
/// builds its box tree anew, a page can have thousands of icons, and parsing
/// is most of the work for them. Many icons also occur more than once.
#[derive(Debug, Default)]
pub(crate) struct ParsedPaths {
    current: HashMap<Box<str>, ParsedPath>,
    /// Those of the box tree before that this one did not use so far.
    before: HashMap<Box<str>, ParsedPath>,
}

#[derive(Debug)]
struct ParsedPath {
    geometry: Geometry,
    /// What it takes of [`MAX_SEGMENTS`].
    segments: usize,
}

impl ParsedPaths {
    /// For the next box tree.
    pub(crate) fn next(self) -> Self {
        ParsedPaths {
            before: self.current,
            current: HashMap::new(),
        }
    }

    fn get(&mut self, data: &str) -> Option<&ParsedPath> {
        if let Some((data, path)) = self.before.remove_entry(data) {
            self.current.insert(data, path);
        }
        self.current.get(data)
    }
}

impl Default for SvgBudget {
    fn default() -> Self {
        SvgBudget {
            shapes: Counter::new(MAX_SHAPES),
            groups: Counter::new(MAX_GROUPS),
            segments: Counter::new(MAX_SEGMENTS),
            depth: Counter::new(0),
            layers: Counter::new(MAX_LAYERS),
            clip_layers: Counter::new(MAX_CLIP_LAYERS),
            mask_layers: Counter::new(MAX_MASK_LAYERS),
            copies: Counter::new(MAX_COPIES),
            text_chars: Counter::new(MAX_TEXT_CHARS),
            text_read: text::MAX_TEXT_READ,
            ids: HashMap::new(),
            clips: HashMap::new(),
            clip_stack: Vec::new(),
            servers: HashMap::new(),
            masks: HashMap::new(),
            markers: HashMap::new(),
            filters: HashMap::new(),
            reference_stack: Vec::new(),
            paths: ParsedPaths::default(),
        }
    }
}

impl SvgBudget {
    /// The budget of a box tree after one that parsed `paths`.
    pub(crate) fn new(paths: ParsedPaths) -> Self {
        SvgBudget {
            paths: paths.next(),
            ..SvgBudget::default()
        }
    }

    pub(crate) fn into_paths(self) -> ParsedPaths {
        self.paths
    }

    /// The path of the path data `data`.
    fn path(&mut self, data: &str) -> Geometry {
        if let Some(path) = self.paths.get(data)
            && let Some(left) = self.segments.left.checked_sub(path.segments)
        {
            self.segments.left = left;
            return path.geometry.clone();
        }
        let left = self.segments.left;
        let mut b = path::PathBuilder::new(&mut self.segments.left);
        path::parse_path_data(data, &mut b);
        let exhausted = b.exhausted;
        let point = b.lone_point();
        let geometry = match b.finish() {
            Some(path) => Geometry::Path(Arc::new(path)),
            None => Geometry::Point(point),
        };
        if exhausted {
            self.segments_ran_out();
        } else {
            let path = ParsedPath {
                geometry: geometry.clone(),
                segments: left - self.segments.left,
            };
            self.paths.current.insert(data.into(), path);
        }
        geometry
    }

    /// Takes one opacity layer; false (with a warning, once) if there is
    /// none left.
    fn take_layer(&mut self) -> bool {
        self.layers.take(
            1,
            format_args!(
                "inline SVG: more than {MAX_LAYERS} opacity layers in the document; the \
                 opacity of the rest applies to each paint"
            ),
        )
    }

    /// Takes one clip layer; false (with a warning, once) if there is
    /// none left.
    fn take_clip_layer(&mut self) -> bool {
        self.take_clip_layers(1)
    }

    /// Takes `n` clip layers or none; false (with a warning, once) if fewer
    /// are left.
    fn take_clip_layers(&mut self, n: usize) -> bool {
        self.clip_layers.take(
            n,
            format_args!(
                "inline SVG: more than {MAX_CLIP_LAYERS} clip paths that need a layer in the \
                 document; the rest are ignored"
            ),
        )
    }

    /// Takes one use of a mask; false (with a warning, once) if there is none
    /// left.
    fn take_mask_layer(&mut self) -> bool {
        self.mask_layers.take(
            1,
            format_args!(
                "inline SVG: more than {MAX_MASK_LAYERS} uses of masks in the document; the \
                 rest are ignored"
            ),
        )
    }

    /// Takes `n` groups and shapes of the content of masks, markers and patterns;
    /// false (with a warning, once) if fewer are left.
    fn take_copies(&mut self, n: usize) -> bool {
        self.copies.take(
            n,
            format_args!(
                "inline SVG: masks, markers and patterns draw more than {MAX_COPIES} groups and \
                 shapes in the document; the rest are ignored"
            ),
        )
    }

    /// Takes one group; false (with a warning, once) if there is none
    /// left.
    fn take_group(&mut self) -> bool {
        self.take_groups(1)
    }

    /// Takes `n` groups or none; false (with a warning, once) if fewer
    /// are left.
    fn take_groups(&mut self, n: usize) -> bool {
        self.groups.take(
            n,
            format_args!(
                "inline SVG: more than {MAX_GROUPS} groups in the document; the rest are not \
                 drawn"
            ),
        )
    }

    fn segments_ran_out(&mut self) {
        self.segments.warn(format_args!(
            "inline SVG: more than {MAX_SEGMENTS} path segments in the document; \
             the rest is not drawn"
        ));
    }

    /// The element with `id` in the tree of `doc` with the root `tree`: the document
    /// or a shadow tree. Each tree is read once.
    fn element_by_id(&mut self, doc: &Document, tree: NodeId, id: &str) -> Option<NodeId> {
        self.ids
            .entry(tree)
            .or_insert_with(|| {
                doc.element_ids_in(tree)
                    .into_iter()
                    .map(|(id, node)| (Box::from(id), node))
                    .collect()
            })
            .get(id)
            .copied()
    }

    /// The element that `url`, the text of a `url()`, refers to.
    fn referenced(&mut self, doc: &Document, url: &TreeReference) -> Option<NodeId> {
        self.element_by_id(doc, url.tree(), url.text().strip_prefix('#')?)
    }
}

/// True if `node` is part of the content of an `<svg>`, not an element with a box
/// of its own.
pub(crate) fn is_inside_svg(doc: &Document, node: NodeId) -> bool {
    let is_svg = |n: NodeId| doc.element(n).is_some_and(|e| e.name.ns == ns!(svg));
    is_svg(node)
        && doc
            .parent(node)
            .is_some_and(|parent| is_svg(parent) && !is_foreign_object(doc, parent))
}

/// True for a `foreignObject` element, whose children are HTML in the SVG.
pub fn is_foreign_object(doc: &Document, node: NodeId) -> bool {
    doc.element(node)
        .is_some_and(|e| e.name.ns == ns!(svg) && *e.local_name() == local_name!("foreignObject"))
}

/// True for an SVG element outside of an `<svg>`, other than an `<svg>`: nothing in it has a
/// box. That is also so for a child of a `foreignObject`.
pub fn is_svg_without_root(doc: &Document, node: NodeId) -> bool {
    let is_svg = |n: NodeId| doc.element(n).filter(|e| e.name.ns == ns!(svg));
    is_svg(node).is_some_and(|e| *e.local_name() != local_name!("svg"))
        && doc
            .flat_parent(node)
            .is_none_or(|parent| is_svg(parent).is_none() || is_foreign_object(doc, parent))
}

/// Builds the content of the outer `<svg>` element `node`.
pub(crate) fn build(
    doc: &Document,
    styles: &StyleMap,
    smil: Option<&SmilDocument>,
    images: ImageSizes<'_>,
    node: NodeId,
    budget: &mut SvgBudget,
) -> SvgContent {
    let element = doc.element(node);
    let mut content = SvgContent {
        view_box: element.and_then(viewport::view_box),
        preserve_aspect_ratio: element
            .map(viewport::preserve_aspect_ratio)
            .unwrap_or_default(),
        svg: Some(node),
        ..SvgContent::empty()
    };
    let mut builder = Builder {
        doc,
        styles,
        smil,
        images,
        budget,
        nodes: &mut content.nodes,
        references: &mut content.references,
        scope: None,
        copy: false,
        rotated: false,
        hit: None,
    };
    builder.children(node, 0);
    content.find_text();
    content
}

/// The natural sizes of the images of `image` elements, and where the builder notes which
/// ones it used ([`crate::FragmentTree::natural_uses`]).
#[derive(Clone, Copy)]
pub(crate) struct ImageSizes<'a> {
    pub(crate) sizes: &'a dyn ReplacedSizes,
    pub(crate) uses: &'a RefCell<Vec<NaturalUse>>,
}

struct Builder<'a> {
    doc: &'a Document,
    styles: &'a StyleMap,
    /// The animated attributes of SMIL animations (ADR 0049).
    smil: Option<&'a SmilDocument>,
    images: ImageSizes<'a>,
    budget: &'a mut SvgBudget,
    nodes: &'a mut Vec<Node>,
    references: &'a mut References,
    /// The instance tree whose styles the elements have: `None` for the
    /// document, else the copy that a `use` draws.
    scope: Option<InstanceId>,
    /// True inside the copy of a `use`: its nodes are not DOM elements of
    /// the `<svg>`.
    copy: bool,
    /// True if an element on the way down has a `transform` that rotates
    /// or skews (a clip rectangle is then not axis-aligned).
    rotated: bool,
    /// The outermost `use` element of the copy being built, if any.
    hit: Option<NodeId>,
}

impl Builder<'_> {
    /// Adds the content of the element children of `parent`, which is
    /// `depth` groups below the `<svg>` element.
    fn children(&mut self, parent: NodeId, depth: usize) {
        let doc = self.doc;
        for child in doc.children(parent) {
            // The content of a pattern is read for each pattern that refers to it.
            if self.copy && self.charge(1).is_none() {
                return;
            }
            self.element(child, depth);
        }
    }

    /// Adds the content of the SVG element `node`.
    fn element(&mut self, node: NodeId, depth: usize) {
        let (doc, styles) = (self.doc, self.styles);
        let Some(e) = doc.element(node).filter(|e| e.name.ns == ns!(svg)) else {
            return;
        };
        let Some(style) = styles.style_in(self.scope, node) else {
            return;
        };
        if style.display == Display::None || !conditions::pass(e) {
            return;
        }
        match &**e.local_name() {
            "g" | "a" | "switch" => self.group(node, e, style, depth),
            "use" => self.use_element(node, e, style, depth),
            "svg" => self.view(node, None, depth),
            "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "image" => {
                self.shape(node, e, style);
            }
            "text" => self.text(node, e, style),
            // Only the element itself shows its HTML: not a copy, and not one in a pattern, a
            // mask or a clip path (Chrome 159).
            "foreignObject" if !self.copy => self.shape(node, e, style),
            _ => {}
        }
    }

    /// The identity of `node` in the box dump: none in a copy.
    fn dom_node(&self, node: NodeId) -> Option<NodeId> {
        (!self.copy).then_some(node)
    }

    /// Warns (once) and returns true if `depth` is too deep for a group.
    fn too_deep(&mut self, depth: usize) -> bool {
        if depth < MAX_DEPTH {
            return false;
        }
        self.budget.depth.warn(format_args!(
            "inline SVG: groups nested more than {MAX_DEPTH} deep; their content is \
             not drawn"
        ));
        true
    }

    /// A `g`, `a` or `switch` element.
    fn group(&mut self, node: NodeId, e: &ElementData, style: &Arc<ComputedStyle>, depth: usize) {
        if self.too_deep(depth) || !self.budget.take_group() {
            return;
        }
        let rotated = self.rotated;
        self.rotated |= rotates(style);
        let clip = self.clip_for(style);
        self.effect_references(style);
        let start = self.nodes.len();
        self.nodes.push(Node::BeginGroup(Box::new(Group {
            style: Some(Arc::clone(style)),
            layer: false,
            node: self.dom_node(node),
            clip,
            kind: GroupKind::Plain,
        })));
        if &**e.local_name() == "switch" {
            if let Some(child) = chosen_child(self.doc, node) {
                self.element(child, depth + 1);
            }
        } else {
            self.children(node, depth + 1);
        }
        self.rotated = rotated;
        let empty = self.nodes.len() == start + 1;
        self.end_group(start, style, self.dom_node(node).is_some(), empty);
    }

    /// Closes the group that began at `start`. An empty group draws
    /// nothing; it stays if it is an element of the `<svg>` (`keep`), for
    /// the box dump.
    fn end_group(&mut self, start: usize, style: &Arc<ComputedStyle>, keep: bool, empty: bool) {
        if empty && !keep {
            self.nodes.truncate(start);
            return;
        }
        self.nodes.push(Node::EndGroup);
        let needs_layer = style.has_blend_mode()
            || (style.opacity < 1.0 && (style.has_filter() || !self.single_paint(start + 1)));
        if !empty && needs_layer {
            let layer = self.budget.take_layer();
            if let Some(Node::BeginGroup(group)) = self.nodes.get_mut(start) {
                group.layer = layer;
            }
        }
    }

    /// A `use` element: two groups (the element and the translation by its
    /// `x` and `y`) around the copy of the referenced element. Without a
    /// copy (a bad reference, a cycle, a limit) the groups are empty.
    fn use_element(
        &mut self,
        node: NodeId,
        e: &ElementData,
        style: &Arc<ComputedStyle>,
        depth: usize,
    ) {
        if self.too_deep(depth + 1) || !self.budget.take_groups(2) {
            return;
        }
        let rotated = self.rotated;
        self.rotated |= rotates(style);
        let clip = self.clip_for(style);
        self.effect_references(style);
        let geometry = style.svg_geometry();
        let offset = UseOffset {
            x: geometry.x.clone(),
            y: geometry.y.clone(),
            context: false,
        };
        let start = self.nodes.len();
        self.nodes.push(Node::BeginGroup(Box::new(Group {
            style: Some(Arc::clone(style)),
            layer: false,
            node: self.dom_node(node),
            clip,
            kind: GroupKind::Plain,
        })));
        self.nodes.push(Node::BeginGroup(Box::new(Group {
            style: None,
            layer: false,
            node: None,
            clip: None,
            kind: GroupKind::UseOffset(offset),
        })));
        if let Some(instance) = self.styles.use_instance(self.scope, node) {
            let target = self.styles.instance_target(instance);
            let saved = (self.scope, self.copy, self.hit);
            self.hit = self.hit.or(self.dom_node(node));
            self.scope = Some(instance);
            self.copy = true;
            if let Some(target) = target {
                self.instance(target, (node, e), depth + 2);
            }
            (self.scope, self.copy, self.hit) = saved;
        }
        let copy = self.nodes.get(start + 2..).unwrap_or_default();
        if copy.iter().any(Node::uses_context) {
            if let Some(Node::BeginGroup(group)) = self.nodes.get_mut(start + 1)
                && let GroupKind::UseOffset(offset) = &mut group.kind
            {
                offset.context = true;
            }
            self.paint_references(style);
        }
        self.nodes.push(Node::EndGroup);
        self.rotated = rotated;
        let empty = self.nodes.len() == start + 3;
        self.end_group(start, style, self.dom_node(node).is_some(), empty);
    }

    /// The copy that a `use` draws: the element `target`; for a `symbol` or an
    /// `<svg>`, the new viewport that the `use` element `e` makes of it.
    fn instance(&mut self, target: NodeId, e: (NodeId, &ElementData), depth: usize) {
        let has_view = self.doc.element(target).is_some_and(|t| {
            t.name.ns == ns!(svg) && matches!(&**t.local_name(), "symbol" | "svg")
        });
        if has_view {
            self.view(target, Some(e), depth);
        } else {
            self.element(target, depth);
        }
    }

    /// The element `target` with a viewport of its own: an `<svg>` in the content,
    /// or a `symbol` that the `use` element `use_element` draws (the `symbol`
    /// itself draws nothing). A group with the viewport, around its content.
    fn view(&mut self, target: NodeId, use_element: Option<(NodeId, &ElementData)>, depth: usize) {
        let (doc, styles) = (self.doc, self.styles);
        let Some(element) = doc.element(target) else {
            return;
        };
        let Some(style) = styles.style_in(self.scope, target) else {
            return;
        };
        if style.display == Display::None || !conditions::pass(element) {
            return;
        }
        if self.too_deep(depth) || !self.budget.take_group() {
            return;
        }
        let zero = LengthPercentage::Px(0.0);
        let smil = self.smil;
        let own = |name: &str| animated_length(smil, (target, element), name, style.font_size);
        // Chromium (measured, `tools/probes/svg-symbol.json`): an attribute
        // of the `use` element that is not a non-negative length (`auto`,
        // `-5`, `foo`, empty) is zero, whatever the symbol says; on
        // the symbol, a negative one is zero and an invalid one
        // (`auto` too) counts as missing. The same for an `<svg>` (Chrome 159).
        let size = |name: &str| {
            if let Some(element) = use_element.filter(|(_, e)| e.attr(name).is_some()) {
                return match animated_length(smil, element, name, style.font_size) {
                    Some(v) if !is_negative(&v) => v,
                    _ => zero.clone(),
                };
            }
            match own(name) {
                Some(v) if is_negative(&v) => zero.clone(),
                Some(v) => v,
                None => LengthPercentage::Percent(1.0),
            }
        };
        let offset = |name: &str| own(name).unwrap_or_else(|| zero.clone());
        let rotated = self.rotated;
        self.rotated |= rotates(style);
        // A rotated viewport clips with a path, which takes a layer.
        let clip = !matches!(style.overflow_x, Overflow::Visible | Overflow::Auto)
            && (!self.rotated || self.budget.take_clip_layer());
        let view = InnerView {
            width: size("width"),
            height: size("height"),
            x: offset("x"),
            y: offset("y"),
            view_box: viewport::view_box(element),
            preserve_aspect_ratio: viewport::preserve_aspect_ratio(element),
            clip,
        };
        let clip = self.clip_for(style);
        self.effect_references(style);
        let start = self.nodes.len();
        // Only an `<svg>` that no `use` draws is an element of the content.
        let node = self.dom_node(target).filter(|_| use_element.is_none());
        self.nodes.push(Node::BeginGroup(Box::new(Group {
            style: Some(Arc::clone(style)),
            layer: false,
            node,
            clip,
            kind: GroupKind::View(view),
        })));
        // A `viewBox` with a zero width or height draws nothing (SVG 2 §8.2).
        if !viewport::view_box_disables_rendering(element) {
            self.children(target, depth + 1);
        }
        self.rotated = rotated;
        let empty = self.nodes.len() == start + 1;
        self.end_group(start, style, node.is_some(), empty);
    }

    /// True if the nodes from `from` to the end of the group are one shape
    /// with one paint: the group's opacity is the same as the alpha of
    /// that paint.
    fn single_paint(&self, from: usize) -> bool {
        match self.nodes.get(from..) {
            Some([Node::Shape(shape), Node::EndGroup]) => {
                !has_two_paints(&shape.style)
                    && !shape.markers.draws
                    && !shape.style.has_filter()
                    && !matches!(shape.geometry, Geometry::Image(_) | Geometry::Html(_))
            }
            _ => false,
        }
    }

    fn shape(&mut self, node: NodeId, e: &ElementData, style: &Arc<ComputedStyle>) {
        if self.budget.shapes.left == 0 {
            self.budget.shapes.warn(format_args!(
                "inline SVG: more than {MAX_SHAPES} shapes in the document; the rest is \
                 not drawn"
            ));
            return;
        }
        let Some(geometry) = self.geometry(node, e, style) else {
            return;
        };
        self.push_shape(node, e, style, geometry);
    }

    /// A `text` element: a shape that draws its characters.
    fn text(&mut self, node: NodeId, e: &ElementData, style: &Arc<ComputedStyle>) {
        if self.budget.shapes.left == 0 {
            self.budget.shapes.warn(format_args!(
                "inline SVG: more than {MAX_SHAPES} shapes in the document; the rest is \
                 not drawn"
            ));
            return;
        }
        let block = self.text_geometry(node, e, style);
        self.push_shape(node, e, style, Geometry::Text(Arc::new(block)));
    }

    /// Adds the shape `geometry` of element `e`, which counts against the
    /// shape budget.
    fn push_shape(
        &mut self,
        node: NodeId,
        e: &ElementData,
        style: &Arc<ComputedStyle>,
        geometry: Geometry,
    ) {
        self.budget.shapes.left -= 1;
        // A translucent text is a group (as in `draw_shape`): its elements
        // can have their own paints.
        let is_text = matches!(geometry, Geometry::Text(_));
        let rotated = self.rotated;
        self.rotated |= rotates(style);
        let clip = self.clip_for(style);
        let markers = self.marker_references(style, &geometry);
        self.rotated = rotated;
        let is_image = matches!(geometry, Geometry::Image(_) | Geometry::Html(_));
        let many =
            is_text || is_image || markers.draws || has_two_paints(style) || style.has_filter();
        let needs_layer = (style.opacity < 1.0 && many) || style.has_blend_mode();
        let layered = !needs_layer || self.budget.take_layer();
        self.effect_references(style);
        match &geometry {
            Geometry::Text(block) => {
                for (_, style) in block.styles() {
                    self.paint_references(style);
                }
            }
            _ => self.paint_references(style),
        }
        // `pathLength` belongs to the shapes, not to text (SVG 2 §8.9.2).
        let path_length = if is_text {
            None
        } else {
            e.attr("pathLength")
                .and_then(|v| v.trim().parse::<f32>().ok())
                .filter(|v| v.is_finite() && *v > 0.0)
        };
        self.nodes.push(Node::Shape(Box::new(Shape {
            style: Arc::clone(style),
            layered,
            geometry,
            path_length,
            node: self.dom_node(node),
            clip,
            hit: self.hit,
            markers,
        })));
    }

    /// The geometry of shape element `e` with `style`. Invalid values make a
    /// shape that draws nothing but still has a bounding box (SVG 2 §10: a
    /// negative size or radius, a missing `d`, ...). `None` if the segment budget
    /// is used up.
    fn geometry(
        &mut self,
        node: NodeId,
        e: &ElementData,
        style: &ComputedStyle,
    ) -> Option<Geometry> {
        let smil = self.smil;
        let g = style.svg_geometry();
        let attribute = |name: &str| {
            animated_length(smil, (node, e), name, style.font_size)
                .unwrap_or(LengthPercentage::ZERO)
        };
        Some(match &**e.local_name() {
            "path" => {
                // A SMIL animation stands for the attribute: a rule wins (Chrome 159).
                self.budget.path(match &g.d {
                    PathValue::Attribute => animated_attr(smil, node, e, "d").unwrap_or(""),
                    PathValue::None => "",
                    PathValue::Data(data) => data,
                })
            }
            name @ ("polyline" | "polygon") => {
                let (path, point, exhausted) = path::points_path(
                    animated_attr(smil, node, e, "points").unwrap_or(""),
                    name == "polygon",
                    &mut self.budget.segments.left,
                );
                if exhausted {
                    self.budget.segments_ran_out();
                }
                match path {
                    Some(path) => Geometry::Path(path),
                    None => Geometry::Point(point),
                }
            }
            "rect" => {
                self.charge(10)?;
                Geometry::Rect {
                    x: g.x.clone(),
                    y: g.y.clone(),
                    width: shape_size(&style.width),
                    height: shape_size(&style.height),
                    rx: shape_radius(g.rx.as_ref()),
                    ry: shape_radius(g.ry.as_ref()),
                }
            }
            "circle" => {
                self.charge(6)?;
                Geometry::Circle {
                    cx: g.cx.clone(),
                    cy: g.cy.clone(),
                    r: g.r.clone(),
                }
            }
            "ellipse" => {
                self.charge(6)?;
                Geometry::Ellipse {
                    cx: g.cx.clone(),
                    cy: g.cy.clone(),
                    rx: shape_radius(g.rx.as_ref()),
                    ry: shape_radius(g.ry.as_ref()),
                }
            }
            "image" => {
                self.charge(4)?;
                Geometry::Image(Box::new(self.image_geometry(node, e, style)))
            }
            "foreignObject" => Geometry::Html(Box::new(HtmlGeometry::of(style))),
            "line" => {
                self.charge(2)?;
                Geometry::Line {
                    x1: attribute("x1"),
                    y1: attribute("y1"),
                    x2: attribute("x2"),
                    y2: attribute("y2"),
                }
            }
            _ => return None,
        })
    }

    /// Takes `segments` from the segment budget, or returns `None` if they
    /// do not fit.
    fn charge(&mut self, segments: usize) -> Option<()> {
        if self.budget.segments.left < segments {
            self.budget.segments.left = 0;
            self.budget.segments_ran_out();
            return None;
        }
        self.budget.segments.left -= segments;
        Some(())
    }
}

/// The attribute `name` of `e`, the element `node`, as a length: the value of a SMIL animation
/// (ADR 0049), in the copy of a `use` too, or the attribute; `None` if it is missing or invalid.
/// For the attributes that no property has.
fn animated_length(
    smil: Option<&SmilDocument>,
    (node, e): (NodeId, &ElementData),
    name: &str,
    font_size: f32,
) -> Option<LengthPercentage> {
    parse_length(animated_attr(smil, node, e, name)?, font_size)
}

/// A width or height of a shape. A keyword is 0.
fn shape_size(computed: &Size) -> LengthPercentage {
    match computed {
        Size::LengthPercentage(length) => length.clone(),
        _ => LengthPercentage::ZERO,
    }
}

/// `rx` or `ry`: `None` for `auto` and for a negative one.
fn shape_radius(computed: Option<&LengthPercentage>) -> Option<LengthPercentage> {
    computed.filter(|v| !is_negative(v)).cloned()
}

/// True if the transform of `style` rotates or skews (its matrix is not
/// a scale and a translation).
fn rotates(style: &ComputedStyle) -> bool {
    if !style.has_transform() {
        return false;
    }
    let m = crate::positioned::style_transform(style, crate::geom::Rect::new(0.0, 0.0, 1.0, 1.0));
    !m.keeps_axes()
}

/// True if `style` may give a shape both a fill and a stroke (a
/// conservative answer: the drawing code can find that one is invisible).
fn has_two_paints(style: &ComputedStyle) -> bool {
    let stroke_width_zero = matches!(style.stroke_width, LengthPercentage::Px(w) if w <= 0.0);
    let paints = |paint: &SvgPaint| {
        !matches!(paint, SvgPaint::None | SvgPaint::Color(_))
            || paint.used_color(style.color).is_some()
    };
    paints(&style.fill) && paints(&style.stroke) && !stroke_width_zero
}

/// True for a negative length or percentage.
fn is_negative(v: &LengthPercentage) -> bool {
    match v {
        LengthPercentage::Px(v) | LengthPercentage::Percent(v) => *v < 0.0,
        LengthPercentage::Calc(_) => false,
    }
}

/// A geometry attribute (`x`, `width`, `r`, ...) as a length in px or a
/// percentage of the SVG viewport; `None` if it is missing or invalid.
/// `em` refers to the element's font size, `ex` is half of it.
fn attribute_length(e: &ElementData, name: &str, font_size: f32) -> Option<LengthPercentage> {
    parse_length(e.attr(name)?, font_size)
}

/// The value of the attribute `name` of `e`: the animated one of a SMIL
/// animation (ADR 0049) or the attribute.
fn animated_attr<'a>(
    smil: Option<&'a SmilDocument>,
    node: NodeId,
    e: &'a ElementData,
    name: &str,
) -> Option<&'a str> {
    smil.and_then(|s| s.attribute(node, name))
        .or_else(|| e.attr(name))
}

/// The `calc(Apx + B%)` that a SMIL animation makes between a length and a
/// percentage (ADR 0049 section 4); `None` for any other text.
fn parse_mixed_length(text: &str) -> Option<LengthPercentage> {
    let (px, pct) = swb_style::smil::parse_mixed(text)?;
    let (px, pct) = (px as f32, pct as f32);
    (px.is_finite() && pct.is_finite()).then(|| {
        LengthPercentage::Calc(Arc::new(swb_style::ComputedCalc::Sum(vec![
            swb_style::ComputedCalc::Px(crate::geom::clamp_length(px)),
            swb_style::ComputedCalc::Percent(pct / 100.0),
        ])))
    })
}

/// A length in px or a percentage of the SVG viewport; `None` if `text` is
/// not one.
fn parse_length(text: &str, font_size: f32) -> Option<LengthPercentage> {
    if let Some(mixed) = parse_mixed_length(text) {
        return Some(mixed);
    }
    let length = svgtypes::Length::from_str(text.trim()).ok()?;
    if length.unit == svgtypes::LengthUnit::Percent {
        let n = length.number as f32;
        return n.is_finite().then(|| LengthPercentage::Percent(n / 100.0));
    }
    viewport::length_px(&length, font_size)
        .map(|px| LengthPercentage::Px(crate::geom::clamp_length(px)))
}

/// A point from two lengths resolved against the viewport size.
fn resolve_point(x: &LengthPercentage, y: &LengthPercentage, viewport: (f32, f32)) -> Point {
    Point::new(x.resolve(viewport.0), y.resolve(viewport.1))
}

#[cfg(test)]
mod tests;
