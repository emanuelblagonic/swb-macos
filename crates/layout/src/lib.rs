//! Box tree construction, layout algorithms and the fragment tree.
//!
//! [`layout`] takes a document with computed styles and produces a
//! [`FragmentTree`]: positioned boxes and glyph runs in CSS pixels.
//!
//! Supported: block layout with margin collapsing, inline layout with line
//! breaking and vertical alignment, list markers, replaced elements
//! (images, video and audio with their controls, see `media.rs`; inline
//! SVG, see `svg/`), form
//! controls, flex layout, grid layout, table layout, floats and clearance
//! (`floats.rs`), relative, absolute, fixed and sticky positioning
//! (`positioned.rs`), transforms (paint applies them), the scrollable
//! overflow of scroll containers (see `scroll.rs`).
//!
//! All lengths and coordinates stay within ±[`swb_style::Length::MAX_PX`],
//! and box nesting is limited (see `box_tree.rs`), so that hostile content
//! cannot produce infinite values or unbounded recursion.
//!
//! Modules: `align` (self-alignment helpers), `aspect` (`aspect-ratio` of
//! boxes that are not replaced), `block` (block layout, sizes
//! and margins), `box_tree` (the box tree), `canvas` (the size of
//! `<canvas>`), `collapsed_margin` (margin
//! collapsing), `control` (form controls), `flex`, `floats`, `fonts`,
//! `fragment` (the fragment tree), `geom` (points, sizes, rectangles),
//! `grid`, `inline` (line layout), `intrinsic` (min- and max-content
//! sizes), `list_marker`, `media` (video and audio controls),
//! `positioned` (out-of-flow, sticky and transforms), `replaced`, `scroll`
//! (scrollable overflow), `shape` (the geometry of the basic shapes of
//! `clip-path`), `source_map` (text offsets), `svg` (inline SVG)
//! and `table`.

mod align;
mod aspect;
pub mod bezier;
mod block;
mod box_tree;
mod canvas;
mod collapsed_margin;
mod columns;
#[cfg(test)]
mod containment_tests;
mod control;
pub mod decoration;
mod definite;
mod flex;
mod floats;
mod fonts;
mod fragment;
mod geom;
mod grid;
mod inline;
mod intrinsic;
mod keywords;
mod line_clamp;
#[cfg(test)]
mod line_clamp_tests;
mod list_marker;
mod list_symbol;
#[cfg(all(test, target_os = "macos"))]
mod macos_tests;
mod made_styles;
mod media;
mod memory;
#[cfg(test)]
mod memory_tests;
mod missing;
mod paint_restyle;
mod positioned;
mod replaced;
mod same;
#[cfg(test)]
mod scale_tests;
mod scroll;
mod shape;
#[cfg(test)]
mod small_features_tests;
mod snap;
mod source_map;
#[cfg(test)]
mod static_css_tests;
#[cfg(test)]
mod static_position_tests;
pub mod svg;
mod table;
#[cfg(test)]
mod top_layer_tests;
mod unscrolled;
mod web_face;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use swb_dom::{Document, NodeId, local_name};
use swb_style::{ComputedStyle, Overflow, StyleMap};
use swb_text::FontContext;

pub use box_tree::transform_text;
pub use columns::{Fragmentation, Slice, SlicePiece};
pub use control::{
    Control, ControlKind, ControlPart, DateField, DatePiece, FormControls, MAX_SELECT_OPTIONS,
    MeterLevel, NoFormControls,
};
pub use fonts::font_unit_ratios;
pub use fragment::{
    BoxContent, BoxFragment, CanvasBackground, Caret, CellPaint, CollapsedEdge, ControlContent,
    DecorationBase, Fragment, FragmentRef, FragmentTree, MediaButton, MediaContent,
    MediaControlsView, MediaPart, MediaPartKind, MediaText, MediaTimes, PartBackground,
    PositionedGlyph, TablePaint, TextFragment,
};
pub use geom::{Edges, KAPPA, Matrix, Point, Rect, Size};
pub use list_symbol::{ListSymbol, ListSymbolShape};
pub use media::{
    MediaHit, THUMB_BAND, THUMB_SIZE, VolumeSlider, media_hit, media_time_text, time_label,
    timeline_fraction, volume_fraction, volume_slider,
};
pub use memory::LayoutMemory;
pub use missing::{FRAME_COLOR as MISSING_FRAME_COLOR, MissingImage};
pub use paint_restyle::Unsupported;
pub use positioned::{
    Ancestry, GroupTransform, Placeholder, StickyCache, StickyConstraints, clip_property_area,
    forms_stacking_context, has_transform, is_absolute_containing_block, is_fixed_containing_block,
    makes_transform_context, preserves_3d, transform_box, transform_matrix,
};
pub use replaced::{DEFAULT_OBJECT_SIZE, NaturalSize, NaturalUses};
pub use scroll::{
    NoScroll, ScrollOffsets, ScrollState, clamp_scroll_offset, scroll_range, scrolling_area,
};
pub use shape::{
    CornerRadii, ShapeGeometry, box_geometry, has_rounded_corner, rounded_path, shape_geometry,
};
pub use snap::{SnapArea, SnapContainer, is_snap_container, snap_containers};
pub use unscrolled::{BoxOwner, UnscrolledBox};
pub use web_face::{local_font_name, web_font_face};

use block::ContainingBlock;
use box_tree::BuildContext;

/// Natural sizes of replaced elements (images, video posters), supplied by
/// the engine.
pub trait ReplacedSizes {
    /// The natural dimensions of the image of replaced element `node` (the
    /// source of an `<img>`, the poster of a `<video>`), or `None` if it is
    /// not loaded or broken.
    fn natural_size(&self, node: NodeId) -> Option<NaturalSize>;

    /// Whether the image of `node` is an SVG image, which the `image` element of SVG
    /// draws for the size of its rectangle. The default has none.
    fn is_vector(&self, _node: NodeId) -> bool {
        false
    }

    /// Whether the `<video>` element `node` shows a frame of its video (not
    /// its poster, and not nothing): the default poster (#333) of a video
    /// without a `poster` attribute shows only while it does not (M14
    /// feature 7a, measured: with a frame the letterbox is transparent).
    /// The default has none.
    fn shows_video_frame(&self, _node: NodeId) -> bool {
        false
    }

    /// Why the image element `node` has no picture; `None` if it has one or still loads it.
    /// The default knows no such images.
    fn missing(&self, _node: NodeId) -> Option<MissingImage> {
        None
    }
}

/// A `ReplacedSizes` that knows no sizes.
pub struct NoReplacedSizes;

impl ReplacedSizes for NoReplacedSizes {
    fn natural_size(&self, _node: NodeId) -> Option<NaturalSize> {
        None
    }
}

/// Inputs for layout.
pub struct LayoutInput<'a> {
    /// The document.
    pub document: &'a Document,
    /// Computed styles of the document's elements.
    pub styles: &'a StyleMap,
    /// The viewport (initial containing block) size in CSS px.
    pub viewport: Size,
    /// The page scale: device px per CSS px. Text is shaped and measured at
    /// the device size, and the roundings that copy Chromium's are made in
    /// device px (ADR 0063 section 5); 1 lays out as before.
    pub scale: f32,
    /// Natural sizes of images and video posters.
    pub replaced: &'a dyn ReplacedSizes,
    /// The states of form controls.
    pub controls: &'a dyn FormControls,
    /// The SMIL animations of the document, whose animated geometry
    /// attributes inline SVG reads (ADR 0049); `None` without.
    pub smil: Option<&'a swb_style::smil::SmilDocument>,
}

/// State shared by all layout functions during one layout pass.
pub(crate) struct LayoutContext<'a> {
    pub(crate) fonts: &'a mut FontContext,
    /// The page scale (see [`LayoutInput::scale`]); finite and above 0.
    pub(crate) scale: f32,
    /// True if the document is in quirks mode.
    pub(crate) quirks: bool,
    /// True in quirks mode and limited-quirks mode: the line height quirks
    /// apply (see `inline/mod.rs`).
    pub(crate) line_height_quirks: bool,
    /// The results of this layout and of the ones before, by box: a
    /// container lays its boxes out several times, and most boxes are the
    /// same in the next layout.
    memory: &'a mut LayoutMemory,
    /// The number of boxes laid out whose result was not in `memory`.
    pub(crate) uncached_layouts: usize,
    /// The number of block boxes, independent boxes and line boxes laid
    /// out: a measure of layout work (see `block::fit_independent`).
    pub(crate) layout_units: u64,
    /// Data of the tables of this layout pass.
    pub(crate) tables: table::TableCache,
    /// Data of the grid containers of this layout pass.
    pub(crate) grids: grid::GridCache,
    /// The block formatting contexts being laid out (the first
    /// `bfc_depth`), innermost last; the others are kept for reuse.
    bfcs: Vec<floats::Bfc>,
    bfc_depth: usize,
    /// The work budget of float layout (see [`floats::WORK_BUDGET`]) that
    /// no BFC on the stack holds.
    float_budget: u64,
    /// True once the float work budget of this layout pass ran out.
    pub(crate) float_budget_spent: bool,
    /// The definite content height of the container whose content sizes
    /// are being computed (see `intrinsic.rs`): a replaced child with a
    /// percentage `height` resolves it against this height.
    pub(crate) intrinsic_height_base: Option<f32>,
    /// The content height that the box whose content sizes are computed next stretches to
    /// in a flex container with a definite height. It counts as the `height` of the box.
    pub(crate) intrinsic_stretch: Option<f32>,
    /// True if the content sizes of the box that is computed next are those of its content,
    /// not from its ratio (see [`intrinsic::least_ratio_width`]).
    pub(crate) intrinsic_content_only: bool,
    /// The multi-column container whose content is being laid out: then
    /// the boxes keep what the slicer needs ([`columns::FlowInfo`]).
    pub(crate) columns: Option<columns::ColumnContext>,
    /// True while the content sizes of a column are computed: the boxes that
    /// span the columns do not count.
    pub(crate) skip_spanners: bool,
    /// The work that columns can still do.
    pub(crate) column_budget: columns::ColumnBudget,
}

/// True once a spent float work budget was logged: the warning appears
/// once per process, not once per layout pass.
static FLOAT_BUDGET_WARNED: AtomicBool = AtomicBool::new(false);

impl<'a> LayoutContext<'a> {
    pub(crate) fn new(fonts: &'a mut FontContext, memory: &'a mut LayoutMemory) -> Self {
        LayoutContext {
            fonts,
            memory,
            scale: 1.0,
            quirks: false,
            line_height_quirks: false,
            uncached_layouts: 0,
            layout_units: 0,
            tables: table::TableCache::default(),
            grids: grid::GridCache::default(),
            bfcs: Vec::new(),
            bfc_depth: 0,
            float_budget: floats::WORK_BUDGET,
            float_budget_spent: false,
            intrinsic_height_base: None,
            intrinsic_stretch: None,
            intrinsic_content_only: false,
            columns: None,
            skip_spanners: false,
            column_budget: columns::ColumnBudget::default(),
        }
    }

    /// The innermost block formatting context.
    pub(crate) fn bfc(&mut self) -> &mut floats::Bfc {
        if self.bfc_depth == 0 {
            self.push_bfc();
        }
        &mut self.bfcs[self.bfc_depth - 1]
    }

    /// Starts a new block formatting context; it takes over the work
    /// budget.
    pub(crate) fn push_bfc(&mut self) {
        let budget = match self.bfc_depth.checked_sub(1) {
            Some(outer) => std::mem::take(&mut self.bfcs[outer].budget),
            None => std::mem::take(&mut self.float_budget),
        };
        match self.bfcs.get_mut(self.bfc_depth) {
            Some(spare) => spare.reset(budget),
            None => self.bfcs.push(floats::Bfc::new(budget)),
        }
        self.bfc_depth += 1;
    }

    /// Ends the innermost block formatting context; returns the bottom of
    /// its lowest float. The remaining work budget goes back to the outer
    /// context.
    pub(crate) fn pop_bfc(&mut self) -> Option<f32> {
        let depth = self.bfc_depth.checked_sub(1)?;
        self.bfc_depth = depth;
        let bfc = &mut self.bfcs[depth];
        let budget = std::mem::take(&mut bfc.budget);
        let bottom = bfc.exclusions.bottom();
        if budget == 0 && !self.float_budget_spent {
            self.float_budget_spent = true;
            if FLOAT_BUDGET_WARNED.swap(true, Ordering::Relaxed) {
                log::debug!("float layout work budget spent");
            } else {
                log::warn!(
                    "float layout work budget spent; later floats and boxes go below all floats"
                );
            }
        }
        match depth.checked_sub(1) {
            Some(outer) => self.bfcs[outer].budget = budget,
            None => self.float_budget = budget,
        }
        bottom
    }

    /// True if no limit of the work of a layout acted in this one. Which
    /// boxes such a limit reaches depends on the order of the work.
    fn within_limits(&self) -> bool {
        !self.float_budget_spent
            && !self.tables.is_limited()
            && !self.grids.is_limited()
            && !self.column_budget.is_spent()
    }
}

/// Lays out a document.
pub fn layout(input: &LayoutInput<'_>, fonts: &mut FontContext) -> FragmentTree {
    layout_again(input, fonts, &mut LayoutMemory::default())
}

/// Lays out a document that was laid out before: `memory` is what the last
/// layout kept, and gets what this one keeps (ADR 0190). The result is the
/// one of [`layout`]; only the work differs. The exception is a page at a
/// limit of that work (`LayoutContext::within_limits`): results that are kept
/// take nothing from it, so it acts later or not at all.
pub fn layout_again(
    input: &LayoutInput<'_>,
    fonts: &mut FontContext,
    memory: &mut LayoutMemory,
) -> FragmentTree {
    layout_with(input, &mut LayoutContext::new(fonts, memory))
}

/// Lays out a document with an existing layout context.
pub(crate) fn layout_with(input: &LayoutInput<'_>, ctx: &mut LayoutContext<'_>) -> FragmentTree {
    ctx.scale = swb_style::sane_scale(input.scale);
    ctx.fonts.start_hyphenation();
    ctx.quirks = input.document.quirks_mode == swb_dom::QuirksMode::Quirks;
    ctx.line_height_quirks = input.document.quirks_mode != swb_dom::QuirksMode::NoQuirks;
    let setting = memory::Setting {
        scale: ctx.scale,
        quirks: input.document.quirks_mode,
        fonts: ctx.fonts.font_set(),
    };
    ctx.memory.begin(setting, input.viewport);
    let viewport_overflow = viewport_overflow(input.document, input.styles);
    let build = BuildContext {
        doc: input.document,
        styles: input.styles,
        replaced: input.replaced,
        controls: input.controls,
        smil: input.smil,
        overflow_source: viewport_overflow.map(|(node, _, _)| node),
        top_layer: input
            .document
            .top_layer()
            .is_some_and(|t| !t.drawn().is_empty()),
        reached: std::cell::RefCell::default(),
        natural_uses: std::cell::RefCell::default(),
    };
    let mut boxes = box_tree::build_boxes(
        &build,
        ctx.memory.last_id(),
        ctx.memory.svg_paths(),
        ctx.memory.made_styles(),
    );
    ctx.memory.adopt(&mut boxes);
    let icb = ContainingBlock {
        width: input.viewport.width,
        height: Some(input.viewport.height),
    };
    let mut root = boxes.root.as_ref().map(|root_box| {
        let mut root = block::layout_root(ctx, root_box, icb);
        root.is_root = true;
        positioned::place_out_of_flow(ctx, root_box, &mut root, input.viewport);
        root
    });
    let mut top_layer = positioned::lay_out_top_layer(ctx, &boxes.top_layer, input.viewport);
    if input.styles.has_hidden_contents() {
        for b in root.iter_mut().chain(&mut top_layer) {
            hide_contents(b);
        }
    }
    let svg_effects = std::mem::take(&mut boxes.svg_effects);
    svg_effects.shape_text(ctx.fonts, ctx.scale);
    let complete = ctx.within_limits() && !boxes.text_cut;
    ctx.memory.end(boxes, complete);
    let scroll_size = scroll::viewport_scroll_size(root.iter().chain(&top_layer), input.viewport);
    FragmentTree {
        root,
        top_layer,
        canvas_background: canvas_background(input.document, input.styles),
        scroll_size,
        viewport_overflow: viewport_overflow
            .map_or((Overflow::Visible, Overflow::Visible), |(_, x, y)| (x, y)),
        viewport_scrollbar_hidden: input
            .document
            .document_element()
            .and_then(|root| input.styles.get(root))
            .is_some_and(|s| s.scrollbar_width == swb_style::ScrollbarWidth::None),
        viewport_scrollbar_colors: input
            .document
            .document_element()
            .and_then(|root| input.styles.get(root))
            .and_then(|s| s.scrollbar_colors()),
        viewport: input.viewport,
        scale: ctx.scale,
        natural_uses: NaturalUses::after_layout(&build.natural_uses.borrow()),
        svg_effects,
    }
}

/// Moves the children of the boxes with hidden contents into
/// [`BoxFragment::hidden`], so that only the walks that ask for them see
/// them. Runs after the out-of-flow pass, which places the boxes in the
/// hidden contents. The kept fragments share their children with the tree:
/// only the children on the way to a hidden box are copied. The recursion
/// depth is bounded by the box tree depth.
fn hide_contents(b: &mut BoxFragment) {
    if let Some(hidden) = with_hidden_contents(b) {
        *b = hidden;
    }
}

/// `b` with the hidden contents moved; `None` if it has none.
fn with_hidden_contents(b: &BoxFragment) -> Option<BoxFragment> {
    if b.style.skips_contents() {
        let mut b = b.clone();
        b.hidden = Some(std::mem::take(&mut b.children));
        return Some(b);
    }
    let mut children = None;
    for (i, child) in b.children.iter().enumerate() {
        if let Fragment::Box(child) = child
            && let Some(child) = with_hidden_contents(child)
        {
            let children = children.get_or_insert_with(|| Vec::clone(&b.children));
            children[i] = Fragment::Box(child);
        }
    }
    let children = Arc::new(children?);
    Some(BoxFragment {
        children,
        ..b.clone()
    })
}

/// The element whose `overflow` applies to the viewport, and that value
/// (CSS Overflow 3 §3.3,
/// <https://www.w3.org/TR/css-overflow-3/#overflow-propagation>): the root
/// element's, or, if the root is an HTML `html` element with `overflow:
/// visible`, the `body` element's. `None` if neither has a non-visible
/// overflow.
fn viewport_overflow(doc: &Document, styles: &StyleMap) -> Option<(NodeId, Overflow, Overflow)> {
    let visible =
        |s: &ComputedStyle| s.overflow_x == Overflow::Visible && s.overflow_y == Overflow::Visible;
    let root = doc.document_element()?;
    let root_style = styles.get(root)?;
    let (source, style) = if !visible(root_style) {
        (root, root_style)
    } else if doc.is_html_element(root, &local_name!("html"))
        && let Some(body) = doc.body()
        && doc.parent(body) == Some(root)
        && let Some(body_style) = styles.get(body)
        && !visible(body_style)
    {
        (body, body_style)
    } else {
        return None;
    };
    Some((source, style.overflow_x, style.overflow_y))
}

/// The background that paints the canvas: the root element's, or the
/// body's if the root has no background (CSS 2.2 §14.2,
/// <https://www.w3.org/TR/CSS22/colors.html#background>).
fn canvas_background(doc: &Document, styles: &StyleMap) -> Option<CanvasBackground> {
    let root = doc.document_element()?;
    let root_style = styles.get(root)?;
    if has_background(root_style) {
        return Some(CanvasBackground {
            source: root,
            style: Arc::clone(root_style),
        });
    }
    if doc.is_html_element(root, &local_name!("html"))
        && let Some(body) = doc.body()
        && let Some(body_style) = styles.get(body)
        && has_background(body_style)
    {
        return Some(CanvasBackground {
            source: body,
            style: Arc::clone(body_style),
        });
    }
    None
}

/// True if a style has a background color or image.
pub(crate) fn has_background(style: &ComputedStyle) -> bool {
    !style.background_color.resolve(style.color).is_transparent()
        || style.background_image.iter().any(Option::is_some)
}

#[cfg(test)]
mod alignment_tests;
#[cfg(test)]
pub(crate) mod test_support;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::layout_html;

    const DETAILS: &str = "<!DOCTYPE html><style>body{margin:0;font:16px/20px sans-serif}\
        summary{display:block} p{margin:16px 0}</style>";

    #[test]
    fn closed_details_contents_are_laid_out_but_have_no_height() {
        let l = layout_html(&format!(
            "{DETAILS}<details id=d><summary id=s>S</summary>t<p id=p>x</p></details>\
             <div id=after>a</div>"
        ));
        assert_eq!(l.rect("d").height, 20.0);
        assert_eq!(l.rect("after").y, 20.0);
        // The paragraph has a box, below the text, in the hidden children.
        let p = l.rect("p");
        assert_eq!((p.y, p.height), (20.0 + 20.0 + 16.0, 20.0));
        assert!(l.texts().iter().all(|(_, t)| t != "x"), "not in the tree");
        let content = l
            .tree
            .root
            .as_ref()
            .and_then(|root| find_content(root))
            .expect("the ::details-content fragment");
        assert!(content.children.is_empty());
        assert!(content.hidden.as_ref().is_some_and(|h| !h.is_empty()));
    }

    fn find_content(b: &BoxFragment) -> Option<&BoxFragment> {
        if b.pseudo == Some(swb_style::PseudoKind::DetailsContent) {
            return Some(b);
        }
        b.children.iter().find_map(|c| match c {
            Fragment::Box(c) => find_content(c),
            Fragment::Text(_) => None,
        })
    }

    #[test]
    fn open_details_contents_flow_after_the_summary() {
        let l = layout_html(&format!(
            "{DETAILS}<details id=d open><summary id=s>S</summary><p id=p>x</p></details>\
             <div id=after>a</div>"
        ));
        assert_eq!(l.rect("p").y, 20.0 + 16.0);
        // The last margin collapses through the details element.
        assert_eq!(l.rect("d").height, 20.0 + 16.0 + 20.0);
        assert_eq!(l.rect("after").y, 20.0 + 16.0 + 20.0 + 16.0);
        assert!(l.texts().iter().any(|(_, t)| t == "x"));
    }

    #[test]
    fn closed_details_contents_are_the_containing_block_of_absolute_boxes() {
        let l = layout_html(&format!(
            "{DETAILS}<div style='margin-left:30px'><details id=d><summary>S</summary>\
             <div id=a style='position:absolute;left:5px;top:100px;width:10px;height:10px'></div>\
             </details></div>"
        ));
        let a = l.rect("a");
        assert_eq!((a.x, a.y), (35.0, 120.0));
    }

    #[test]
    fn closed_details_contents_have_no_intrinsic_size() {
        let l = layout_html(&format!(
            "{DETAILS}<details id=d style='display:flex'><summary id=s>S</summary>\
             <p id=p>wide paragraph text</p></details>"
        ));
        let (s, p) = (l.rect("s"), l.rect("p"));
        assert_eq!(p.width, 0.0);
        assert_eq!(p.x, s.right());
    }

    #[test]
    fn body_overflow_applies_to_the_viewport() {
        let l = layout_html(
            "<!DOCTYPE html><style>html, body { height: 100% } body { overflow-x: hidden }\
             </style><body style='margin:0'><div style='height:2000px; width:3000px'></div>",
        );
        // The hidden axis keeps its extent: scripts can scroll it.
        assert_eq!(l.tree.scroll_size, Size::new(3000.0, 2000.0));
        assert_eq!(l.tree.viewport_overflow, (Overflow::Hidden, Overflow::Auto));
        let body = l.tree.border_boxes(l.doc.body().expect("body"));
        assert_eq!(body.len(), 1);
    }

    #[test]
    fn transformed_boxes_count_with_their_transformed_bounds() {
        // Scaled 4 times about its center (750, 50): 550 to 950.
        let l = layout_html(
            "<!DOCTYPE html><body style='margin:0'>\
             <div style='margin-left:700px; width:100px; height:100px; transform:scale(4)'></div>",
        );
        assert_eq!(l.tree.scroll_size.width, 950.0);
    }

    #[test]
    fn clipped_boxes_in_a_block_in_a_positioned_inline_box_do_not_count() {
        // The inline box is the containing block, inside the clipping box.
        let l = layout_html(
            "<!DOCTYPE html><body style='margin:0'><div style='overflow:hidden; height:100px'>\
             <span style='position:relative'><div><div style='position:absolute; top:3000px;\
             width:10px; height:10px'></div></div></span></div>",
        );
        assert_eq!(l.tree.scroll_size.height, 600.0);
    }

    #[test]
    fn root_overflow_hidden_keeps_the_scroll_size() {
        let l = layout_html(
            "<!DOCTYPE html><style>html { overflow: hidden }</style>\
             <body style='margin:0'><div style='height:2000px'></div>",
        );
        assert_eq!(l.tree.scroll_size, Size::new(800.0, 2000.0));
        assert_eq!(
            l.tree.viewport_overflow,
            (Overflow::Hidden, Overflow::Hidden)
        );
    }

    #[test]
    fn hanging_spaces_do_not_extend_the_scroll_size() {
        // Chromium 148: 800 px for `pre-wrap`; `pre` keeps its spaces.
        let spaces = " ".repeat(200);
        let html = |white_space: &str| {
            format!(
                "<!DOCTYPE html><body style='margin:0'><div style='width:100px;\
                 white-space:{white_space};font:16px monospace'>bbbb{spaces}</div>"
            )
        };
        assert_eq!(layout_html(&html("pre-wrap")).tree.scroll_size.width, 800.0);
        assert!(layout_html(&html("pre")).tree.scroll_size.width > 1900.0);
        // Also when an inline box covers the spaces.
        let in_span = format!(
            "<!DOCTYPE html><body style='margin:0;white-space:pre-wrap;font:16px monospace'>\
             aa <span>bb{spaces}</span>"
        );
        assert_eq!(layout_html(&in_span).tree.scroll_size.width, 800.0);
        // A line break after them is a box without width at their end; it
        // does not count either (Chromium 148: the viewport width).
        let with_br = format!(
            "<!DOCTYPE html><body style='margin:0;white-space:pre-wrap;font:16px monospace'>\
             aa{spaces}<br>b"
        );
        assert_eq!(layout_html(&with_br).tree.scroll_size.width, 800.0);
        // Zero-size inline content counts with its position (Chromium
        // counts its line box: 1500).
        let empty_span = "<!DOCTYPE html><body style='margin:0'>\
                          <span style='margin-left:1500px'></span>";
        assert_eq!(layout_html(empty_span).tree.scroll_size.width, 1500.0);
    }

    #[test]
    fn propagated_overflow_does_not_make_body_a_formatting_context() {
        // With `overflow: visible` used, the body's margin collapses with
        // the paragraph's margin.
        let l = layout_html(
            "<!DOCTYPE html><style>body { overflow: hidden; margin: 8px } \
             p { margin-top: 20px }</style><body><p id=p>text",
        );
        let body = l.tree.border_boxes(l.doc.body().expect("body"))[0];
        assert_eq!(body.y, 20.0);
        assert_eq!(l.rect("p").y, 20.0);
    }

    #[test]
    fn huge_lengths_give_finite_geometry() {
        let l = layout_html(
            "<!DOCTYPE html><body>\
             <div style='width:1e39px; padding:0 1e39px'>a b c</div>\
             <div style='margin:0 -1e39px'>a b c</div>\
             <div style='letter-spacing:-1e39px; word-spacing:1e39px'>a b c d e</div>\
             <div style='line-height:1e39'>x</div><div style='line-height:1e39px'>x</div>\
             <span style='display:inline-block; vertical-align:1e39px'>v</span>\
             <div style='display:flex'><div style='flex-grow:1e39'>a</div>\
             <div style='flex-grow:1e39'>b</div></div>\
             <div style='display:flex; width:100px'><div style='flex-shrink:1e39; width:1e39px'>a\
             </div><div style='flex-shrink:1e39; width:1e39px'>b</div></div>\
             <table style='border-spacing:1e39px'><tr><td style='width:1e39px'>a</td>\
             <td style='width:1e39px; height:1e39px'>b</td></tr>\
             <tr style='height:1e39px'><td colspan=2 style='padding:1e39px'>c</td></tr></table>\
             <table style='width:1e39px; height:1e39px; border-collapse:collapse'>\
             <tr><td style='border:1e39px solid'>d</td></tr></table>",
        );
        assert!(l.tree.scroll_size.width.is_finite() && l.tree.scroll_size.height.is_finite());
        let mut all_finite = true;
        l.tree.walk(|f, origin| {
            let r = match f {
                FragmentRef::Box(b) => b.border_rect,
                FragmentRef::Text(t) => t.rect,
            };
            all_finite &= [origin.x, origin.y, r.x, r.y, r.width, r.height]
                .iter()
                .all(|v| v.is_finite());
        });
        assert!(all_finite);
        assert!(l.root().border_rect.height <= swb_style::Length::MAX_PX * 16.0);
    }
}
