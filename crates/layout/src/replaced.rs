//! Sizing of replaced elements (images, video, audio).
//!
//! CSS 2.2 §10.3.2 and §10.6.2, with the min/max rules of §10.4:
//! <https://www.w3.org/TR/CSS22/visudet.html#inline-replaced-width>.
//!
//! An image can lack a natural width, height or aspect ratio (SVG images,
//! CSS Images 3 §5.1: <https://www.w3.org/TR/css-images-3/#natural-dimensions>;
//! a video without a loaded poster and audio lack all three, see
//! `media.rs`). A missing dimension comes from the aspect ratio, or else
//! from the default object size (300×150). An image with only an aspect
//! ratio fills the available width, as in Chromium (CSS 2.2 leaves this
//! case undefined and suggests the same).
//!
//! The aspect ratio is the `aspect-ratio` property, or the natural ratio;
//! with `auto && <ratio>` the natural ratio wins (CSS Sizing 4 §7.1).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use swb_dom::NodeId;
use swb_style::{AspectRatio, ComputedStyle, LengthPercentage};

use crate::block::{BoxEdges, ContainingBlock, SizeLimits, fill_width};
use crate::box_tree::{IndependentBox, IndependentContents, Replaced};
use crate::geom::clamp_length;
use crate::intrinsic::ContentSizes;
use crate::keywords::{Keywords, definite_height};
use crate::{MissingImage, ReplacedSizes};

/// The default object size in CSS px
/// (<https://www.w3.org/TR/css-images-3/#default-object-size>).
pub const DEFAULT_OBJECT_SIZE: (f32, f32) = (300.0, 150.0);

/// The natural dimensions of an image. Any of them can be missing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NaturalSize {
    /// The natural width in CSS px.
    pub width: Option<f32>,
    /// The natural height in CSS px.
    pub height: Option<f32>,
    /// The natural aspect ratio (width / height), always positive.
    pub ratio: Option<f32>,
}

impl NaturalSize {
    /// Both dimensions, as raster images have them. The ratio exists if
    /// both are positive.
    pub fn fixed(width: f32, height: f32) -> Self {
        NaturalSize {
            width: Some(width),
            height: Some(height),
            ratio: (width > 0.0 && height > 0.0).then(|| width / height),
        }
    }

    /// The size in CSS px without any other constraint: the default sizing
    /// algorithm (<https://www.w3.org/TR/css-images-3/#default-sizing>), except
    /// that an image with only a ratio is contained in the default size.
    /// `naturalWidth` and `naturalHeight` say it with [`DEFAULT_OBJECT_SIZE`], and a
    /// canvas draws an image with its own size as the default (Chromium 148,
    /// measured, probe `canvas-2d-bitmaps.json`).
    pub fn concrete(&self, default: (f32, f32)) -> (f32, f32) {
        match (self.width, self.height, self.ratio) {
            (Some(width), Some(height), _) => (width, height),
            (Some(width), None, Some(ratio)) => (width, width / ratio),
            (None, Some(height), Some(ratio)) => (height * ratio, height),
            (Some(width), None, None) => (width, default.1),
            (None, Some(height), None) => (default.0, height),
            (None, None, Some(ratio)) => {
                let width = default.0.min(default.1 * ratio);
                (width, width / ratio)
            }
            (None, None, None) => default,
        }
    }
}

/// The natural size of an image that is not loaded or is broken.
const NO_IMAGE: NaturalSize = NaturalSize {
    width: Some(0.0),
    height: Some(0.0),
    ratio: None,
};

/// The natural size of a replaced box, and what the layout read of it. An
/// image that arrives outdates only a layout that read something of its size
/// that is different now ([`NaturalUses::hold`], ADR 0189): one with a width
/// and a height from its style changes nothing. So every read goes through the
/// methods, and a function reads only what its result depends on.
#[derive(Clone, Debug)]
pub(crate) struct Natural {
    size: NaturalSize,
    read: Rc<Cell<u8>>,
}

/// The parts of a natural size (bits of [`Natural::read`]).
const WIDTH: u8 = 1;
const HEIGHT: u8 = 2;
/// The preferred aspect ratio, which the property can give too.
const RATIO: u8 = 4;
/// Whether it has a width or a height.
const LENGTHS: u8 = 8;

impl Natural {
    /// The size of a box that does not depend on an image.
    pub(crate) fn fixed(size: NaturalSize) -> Self {
        Natural {
            size,
            read: Rc::default(),
        }
    }

    fn note(&self, part: u8) {
        self.read.set(self.read.get() | part);
    }

    fn width(&self) -> Option<f32> {
        self.note(WIDTH);
        self.size.width
    }

    fn height(&self) -> Option<f32> {
        self.note(HEIGHT);
        self.size.height
    }

    /// True if the parts of the old size `old` that layouts read are the same
    /// here, in a box with the same style. Then `self` counts as read as far
    /// as `old` was: kept results (`memory.rs`) come from those reads.
    pub(crate) fn adopt(&self, old: &Natural, aspect: AspectRatio) -> bool {
        let read = old.read.get();
        let same = same_parts(read, aspect, &old.size, &self.size);
        if same {
            self.note(read);
        }
        same
    }

    /// The preferred aspect ratio with the style `style`.
    fn ratio(&self, style: &ComputedStyle) -> Option<f32> {
        self.note(RATIO);
        aspect_ratio(style.aspect_ratio, &self.size)
    }

    /// [`auto_size`] with the preferred aspect ratio `ratio`.
    fn auto_size(&self, ratio: Option<f32>, stretch: f32) -> (f32, f32) {
        self.note(WIDTH | HEIGHT);
        auto_size(&self.size, ratio, stretch)
    }
}

fn has_lengths(size: &NaturalSize) -> bool {
    size.width.is_some() || size.height.is_some()
}

/// True if the parts `read` of two natural sizes are the same for a box with
/// the `aspect-ratio` `aspect`.
fn same_parts(read: u8, aspect: AspectRatio, old: &NaturalSize, new: &NaturalSize) -> bool {
    let read = |part: u8| read & part != 0;
    (!read(WIDTH) || old.width == new.width)
        && (!read(HEIGHT) || old.height == new.height)
        && (!read(RATIO) || aspect_ratio(aspect, old) == aspect_ratio(aspect, new))
        && (!read(LENGTHS) || has_lengths(old) == has_lengths(new))
}

/// What the layout of an SVG `image` element reads of the natural size of its image.
#[derive(Clone, Copy, Debug)]
pub(crate) enum NaturalReads {
    Nothing,
    Ratio,
    All,
}

/// What a layout read of the natural size of the image of one element.
#[derive(Clone, Debug)]
pub(crate) struct NaturalUse {
    node: NodeId,
    /// The size without an image: 0 by 0 for an `<img>`, none for a video.
    absent: NaturalSize,
    aspect: AspectRatio,
    natural: Natural,
    /// Whether it is an SVG image, if the layout read that.
    vector: Option<bool>,
    /// The state of an image, which decides what the element shows.
    state: Option<ImageState>,
}

/// Whether an image element has a picture, loads it or has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ImageState {
    LoadedOrLoading,
    Missing(MissingImage),
}

impl ImageState {
    fn of(node: NodeId, sizes: &dyn ReplacedSizes) -> Self {
        (sizes.missing(node)).map_or(ImageState::LoadedOrLoading, ImageState::Missing)
    }
}

impl NaturalUse {
    /// The state of the image of `node`, whose natural size the layout does not read.
    pub(crate) fn of_state(node: NodeId, sizes: &dyn ReplacedSizes) -> Self {
        NaturalUse {
            node,
            absent: NO_IMAGE,
            aspect: AspectRatio::AUTO,
            natural: Natural::fixed(NO_IMAGE),
            vector: None,
            state: Some(ImageState::of(node, sizes)),
        }
    }

    /// The natural size of the image of `node`, or `absent`, for a box with
    /// the style `style`.
    pub(crate) fn new(
        node: NodeId,
        style: &ComputedStyle,
        media: bool,
        sizes: &dyn ReplacedSizes,
    ) -> Self {
        let absent = if media {
            NaturalSize::default()
        } else {
            NO_IMAGE
        };
        NaturalUse {
            node,
            absent,
            aspect: style.aspect_ratio,
            natural: Natural::fixed(sizes.natural_size(node).unwrap_or(absent)),
            vector: None,
            state: (!media).then(|| ImageState::of(node, sizes)),
        }
    }

    /// The natural size of the image of the SVG `image` element `node`, of which the layout
    /// reads `reads`, as well as whether it is an SVG image (`vector`).
    pub(crate) fn of_svg(
        node: NodeId,
        vector: bool,
        reads: NaturalReads,
        sizes: &dyn ReplacedSizes,
    ) -> (Self, NaturalSize) {
        let size = sizes.natural_size(node).unwrap_or(NO_IMAGE);
        let natural = Natural::fixed(size);
        natural.note(match reads {
            NaturalReads::Nothing => 0,
            NaturalReads::Ratio => RATIO,
            NaturalReads::All => WIDTH | HEIGHT | RATIO,
        });
        let used = NaturalUse {
            node,
            absent: NO_IMAGE,
            aspect: AspectRatio::AUTO,
            natural,
            vector: Some(vector),
            state: Some(ImageState::of(node, sizes)),
        };
        (used, size)
    }

    pub(crate) fn natural(&self) -> Natural {
        self.natural.clone()
    }
}

/// What a layout read of the natural sizes of images, by element
/// ([`crate::FragmentTree::natural_uses`]).
#[derive(Clone, Debug, Default)]
pub struct NaturalUses(Arc<[ReadSize]>);

/// A [`NaturalUse`] after the layout.
#[derive(Clone, Copy, Debug)]
struct ReadSize {
    node: NodeId,
    absent: NaturalSize,
    aspect: AspectRatio,
    size: NaturalSize,
    read: u8,
    vector: Option<bool>,
    state: Option<ImageState>,
}

impl NaturalUses {
    pub(crate) fn after_layout(uses: &[NaturalUse]) -> Self {
        let read = uses.iter().map(|used| ReadSize {
            node: used.node,
            absent: used.absent,
            aspect: used.aspect,
            size: used.natural.size,
            read: used.natural.read.get(),
            vector: used.vector,
            state: used.state,
        });
        let counts =
            |used: &ReadSize| used.read != 0 || used.vector.is_some() || used.state.is_some();
        NaturalUses(read.filter(counts).collect())
    }

    /// True if everything that the layout read is the same with the sizes
    /// `sizes`: a new layout would give the same boxes.
    pub fn hold(&self, sizes: &dyn ReplacedSizes) -> bool {
        self.0.iter().all(|used| {
            let new = sizes.natural_size(used.node).unwrap_or(used.absent);
            same_parts(used.read, used.aspect, &used.size, &new)
                && used.vector.is_none_or(|v| v == sizes.is_vector(used.node))
                && (used.state).is_none_or(|s| s == ImageState::of(used.node, sizes))
        })
    }
}

/// The used content width and height of a replaced element.
pub(crate) fn used_size(
    style: &ComputedStyle,
    replaced: &Replaced,
    cb: ContainingBlock,
    edges: &BoxEdges,
) -> (f32, f32) {
    sized(style, replaced, Some(cb.width), cb.height, edges)
}

/// The content width of a replaced element for intrinsic sizing:
/// percentages of the containing block's width count as `auto` (Chromium's
/// `ComputeMinAndMaxContentContributionForReplaced`), and an image with
/// only an aspect ratio contributes 0 unless its height is definite (as in
/// Chromium). `stretched` is the content height that the element stretches to, if it does.
pub(crate) fn intrinsic_width(
    style: &ComputedStyle,
    replaced: &Replaced,
    (cb_height, stretched): (Option<f32>, Option<f32>),
    edges: &BoxEdges,
) -> f32 {
    let cb = ContainingBlock {
        width: 0.0,
        height: cb_height,
    };
    let height = definite_height(style, cb, edges.sum().vertical()).or(stretched);
    sized_with_height(style, replaced, height, (None, cb_height), edges).0
}

/// The content width of a replaced element as its natural width (CSS
/// default sizing without a containing block), for the content sizes of
/// the box itself. A definite height gives the width through the aspect
/// ratio (Chromium); otherwise an image with only an aspect ratio is 0
/// wide. The element's own `width`, `min-width` and `max-width` do not
/// count here: in Chromium, a row flex item with only a ratio and
/// `width: 100px` shrinks below 100px (layout test
/// `replaced-ratio-transfer`).
pub(crate) fn natural_content_width(
    style: &ComputedStyle,
    replaced: &Replaced,
    (cb_height, stretched): (Option<f32>, Option<f32>),
    edges: &BoxEdges,
) -> f32 {
    let ratio = replaced.natural.ratio(style);
    let v_edges = edges.sum().vertical();
    let cb = ContainingBlock {
        width: 0.0,
        height: cb_height,
    };
    let height = definite_height(style, cb, v_edges).or(stretched);
    if let (Some(r), Some(height)) = (ratio, height) {
        return clamp_length(SizeLimits::of_height(style, cb, v_edges).clamp(height) * r);
    }
    clamp_length(replaced.natural.auto_size(ratio, 0.0).0)
}

/// The available width of an image that has only an aspect ratio, for intrinsic sizes.
fn width_without_container(style: &ComputedStyle) -> f32 {
    let width = style.width.as_length_percentage();
    if width.is_some_and(LengthPercentage::has_percentage) {
        DEFAULT_OBJECT_SIZE.0
    } else {
        0.0
    }
}

fn sized(
    style: &ComputedStyle,
    replaced: &Replaced,
    cb_width: Option<f32>,
    cb_height: Option<f32>,
    edges: &BoxEdges,
) -> (f32, f32) {
    let v_edges = edges.sum().vertical();
    let cb = ContainingBlock {
        width: cb_width.unwrap_or(0.0),
        height: cb_height,
    };
    let height = definite_height(style, cb, v_edges);
    sized_with_height(style, replaced, height, (cb_width, cb_height), edges)
}

/// [`sized`] with the content height `height` in place of the element's
/// own `height` (`None` for `auto`).
fn sized_with_height(
    style: &ComputedStyle,
    replaced: &Replaced,
    height: Option<f32>,
    (cb_width, cb_height): (Option<f32>, Option<f32>),
    edges: &BoxEdges,
) -> (f32, f32) {
    let h_edges = edges.sum().horizontal();
    let v_edges = edges.sum().vertical();
    // The keywords of the content all mean the natural width.
    let fill = cb_width.map(|cb| fill_width(style, cb, cb, edges));
    let keywords = Keywords::of_width(style, fill, || {
        let heights = (cb_height, height);
        ContentSizes::both(natural_content_width(style, replaced, heights, edges))
    });
    let width = keywords.size(&style.width, cb_width, style.box_sizing, h_edges);
    let natural = &replaced.natural;
    // With both sizes given, nothing of the image counts (and none of it is
    // read, see [`Natural`]).
    let ratio = (width.is_none() || height.is_none())
        .then(|| natural.ratio(style))
        .flatten();

    let (w, h) = match (width, height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (
            w,
            ratio.map_or_else(
                || natural.height().unwrap_or(DEFAULT_OBJECT_SIZE.1),
                |r| w / r,
            ),
        ),
        (None, Some(h)) => (
            ratio.map_or_else(
                || natural.width().unwrap_or(DEFAULT_OBJECT_SIZE.0),
                |r| h * r,
            ),
            h,
        ),
        (None, None) => {
            // An image with only an aspect ratio fills the available width;
            // without a containing block (intrinsic sizing) it is 0 wide, or
            // as wide as an object without a size if its width is a percentage
            // (measured in Chrome 159).
            natural.auto_size(
                ratio,
                fill.unwrap_or_else(|| width_without_container(style)),
            )
        }
    };

    // Min/max constraints (CSS 2.2 §10.4); a maximum below the minimum
    // counts as the minimum.
    let w_limits = SizeLimits::of_width(style, cb_width, h_edges, keywords);
    let (min_w, max_w) = (w_limits.min(), w_limits.max());
    let cb = ContainingBlock {
        width: cb_width.unwrap_or(0.0),
        height: cb_height,
    };
    let h_limits = SizeLimits::of_height(style, cb, v_edges);
    let (min_h, max_h) = (h_limits.min(), h_limits.max());
    let limit = |v: f32, min: f32, max: f32| v.min(max).max(min);

    let (w, h) = match (width.is_none(), height.is_none(), ratio) {
        (true, true, Some(r)) => constrain_both(w, h, r, (min_w, max_w), (min_h, max_h)),
        (true, false, Some(r)) => {
            let h = limit(h, min_h, max_h);
            (limit(h * r, min_w, max_w), h)
        }
        (false, true, Some(r)) => {
            let w = limit(w, min_w, max_w);
            (w, limit(w / r, min_h, max_h))
        }
        _ => (limit(w, min_w, max_w), limit(h, min_h, max_h)),
    };
    (clamp_length(w), clamp_length(h))
}

/// The table of CSS 2.2 §10.4 for a replaced element with the aspect ratio
/// `ratio` whose `width` and `height` are both `auto`: `w` × `h` is the
/// size before the constraints, and the result keeps the ratio where the
/// constraints allow it
/// (<https://www.w3.org/TR/CSS22/visudet.html#min-max-widths>). The table
/// uses `w / h`; this uses `ratio`, which is the same when both are
/// positive and stays defined when the size is 0 (an image with only a
/// ratio and no available width; Chromium keeps the ratio there too).
pub(crate) fn constrain_both(
    w: f32,
    h: f32,
    ratio: f32,
    (min_w, max_w): (f32, f32),
    (min_h, max_h): (f32, f32),
) -> (f32, f32) {
    let (over_w, under_w) = (w > max_w, w < min_w);
    let (over_h, under_h) = (h > max_h, h < min_h);
    let width_of = |height: f32| height * ratio;
    let height_of = |width: f32| width / ratio;
    match (over_w, under_w, over_h, under_h) {
        // max-width / w <= max-height / h, with w / h = ratio.
        (true, _, true, _) => {
            if max_w <= width_of(max_h) {
                (max_w, height_of(max_w).max(min_h))
            } else {
                (width_of(max_h).max(min_w), max_h)
            }
        }
        // min-width / w <= min-height / h, with w / h = ratio.
        (_, true, _, true) => {
            if min_w <= width_of(min_h) {
                (width_of(min_h).min(max_w), min_h)
            } else {
                (min_w, height_of(min_w).min(max_h))
            }
        }
        (_, true, true, _) => (min_w, max_h),
        (true, _, _, true) => (max_w, min_h),
        (true, ..) => (max_w, height_of(max_w).max(min_h)),
        (_, true, ..) => (min_w, height_of(min_w).min(max_h)),
        (.., true, _) => (width_of(max_h).max(min_w), max_h),
        (.., true) => (width_of(min_h).min(max_w), min_h),
        _ => (w, h),
    }
}

/// The content height of a flex item that is a replaced element, laid out
/// with the content width `width` (its flexed width in a row, or its cross
/// size in a column): its definite `height`, else `width` through the
/// aspect ratio within `min-height` and `max-height`, else its used height.
pub(crate) fn flex_item_height(
    style: &ComputedStyle,
    replaced: &Replaced,
    width: f32,
    cb: ContainingBlock,
    edges: &BoxEdges,
) -> f32 {
    let (_, used) = used_size(style, replaced, cb, edges);
    let v_edges = edges.sum().vertical();
    if definite_height(style, cb, v_edges).is_some() {
        return used;
    }
    let Some(ratio) = replaced.natural.ratio(style) else {
        return used;
    };
    clamp_length(SizeLimits::of_height(style, cb, v_edges).clamp(width / ratio))
}

/// The content height of an item of a column flex container that is an
/// image with an aspect ratio, for its flex base size and its automatic
/// minimum size (its min- and max-content height): `cross` (its content
/// width, if definite or stretched) through the ratio; otherwise the
/// automatic height without the element's own `height` (CSS 2.2 §10.6.2
/// and §10.4). So a definite `height` can shrink to this height, as in
/// Chromium. `None` for other boxes.
pub(crate) fn column_flex_height(
    ib: &IndependentBox,
    cross: Option<f32>,
    cb: ContainingBlock,
    edges: &BoxEdges,
) -> Option<f32> {
    let IndependentContents::Replaced(replaced) = &ib.contents else {
        return None;
    };
    let style = &ib.base.style;
    let ratio = replaced.natural.ratio(style)?;
    Some(match cross {
        Some(width) => clamp_length(width / ratio),
        None => sized_with_height(style, replaced, None, (Some(cb.width), cb.height), edges).1,
    })
}

/// The content width of an item of a column flex container that is an
/// image with an aspect ratio and an automatic width that does not
/// stretch: its flexed content height through the ratio, within
/// `min-width` and `max-width` (as in Chromium; it can be wider than the
/// container). `None` for other boxes.
pub(crate) fn column_flex_width(
    ib: &IndependentBox,
    height: f32,
    cb: ContainingBlock,
    edges: &BoxEdges,
) -> Option<f32> {
    width_from_height(ib, height, Some(cb.width), edges)
}

/// The content width of an image with an aspect ratio and an automatic
/// width whose content height is `height`: the height through the ratio,
/// within `min-width` and `max-width` (percentages of `cb_width`; without
/// it, a percentage `min-width` is 0 and a percentage `max-width` is
/// `none`). Also for a block, flex or grid container with an
/// `aspect-ratio`. `None` for other boxes.
pub(crate) fn width_from_height(
    ib: &IndependentBox,
    height: f32,
    cb_width: Option<f32>,
    edges: &BoxEdges,
) -> Option<f32> {
    let style = &ib.base.style;
    let IndependentContents::Replaced(replaced) = &ib.contents else {
        // A block, flex or grid container with an `aspect-ratio`.
        return crate::aspect::applies_to(ib)
            .then(|| crate::aspect::width_from_height(style, height, cb_width, edges))
            .flatten();
    };
    if !style.width.is_auto() {
        return None;
    }
    let ratio = replaced.natural.ratio(style)?;
    let h_edges = edges.sum().horizontal();
    let own = height * ratio;
    let keywords = Keywords::of_width(style, None, || ContentSizes::both(own));
    let limits = SizeLimits::of_width(style, cb_width, h_edges, keywords);
    Some(clamp_length(limits.clamp(own)))
}

/// The content width that an image gives as an item of a row flex container with the
/// content box `cb`, for its flex base size and its automatic minimum width (measured in
/// Chrome 159). With an automatic width it is the used width of the image, where
/// `stretched`, the height that it stretches to, counts as its `height`: an image with
/// only an aspect ratio fills the line. With another `width`, only a height counts,
/// through the ratio. `None` for other boxes, and where the natural width counts.
pub(crate) fn row_flex_width(
    ib: &IndependentBox,
    stretched: Option<f32>,
    cb: ContainingBlock,
    edges: &BoxEdges,
) -> Option<f32> {
    let IndependentContents::Replaced(replaced) = &ib.contents else {
        return None;
    };
    let style = &ib.base.style;
    let ratio = replaced.natural.ratio(style)?;
    let v_edges = edges.sum().vertical();
    let height = definite_height(style, cb, v_edges).or(stretched);
    if style.width.is_auto() {
        let cb = (Some(cb.width), cb.height);
        return Some(sized_with_height(style, replaced, height, cb, edges).0);
    }
    let height = SizeLimits::of_height(style, cb, v_edges).clamp(height?);
    let none = Keywords::default();
    let widths = SizeLimits::of_width(style, Some(cb.width), edges.sum().horizontal(), none);
    Some(clamp_length(widths.clamp(height * ratio)))
}

/// The preferred aspect ratio: the `aspect-ratio` property or the natural
/// ratio (`auto && <ratio>` prefers the natural one), limited so that a
/// length divided or multiplied by it stays finite.
fn aspect_ratio(property: AspectRatio, natural: &NaturalSize) -> Option<f32> {
    let max = swb_style::Length::MAX_PX;
    property
        .preferred(natural.ratio)
        .filter(|r| r.is_finite() && *r > 0.0)
        .map(|r| r.max(1.0 / max).min(max))
}

/// The size when `width` and `height` are both `auto` (CSS 2.2 §10.3.2 and
/// §10.6.2). `stretch` is the available content width. A natural height does not
/// count if `aspect-ratio` gives another `ratio` than the natural one. The result is
/// clamped to the layout length limit.
fn auto_size(natural: &NaturalSize, ratio: Option<f32>, stretch: f32) -> (f32, f32) {
    let (width, height) = auto_size_unclamped(natural, ratio, stretch);
    (clamp_length(width), clamp_length(height))
}

fn auto_size_unclamped(natural: &NaturalSize, ratio: Option<f32>, stretch: f32) -> (f32, f32) {
    let width = match (natural.width, natural.height, ratio) {
        (Some(w), _, _) => w,
        (None, Some(h), Some(r)) => h * r,
        (None, None, Some(_)) => stretch,
        _ => DEFAULT_OBJECT_SIZE.0,
    };
    let of_ratio = natural.width.is_some() && ratio.is_some() && ratio != natural.ratio;
    let height = match (natural.height, ratio) {
        (Some(h), _) if !of_ratio => h,
        (_, Some(r)) => width / r,
        (Some(h), None) => h,
        (None, None) => DEFAULT_OBJECT_SIZE.1,
    };
    (width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn natural(width: Option<f32>, height: Option<f32>, ratio: Option<f32>) -> NaturalSize {
        NaturalSize {
            width,
            height,
            ratio,
        }
    }

    #[test]
    fn the_concrete_size_follows_the_default_sizing() {
        let default = (400.0, 300.0);
        let size = |w, h, r| natural(w, h, r).concrete(default);
        assert_eq!(size(Some(20.0), Some(40.0), Some(0.5)), (20.0, 40.0));
        assert_eq!(size(Some(20.0), None, Some(0.5)), (20.0, 40.0));
        assert_eq!(size(None, Some(20.0), Some(0.5)), (10.0, 20.0));
        // Only a ratio: contained in the default size.
        assert_eq!(size(None, None, Some(0.5)), (150.0, 300.0));
        assert_eq!(size(None, None, Some(4.0)), (400.0, 100.0));
        // One side without a ratio: the other side is the default's.
        assert_eq!(size(Some(20.0), None, None), (20.0, 300.0));
        assert_eq!(size(None, Some(20.0), None), (400.0, 20.0));
        assert_eq!(size(None, None, None), default);
        // A zero size stays.
        assert_eq!(size(Some(0.0), Some(0.0), None), (0.0, 0.0));
    }

    // Expected values measured with Chromium 148 (SVG images in a 400 px
    // wide container).
    #[test]
    fn auto_size_fills_missing_dimensions() {
        let auto = |n: NaturalSize| auto_size(&n, n.ratio, 400.0);
        assert_eq!(auto(NaturalSize::fixed(60.0, 30.0)), (60.0, 30.0));
        assert_eq!(auto(natural(None, None, Some(2.0))), (400.0, 200.0));
        assert_eq!(auto(natural(Some(60.0), None, None)), (60.0, 150.0));
        assert_eq!(auto(natural(None, Some(30.0), None)), (300.0, 30.0));
        assert_eq!(auto(natural(Some(60.0), None, Some(2.0))), (60.0, 30.0));
        assert_eq!(auto(natural(None, Some(30.0), Some(2.0))), (60.0, 30.0));
        assert_eq!(auto(natural(None, None, None)), (300.0, 150.0));
        assert_eq!(auto(NaturalSize::fixed(0.0, 20.0)), (0.0, 20.0));
    }

    #[test]
    fn extreme_ratios_give_finite_sizes() {
        let max = swb_style::Length::MAX_PX;
        // viewBox="0 0 1e-18 1e19": a tiny ratio with only a width.
        let tall = auto_size(&natural(Some(100.0), None, Some(1e-37)), Some(1e-37), 0.0);
        assert_eq!(tall, (100.0, max));
        let wide = auto_size(&natural(None, Some(100.0), Some(1e37)), Some(1e37), 0.0);
        assert_eq!(wide, (max, 100.0));
        let style = ComputedStyle::initial();
        let ratio = aspect_ratio(style.aspect_ratio, &natural(None, None, Some(1e37)));
        assert_eq!(ratio, Some(max));
    }

    /// CSS 2.2 §10.4 for a 100×50 image, measured with Chromium 148.
    #[test]
    fn min_max_constraints_keep_the_ratio() {
        let c = |min_w: f32, max_w: f32, min_h: f32, max_h: f32| {
            constrain_both(100.0, 50.0, 2.0, (min_w, max_w), (min_h, max_h))
        };
        let inf = f32::INFINITY;
        assert_eq!(c(0.0, 80.0, 0.0, 20.0), (40.0, 20.0));
        assert_eq!(c(0.0, 30.0, 0.0, 40.0), (30.0, 15.0));
        assert_eq!(c(200.0, inf, 120.0, inf), (240.0, 120.0));
        assert_eq!(c(150.0, inf, 0.0, 40.0), (150.0, 40.0));
        assert_eq!(c(0.0, 50.0, 60.0, inf), (50.0, 60.0));
        assert_eq!(c(0.0, inf, 70.0, inf), (140.0, 70.0));
        assert_eq!(c(0.0, inf, 0.0, inf), (100.0, 50.0));
    }

    /// An image with only a 2:1 ratio and no available width is 0 × 0
    /// before the constraints; Chromium 148 still keeps the ratio
    /// (layout test `replaced-ratio-transfer`).
    #[test]
    fn min_max_constraints_keep_the_ratio_of_empty_sizes() {
        let c = |min_w: f32, max_w: f32, min_h: f32, max_h: f32| {
            constrain_both(0.0, 0.0, 2.0, (min_w, max_w), (min_h, max_h))
        };
        let inf = f32::INFINITY;
        assert_eq!(c(100.0, inf, 0.0, inf), (100.0, 50.0));
        assert_eq!(c(0.0, inf, 40.0, inf), (80.0, 40.0));
        assert_eq!(c(100.0, inf, 0.0, 20.0), (100.0, 20.0));
        assert_eq!(c(100.0, inf, 40.0, inf), (100.0, 50.0));
        assert_eq!(c(60.0, inf, 40.0, inf), (80.0, 40.0));
        assert_eq!(c(0.0, inf, 0.0, inf), (0.0, 0.0));
    }

    #[test]
    fn fixed_sizes_have_a_ratio_only_if_positive() {
        assert_eq!(NaturalSize::fixed(4.0, 2.0).ratio, Some(2.0));
        assert_eq!(NaturalSize::fixed(0.0, 2.0).ratio, None);
    }
}
