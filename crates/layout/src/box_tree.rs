//! Box tree construction: turns the DOM and computed styles into boxes.
//!
//! Follows CSS 2.2 §9.2 (<https://www.w3.org/TR/CSS22/visuren.html#box-gen>)
//! and CSS Display 3 (<https://www.w3.org/TR/css-display-3/>):
//!
//! - A block container holds either only block-level boxes or only inline
//!   content (an inline formatting context). Inline content next to
//!   block-level boxes is wrapped in anonymous block boxes.
//! - A block-level box inside an inline box splits the inline box: the
//!   inline content before and after the block goes into separate anonymous
//!   blocks, and the inline box is continued in both.
//! - Inline content is stored as a flat list of items with start/end
//!   markers for inline boxes, which makes line breaking straightforward.
//! - A float belongs to the inline content around it (also at its start,
//!   as in Chromium); it becomes a block-level box only if that inline
//!   content is empty. Inline content that is empty but has a whole inline
//!   box keeps its anonymous block, so that the inline box gets a box.
//!
//! White-space processing (CSS Text 3 §4.1.1) happens when an inline
//! formatting context is finished, because spaces collapse across inline
//! box boundaries.
//!
//! Boxes nest at most [`MAX_BOX_DEPTH`] levels deep. The content of
//! elements below that depth is flattened into the box at the limit (only
//! text and line breaks are kept). This bounds the recursion of box
//! construction, layout and paint, also for documents that were not built
//! by the HTML parser (which has its own depth limit).
//!
//! Generated text (the `content` of `::before`, `::after` and `::marker`,
//! and list marker numbers) is limited to [`MAX_GENERATED_TEXT`] bytes per
//! box tree.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use swb_dom::{Document, NodeData, NodeId, local_name, ns};
use swb_style::{
    ComputedStyle, ContainerType, Display, LengthPercentageOrAuto, Overflow, Overlay, PseudoKind,
    StyleMap, TextTransform,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::control::FormControls;
use crate::made_styles::MadeStyles;
use crate::media::Media;
use crate::missing::MissingImage;
use crate::replaced::{Natural, NaturalUse};
use crate::source_map::{CharSource, SourceMap};
use crate::svg::{ParsedPaths, SvgBudget, SvgContent};
use crate::{NaturalSize, ReplacedSizes};

/// The maximum nesting depth of boxes (elements, pseudo-elements and
/// `display: contents` elements count). With this limit, box construction,
/// layout and paint run on a 2 MiB stack (the default stack size of Rust
/// threads); see `tests/deep_nesting.rs`. Chromium's HTML parser limits the
/// DOM depth to 512 for the same reason.
pub(crate) const MAX_BOX_DEPTH: usize = 256;

/// The maximum length in bytes of all generated text of one box tree. One
/// `content` string in a style sheet can apply to every element, so a
/// small page could otherwise produce hundreds of megabytes of text (100 KB
/// on 3,000 elements took 13 GB in layout). Real pages generate a few
/// kilobytes. 1 MiB of short words still takes about 250 MB in layout.
/// The text after the limit is dropped. Counter text also has a limit of
/// its own (4 MiB, ADR 0007). Chromium has no such limit.
pub(crate) const MAX_GENERATED_TEXT: usize = 1 << 20;

/// The style and origin of a box.
#[derive(Clone, Debug)]
pub(crate) struct BoxBase {
    pub(crate) node: Option<NodeId>,
    pub(crate) pseudo: Option<PseudoKind>,
    pub(crate) style: Arc<ComputedStyle>,
    /// A number that identifies the box in its document. A box keeps it from
    /// one layout to the next while its subtree stays the same (`same.rs`).
    /// The parts of an inline box that is split by a block share the number.
    pub(crate) id: usize,
}

impl BoxBase {
    /// The element whose own box this is. `None` for anonymous boxes and
    /// for pseudo-element boxes (their `node` is the originating element).
    pub(crate) fn element(&self) -> Option<NodeId> {
        self.node.filter(|_| self.pseudo.is_none())
    }
}

/// A block-level box.
#[derive(Debug)]
pub(crate) enum BlockLevelBox {
    /// A block container in the normal flow that does not establish a new
    /// block formatting context.
    Block {
        base: BoxBase,
        contents: BlockContainer,
        marker: Option<Marker>,
    },
    /// A block-level box that establishes an independent formatting context
    /// (flow-root, flex, replaced, ...).
    Independent(IndependentBox),
    /// A float.
    Float(IndependentBox),
    /// An absolutely positioned box.
    AbsolutelyPositioned(IndependentBox),
    /// An in-flow block-level box inside inline boxes (which it splits).
    InInline(Box<BlockInInline>),
}

/// The most inline boxes around a block-level child that get a box around
/// it (the innermost ones).
const MAX_INLINE_WRAPPERS: usize = 8;

/// A block-level box inside inline boxes. The inline boxes get a box around
/// it (only for geometry, as in Chromium's block-in-inline).
#[derive(Debug)]
pub(crate) struct BlockInInline {
    /// The open inline boxes, outermost first (at most the innermost
    /// [`MAX_INLINE_WRAPPERS`]).
    pub(crate) inline_boxes: Vec<BoxBase>,
    pub(crate) block: BlockLevelBox,
    /// True if any open inline box is positioned (all of them, not only
    /// `inline_boxes`): it is the containing block of the absolutely
    /// positioned boxes in the block (see `BoxFragment::in_positioned_inline`).
    pub(crate) in_positioned_inline: bool,
}

/// The contents of a block container.
#[derive(Debug)]
pub(crate) enum BlockContainer {
    /// Only block-level children.
    Blocks(Vec<BlockLevelBox>),
    /// Only inline-level content.
    Inline(InlineFormattingContext),
}

/// A box that establishes an independent formatting context.
#[derive(Debug)]
pub(crate) struct IndependentBox {
    pub(crate) base: BoxBase,
    pub(crate) contents: IndependentContents,
    pub(crate) marker: Option<Marker>,
}

/// The kind of formatting context an independent box establishes.
#[derive(Debug)]
pub(crate) enum IndependentContents {
    /// A new block formatting context with flow content.
    Flow(BlockContainer),
    /// A flex container with its children: the flex items and the
    /// absolutely positioned children. Every flex item establishes an
    /// independent formatting context.
    Flex(Vec<IndependentBox>),
    /// A grid container with its children: the grid items (built as flex
    /// items are) and the absolutely positioned children.
    Grid(Vec<IndependentBox>),
    /// A replaced element (an image, a video or audio controls).
    Replaced(Replaced),
    /// A table (CSS 2.2 §17): its captions, columns and row groups.
    Table(crate::table::TableBox),
    /// A form control (see `control.rs`).
    Control(Box<crate::control::ControlBox>),
}

/// A replaced element.
#[derive(Debug)]
pub(crate) struct Replaced {
    pub(crate) node: NodeId,
    /// The natural dimensions: 0 by 0 for an image that is not loaded or is
    /// broken.
    pub(crate) natural: Natural,
    /// The media element, or `None` for an image.
    pub(crate) media: Option<Media>,
    /// The content of an inline `<svg>` element.
    pub(crate) svg: Option<Arc<SvgContent>>,
    /// The boxes of the `foreignObject` elements in it.
    pub(crate) html: Vec<IndependentBox>,
    pub(crate) kind: ReplacedKind,
}

/// What the content box of a replaced box shows that is no media element and no inline SVG.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReplacedKind {
    /// The picture of its element, if it is loaded.
    Picture,
    /// The document of the frame of an `<iframe>`.
    Frame,
    /// The icon of an image that failed to load (`missing.rs`).
    MissingIcon,
    /// The outline of an image that has a size and no source (`missing.rs`).
    Outline,
}

/// A list item marker.
#[derive(Debug)]
pub(crate) struct Marker {
    pub(crate) base: BoxBase,
    pub(crate) text: String,
    pub(crate) outside: bool,
}

/// An inline formatting context: a flat list of inline items and the text
/// they refer to.
#[derive(Debug, Default)]
pub(crate) struct InlineFormattingContext {
    /// A number that identifies the context in its document: the key of its
    /// shaped text, kept while that stays the same (`same.rs`).
    pub(crate) id: usize,
    pub(crate) items: Vec<InlineItem>,
    /// All text of the context after white-space processing. Atomic inlines
    /// are represented by U+FFFC so that line breaking sees them.
    pub(crate) text: String,
}

impl InlineFormattingContext {
    /// True if the context generates no line box that is not empty: it has
    /// no text, no atomic inlines, no forced line breaks, and no inline box
    /// with a non-zero margin, border or padding on an inline side (CSS 2.2
    /// §9.4.2). Floats and absolutely positioned boxes do not count.
    pub(crate) fn is_empty(&self) -> bool {
        let mut open: Vec<&ComputedStyle> = Vec::new();
        for item in &self.items {
            match item {
                InlineItem::Text { range, .. } => {
                    if !range.is_empty() {
                        return false;
                    }
                }
                InlineItem::StartBox { base, continued } => {
                    if !continued && has_inline_start_edge(&base.style) {
                        return false;
                    }
                    open.push(&base.style);
                }
                InlineItem::EndBox { split } => {
                    if open.pop().is_some_and(|s| !split && has_inline_end_edge(s)) {
                        return false;
                    }
                }
                InlineItem::Atomic { .. } | InlineItem::LineBreak(_) => return false,
                InlineItem::Float(_) | InlineItem::AbsolutelyPositioned(_) => {}
            }
        }
        true
    }

    /// True if an absolutely positioned box comes after a float (its static
    /// position is next to the float, so the content stays inline even if
    /// it makes no line box).
    pub(crate) fn has_absolute_after_float(&self) -> bool {
        let mut float = false;
        for item in &self.items {
            match item {
                InlineItem::Float(_) => float = true,
                InlineItem::AbsolutelyPositioned(_) if float => return true,
                _ => {}
            }
        }
        false
    }

    /// True if an absolutely positioned box is inside an inline box (which
    /// can be its containing block, so the content stays inline even if it
    /// makes no line box).
    pub(crate) fn has_absolute_in_inline_box(&self) -> bool {
        let mut depth = 0_usize;
        for item in &self.items {
            match item {
                InlineItem::StartBox { .. } => depth += 1,
                InlineItem::EndBox { .. } => depth = depth.saturating_sub(1),
                InlineItem::AbsolutelyPositioned(_) if depth > 0 => return true,
                _ => {}
            }
        }
        false
    }
}

impl InlineFormattingContext {
    /// True if the context has an inline box that a block-level child does
    /// not split (the parts of a split box get their box from the wrapper
    /// around the block, see `BlockInInline`).
    pub(crate) fn has_whole_inline_box(&self) -> bool {
        let mut open: Vec<bool> = Vec::new();
        for item in &self.items {
            match item {
                InlineItem::StartBox { continued, .. } => open.push(*continued),
                InlineItem::EndBox { split } => {
                    let whole = open.pop() == Some(false) && !split;
                    if whole {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }
}

/// True if a margin, border or padding on the inline-start (left) side of
/// an inline box is non-zero.
pub(crate) fn has_inline_start_edge(style: &ComputedStyle) -> bool {
    nonzero_margin(&style.margin_left)
        || !style.padding_left.is_zero()
        || style.border_left_width > 0.0
}

/// True if a margin, border or padding on the inline-end (right) side of
/// an inline box is non-zero.
pub(crate) fn has_inline_end_edge(style: &ComputedStyle) -> bool {
    nonzero_margin(&style.margin_right)
        || !style.padding_right.is_zero()
        || style.border_right_width > 0.0
}

fn nonzero_margin(m: &LengthPercentageOrAuto) -> bool {
    m.non_auto().is_some_and(|lp| !lp.is_zero())
}

/// One item of an inline formatting context.
#[derive(Debug)]
pub(crate) enum InlineItem {
    /// The start of an inline box. `continued` is true if the box was split
    /// by a block-level child and this is not its first part.
    StartBox { base: BoxBase, continued: bool },
    /// The end of the innermost open inline box. `split` is true if the box
    /// continues after a block-level child.
    EndBox { split: bool },
    /// Text: a range of [`InlineFormattingContext::text`]. `node` is the
    /// text node, or the element for generated content. `source` maps the
    /// range to offsets in the text node; generated content has none.
    Text {
        node: NodeId,
        style: Arc<ComputedStyle>,
        range: Range<usize>,
        source: Option<SourceMap>,
    },
    /// An atomic inline (inline-block, image, ...). Its position in the text
    /// is the U+FFFC at `offset`.
    Atomic {
        inner: IndependentBox,
        offset: usize,
    },
    /// A forced line break: a `<br>` element (with its box) or a preserved
    /// newline.
    LineBreak(Option<BoxBase>),
    /// A float that starts in this inline context.
    Float(IndependentBox),
    /// An absolutely positioned box that starts in this inline context.
    AbsolutelyPositioned(IndependentBox),
}

/// Inputs for box construction.
pub(crate) struct BuildContext<'a> {
    pub(crate) doc: &'a Document,
    pub(crate) styles: &'a StyleMap,
    pub(crate) replaced: &'a dyn ReplacedSizes,
    pub(crate) controls: &'a dyn FormControls,
    /// The SMIL animations of the document (animated geometry attributes
    /// of inline SVG).
    pub(crate) smil: Option<&'a swb_style::smil::SmilDocument>,
    /// The element whose `overflow` applies to the viewport (CSS Overflow 3
    /// §3.3). Its box gets the used overflow `visible`.
    pub(crate) overflow_source: Option<NodeId>,
    /// True if the document has elements in the top layer: only then are
    /// elements tested for the flag (see [`BuildContext::placed_style`]).
    pub(crate) top_layer: bool,
    /// The top-layer elements that a walk reached at their place (see
    /// [`BuildContext::placed_style`]), in the order of the walk.
    pub(crate) reached: RefCell<Vec<NodeId>>,
    /// The natural sizes of the images that boxes got, for
    /// [`crate::FragmentTree::natural_uses`].
    pub(crate) natural_uses: RefCell<Vec<NaturalUse>>,
}

impl BuildContext<'_> {
    /// Notes that the boxes of the image element `node` depend on whether it has a picture.
    pub(crate) fn note_image_state(&self, node: NodeId) {
        let used = NaturalUse::of_state(node, self.replaced);
        self.natural_uses.borrow_mut().push(used);
    }

    /// The natural sizes for the `image` elements of inline SVG.
    fn svg_images(&self) -> crate::svg::ImageSizes<'_> {
        crate::svg::ImageSizes {
            sizes: self.replaced,
            uses: &self.natural_uses,
        }
    }

    /// The style of element `node` for a box at its place in the flat tree:
    /// `None` without a style, and for an element in the top layer, whose
    /// box is a child of the initial containing block ([`build_top_layer`];
    /// ADR 0037 section 8). The root element keeps its place. The walk that
    /// reaches a top-layer element here records it: only a recorded element
    /// has boxes, so an element that its flat ancestors do not render has
    /// none.
    pub(crate) fn placed_style(&self, node: NodeId) -> Option<&Arc<ComputedStyle>> {
        let style = self.styles.get(node)?;
        if self.top_layer && self.in_top_layer(node, style) {
            self.reached.borrow_mut().push(node);
            return None;
        }
        Some(style)
    }

    /// True if `node` with the style `style` is drawn in the top layer, and is not the root: it
    /// is in the top layer, or left it and a transition keeps its `overlay` (ADR 0211).
    fn in_top_layer(&self, node: NodeId, style: &ComputedStyle) -> bool {
        let element = self.doc.element(node);
        (element.is_some_and(swb_dom::ElementData::in_top_layer)
            || (style.overlay == Overlay::Auto && self.doc.is_leaving_top_layer(node)))
            && self.doc.document_element() != Some(node)
    }

    /// The base of the box of element `node` with computed style `style`.
    pub(crate) fn element_base(&self, node: NodeId, style: &Arc<ComputedStyle>) -> BoxBase {
        let style = if self.overflow_source == Some(node) {
            let mut used = ComputedStyle::clone(style);
            used.overflow_x = Overflow::Visible;
            used.overflow_y = Overflow::Visible;
            Arc::new(used)
        } else {
            Arc::clone(style)
        };
        BoxBase {
            node: Some(node),
            pseudo: None,
            style,
            id: 0,
        }
    }
}

/// The state of box construction.
#[derive(Default)]
pub(crate) struct BuildState {
    /// The nesting depth of the box being built.
    pub(crate) depth: usize,
    /// The last number given out by [`BuildState::next_id`].
    last_id: usize,
    /// True once content was flattened because of [`MAX_BOX_DEPTH`].
    flattened: bool,
    /// The bytes of generated text so far, at most [`MAX_GENERATED_TEXT`].
    generated_text: usize,
    /// True once generated text was cut because of [`MAX_GENERATED_TEXT`].
    generated_cut: bool,
    /// The limits of inline SVG content.
    svg: SvgBudget,
    /// The styles of the boxes that refer to a clip path or a mask.
    effects: Vec<Arc<ComputedStyle>>,
    /// The styles that layout made.
    pub(crate) made: MadeStyles,
}

impl BuildState {
    pub(crate) fn next_id(&mut self) -> usize {
        self.last_id += 1;
        self.last_id
    }

    /// The text of the `content` of a pseudo-element with style `style`,
    /// limited by [`MAX_GENERATED_TEXT`]. All generated text of a box tree
    /// goes through this method or [`BuildState::generated`].
    pub(crate) fn generated_content(&mut self, style: &ComputedStyle) -> Option<String> {
        swb_style::content_text(style).map(|text| self.generated(text))
    }

    /// A length in bytes of which [`Self::generated`] keeps no more.
    fn generated_limit(&self) -> usize {
        (MAX_GENERATED_TEXT + 1).saturating_sub(self.generated_text)
    }

    /// `text` of a pseudo-element or marker, cut at a character boundary
    /// to the part that fits into [`MAX_GENERATED_TEXT`].
    fn generated(&mut self, mut text: String) -> String {
        let left = MAX_GENERATED_TEXT.saturating_sub(self.generated_text);
        if text.len() > left {
            if !self.generated_cut {
                self.generated_cut = true;
                log::warn!(
                    "more than {MAX_GENERATED_TEXT} bytes of generated content text; the rest is dropped"
                );
            }
            let mut end = left;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
        }
        self.generated_text += text.len();
        text
    }

    /// `base` with a new box number.
    pub(crate) fn numbered(&mut self, mut base: BoxBase) -> BoxBase {
        base.id = self.next_id();
        if crate::svg::refers(&base.style) {
            self.effects.push(Arc::clone(&base.style));
        }
        base
    }

    /// The base of an anonymous box that inherits from `parent`.
    pub(crate) fn anonymous(&mut self, parent: &ComputedStyle, display: Display) -> BoxBase {
        let mut style = ComputedStyle::anonymous_from(parent);
        style.display = display;
        BoxBase {
            node: None,
            pseudo: None,
            style: Arc::new(style),
            id: self.next_id(),
        }
    }
}

/// The boxes of a document: the box of the root element and the boxes of
/// the top layer.
#[derive(Default)]
pub(crate) struct BoxTree {
    pub(crate) root: Option<IndependentBox>,
    /// See [`build_top_layer`].
    pub(crate) top_layer: Vec<IndependentBox>,
    /// See [`BuildContext::overflow_source`].
    pub(crate) overflow_source: Option<NodeId>,
    /// The last number given to a box.
    pub(crate) last_id: usize,
    /// True if [`MAX_GENERATED_TEXT`] cut text.
    pub(crate) text_cut: bool,
    /// The path data of inline SVG, for the next box tree.
    pub(crate) svg_paths: ParsedPaths,
    /// The styles that layout made, for the next box tree.
    pub(crate) made: MadeStyles,
    /// The clip paths and masks that the boxes refer to.
    pub(crate) svg_effects: crate::svg::BoxEffects,
}

/// Builds the box of the root element and the boxes of the top layer (one
/// numbering of boxes for both). The numbers start after `last_id`;
/// `svg_paths` and `made` are those of the box tree before.
pub(crate) fn build_boxes(
    ctx: &BuildContext<'_>,
    last_id: usize,
    svg_paths: ParsedPaths,
    made: MadeStyles,
) -> BoxTree {
    let mut state = BuildState {
        last_id,
        made: made.next(),
        svg: SvgBudget::new(svg_paths),
        ..BuildState::default()
    };
    let root = build_root(ctx, &mut state);
    let top_layer = if ctx.top_layer {
        build_top_layer(ctx, &mut state)
    } else {
        Vec::new()
    };
    let boxes = std::mem::take(&mut state.effects);
    let svg_effects = crate::svg::box_effects(
        ctx.doc,
        ctx.styles,
        ctx.smil,
        ctx.svg_images(),
        &boxes,
        &mut state.svg,
    );
    BoxTree {
        root,
        top_layer,
        svg_effects,
        overflow_source: ctx.overflow_source,
        last_id: state.last_id,
        text_cut: state.generated_cut,
        svg_paths: state.svg.into_paths(),
        made: state.made,
    }
}

/// Builds the box of the root element.
fn build_root(ctx: &BuildContext<'_>, state: &mut BuildState) -> Option<IndependentBox> {
    let root = ctx.doc.document_element()?;
    let style = ctx.styles.get(root)?;
    if style.display == Display::None {
        return None;
    }
    let base = state.numbered(ctx.element_base(root, style));
    Some(build_independent(ctx, base, state))
}

/// Builds the boxes of the top layer (CSS Position 4 §3; ADR 0037 section
/// 8), children of the initial containing block after the root box: for
/// each element of the top layer in order, its `::backdrop` box and its own
/// box. An element has boxes only if a walk of the box tree reached it at
/// its place ([`BuildContext::placed_style`]): not one inside a
/// `display: none` ancestor, outside the flat tree, in the fallback content
/// of a replaced element or in a closed `details` (measured in Chromium
/// 148, cases `escape-ancestors` and `top-layer-not-rendered-*`, also in
/// the skipped contents of `content-visibility: hidden`). An element reached
/// only in the box of another top-layer element is built after it; the
/// results are sorted by layer position at the end, so each entry costs
/// O(1) besides its own boxes. An element with `display: none` has no
/// boxes. Their depth counts from 1 again.
fn build_top_layer(ctx: &BuildContext<'_>, state: &mut BuildState) -> Vec<IndependentBox> {
    let Some(layer) = ctx.doc.top_layer().map(swb_dom::TopLayerState::drawn) else {
        return Vec::new();
    };
    let position: HashMap<NodeId, usize> = layer.iter().enumerate().map(|(i, &n)| (n, i)).collect();
    let mut built: Vec<(usize, Vec<IndependentBox>)> = Vec::new();
    let mut done: HashSet<NodeId> = HashSet::new();
    let mut work: Vec<NodeId> = ctx.reached.take();
    while let Some(node) = work.pop() {
        if !done.insert(node) {
            continue;
        }
        if let Some(&index) = position.get(&node)
            && let Some(boxes) = build_top_layer_entry(ctx, node, state)
        {
            built.push((index, boxes));
        }
        work.extend(ctx.reached.take());
    }
    state.depth = 0;
    built.sort_by_key(|(index, _)| *index);
    built.into_iter().flat_map(|(_, boxes)| boxes).collect()
}

/// The boxes of the top-layer element `node`: its backdrop and itself.
fn build_top_layer_entry(
    ctx: &BuildContext<'_>,
    node: NodeId,
    state: &mut BuildState,
) -> Option<Vec<IndependentBox>> {
    let style = ctx.styles.get(node)?;
    // The fix-up makes every element of the top layer absolutely
    // positioned and blockifies it; a style without it is from before the
    // element joined.
    if !ctx.in_top_layer(node, style)
        || !style.is_absolutely_positioned()
        || matches!(style.display, Display::None | Display::Contents)
    {
        return None;
    }
    state.depth = 1;
    let mut boxes = Vec::with_capacity(2);
    if let Some(backdrop) = ctx.styles.pseudo(node, PseudoKind::Backdrop) {
        let base = state.numbered(BoxBase {
            node: Some(node),
            pseudo: Some(PseudoKind::Backdrop),
            style: Arc::clone(backdrop),
            id: 0,
        });
        boxes.push(build_independent(ctx, base, state));
    }
    let base = state.numbered(ctx.element_base(node, style));
    boxes.push(build_independent(ctx, base, state));
    Some(boxes)
}

pub(crate) fn build_independent(
    ctx: &BuildContext<'_>,
    base: BoxBase,
    state: &mut BuildState,
) -> IndependentBox {
    if let Some(look) = crate::missing::look(ctx, &base) {
        return crate::missing::build(ctx, &base, look, state);
    }
    let element = base.element();
    if let Some(replaced) = element.and_then(|node| replaced(ctx, node, &base.style, state)) {
        return IndependentBox {
            contents: IndependentContents::Replaced(replaced),
            base,
            marker: None,
        };
    }
    if let Some(node) = element
        && let Some(contents) = crate::control::build(ctx, node, &base, state)
    {
        return IndependentBox {
            contents,
            base,
            marker: None,
        };
    }
    if base.pseudo == Some(PseudoKind::FileButton)
        && let Some(contents) = crate::control::build_file_button(ctx, &base, state)
    {
        return IndependentBox {
            contents,
            base,
            marker: None,
        };
    }
    let marker = element.and_then(|n| build_marker(ctx, n, &base.style, state));
    let contents = match base.style.display {
        Display::Flex | Display::InlineFlex => {
            IndependentContents::Flex(build_item_boxes(ctx, &base, state))
        }
        Display::Grid | Display::InlineGrid => {
            IndependentContents::Grid(build_item_boxes(ctx, &base, state))
        }
        Display::Table | Display::InlineTable => {
            IndependentContents::Table(crate::table::build_table(ctx, &base, state))
        }
        _ => IndependentContents::Flow(build_block_container(ctx, &base, state)),
    };
    IndependentBox {
        base,
        contents,
        marker,
    }
}

/// The box of the `foreignObject` element `node`, a block with the style `style`, or `None`
/// below the limit of the depth.
pub(crate) fn build_html_of_svg(
    ctx: &BuildContext<'_>,
    node: NodeId,
    style: Arc<ComputedStyle>,
    state: &mut BuildState,
) -> Option<IndependentBox> {
    if state.depth >= MAX_BOX_DEPTH {
        return None;
    }
    state.depth += 1;
    let base = state.numbered(BoxBase {
        node: Some(node),
        pseudo: None,
        style,
        id: 0,
    });
    let contents = IndependentContents::Flow(build_block_container(ctx, &base, state));
    state.depth -= 1;
    Some(IndependentBox {
        base,
        contents,
        marker: None,
    })
}

/// The replaced element `node` (an image, a video or audio, an inline
/// `<svg>`, a `<canvas>` in a document with scripting enabled), or `None`
/// if it is not one. With scripting disabled, `<canvas>` is not: it shows
/// its fallback content (as in Chromium with JavaScript disabled).
fn replaced(
    ctx: &BuildContext<'_>,
    node: NodeId,
    style: &ComputedStyle,
    state: &mut BuildState,
) -> Option<Replaced> {
    let element = ctx.doc.element(node)?;
    if element.name.ns == ns!(svg) && *element.local_name() == local_name!("svg") {
        let natural_size = if style.contain.size || style.container_type == ContainerType::Size {
            contained_natural_size(style)
        } else {
            crate::svg::natural_size(element, style)
        };
        let images = ctx.svg_images();
        let content =
            crate::svg::build(ctx.doc, ctx.styles, ctx.smil, images, node, &mut state.svg);
        let html = crate::svg::build_html_boxes(ctx, &content, state);
        return Some(Replaced {
            node,
            natural: Natural::fixed(natural_size),
            media: None,
            svg: Some(Arc::new(content)),
            html,
            kind: ReplacedKind::Picture,
        });
    }
    if element.is_html_named(&local_name!("iframe")) {
        // No natural width, height or aspect ratio: the default object
        // size of 300×150 applies (CSS 2.2 §10.3.2, §10.6.2; ADR 0031
        // section 4).
        return Some(Replaced {
            node,
            natural: Natural::fixed(
                if style.contain.size || style.container_type == ContainerType::Size {
                    contained_natural_size(style)
                } else {
                    NaturalSize::default()
                },
            ),
            media: None,
            svg: None,
            html: Vec::new(),
            kind: ReplacedKind::Frame,
        });
    }
    if element.is_html_named(&local_name!("canvas")) {
        if !ctx.doc.scripting() {
            return None;
        }
        // The natural size is the size of the bitmap, which paints as the
        // image of the node (ADR 0051).
        let (width, height) = crate::canvas::size(element);
        let natural_size = if style.contain.size || style.container_type == ContainerType::Size {
            contained_natural_size(style)
        } else {
            NaturalSize::fixed(width, height)
        };
        return Some(Replaced {
            node,
            natural: Natural::fixed(natural_size),
            media: None,
            svg: None,
            html: Vec::new(),
            kind: ReplacedKind::Picture,
        });
    }
    let media = if crate::missing::is_image(element) {
        None
    } else {
        let media = Media::of(ctx.doc, node)?;
        Some(Media {
            frame: !media.audio && ctx.replaced.shows_video_frame(node),
            ..media
        })
    };
    let natural = if style.contain.size || style.container_type == ContainerType::Size {
        if media.is_none() {
            ctx.note_image_state(node);
        }
        Natural::fixed(contained_natural_size(style))
    } else {
        // A video without a loaded poster, and audio, have no natural size.
        let used = NaturalUse::new(node, style, media.is_some(), ctx.replaced);
        let natural = used.natural();
        ctx.natural_uses.borrow_mut().push(used);
        natural
    };
    Some(Replaced {
        node,
        natural,
        media,
        svg: None,
        html: Vec::new(),
        kind: match ctx.replaced.missing(node) {
            Some(MissingImage::NoSource) if media.is_none() => ReplacedKind::Outline,
            _ => ReplacedKind::Picture,
        },
    })
}

/// The natural size of a replaced element with size containment: no
/// natural aspect ratio, and the `contain-intrinsic-size` lengths (0 for
/// `none`) in place of the natural width and height, whether or not the
/// content is loaded. An `aspect-ratio` hint still applies.
/// <https://www.w3.org/TR/css-sizing-4/#intrinsic-size-override>
fn contained_natural_size(style: &ComputedStyle) -> NaturalSize {
    NaturalSize {
        width: Some(style.contain_intrinsic_width.size()),
        // With an `aspect-ratio`, the height follows the width (measured in
        // Chromium 148).
        height: if style.aspect_ratio.ratio.is_some() {
            None
        } else {
            Some(style.contain_intrinsic_height.size())
        },
        ratio: None,
    }
}

/// True for elements whose box is atomic like a replaced element: images,
/// media elements and form controls.
pub(crate) fn is_atomic(ctx: &BuildContext<'_>, node: NodeId) -> bool {
    is_replaced(ctx, node) || ctx.controls.is_control(node)
}

/// True for a replaced element (see [`replaced`]).
fn is_replaced(ctx: &BuildContext<'_>, node: NodeId) -> bool {
    ctx.doc
        .element(node)
        .is_some_and(|e| swb_style::is_replaced_element(e, ctx.doc.scripting()))
}

/// The marker of list item `node` (an element, not a pseudo-element). Its
/// text comes from style (`StyleMap::list_marker_text`).
fn build_marker(
    ctx: &BuildContext<'_>,
    node: NodeId,
    style: &ComputedStyle,
    state: &mut BuildState,
) -> Option<Marker> {
    if style.display != Display::ListItem {
        return None;
    }
    let marker_style = ctx.styles.pseudo(node, PseudoKind::Marker)?;
    let limit = state.generated_limit();
    let text = state.generated(ctx.styles.list_marker_text(node, style, limit)?);
    if text.is_empty() {
        return None;
    }
    Some(Marker {
        base: BoxBase {
            node: Some(node),
            pseudo: Some(PseudoKind::Marker),
            style: Arc::clone(marker_style),
            id: state.next_id(),
        },
        text,
        outside: style.list_style_position == swb_style::ListStylePosition::Outside,
    })
}

/// Builds the contents of a block container element (or pseudo-element).
pub(crate) fn build_block_container(
    ctx: &BuildContext<'_>,
    base: &BoxBase,
    state: &mut BuildState,
) -> BlockContainer {
    let mut builder = ContainerBuilder::new(Arc::clone(&base.style));
    if let Some(node) = base.element() {
        builder.push_children(ctx, node, state);
    } else if let Some(node) = base.node
        && base.pseudo == Some(PseudoKind::DetailsContent)
    {
        builder.push_details_content(ctx, node, state);
    } else if let Some(node) = base.node
        && let Some(text) = state.generated_content(&base.style)
    {
        builder.inline.push_generated(node, &base.style, &text);
    }
    builder.finish(state)
}

/// Builds the children of a flex or grid container: every in-flow child
/// becomes an item; contiguous inline content is wrapped in anonymous
/// blocks. Floats are items (`float` does not apply to them).
pub(crate) fn build_item_boxes(
    ctx: &BuildContext<'_>,
    base: &BoxBase,
    state: &mut BuildState,
) -> Vec<IndependentBox> {
    let blocks = match build_block_container(ctx, base, state) {
        BlockContainer::Blocks(blocks) => blocks,
        BlockContainer::Inline(ifc) if ifc.is_empty() => Vec::new(),
        BlockContainer::Inline(ifc) => vec![BlockLevelBox::Block {
            base: state.anonymous(&base.style, Display::Block),
            contents: BlockContainer::Inline(ifc),
            marker: None,
        }],
    };
    blocks.into_iter().map(into_flex_item).collect()
}

/// A block-level box as a flex item: every flex item establishes an
/// independent formatting context.
fn into_flex_item(block: BlockLevelBox) -> IndependentBox {
    match block {
        BlockLevelBox::Block {
            base,
            contents,
            marker,
        } => IndependentBox {
            base,
            contents: IndependentContents::Flow(contents),
            marker,
        },
        BlockLevelBox::Independent(ib)
        | BlockLevelBox::Float(ib)
        | BlockLevelBox::AbsolutelyPositioned(ib) => ib,
        // Flex items are blockified, so they are never inside inline boxes.
        BlockLevelBox::InInline(b) => into_flex_item(b.block),
    }
}

/// Collects the children of one block container.
pub(crate) struct ContainerBuilder {
    style: Arc<ComputedStyle>,
    blocks: Vec<BlockLevelBox>,
    inline: InlineBuilder,
    /// Inline boxes that are open at the current position.
    open_inline_boxes: Vec<BoxBase>,
}

impl ContainerBuilder {
    pub(crate) fn new(style: Arc<ComputedStyle>) -> Self {
        ContainerBuilder {
            style,
            blocks: Vec::new(),
            inline: InlineBuilder::default(),
            open_inline_boxes: Vec::new(),
        }
    }

    fn push_children(&mut self, ctx: &BuildContext<'_>, parent: NodeId, state: &mut BuildState) {
        let parent_style = ctx.styles.get(parent).cloned();
        if parent_style.is_some() {
            self.push_pseudo(ctx, parent, PseudoKind::Before, state);
        }
        if ctx
            .styles
            .pseudo(parent, PseudoKind::DetailsContent)
            .is_some()
        {
            self.push_details_children(ctx, parent, state);
        } else {
            // A top-layer element in skipped contents is not reached.
            let reached = ctx.reached.borrow().len();
            self.push_nodes(
                ctx,
                ctx.doc.flat_children(parent),
                parent_style.as_ref(),
                state,
            );
            if parent_style.as_ref().is_some_and(|s| s.skips_contents()) {
                ctx.reached.borrow_mut().truncate(reached);
            }
        }
        if parent_style.is_some() {
            self.push_pseudo(ctx, parent, PseudoKind::After, state);
        }
    }

    /// Adds the children of a `details` element: its summary (the first
    /// `summary` child, or the default summary) and the `::details-content`
    /// box with all other children.
    /// <https://html.spec.whatwg.org/multipage/rendering.html#the-details-and-summary-elements>
    fn push_details_children(
        &mut self,
        ctx: &BuildContext<'_>,
        details: NodeId,
        state: &mut BuildState,
    ) {
        match ctx.doc.details_summary(details) {
            Some(summary) => self.push_element(ctx, summary, state),
            None => self.push_pseudo(ctx, details, PseudoKind::DetailsSummary, state),
        }
        self.push_pseudo(ctx, details, PseudoKind::DetailsContent, state);
    }

    /// Adds the children of `details` that are in its `::details-content`
    /// box: all but the summary. `self.style` is the style of the box.
    fn push_details_content(
        &mut self,
        ctx: &BuildContext<'_>,
        details: NodeId,
        state: &mut BuildState,
    ) {
        let summary = ctx.doc.details_summary(details);
        let style = Arc::clone(&self.style);
        let children = ctx.doc.children(details).filter(|&c| Some(c) != summary);
        // The contents of a closed `details` are laid out but not rendered:
        // a top-layer element in them is not reached.
        let reached = ctx.reached.borrow().len();
        self.push_nodes(ctx, children, Some(&style), state);
        if style.contents_hidden {
            ctx.reached.borrow_mut().truncate(reached);
        }
    }

    /// Adds `nodes`, the children of an element whose style is
    /// `parent_style` (or of its `::details-content` box).
    fn push_nodes(
        &mut self,
        ctx: &BuildContext<'_>,
        nodes: impl Iterator<Item = NodeId>,
        parent_style: Option<&Arc<ComputedStyle>>,
        state: &mut BuildState,
    ) {
        // Consecutive table-internal children share one anonymous table.
        let mut table: Option<AnonymousTable> = None;
        for child in nodes {
            if let Some(pending) = &mut table {
                if pending.takes(ctx, child, parent_style, state) {
                    continue;
                }
                self.push_anonymous_table(table.take(), parent_style, ctx, state);
            }
            match &ctx.doc.node(child).data {
                NodeData::Text(text) => {
                    if let Some(style) = parent_style {
                        self.inline.push_text(child, style, text);
                    }
                }
                NodeData::Element(_) if is_table_internal(ctx, child) => {
                    let mut pending = self.anonymous_table(state);
                    pending.builder.push_element(ctx, child, state);
                    table = Some(pending);
                }
                NodeData::Element(_) => self.push_element(ctx, child, state),
                _ => {}
            }
        }
        self.push_anonymous_table(table, parent_style, ctx, state);
    }

    /// A builder for an anonymous table around misparented table-internal
    /// boxes (CSS 2.2 §17.2.1): an `inline-table` inside an inline box, a
    /// `table` otherwise.
    fn anonymous_table(&mut self, state: &mut BuildState) -> AnonymousTable {
        let (parent, display) = match self.open_inline_boxes.last() {
            Some(inline) => (&inline.style, Display::InlineTable),
            None => (&self.style, Display::Table),
        };
        let base = state.anonymous(parent, display);
        AnonymousTable {
            builder: crate::table::TableBuilder::new(Arc::clone(&base.style), 1),
            base,
            spaces: Vec::new(),
        }
    }

    /// Adds a pending anonymous table and the white space after it.
    fn push_anonymous_table(
        &mut self,
        table: Option<AnonymousTable>,
        parent_style: Option<&Arc<ComputedStyle>>,
        ctx: &BuildContext<'_>,
        state: &mut BuildState,
    ) {
        let Some(table) = table else {
            return;
        };
        let contents = table.builder.finish(state);
        self.push_table_box(table.base, contents, state);
        if let Some(style) = parent_style {
            for space in table.spaces {
                if let Some(text) = ctx.doc.node(space).as_text() {
                    self.inline.push_text(space, style, text);
                }
            }
        }
    }

    /// Adds an anonymous table box.
    fn push_table_box(
        &mut self,
        base: BoxBase,
        contents: crate::table::TableBox,
        state: &mut BuildState,
    ) {
        let inline = base.style.display == Display::InlineTable;
        let table = IndependentBox {
            base,
            contents: IndependentContents::Table(contents),
            marker: None,
        };
        if inline {
            self.inline.push(RawItem::Atomic(table));
        } else {
            self.push_block(BlockLevelBox::Independent(table), state);
        }
    }

    /// Adds the text of a text node whose parent has style `style`.
    pub(crate) fn push_text(&mut self, node: NodeId, style: &Arc<ComputedStyle>, text: &str) {
        self.inline.push_text(node, style, text);
    }

    /// Adds generated text (the `content` of a pseudo-element) of
    /// `element`.
    pub(crate) fn push_generated(
        &mut self,
        element: NodeId,
        style: &Arc<ComputedStyle>,
        text: &str,
    ) {
        self.inline.push_generated(element, style, text);
    }

    /// Adds a float.
    pub(crate) fn push_float(&mut self, float: IndependentBox) {
        self.inline.push(RawItem::Float(float));
    }

    /// Adds the box of the pseudo-element `kind` of `node`, if it has one.
    pub(crate) fn push_pseudo(
        &mut self,
        ctx: &BuildContext<'_>,
        node: NodeId,
        kind: PseudoKind,
        state: &mut BuildState,
    ) {
        let Some(style) = ctx.styles.pseudo(node, kind) else {
            return;
        };
        if state.depth >= MAX_BOX_DEPTH {
            return;
        }
        let base = state.numbered(BoxBase {
            node: Some(node),
            pseudo: Some(kind),
            style: Arc::clone(style),
            id: 0,
        });
        state.depth += 1;
        self.push_box(ctx, base, state);
        state.depth -= 1;
    }

    /// Adds the box of element `node` (or its children, or its text below
    /// the depth limit).
    pub(crate) fn push_element(
        &mut self,
        ctx: &BuildContext<'_>,
        node: NodeId,
        state: &mut BuildState,
    ) {
        let Some(style) = ctx.placed_style(node) else {
            return;
        };
        if style.display == Display::None || crate::svg::is_svg_without_root(ctx.doc, node) {
            return;
        }
        if state.depth >= MAX_BOX_DEPTH {
            self.push_flattened(ctx, node, state);
            return;
        }
        state.depth += 1;
        if style.display == Display::Contents {
            self.push_children(ctx, node, state);
        } else if ctx
            .doc
            .element(node)
            .is_some_and(|e| e.is_html_named(&local_name!("br")))
        {
            let base = state.numbered(ctx.element_base(node, style));
            self.inline.push(RawItem::LineBreak(Some(base)));
        } else {
            let base = state.numbered(ctx.element_base(node, style));
            self.push_box(ctx, base, state);
        }
        state.depth -= 1;
    }

    /// Adds the text and line breaks of the subtree of `root` as inline
    /// content of this container, without boxes. Used below
    /// [`MAX_BOX_DEPTH`]; iterative, so that the depth of the subtree does
    /// not matter.
    pub(crate) fn push_flattened(
        &mut self,
        ctx: &BuildContext<'_>,
        root: NodeId,
        state: &mut BuildState,
    ) {
        if !state.flattened {
            state.flattened = true;
            log::warn!("boxes nested deeper than {MAX_BOX_DEPTH} levels; flattening the content");
        }
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            match &ctx.doc.node(node).data {
                NodeData::Text(text) => {
                    if let Some(style) = ctx.doc.flat_parent(node).and_then(|p| ctx.styles.get(p)) {
                        self.inline.push_text(node, style, text);
                    }
                }
                NodeData::Element(element) => {
                    if ctx
                        .placed_style(node)
                        .is_none_or(|s| s.display == Display::None)
                        || crate::svg::is_svg_without_root(ctx.doc, node)
                    {
                        continue;
                    }
                    if element.is_html_named(&local_name!("br")) {
                        self.inline.push(RawItem::LineBreak(None));
                        continue;
                    }
                    let first = stack.len();
                    stack.extend(ctx.doc.flat_children(node));
                    stack[first..].reverse();
                }
                _ => {}
            }
        }
    }

    /// Adds the box of an element or pseudo-element.
    pub(crate) fn push_box(
        &mut self,
        ctx: &BuildContext<'_>,
        base: BoxBase,
        state: &mut BuildState,
    ) {
        let style = Arc::clone(&base.style);
        let atomic = base.element().is_some_and(|n| is_atomic(ctx, n));
        if style.display.is_table_internal() && !atomic {
            // A misparented table part on its own (a pseudo-element; runs of
            // elements are collected in `push_children`).
            let mut table = self.anonymous_table(state);
            table.builder.push_pseudo(ctx, base, state);
            let contents = table.builder.finish(state);
            self.push_table_box(table.base, contents, state);
            return;
        }
        if style.is_absolutely_positioned() {
            let inner = build_independent(ctx, base, state);
            // A child of a flex or grid container is a child of the
            // container, not of the anonymous item around the text before
            // it: it ends that item, and its static position is not in
            // the text (CSS Flexbox 1 §4.1; measured in Chromium 148).
            if matches!(
                self.style.display,
                Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid
            ) {
                self.flush_inline(state);
                self.blocks.push(BlockLevelBox::AbsolutelyPositioned(inner));
                return;
            }
            // Inside an inline box, the box stays inline: the inline box
            // can be its containing block, and the box is then in its
            // fragments (it needs no `in_positioned_inline` mark). After a
            // float it stays inline too: it keeps its place in tree order,
            // and its static position is next to the float.
            // A box that was inline-level is on the line of the text after it;
            // `flush_inline` takes it out again if there is no text.
            let on_line = style.original_display.is_inline_level();
            if on_line
                || self.inline.has_content()
                || self.inline.has_float()
                || !self.open_inline_boxes.is_empty()
            {
                self.inline.push(RawItem::AbsolutelyPositioned(inner));
            } else {
                self.blocks.push(BlockLevelBox::AbsolutelyPositioned(inner));
            }
            return;
        }
        if style.is_floating() {
            // A float belongs to the inline content around it; it becomes
            // block-level only if that content turns out empty (see
            // `flush_inline`). As in Chromium, a float before text is a
            // float of that text's inline formatting context.
            let inner = build_independent(ctx, base, state);
            self.inline.push(RawItem::Float(inner));
            return;
        }
        if style.display == Display::Inline && !atomic {
            self.inline.push(RawItem::StartBox {
                base: base.clone(),
                continued: false,
            });
            self.open_inline_boxes.push(base.clone());
            if base.pseudo.is_some() {
                if let Some(node) = base.node
                    && let Some(text) = state.generated_content(&style)
                {
                    self.inline.push_generated(node, &style, &text);
                }
            } else if let Some(node) = base.node {
                self.push_children(ctx, node, state);
            }
            self.open_inline_boxes.pop();
            self.inline.push(RawItem::EndBox { split: false });
            return;
        }
        if style.display.is_inline_level() {
            let inner = build_independent(ctx, base, state);
            self.inline.push(RawItem::Atomic(inner));
            return;
        }
        // A block-level box.
        let block = build_block_level(ctx, base, state);
        self.push_block(block, state);
    }

    /// True if any open inline box is positioned (all of them, not only the
    /// ones that get wrapper boxes; see `BlockInInline::in_positioned_inline`).
    fn in_positioned_inline(&self) -> bool {
        self.open_inline_boxes
            .iter()
            .any(|b| b.style.position != swb_style::Position::Static)
    }

    /// Adds a float at block level. Inside a positioned inline box
    /// (`in_positioned_inline`), it gets the mark of that box (it needs no
    /// inline box wrappers: out-of-flow boxes do not split inline boxes).
    fn push_float_block(&mut self, block: BlockLevelBox, in_positioned_inline: bool) {
        if in_positioned_inline {
            self.blocks
                .push(BlockLevelBox::InInline(Box::new(BlockInInline {
                    inline_boxes: Vec::new(),
                    block,
                    in_positioned_inline: true,
                })));
        } else {
            self.blocks.push(block);
        }
    }

    /// Adds a block-level box, splitting open inline boxes around it.
    pub(crate) fn push_block(&mut self, block: BlockLevelBox, state: &mut BuildState) {
        let open = self.open_inline_boxes.clone();
        for _ in &open {
            self.inline.push(RawItem::EndBox { split: true });
        }
        self.flush_inline(state);
        if open.is_empty() {
            self.blocks.push(block);
        } else {
            // The innermost boxes only, so that memory does not grow with
            // the nesting depth times the number of blocks.
            let skip = open.len().saturating_sub(MAX_INLINE_WRAPPERS);
            let in_positioned_inline = self.in_positioned_inline();
            self.blocks
                .push(BlockLevelBox::InInline(Box::new(BlockInInline {
                    inline_boxes: open[skip..].to_vec(),
                    block,
                    in_positioned_inline,
                })));
        }
        for base in open {
            self.inline.push(RawItem::StartBox {
                base,
                continued: true,
            });
        }
    }

    /// Wraps the pending inline content in an anonymous block, if it has
    /// any content or inline boxes (an empty inline box gets an empty line
    /// box, as in Chromium).
    fn flush_inline(&mut self, state: &mut BuildState) {
        let ifc = self.take_inline().finish(state);
        if ifc.is_empty()
            && !ifc.has_whole_inline_box()
            && !ifc.has_absolute_in_inline_box()
            && !ifc.has_absolute_after_float()
        {
            // Out-of-flow boxes inside whitespace-only inline content still
            // need a place in the tree. A float inside a positioned inline
            // box (whose start is among the items, also when it continues
            // from an earlier part) gets that box's mark.
            let mut open: Vec<bool> = Vec::new();
            for item in ifc.items {
                match item {
                    InlineItem::StartBox { base, .. } => {
                        open.push(base.style.position != swb_style::Position::Static);
                    }
                    InlineItem::EndBox { .. } => {
                        open.pop();
                    }
                    InlineItem::Float(b) => {
                        let marked = open.contains(&true);
                        self.push_float_block(BlockLevelBox::Float(b), marked);
                    }
                    InlineItem::AbsolutelyPositioned(b) => {
                        self.blocks.push(BlockLevelBox::AbsolutelyPositioned(b));
                    }
                    _ => {}
                }
            }
        } else {
            self.blocks.push(BlockLevelBox::Block {
                base: state.anonymous(&self.style, Display::Block),
                contents: BlockContainer::Inline(ifc),
                marker: None,
            });
        }
    }

    /// Takes the pending inline content (without the white-space-only
    /// runs of a flex or grid container).
    fn take_inline(&mut self) -> InlineBuilder {
        let mut inline = std::mem::take(&mut self.inline);
        if matches!(
            self.style.display,
            Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid
        ) {
            inline.drop_white_space_runs();
        }
        inline
    }

    /// Finishes the container.
    pub(crate) fn finish(mut self, state: &mut BuildState) -> BlockContainer {
        if self.blocks.is_empty() {
            return BlockContainer::Inline(self.take_inline().finish(state));
        }
        self.flush_inline(state);
        BlockContainer::Blocks(self.blocks)
    }
}

fn build_block_level(
    ctx: &BuildContext<'_>,
    base: BoxBase,
    state: &mut BuildState,
) -> BlockLevelBox {
    let style = &base.style;
    // A multi-column container establishes a new block formatting context
    // (CSS Multicol 1 §2), and so does a box with `column-span: all` (§6.1),
    // also outside columns (measured in Chromium 148).
    let own_context = crate::columns::is_multicol(style) || crate::columns::spans_all(style);
    let establishes_bfc = !matches!(style.display, Display::Block | Display::ListItem)
        || style.overflow_x.is_scroll_container()
        || style.overflow_y.is_scroll_container()
        || own_context
        // Layout and paint containment (`contain`, `content-visibility`)
        // make an independent formatting context (measured in Chromium
        // 148, `ct-layout`, `ct-paint`, `ct-content`; ADR 0038, "7b").
        || style.has_layout_containment()
        || style.has_paint_containment()
        // `container-type: size` and `inline-size` make an independent
        // formatting context (measured in Chromium 148,
        // `containment-layout-effects`; ADR 0038). `contain: size` and
        // `inline-size` alone do not (`contain-size-bfc`): their margins
        // collapse through them and they do not contain floats.
        || matches!(
            style.container_type,
            ContainerType::Size | ContainerType::InlineSize
        )
        || base.element().is_some_and(|n| is_atomic(ctx, n));
    if establishes_bfc {
        return BlockLevelBox::Independent(build_independent(ctx, base, state));
    }
    // The default summary of `details` is a list item without an element.
    let marker_node = match base.pseudo {
        None => base.element(),
        Some(PseudoKind::DetailsSummary) => base.node,
        Some(_) => None,
    };
    let marker = marker_node.and_then(|n| build_marker(ctx, n, &base.style, state));
    let contents = build_block_container(ctx, &base, state);
    BlockLevelBox::Block {
        base,
        contents,
        marker,
    }
}

/// A pending anonymous table around misparented table parts, and the
/// collapsible white space after its last part (dropped if another table
/// part follows).
struct AnonymousTable {
    base: BoxBase,
    builder: crate::table::TableBuilder,
    spaces: Vec<NodeId>,
}

impl AnonymousTable {
    /// Takes `child` of the parent (with style `parent_style`) into the
    /// pending anonymous table if it continues the run: a table part, an
    /// element without a box (`display: none`, `<script>`), a comment, or
    /// collapsible white space (kept for after the table, dropped if
    /// another table part follows). Returns false if the run ends.
    fn takes(
        &mut self,
        ctx: &BuildContext<'_>,
        child: NodeId,
        parent_style: Option<&Arc<ComputedStyle>>,
        state: &mut BuildState,
    ) -> bool {
        match &ctx.doc.node(child).data {
            NodeData::Element(_) if is_table_internal(ctx, child) => {
                self.spaces.clear();
                self.builder.push_element(ctx, child, state);
                true
            }
            NodeData::Element(_) => ctx
                .styles
                .get(child)
                .is_none_or(|s| s.display == Display::None),
            NodeData::Text(text) => {
                let collapsible =
                    parent_style.is_some_and(|style| is_collapsible_white_space(style, text));
                if collapsible {
                    self.spaces.push(child);
                }
                collapsible
            }
            _ => true,
        }
    }
}

/// True if `node` is an element with an internal table display type.
/// Replaced elements and form controls are not table parts: they stay
/// atomic block-level boxes (inside a table, in an anonymous cell), as in
/// Chromium.
fn is_table_internal(ctx: &BuildContext<'_>, node: NodeId) -> bool {
    ctx.doc.element(node).is_some()
        && !is_atomic(ctx, node)
        && ctx
            .styles
            .get(node)
            .is_some_and(|s| s.display.is_table_internal())
}

/// An inline formatting context with the text of form control `node`:
/// the value of a text field (`selectable`: its caret stops are byte
/// offsets in `text`) or a label (generated content).
pub(crate) fn control_text(
    node: NodeId,
    style: &Arc<ComputedStyle>,
    text: &str,
    selectable: bool,
    state: &mut BuildState,
) -> InlineFormattingContext {
    let mut builder = InlineBuilder::default();
    if selectable {
        builder.push_text(node, style, text);
    } else {
        builder.push_generated(node, style, text);
    }
    builder.finish(state)
}

/// Inline content before white-space processing.
#[derive(Default)]
struct InlineBuilder {
    items: Vec<RawItem>,
    /// True once an item other than collapsible white space or an inline
    /// box marker was pushed (kept up to date so the check is O(1)).
    has_content: bool,
    /// True once a float was pushed.
    has_float: bool,
}

enum RawItem {
    StartBox {
        base: BoxBase,
        continued: bool,
    },
    EndBox {
        split: bool,
    },
    Text {
        node: NodeId,
        style: Arc<ComputedStyle>,
        text: String,
        generated: bool,
    },
    Atomic(IndependentBox),
    LineBreak(Option<BoxBase>),
    Float(IndependentBox),
    AbsolutelyPositioned(IndependentBox),
}

/// True for the characters that white-space processing treats as
/// collapsible white space (CSS Text 3 §4.1.1, plus form feed and carriage
/// return as in Chromium).
pub(crate) fn is_collapsible_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0C')
}

/// True if `text` is only collapsible white space in `style`.
pub(crate) fn is_collapsible_white_space(style: &ComputedStyle, text: &str) -> bool {
    style.white_space.collapses_spaces() && text.chars().all(is_collapsible_space)
}

impl InlineBuilder {
    /// Adds the text of a text node.
    fn push_text(&mut self, node: NodeId, style: &Arc<ComputedStyle>, text: &str) {
        self.push_text_item(node, style, text, false);
    }

    /// Adds generated text (the `content` of a pseudo-element) of `element`.
    fn push_generated(&mut self, element: NodeId, style: &Arc<ComputedStyle>, text: &str) {
        self.push_text_item(element, style, text, true);
    }

    fn push_text_item(
        &mut self,
        node: NodeId,
        style: &Arc<ComputedStyle>,
        text: &str,
        generated: bool,
    ) {
        if text.is_empty() {
            return;
        }
        self.push(RawItem::Text {
            node,
            style: Arc::clone(style),
            text: text.to_owned(),
            generated,
        });
    }

    fn push(&mut self, item: RawItem) {
        let content = match &item {
            RawItem::Text { style, text, .. } => !is_collapsible_white_space(style, text),
            RawItem::StartBox { .. } | RawItem::EndBox { .. } | RawItem::Float(_) => false,
            _ => true,
        };
        self.has_content |= content;
        self.has_float |= matches!(item, RawItem::Float(_));
        self.items.push(item);
    }

    /// True if there is anything other than collapsible white space.
    fn has_content(&self) -> bool {
        self.has_content
    }

    /// True if a float was pushed.
    fn has_float(&self) -> bool {
        self.has_float
    }

    /// For the children of a flex or grid container: drops each text node
    /// that is only white space characters (space, tab, line feed, form
    /// feed and carriage return), whatever `white-space` says. CSS
    /// Flexbox 1 §4 and CSS Grid 1 §6: such a run is not rendered.
    /// Measured in Chromium 148 (`tools/probes/flex-whitespace.json`):
    /// every `white-space` value, nodes next to `display: contents`
    /// children (also next to a text node with other characters: the
    /// node counts, not the run), floats and comments; a no-break space or
    /// a zero-width space is not white space, so a node with one stays an
    /// item. Generated text stays.
    fn drop_white_space_runs(&mut self) {
        let space_only = |item: &RawItem| match item {
            RawItem::Text {
                text, generated, ..
            } => !generated && text.chars().all(is_collapsible_space),
            _ => false,
        };
        if !self.items.iter().any(space_only) {
            return;
        }
        self.items.retain(|item| !space_only(item));
        self.has_content = self.items.iter().any(|item| match item {
            RawItem::Text { style, text, .. } => !is_collapsible_white_space(style, text),
            RawItem::StartBox { .. } | RawItem::EndBox { .. } | RawItem::Float(_) => false,
            _ => true,
        });
    }

    /// Performs white-space processing and produces the final context.
    fn finish(self, state: &mut BuildState) -> InlineFormattingContext {
        let mut ifc = InlineFormattingContext {
            id: state.next_id(),
            ..InlineFormattingContext::default()
        };
        // True if the last character emitted was a collapsible space (or we
        // are at the start), so that the next collapsible space is removed.
        let mut after_space = true;
        for item in self.items {
            match item {
                RawItem::StartBox { base, continued } => {
                    ifc.items.push(InlineItem::StartBox { base, continued });
                }
                RawItem::EndBox { split } => ifc.items.push(InlineItem::EndBox { split }),
                RawItem::Text {
                    node,
                    style,
                    text,
                    generated,
                } => {
                    let source = TextSource {
                        node,
                        style: &style,
                        generated,
                    };
                    process_text(&mut ifc, source, &text, &mut after_space);
                }
                RawItem::Atomic(inner) => {
                    let offset = ifc.text.len();
                    ifc.text.push('\u{FFFC}');
                    ifc.items.push(InlineItem::Atomic { inner, offset });
                    after_space = false;
                }
                RawItem::LineBreak(base) => {
                    ifc.items.push(InlineItem::LineBreak(base));
                    after_space = true;
                }
                RawItem::Float(b) => ifc.items.push(InlineItem::Float(b)),
                RawItem::AbsolutelyPositioned(b) => {
                    ifc.items.push(InlineItem::AbsolutelyPositioned(b));
                }
            }
        }
        ifc
    }
}

/// White-space processing for one text item (CSS Text 3 §4.1.1,
/// <https://www.w3.org/TR/css-text-3/#white-space-phase-1>), followed by
/// `text-transform`. Appends text items (and line breaks for preserved
/// newlines) to `ifc`. Generated text (`content` of pseudo-elements) has
/// no source map: it cannot be selected.
fn process_text(
    ifc: &mut InlineFormattingContext,
    source: TextSource<'_>,
    text: &str,
    after_space: &mut bool,
) {
    let ws = source.style.white_space;
    ifc.text.reserve(text.len());
    let mut segment = Segment {
        start: ifc.text.len(),
        chars: Vec::with_capacity(text.len()),
    };
    if ws.collapses_spaces() {
        let mut chars = text.char_indices().peekable();
        while let Some((start, c)) = chars.next() {
            if !is_collapsible_space(c) {
                segment.push(ifc, c, start, c.len_utf8());
                *after_space = false;
                continue;
            }
            // A run of collapsible white space. Spaces and tabs around
            // segment breaks are removed; CR LF is one segment break.
            let mut breaks = usize::from(matches!(c, '\n' | '\r'));
            let mut previous = c;
            while let Some(&(_, next)) = chars.peek().filter(|(_, n)| is_collapsible_space(*n)) {
                breaks += usize::from(next == '\r' || (next == '\n' && previous != '\r'));
                previous = next;
                chars.next();
            }
            if ws.is_pre_line() && breaks > 0 {
                for _ in 0..breaks {
                    segment.finish(ifc, &source);
                    ifc.items.push(InlineItem::LineBreak(None));
                }
                *after_space = true;
            } else if !*after_space {
                segment.push(ifc, ' ', start, 1);
                *after_space = true;
            }
        }
    } else {
        for (start, c) in text.char_indices() {
            match c {
                '\n' => {
                    segment.finish(ifc, &source);
                    ifc.items.push(InlineItem::LineBreak(None));
                }
                '\r' => {}
                c => segment.push(ifc, c, start, c.len_utf8()),
            }
        }
        *after_space = false;
    }
    segment.finish(ifc, &source);
}

/// The node and style of a text item, and whether it is generated
/// content.
#[derive(Clone, Copy)]
struct TextSource<'a> {
    node: NodeId,
    style: &'a Arc<ComputedStyle>,
    generated: bool,
}

/// The text of a text item being built (up to a preserved newline or the
/// end of the text), with the origin of each character.
struct Segment {
    /// The start of the segment in the context's text.
    start: usize,
    chars: Vec<CharSource>,
}

impl Segment {
    /// Appends `c`, which comes from `node_len` bytes at `node` in the
    /// node's data.
    fn push(&mut self, ifc: &mut InlineFormattingContext, c: char, node: usize, node_len: usize) {
        let to_u32 = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
        self.chars.push(CharSource {
            item: to_u32(ifc.text.len() - self.start),
            item_len: to_u32(c.len_utf8()),
            node: to_u32(node),
            node_len: to_u32(node_len),
            exact: true,
        });
        ifc.text.push(c);
    }

    /// Applies `text-transform`, adds the text item, and starts an empty
    /// segment at the end of the text.
    fn finish(&mut self, ifc: &mut InlineFormattingContext, source: &TextSource<'_>) {
        let start = self.start;
        if ifc.text.len() > start {
            let style = source.style;
            if style.text_transform != TextTransform::None {
                let previous = previous_char(ifc, start);
                let (transformed, lengths) =
                    apply_text_transform(&ifc.text[start..], style.text_transform, previous);
                self.remap(&lengths);
                ifc.text.truncate(start);
                ifc.text.push_str(&transformed);
            }
            ifc.items.push(InlineItem::Text {
                node: source.node,
                style: Arc::clone(style),
                range: start..ifc.text.len(),
                source: (!source.generated).then(|| SourceMap::new(&self.chars)),
            });
        }
        self.start = ifc.text.len();
        self.chars.clear();
    }

    /// Updates the item offsets of the characters after `text-transform`.
    /// `lengths` has, for each character, its new length and whether it
    /// stayed one character of the same length.
    fn remap(&mut self, lengths: &[(usize, bool)]) {
        let mut item = 0;
        for (c, &(len, exact)) in self.chars.iter_mut().zip(lengths) {
            c.item = u32::try_from(item).unwrap_or(u32::MAX);
            c.item_len = u32::try_from(len).unwrap_or(u32::MAX);
            c.exact &= exact;
            item += len;
        }
    }
}

/// The character before text offset `start` (where a new text item
/// begins), for word boundaries across elements; `None` after a forced line
/// break, which always ends a word.
fn previous_char(ifc: &InlineFormattingContext, start: usize) -> Option<char> {
    for item in ifc.items.iter().rev() {
        match item {
            InlineItem::LineBreak(_) => return None,
            InlineItem::Text { .. } | InlineItem::Atomic { .. } => break,
            _ => {}
        }
    }
    ifc.text[..start].chars().next_back()
}

/// Applies `text-transform` to `text` (CSS Text 3 §2.1,
/// <https://www.w3.org/TR/css-text-3/#text-transform-property>). Returns
/// the new text and, for each character of `text`, its length in the new
/// text and whether it stayed one character of the same length.
/// `previous` is the character before the text in the inline formatting
/// context: with `capitalize`, a word that starts at the beginning of
/// `text` and directly follows a letter or digit continues a word of a
/// preceding element and is not changed. Words are found with the word
/// boundaries of UAX #29.
fn apply_text_transform(
    text: &str,
    transform: TextTransform,
    previous: Option<char>,
) -> (String, Vec<(usize, bool)>) {
    let capitalized = match transform {
        TextTransform::Capitalize => capitalized_offsets(text, previous),
        _ => Vec::new(),
    };
    let mut out = String::with_capacity(text.len());
    let mut lengths = Vec::with_capacity(text.len());
    for (offset, c) in text.char_indices() {
        let before = out.len();
        match transform {
            TextTransform::Uppercase => out.extend(c.to_uppercase()),
            // Lowercase per character, except the final sigma below.
            TextTransform::Lowercase => out.extend(c.to_lowercase()),
            TextTransform::Capitalize if capitalized.binary_search(&offset).is_ok() => {
                out.extend(c.to_uppercase());
            }
            _ => out.push(c),
        }
        let new = &out[before..];
        let mut chars = new.chars();
        let single = chars.next().is_some() && chars.next().is_none();
        lengths.push((new.len(), single && new.len() == c.len_utf8()));
    }
    if transform == TextTransform::Lowercase && text.contains('Σ') {
        // `str::to_lowercase` maps a final 'Σ' to 'ς' (Unicode
        // Final_Sigma). Both have the same length as 'σ', so the lengths
        // stay valid.
        out = text.to_lowercase();
    }
    (out, lengths)
}

/// `text` after `text-transform` as layout applies it, for the rendered
/// text of scripts (`innerText`). `previous` is the character before the
/// text on its line (`None` at the start of a line).
pub fn transform_text(text: &str, transform: TextTransform, previous: Option<char>) -> String {
    if transform == TextTransform::None {
        return text.to_owned();
    }
    apply_text_transform(text, transform, previous).0
}

/// The byte offsets of the letters that `capitalize` puts in uppercase.
fn capitalized_offsets(text: &str, previous: Option<char>) -> Vec<usize> {
    let continues_word = previous.is_some_and(char::is_alphanumeric);
    text.split_word_bound_indices()
        .filter(|&(offset, segment)| {
            segment.chars().next().is_some_and(char::is_alphabetic)
                && !(offset == 0 && continues_word)
        })
        .map(|(offset, _)| offset)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text items of an inline formatting context built from `text`
    /// in an element with `style`: the item text and the node offset of
    /// each item offset (the end included).
    fn processed(style: &str, text: &str) -> Vec<(String, Vec<u32>)> {
        let doc = swb_dom::parse_html(&format!("<p style='{style}'>{text}</p>"));
        let styles = crate::test_support::styles_for(&doc);
        let p = doc
            .find_element(NodeId::DOCUMENT, |e| e.is_html_named(&local_name!("p")))
            .expect("a p element");
        let mut builder = InlineBuilder::default();
        for child in doc.children(p) {
            if let Some(data) = doc.node(child).as_text() {
                builder.push_text(child, styles.get(p).expect("p has a style"), data);
            }
        }
        let mut state = BuildState::default();
        let ifc = builder.finish(&mut state);
        ifc.items
            .iter()
            .filter_map(|item| match item {
                InlineItem::Text { range, source, .. } => {
                    let map = source.as_ref().expect("text nodes have a source map");
                    let offsets = (0..=range.len()).map(|i| map.node_offset(i)).collect();
                    Some((ifc.text[range.clone()].to_owned(), offsets))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn generated_text_is_cut_at_the_limit() {
        let mut state = BuildState::default();
        assert_eq!(state.generated("ab".to_owned()), "ab");
        // Fill the budget up to 1 byte before a 2-byte character.
        let filler = "x".repeat(MAX_GENERATED_TEXT - 3);
        assert_eq!(state.generated(filler.clone()).len(), filler.len());
        assert_eq!(state.generated("éé".to_owned()), "");
        assert_eq!(state.generated("y".to_owned()), "y");
        assert_eq!(state.generated("z".to_owned()), "");
        assert_eq!(state.generated_text, MAX_GENERATED_TEXT);
        assert!(state.generated_cut);
    }

    #[test]
    fn generated_text_cut_inside_a_character_keeps_the_whole_characters() {
        let mut state = BuildState::default();
        state.generated("x".repeat(MAX_GENERATED_TEXT - 3));
        assert_eq!(state.generated("éé".to_owned()), "é");
        assert_eq!(state.generated_text, MAX_GENERATED_TEXT - 1);
    }

    #[test]
    fn white_space_collapsing_keeps_source_offsets() {
        assert_eq!(
            processed("", "  a \n\t b  "),
            vec![("a b ".to_owned(), vec![2, 3, 7, 8, 9])]
        );
    }

    #[test]
    fn pre_line_removes_spaces_around_newlines() {
        // The parser turns CR LF into LF.
        let items = processed("white-space:pre-line", "a  \r\n  b \n\nc");
        let texts: Vec<&str> = items.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(texts, ["a", "b", "c"]);
        assert_eq!(items[1].1, vec![6, 7]);
        assert_eq!(items[2].1, vec![10, 11]);
    }

    #[test]
    fn carriage_returns_are_segment_breaks() {
        // Character references keep CR in the DOM: CR LF is one break, a
        // lone CR another.
        let items = processed("white-space:pre-line", "a&#13;&#10;b&#13;c");
        let texts: Vec<&str> = items.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(texts, ["a", "b", "c"]);
        assert_eq!(items[2].1, vec![5, 6]);
        let items = processed("", "a&#13;&#10;b&#13;c");
        assert_eq!(items, vec![("a b c".to_owned(), vec![0, 1, 3, 4, 5, 6])]);
        let items = processed("white-space:pre", "a&#13;&#10;b");
        assert_eq!(items[0].0, "a");
        assert_eq!(items[1], ("b".to_owned(), vec![3, 4]));
    }

    #[test]
    fn lowercase_keeps_the_final_sigma() {
        let items = processed("text-transform:lowercase", "ΟΔΟΣ ΑΣ");
        assert_eq!(items[0].0, "οδος ας");
        assert_eq!(items[0].1.len(), "οδος ας".len() + 1);
    }

    #[test]
    fn preserved_text_keeps_offsets() {
        let items = processed("white-space:pre", "a\n b");
        assert_eq!(items[0], ("a".to_owned(), vec![0, 1]));
        assert_eq!(items[1], (" b".to_owned(), vec![2, 3, 4]));
    }

    #[test]
    fn text_transform_keeps_character_boundaries() {
        // 'ß' becomes "SS"; offsets inside it map to its end.
        let items = processed("text-transform:uppercase", "aßc");
        assert_eq!(items[0], ("ASSC".to_owned(), vec![0, 1, 3, 3, 4]));
        let items = processed("text-transform:capitalize", "ǰx yz");
        assert_eq!(items[0].0, "J\u{30C}x Yz");
        assert_eq!(items[0].1, vec![0, 2, 2, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn capitalize_words() {
        let capitalize = |text: &str, previous: Option<char>| {
            apply_text_transform(text, TextTransform::Capitalize, previous).0
        };
        assert_eq!(capitalize("hello big-world", None), "Hello Big-World");
        assert_eq!(capitalize("(hello) \"quoted\"", None), "(Hello) \"Quoted\"");
        assert_eq!(capitalize("don't 3rd", None), "Don't 3rd");
        // A word that continues across an element boundary.
        assert_eq!(capitalize("bar baz", Some('o')), "bar Baz");
        assert_eq!(capitalize("bar", Some(' ')), "Bar");
    }

    fn layout_text(html: &str) -> String {
        let l = crate::test_support::layout_html(html);
        l.texts().into_iter().map(|(_, t)| t).collect()
    }

    #[test]
    fn text_transform_applies_to_every_preserved_line() {
        let text = layout_text(
            "<pre style='text-transform:uppercase'>abc\ndef</pre>\
             <div style='white-space:pre-line; text-transform:uppercase'>ghi\njkl</div>",
        );
        assert_eq!(text, "ABCDEFGHIJKL");
    }

    #[test]
    fn capitalize_continues_words_across_elements() {
        let text = layout_text(
            "<p style='text-transform:capitalize'>foo<b>bar</b> (hello) <i>x</i>y<br>z</p>",
        );
        assert_eq!(text, "Foobar (Hello) XyZ");
    }

    /// Attaches an open root with `markup` to `host`; returns the root.
    fn attach(doc: &mut Document, host: NodeId, markup: &str) -> NodeId {
        let init = swb_dom::ShadowRootInit {
            mode: swb_dom::ShadowRootMode::Open,
            slot_assignment: swb_dom::SlotAssignment::Named,
            delegates_focus: false,
            clonable: false,
            serializable: false,
        };
        let root = doc.attach_shadow(host, init, false).expect("a host");
        let fragment = swb_dom::parse_fragment(doc, host, markup).expect("markup fits");
        doc.append_child(root, fragment).expect("a fragment");
        root
    }

    fn texts_of(doc: Document) -> String {
        let l = crate::test_support::layout_document(doc);
        l.texts().into_iter().map(|(_, t)| t).collect()
    }

    #[test]
    fn a_host_shows_its_shadow_tree_with_the_slotted_children() {
        let mut doc = swb_dom::parse_html(
            "<div id=h><b slot=a>A</b><i>D</i><u slot=none>U</u></div>\
             <table><tr id=r></tr></table>",
        );
        let host = doc.element_by_id("h").expect("a host");
        attach(
            &mut doc,
            host,
            "[<slot name=a></slot>|<slot></slot>|<slot name=c>fallback</slot>]",
        );
        // A table row whose cells come through a slot.
        let row = doc.element_by_id("r").expect("a row");
        let cell = doc
            .create_element(
                swb_dom::QualName::new(None, swb_dom::ns!(html), local_name!("td")),
                Vec::new(),
            )
            .expect("an element");
        let text = doc.create_text("cell").expect("a node");
        doc.append_child(cell, text).expect("appended");
        doc.append_child(row, cell).expect("appended");
        // `tr` cannot be a host; a `div` inside the cell can.
        let inner = doc
            .create_element(
                swb_dom::QualName::new(None, swb_dom::ns!(html), local_name!("div")),
                Vec::new(),
            )
            .expect("an element");
        doc.append_child(cell, inner).expect("appended");
        attach(&mut doc, inner, "<span>!</span>");
        assert_eq!(texts_of(doc), "[A|D|fallback]cell!");
    }

    #[test]
    fn nested_hosts_below_the_depth_limit_are_flattened_in_the_flat_tree() {
        let mut doc = swb_dom::parse_html("<div id=h>light</div>");
        let mut host = doc.element_by_id("h").expect("a host");
        for _ in 0..MAX_BOX_DEPTH + 10 {
            let root = attach(&mut doc, host, "<div><slot></slot></div>");
            let div = doc.first_element_child(root).expect("a div");
            host = div;
        }
        attach(
            &mut doc,
            host,
            "<span>deep</span><slot style='font-size:30px'></slot>",
        );
        let l = crate::test_support::layout_document(doc);
        let mut texts = Vec::new();
        l.tree.walk(|f, _| {
            if let crate::FragmentRef::Text(t) = f {
                texts.push((t.text.to_string(), t.style.font_size));
            }
        });
        // The light text takes the style of the slot, its flat parent.
        assert_eq!(
            texts,
            [("deep".to_owned(), 16.0), ("light".to_owned(), 30.0)]
        );
    }
}
