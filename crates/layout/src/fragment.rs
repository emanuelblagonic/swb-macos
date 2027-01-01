//! The fragment tree: the output of layout.
//!
//! Every fragment's position is relative to the border-box origin of its
//! parent [`BoxFragment`]. The root fragment is positioned relative to the
//! initial containing block (the page origin). Use [`FragmentTree::walk`]
//! to visit fragments with absolute positions, and
//! [`FragmentTree::walk_scrolled`] for their positions with the scroll
//! offsets of scroll containers applied (see `scroll.rs`).

use std::sync::Arc;

use swb_dom::NodeId;
use swb_style::{ComputedStyle, PseudoKind};
use swb_text::{FontId, GlyphId};

use crate::geom::{Edges, Matrix, Point, Rect};
use crate::list_symbol::ListSymbol;
use crate::scroll::{NoScroll, ScrollOffsets, ScrollState, clamp_scroll_offset, scroll_range};
use crate::{Ancestry, GroupTransform, StickyCache};

/// The result of laying out a document.
#[derive(Clone, Debug)]
pub struct FragmentTree {
    /// The fragment of the root element, or `None` if the document has no
    /// rendered root.
    pub root: Option<BoxFragment>,
    /// The fragments of the top layer (ADR 0037 section 8): for each
    /// element of the top layer in order, its `::backdrop` box and its own
    /// box, children of the initial containing block after the root (their
    /// `border_rect` is in document coordinates, like the root's). Walkers
    /// visit them after the root, each with the state of a root
    /// ([`FragmentTree::roots`]).
    pub top_layer: Vec<BoxFragment>,
    /// The background of the canvas (propagated from the root or body).
    pub canvas_background: Option<CanvasBackground>,
    /// The size of the scrollable area: the union of the initial containing
    /// block and all content that is not clipped.
    pub scroll_size: crate::geom::Size,
    /// The overflow of the viewport (propagated from the root or the body;
    /// `visible` if neither has another value), horizontal and vertical.
    /// The user cannot scroll an axis with `hidden` or `clip`; scripts can.
    pub viewport_overflow: (swb_style::Overflow, swb_style::Overflow),
    /// True if the root element has `scrollbar-width: none`: the viewport
    /// shows no scroll indicator (CSS Scrollbars 1 §3: the root element's
    /// value applies to the viewport; `body` is not consulted).
    pub viewport_scrollbar_hidden: bool,
    /// The `scrollbar-color` of the root element, for the viewport: the
    /// thumb and the track.
    pub viewport_scrollbar_colors: Option<[swb_style::Rgba; 2]>,
    /// The size of the viewport (the initial containing block).
    pub viewport: crate::geom::Size,
    /// The page scale that the tree was laid out at (device px per CSS
    /// px; see [`crate::LayoutInput::scale`]).
    pub scale: f32,
    /// What the layout read of the natural sizes of images: an image that
    /// arrives and changes none of it leaves the tree valid.
    pub natural_uses: crate::NaturalUses,
    /// The clip paths and masks of inline SVG that the boxes refer to.
    pub svg_effects: crate::svg::BoxEffects,
}

/// The background that paints the canvas, and the element it comes from.
/// That element does not paint its background again.
#[derive(Clone, Debug)]
pub struct CanvasBackground {
    /// The root element or the body.
    pub source: NodeId,
    /// The style with the background.
    pub style: Arc<ComputedStyle>,
}

/// A reference to a fragment of either kind.
#[derive(Clone, Copy, Debug)]
pub enum FragmentRef<'a> {
    /// A box fragment.
    Box(&'a BoxFragment),
    /// A text fragment.
    Text(&'a TextFragment),
}

impl FragmentTree {
    /// The root fragment and the fragments of the top layer, in paint
    /// order: the boxes that are children of the initial containing block.
    pub fn roots(&self) -> impl Iterator<Item = &BoxFragment> {
        self.root.iter().chain(&self.top_layer)
    }

    /// Calls `visit` for every fragment, the root included, in tree order
    /// (parents before children). The second argument is the absolute
    /// position of the fragment's parent border-box origin. Scroll offsets
    /// are not applied: these are the positions of the layout.
    pub fn walk<'a>(&'a self, visit: impl FnMut(FragmentRef<'a>, Point)) {
        self.walk_scrolled(&NoScroll, visit);
    }

    /// [`FragmentTree::walk`] with the scroll offsets of scroll containers
    /// applied: the second argument is the absolute position that the
    /// fragment is placed against (for an absolutely positioned box, the
    /// offsets of the scroll containers outside its containing block are
    /// taken back; see [`ScrollState`]).
    pub fn walk_scrolled<'a>(
        &'a self,
        offsets: &dyn ScrollOffsets,
        mut visit: impl FnMut(FragmentRef<'a>, Point),
    ) {
        fn walk_box<'a>(
            b: &'a BoxFragment,
            origin: Point,
            state: ScrollState,
            offsets: &dyn ScrollOffsets,
            visit: &mut impl FnMut(FragmentRef<'a>, Point),
        ) {
            let origin = state.origin_of(b, origin);
            visit(FragmentRef::Box(b), origin);
            let (child_origin, child_state) =
                state.enter(b, origin + b.border_rect.origin(), offsets);
            for child in b.children.iter() {
                match child {
                    Fragment::Box(cb) => walk_box(cb, child_origin, child_state, offsets, visit),
                    Fragment::Text(t) => visit(FragmentRef::Text(t), child_origin),
                }
            }
        }
        for root in self.roots() {
            walk_box(
                root,
                Point::default(),
                ScrollState::default(),
                offsets,
                &mut visit,
            );
        }
    }

    /// Calls `visit` for every fragment in tree order (parents before
    /// children) with its absolute rectangle (the border box of a box, the
    /// rectangle of a text), with the scroll offsets of scroll containers
    /// `offsets` applied ([`ScrollState`]), and the transform from these
    /// coordinates to painted document coordinates at the viewport scroll
    /// offset `scroll`: the transforms of the box and its ancestors, the
    /// scroll offset for boxes fixed to the viewport, and sticky offsets
    /// (see [`Ancestry::group_transforms`]). Paint and hit testing place
    /// the fragments the same way. It skips the fragments in
    /// [`BoxFragment::hidden`]; only `walk_painted_in` with `hidden = true`
    /// visits them.
    pub fn walk_painted<'a>(
        &'a self,
        offsets: &dyn ScrollOffsets,
        scroll: Point,
        visit: impl FnMut(FragmentRef<'a>, Rect, &Matrix),
    ) {
        self.walk_painted_in(offsets, scroll, false, visit);
    }

    /// [`FragmentTree::walk_painted`] that also visits the fragments in
    /// [`BoxFragment::hidden`] (the content of a closed `details`), as the
    /// geometry of scripts sees them: Chromium 148 gives the content of a
    /// closed `details` its layout position in `getBoundingClientRect`.
    pub fn walk_painted_with_hidden<'a>(
        &'a self,
        offsets: &dyn ScrollOffsets,
        scroll: Point,
        visit: impl FnMut(FragmentRef<'a>, Rect, &Matrix),
    ) {
        self.walk_painted_in(offsets, scroll, true, visit);
    }

    /// [`FragmentTree::walk_painted`]; with `hidden`, it also visits the
    /// fragments in [`BoxFragment::hidden`].
    fn walk_painted_in<'a>(
        &'a self,
        offsets: &dyn ScrollOffsets,
        scroll: Point,
        hidden: bool,
        mut visit: impl FnMut(FragmentRef<'a>, Rect, &Matrix),
    ) {
        /// The state of the walk above a box.
        struct Above<'s> {
            origin: Point,
            matrix: Matrix,
            /// The transform around the 3D rendering context of the box, in
            /// which the groups of its planes are ([`Ancestry::is_plane`]).
            flat: Matrix,
            state: ScrollState,
            offsets: &'s dyn ScrollOffsets,
            scroll: Point,
            hidden: bool,
        }
        fn walk_box<'a>(
            b: &'a BoxFragment,
            above: &Above<'_>,
            ancestry: &Ancestry,
            cache: &mut (StickyCache, Vec<GroupTransform>),
            visit: &mut impl FnMut(FragmentRef<'a>, Rect, &Matrix),
        ) {
            let origin = above.state.origin_of(b, above.origin);
            let rect = b.border_rect.translate(origin);
            let groups = ancestry.group_transforms(b, rect);
            // The cache is keyed by the address of the sticky constraints:
            // they stay alive until the walk ends.
            cache.1.extend(
                groups
                    .iter()
                    .filter(|g| matches!(g, GroupTransform::Sticky(_)))
                    .cloned(),
            );
            let mut flat = if ancestry.is_plane(b) {
                above.flat
            } else {
                above.matrix
            };
            let mut matrix = flat;
            for g in &groups {
                matrix = g.resolve_with(&matrix, above.scroll, &mut cache.0);
                if !matches!(g, GroupTransform::Matrix(_)) {
                    flat = matrix;
                }
            }
            visit(FragmentRef::Box(b), rect, &matrix);
            let (child_origin, state) = above.state.enter(b, rect.origin(), above.offsets);
            let shift = child_origin - rect.origin();
            let inner = ancestry.enter(b, rect, &groups, shift);
            let below = Above {
                origin: child_origin,
                matrix,
                flat,
                state,
                ..*above
            };
            let hidden = b
                .hidden
                .iter()
                .filter(|_| above.hidden)
                .flat_map(|h| h.iter());
            for child in b.children.iter().chain(hidden) {
                match child {
                    Fragment::Box(child) => walk_box(child, &below, &inner, cache, visit),
                    Fragment::Text(t) => {
                        visit(
                            FragmentRef::Text(t),
                            t.rect.translate(child_origin),
                            &matrix,
                        );
                    }
                }
            }
        }
        for root in self.roots() {
            let above = Above {
                origin: Point::default(),
                matrix: Matrix::IDENTITY,
                flat: Matrix::IDENTITY,
                state: ScrollState::default(),
                offsets,
                scroll,
                hidden,
            };
            let mut cache = (StickyCache::default(), Vec::new());
            walk_box(
                root,
                &above,
                &Ancestry::root(self.viewport),
                &mut cache,
                &mut visit,
            );
        }
    }

    /// The union of the border boxes of each element's fragments as
    /// painted without scroll offsets (pseudo-element boxes excluded). See
    /// [`FragmentTree::element_boxes_scrolled`].
    pub fn element_boxes(&self) -> std::collections::HashMap<NodeId, Rect> {
        self.element_boxes_scrolled(&NoScroll, Point::default())
    }

    /// The union of the border boxes of each element's fragments as
    /// painted with the scroll offsets of scroll containers `offsets` and
    /// at the viewport scroll offset `scroll`, in document coordinates
    /// (pseudo-element boxes excluded; the boxes in hidden contents are
    /// included, see [`BoxFragment::hidden`]). A transformed box gives the
    /// bounding box of its transformed border box, as `getClientRects()`
    /// in browsers.
    pub fn element_boxes_scrolled(
        &self,
        offsets: &dyn ScrollOffsets,
        scroll: Point,
    ) -> std::collections::HashMap<NodeId, Rect> {
        let mut boxes: std::collections::HashMap<NodeId, Rect> = std::collections::HashMap::new();
        self.walk_painted_in(offsets, scroll, true, |f, layout_rect, matrix| {
            if let FragmentRef::Box(b) = f
                && let Some(node) = b.node
                && b.pseudo.is_none()
            {
                let r = matrix.map_rect(&layout_rect);
                let clamp = crate::geom::clamp_length;
                let rect = Rect::new(clamp(r.x), clamp(r.y), clamp(r.width), clamp(r.height));
                boxes
                    .entry(node)
                    .and_modify(|r| *r = r.union(&rect))
                    .or_insert(rect);
                if let BoxContent::Svg(svg) = &b.content {
                    // The elements inside an `<svg>` have boxes of their
                    // own (their bounding boxes); the `<svg>` is placed
                    // like any box.
                    let content = b
                        .content_rect()
                        .translate(layout_rect.origin() - b.border_rect.origin());
                    let size = crate::geom::Size::new(content.width, content.height);
                    for (node, inner) in svg.element_boxes(size) {
                        let r = matrix.map_rect(&inner.translate(content.origin()));
                        let clamp = crate::geom::clamp_length;
                        boxes.insert(
                            node,
                            Rect::new(clamp(r.x), clamp(r.y), clamp(r.width), clamp(r.height)),
                        );
                    }
                }
            }
        });
        boxes
    }

    /// The absolute border boxes of all fragments generated by `node`, in
    /// tree order. An inline element split across lines has several.
    pub fn border_boxes(&self, node: NodeId) -> Vec<Rect> {
        let mut out = Vec::new();
        self.walk(|f, origin| {
            if let FragmentRef::Box(b) = f
                && b.node == Some(node)
                && b.pseudo.is_none()
            {
                out.push(b.border_rect.translate(origin));
            }
        });
        out
    }
}

/// A fragment.
#[derive(Clone, Debug)]
pub enum Fragment {
    /// A box (block, inline box piece, atomic inline, replaced element).
    Box(BoxFragment),
    /// A run of glyphs on one line.
    Text(TextFragment),
}

impl Fragment {
    /// True if `text-overflow: ellipsis` or a `-webkit-line-clamp` hides
    /// the fragment (see [`TextFragment::ellipsized`]): paint skips it.
    pub fn is_ellipsized(&self) -> bool {
        match self {
            Fragment::Box(b) => b.ellipsized,
            Fragment::Text(t) => t.ellipsized,
        }
    }

    /// Moves the fragment by (`dx`, `dy`) relative to its parent.
    pub(crate) fn move_by(&mut self, dx: f32, dy: f32) {
        let rect = match self {
            Fragment::Box(b) => &mut b.border_rect,
            Fragment::Text(t) => &mut t.rect,
        };
        rect.x += dx;
        rect.y += dy;
    }
}

/// What a box fragment contains besides its children.
#[derive(Clone, Debug, PartialEq)]
pub enum BoxContent {
    /// Nothing special.
    None,
    /// The image of a replaced element, painted into the content box.
    Image(NodeId),
    /// A table. Its border box contains its captions; the table's
    /// background and border are painted around the grid.
    Table(Arc<TablePaint>),
    /// A table cell that paints more than its own background and border.
    TableCell(Arc<CellPaint>),
    /// A table row group or row. It paints no background or border (cells
    /// paint them, see [`CellPaint`]).
    TablePart,
    /// A box that only has geometry: it paints nothing and hit testing
    /// does not find it. Table column groups and columns (their boxes cover
    /// their cells), and the part of an inline box around a block-level
    /// child.
    GeometryOnly,
    /// A form control. Its text (value, label) is in its children.
    Control(ControlContent),
    /// A box inside of a form control: the box of a pseudo-element (ADR 0195).
    Part(crate::ControlPart),
    /// A media element (`<video>`, `<audio>`): its poster and controls,
    /// painted into the content box.
    Media(Arc<MediaContent>),
    /// The static position of an absolutely positioned box while layout
    /// runs (see `positioned.rs`). A finished fragment tree has none.
    Placeholder(crate::Placeholder),
    /// An inline `<svg>` element: its content, painted into the content
    /// box.
    Svg(Arc<crate::svg::SvgContent>),
    /// A `foreignObject` element, a child of the box of its `<svg>` (`svg/html.rs`). Its border
    /// box is at the corner of the content box of the `<svg>`, in the units of the element; the
    /// matrix leads from there to its place. It acts as a transform ([`crate::transform_matrix`]).
    SvgHtml(Matrix),
    /// An `<iframe>` element: the document of its frame shows in the
    /// content box (ADR 0031 section 4). The engine finds the frame by the
    /// element.
    Frame(NodeId),
    /// The icon of an image that failed to load, painted into the content box.
    MissingIcon,
    /// The outline of an image that has a size and no source, inside the edge of the content box.
    MissingOutline,
}

/// What a table paints besides its children.
#[derive(Clone, Debug, PartialEq)]
pub struct TablePaint {
    /// The table grid box (the area without captions), relative to the
    /// table's border box. The table's background and border fill it.
    pub grid: Rect,
    /// The borders of the collapsing border model, painted by the table
    /// after its cells; `None` in the separated border model (the table
    /// paints its own border).
    pub collapsed: Option<Vec<CollapsedEdge>>,
}

/// A segment of a collapsed border, relative to the table's border box.
#[derive(Clone, Debug, PartialEq)]
pub struct CollapsedEdge {
    /// The area of the segment.
    pub rect: Rect,
    /// True for a vertical segment (between columns).
    pub vertical: bool,
    /// The border style.
    pub style: swb_style::BorderStyle,
    /// The border color.
    pub color: swb_style::Rgba,
}

/// What a table cell paints besides its own background and border.
#[derive(Clone, Debug, PartialEq)]
pub struct CellPaint {
    /// The backgrounds of its column group, column, row group and row, in
    /// paint order (CSS 2.2 §17.5.1), painted below its own background.
    pub backgrounds: Vec<PartBackground>,
    /// True if the cell paints no background and border
    /// (`empty-cells: hide` and no content).
    pub hidden: bool,
    /// True if the table paints the cell's borders (collapsing borders).
    pub collapsed_borders: bool,
}

/// The background of a table part, painted in a cell.
#[derive(Clone, Debug, PartialEq)]
pub struct PartBackground {
    /// The element of the part (`None` for an anonymous part).
    pub node: Option<NodeId>,
    /// The style with the background.
    pub style: Arc<ComputedStyle>,
    /// The part's border box (the background positioning area), relative
    /// to the cell's border box.
    pub area: Rect,
    /// The area to paint, relative to the cell's border box.
    pub clip: Rect,
}

/// What a media element paints in its content box (see `media.rs`).
#[derive(Clone, Debug, PartialEq)]
pub struct MediaContent {
    /// The element. A video shows the image of this node (its poster),
    /// placed with `object-fit` and `object-position`.
    pub node: NodeId,
    /// True for a video without a `poster` attribute: Chromium fills it
    /// with a dark gray ("default poster").
    pub default_poster: bool,
    /// True for audio controls (their look differs from video controls).
    pub audio: bool,
    /// The parts of the controls in paint order, relative to the content
    /// box.
    pub parts: Vec<MediaPart>,
}

/// One part of the controls of a media element.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaPart {
    /// What the part is.
    pub kind: MediaPartKind,
    /// Its area, relative to the content box. Buttons are 48 × 48 px and
    /// paint draws their icons centered in them.
    pub rect: Rect,
    /// False if the part is dimmed (the control is not available).
    pub enabled: bool,
}

/// The kinds of parts of media controls.
#[derive(Clone, Debug, PartialEq)]
pub enum MediaPartKind {
    /// The background of the controls: a gradient at the bottom of a
    /// video, a rounded panel behind audio controls.
    Panel,
    /// The play button.
    Play,
    /// The current time (and the duration of audio): the glyphs of the
    /// text. The part's area is the text's content area (ascent to
    /// descent) and starts at the pen position.
    Time(MediaText),
    /// The timeline (the seek bar).
    Timeline,
    /// The mute button.
    Mute,
    /// The fullscreen button.
    Fullscreen,
    /// The overflow menu button.
    Menu,
}

/// Shaped text of media controls.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaText {
    /// The font.
    pub font: FontId,
    /// The font size in px.
    pub size: f32,
    /// The glyphs, relative to the pen position on the baseline.
    pub glyphs: Arc<[PositionedGlyph]>,
    /// The baseline, relative to the top of the part's area.
    pub baseline: f32,
}

/// The time display of media controls with the metadata: the current time
/// alone ("0:05") and with the duration ("0:05 / 0:10"). A video shows the
/// long label when it ends before the mute button (measured: 250 px wide
/// shows "0:00", 280 px "0:00 / 0:10"); audio controls always do.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaTimes {
    /// The current time.
    pub current: MediaText,
    /// The current time and the duration.
    pub full: MediaText,
    /// The advance of the long label in px.
    pub full_width: f32,
}

/// A button of media controls that has a hover state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaButton {
    /// Play and pause.
    Play,
    /// Mute and unmute.
    Mute,
    /// Fullscreen.
    Fullscreen,
    /// The overflow menu.
    Menu,
}

/// What the controls of a media element show beyond what layout decides
/// (M14 feature 9, ADR 0047): the state of the playback and of the pointer.
/// The engine makes it from the element's state and gives it to the display
/// list builder; without one the controls look as they do before playback
/// (the play icon, a time of 0:00, the dimmed mute and fullscreen buttons).
/// Layout decides the parts and their places and does not change when a
/// view does.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaControlsView {
    /// The pause icon shows (the element plays); else the play icon.
    pub playing: bool,
    /// The metadata is known: the fullscreen button of a video is enabled,
    /// and the mute button of an element that has an audio track.
    pub metadata: bool,
    /// The media has an audio track (the mute button is enabled).
    pub has_audio: bool,
    /// The shaped time display, if it differs from the one that layout
    /// shaped (the metadata is known).
    pub time: Option<MediaTimes>,
    /// The played part of the timeline, 0 to 1.
    pub played: f32,
    /// The timeline shows its thumb (hovered, focused or dragged).
    pub thumb: bool,
    /// The button under the pointer (its hover circle shows).
    pub hover: Option<MediaButton>,
    /// The volume, 0 to 1.
    pub volume: f32,
    /// The element is muted.
    pub muted: bool,
    /// The volume slider is open.
    pub slider: bool,
    /// The pointer is over the slider (or drags it): its thumb shows.
    pub slider_thumb: bool,
    /// The opacity of the video controls (the fade of the auto-hide); 1 for
    /// audio.
    pub opacity: f32,
    /// The rotation (radians) of the loading arc, while it shows.
    pub spinner: Option<f32>,
    /// The element is fullscreen: the fullscreen button shows the icon that
    /// leaves it (M15 step 5).
    pub fullscreen: bool,
}

impl Default for MediaControlsView {
    /// The controls before any playback.
    fn default() -> MediaControlsView {
        MediaControlsView {
            playing: false,
            metadata: false,
            has_audio: false,
            time: None,
            played: 0.0,
            thumb: false,
            hover: None,
            volume: 1.0,
            muted: false,
            slider: false,
            slider_thumb: false,
            opacity: 1.0,
            spinner: None,
            fullscreen: false,
        }
    }
}

/// What paint needs to know about a form control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlContent {
    /// The kind of control.
    pub kind: crate::ControlKind,
    /// True for a checked checkbox or radio button.
    pub checked: bool,
    /// True if the control is disabled.
    pub disabled: bool,
    /// True if the control has the native look (its border and background
    /// are the user-agent defaults); paint then draws it as Chromium's
    /// theme does instead of with its CSS border and background.
    pub native: bool,
    /// The text caret, relative to the border box, if the control is
    /// focused and editable.
    pub caret: Option<Rect>,
    /// The scroll offset of the text that layout used. The next layout
    /// starts from it, so that the text does not jump.
    pub scroll: Point,
}

/// What the lines of `text-decoration` need to know of the line of text and of the font of a
/// box (ADR 0218), in CSS px.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DecorationBase {
    /// The baseline, relative to the box that has this.
    pub baseline: f32,
    /// The ascent of the primary font.
    pub ascent: f32,
    /// The lower edge of the em box below the baseline (`text-underline-position: under`).
    pub under: f32,
    /// The top of the font's own underline below the baseline, and its thickness
    /// (`from-font`).
    pub underline: f32,
    /// See `underline`.
    pub thickness: f32,
}

/// The fragment of a box.
#[derive(Clone, Debug)]
pub struct BoxFragment {
    /// The element that generated the box; `None` for anonymous boxes.
    pub node: Option<NodeId>,
    /// The pseudo-element, if the box was generated by one.
    pub pseudo: Option<PseudoKind>,
    /// The box's computed style.
    pub style: Arc<ComputedStyle>,
    /// The border box, relative to the parent fragment's border-box origin.
    pub border_rect: Rect,
    /// Border widths. For inline boxes split across lines, the sides at the
    /// split are zero.
    pub border: Edges,
    /// Padding widths (split sides zero, as for `border`).
    pub padding: Edges,
    /// Replaced content.
    pub content: BoxContent,
    /// Child fragments. Shared, so that copying a fragment is cheap: the
    /// flex item cache returns copies of laid-out subtrees.
    pub children: Arc<Vec<Fragment>>,
    /// The baseline of the first line box in the box (or of the first flex
    /// item that has one), relative to the border-box top, if any.
    pub first_baseline: Option<f32>,
    /// The baseline of the last line box in the box, relative to the
    /// border-box top, if any. The baseline of an inline-block. For a flex
    /// container, the same as `first_baseline`.
    pub last_baseline: Option<f32>,
    /// True if this fragment is part of an inline box (not a block).
    pub is_inline: bool,
    /// The baseline of an inline box, relative to its border box, and its font.
    pub decoration_base: Option<DecorationBase>,
    /// The scrollable overflow rectangle (CSS Overflow 3 §2.2), relative
    /// to the border-box origin, if the box is a scroll container. It
    /// starts at the padding box (see `scroll.rs`).
    pub scrollable_overflow: Option<Rect>,
    /// The edges (left, top, right, bottom) of the scrollable overflow
    /// before the contributions of the descendants, if the box is a scroll
    /// container: what a paint-only restyle needs to compute the overflow
    /// again (`scroll::refresh_scrollable_overflow`).
    pub(crate) overflow_base: Option<[f32; 4]>,
    /// True for a block-level box inside a positioned inline box (block in
    /// inline): that inline box is the containing block of the absolutely
    /// positioned boxes in it, but it is not an ancestor in the fragment
    /// tree (its fragments are siblings of this one, right before it).
    /// Positioned layout (`positioned.rs`), scrolling (`scroll.rs`),
    /// paint's clips and the selection clip use it.
    pub in_positioned_inline: bool,
    /// For an inline box on a line where white space hangs at the end
    /// (`white-space: pre-wrap`): the end of the line's content, relative
    /// to the box's own border-box origin. The box and its inline content
    /// after it do not count in scrollable overflow (as in Chromium); see
    /// `scroll::box_overflow_rect`.
    pub hanging_from: Option<f32>,
    /// True for the fragment of the root element. Its `filter` is not a
    /// containing block of fixed and absolute boxes
    /// ([`crate::is_fixed_containing_block`]).
    pub is_root: bool,
    /// The children of a box with hidden contents
    /// ([`ComputedStyle::contents_hidden`]: the content of a closed
    /// `details`), moved out of `children` when layout is done. They are
    /// laid out, so that the boxes of their elements are known
    /// ([`FragmentTree::element_boxes`]), but paint, hit testing, the
    /// selection and scrolling do not see them. Positions are relative to
    /// this box as for `children`. `None` for other boxes.
    pub hidden: Option<Arc<Vec<Fragment>>>,
    /// True for an atomic inline that `text-overflow: ellipsis` or a
    /// `-webkit-line-clamp` hides at the end of a line (CSS Overflow 4
    /// §4.2): it keeps its box (geometry queries see it) but paint and
    /// hit testing skip it and its descendants.
    pub ellipsized: bool,
    /// The data of a box in a multi-column container, and of the container
    /// (ADR 0079).
    pub fragmentation: Option<Arc<crate::Fragmentation>>,
    /// True if a descendant is a placeholder of an absolutely positioned box
    /// (`positioned.rs`): only then does the out-of-flow pass look at the
    /// descendants, which kept fragments share with the tree (ADR 0190).
    pub(crate) placeholders: bool,
}

/// True if a placeholder is among `children` or their descendants.
pub(crate) fn hold_placeholders(children: &[Fragment]) -> bool {
    children.iter().any(|child| match child {
        Fragment::Box(b) => b.placeholders || matches!(b.content, BoxContent::Placeholder(_)),
        Fragment::Text(_) => false,
    })
}

impl BoxFragment {
    /// The padding box, relative to the parent's border-box origin.
    pub fn padding_rect(&self) -> Rect {
        self.border_rect.inset(&self.border)
    }

    /// The element whose scroll offset moves the content of this box: the
    /// element of a scroll container. Pseudo-element boxes and anonymous
    /// boxes cannot be scrolled.
    pub fn scroll_node(&self) -> Option<NodeId> {
        self.scrollable_overflow?;
        self.node.filter(|_| self.pseudo.is_none())
    }

    /// The padding box relative to the box's own border-box origin: the
    /// scrollport of a scroll container.
    pub fn scrollport(&self) -> Rect {
        let size = self.border_rect;
        Rect::new(0.0, 0.0, size.width, size.height).inset(&self.border)
    }

    /// The largest scroll offset of a scroll container on each axis (zero
    /// for other boxes): how far the scrollable overflow extends beyond
    /// the scrollport.
    pub fn max_scroll_offset(&self) -> Point {
        let Some(overflow) = self.scrollable_overflow else {
            return Point::default();
        };
        let port = self.scrollport();
        // The overflow rectangle starts at the scrollport.
        scroll_range(
            crate::geom::Size::new(overflow.width, overflow.height),
            crate::geom::Size::new(port.width, port.height),
        )
    }

    /// The scroll offset of this box from `offsets`, clamped to its scroll
    /// range; zero if the box cannot be scrolled.
    pub fn scroll_offset(&self, offsets: &dyn ScrollOffsets) -> Point {
        let Some(node) = self.scroll_node() else {
            return Point::default();
        };
        clamp_scroll_offset(offsets.scroll_offset(node), self.max_scroll_offset())
    }

    /// The content box, relative to the parent's border-box origin.
    pub fn content_rect(&self) -> Rect {
        self.padding_rect().inset(&self.padding)
    }
}

/// A positioned glyph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionedGlyph {
    /// The glyph.
    pub id: GlyphId,
    /// Horizontal pen position relative to the text fragment's left edge.
    pub x: f32,
    /// Vertical offset from the baseline (down is positive).
    pub y: f32,
}

/// A caret stop in a text fragment: a boundary between glyph clusters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caret {
    /// Byte offset in the data of the text node. Always a character
    /// boundary.
    pub offset: u32,
    /// Horizontal position relative to the fragment's left edge.
    pub x: f32,
}

/// A run of glyphs in one font on one line.
#[derive(Clone, Debug)]
pub struct TextFragment {
    /// The text node.
    pub node: NodeId,
    /// The style of the text (the parent element's style).
    pub style: Arc<ComputedStyle>,
    /// The text's content area (font ascent to descent), relative to the
    /// parent fragment's border-box origin.
    pub rect: Rect,
    /// The baseline position, relative to `rect.y`.
    pub baseline: f32,
    /// The font.
    pub font: FontId,
    /// The font size in px.
    pub font_size: f32,
    /// The glyphs.
    pub glyphs: Arc<[PositionedGlyph]>,
    /// The symbol of a list marker that is drawn instead of the glyphs.
    pub symbol: Option<ListSymbol>,
    /// The text of the run (after white-space processing). For debugging
    /// dumps, and for the hanging white space at its end
    /// (`scroll::text_overflow_rect`).
    pub text: Arc<str>,
    /// The caret stops in visual order, from the left edge to the right
    /// edge of the glyphs. Empty for generated content (pseudo-elements,
    /// list markers), which cannot be selected.
    pub carets: Arc<[Caret]>,
    /// The top of the line box that contains the fragment, relative to
    /// `rect.y` (the selection highlight fills the line box).
    pub line_top: f32,
    /// The height of the line box.
    pub line_height: f32,
    /// The baseline of the line, relative to `rect.y`, and the font of the block container:
    /// its decorations are there. `None` for a list marker outside of its item, which has none.
    pub root: Option<DecorationBase>,
    /// True for text that `text-overflow: ellipsis` or a
    /// `-webkit-line-clamp` hides at the end of a line: it keeps its
    /// rectangle (geometry queries see it) but paint and selection skip
    /// it.
    pub ellipsized: bool,
    /// True for the hyphen behind a soft hyphen at the end of a line: both of its carets have
    /// the offset behind the soft hyphen.
    pub hyphen: bool,
}

impl TextFragment {
    /// True if the text comes from a text node and can be selected
    /// (`user-select` is not `none`).
    pub fn is_selectable(&self) -> bool {
        !self.carets.is_empty() && !self.ellipsized && self.style.is_user_selectable()
    }

    /// The range of node offsets that the fragment shows.
    pub fn node_range(&self) -> Option<(u32, u32)> {
        Some((self.carets.first()?.offset, self.carets.last()?.offset))
    }

    /// The node offset of the caret stop nearest to `x` (relative to the
    /// fragment's left edge). The caret stops are searched one by one:
    /// their x positions decrease with a large negative `letter-spacing`.
    pub fn offset_at(&self, x: f32) -> Option<u32> {
        self.carets
            .iter()
            .min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
            .map(|c| c.offset)
    }

    /// The node offset of the start of the cluster at `x` (relative to the
    /// fragment's left edge): the rightmost cluster start at or before `x`,
    /// or the leftmost one if `x` is before all of them.
    pub fn cluster_at(&self, x: f32) -> Option<u32> {
        // The end stop starts no cluster.
        let starts = self.carets.get(..self.carets.len().checked_sub(1)?)?;
        starts
            .iter()
            .filter(|c| c.x <= x)
            .max_by(|a, b| a.x.total_cmp(&b.x))
            .or_else(|| starts.iter().min_by(|a, b| a.x.total_cmp(&b.x)))
            .map(|c| c.offset)
    }

    /// The horizontal extent (relative to the fragment's left edge) of the
    /// node offsets `start..end`, if it is not empty.
    pub fn x_range(&self, start: u32, end: u32) -> Option<(f32, f32)> {
        let left = self.carets.iter().find(|c| c.offset >= start)?;
        let right = self.carets.iter().rev().find(|c| c.offset <= end)?;
        (right.x > left.x).then_some((left.x, right.x))
    }
}
