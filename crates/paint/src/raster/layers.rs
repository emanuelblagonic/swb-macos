//! The budgets of a strip and what they left out, and the types of the open
//! groups of the rasterizer: the layer of an opacity, mask, clip path,
//! blend or filter group, and the group that starts one.

use std::sync::Arc;

use swb_layout::{Matrix, Rect};
use swb_style::MixBlendMode;
use tiny_skia::Pixmap;

use super::filter_layer::FilterLayer;
use crate::mask::MaskLayer;

/// How often the bands of a raster may do the work that the budgets allow for
/// one pass: once for each of up to eight threads.
const BANDS_WORK: u64 = 8;

/// How often the bands may have the open layers of one pass (800 MB; the system
/// gives memory only to the pixels that they draw). The start page of
/// linear.app, with blurs of 300 px, comes to twice.
const BANDS_OPEN_LAYERS: u64 = 3;

/// What the budgets of a strip left out.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Skipped {
    /// A group layer did not fit into [`super::MAX_GROUP_LAYER_PIXELS`].
    pub(super) layers: bool,
    /// A mask group did not fit into [`super::MAX_MASK_PIXELS`].
    pub(super) masks: bool,
    /// A filter group did not fit into [`super::MAX_FILTER_PIXELS`].
    pub(super) filters: bool,
    /// A transform group was nested deeper than [`super::MAX_TRANSFORM_DEPTH`] or
    /// did not fit into [`super::MAX_TRANSFORM_PIXELS`].
    pub(super) transforms: bool,
    /// An SVG path did not fit into [`super::path::MAX_PATH_WORK`].
    pub(super) paths: bool,
    /// An SVG stroke had more than [`crate::path_cost::MAX_DASHES`] dashes.
    pub(super) dashes: bool,
    /// A frame did not fit into [`super::frame::MAX_FRAME_ITEMS`], or its groups
    /// nested too deep.
    pub(super) frames: bool,
}

impl Skipped {
    /// True if a budget left something out.
    pub(super) fn any(self) -> bool {
        self.layers
            || self.masks
            || self.filters
            || self.transforms
            || self.paths
            || self.dashes
            || self.frames
    }

    /// Adds what `other` left out.
    pub(super) fn merge(&mut self, other: Skipped) {
        self.layers |= other.layers;
        self.masks |= other.masks;
        self.filters |= other.filters;
        self.transforms |= other.transforms;
        self.paths |= other.paths;
        self.dashes |= other.dashes;
        self.frames |= other.frames;
    }

    /// Logs a warning for each budget that left something out.
    pub(super) fn warn(self) {
        let table = [
            (
                self.layers,
                "opacity, mask and transform groups: the layer memory budget ran out; some \
                 opacity groups are drawn without their opacity, some groups are not drawn",
            ),
            (
                self.masks,
                "masks: the work budget of this frame ran out; some masked boxes are not drawn",
            ),
            (
                self.filters,
                "filters: the work budget of this frame ran out; some filtered boxes are drawn \
                 without their filter",
            ),
            (
                self.transforms,
                "transforms: the nesting depth or the work budget of layers ran out; some \
                 transformed boxes are not drawn",
            ),
            (
                self.paths,
                "inline SVG: the path work budget ran out; some shapes are not drawn",
            ),
            (
                self.dashes,
                "inline SVG: a stroke has too many dashes; it is drawn solid",
            ),
            (
                self.frames,
                "frames: the display lists of the visible frames are too long for one frame of \
                 the page, or nest too deep; some frames or groups in them are not drawn",
            ),
        ];
        for (skipped, message) in table {
            if skipped {
                log::warn!("{message}");
            }
        }
    }
}

/// The budgets of one strip. The rasterizer of a transform layer takes
/// them over while it draws, so that the groups inside the layer count
/// too.
#[derive(Default)]
pub(super) struct Budget {
    /// The pixels of the open layers' pixmaps, together: group layers,
    /// transform layers and temporary mask layers.
    pub(super) layer_pixels: u64,
    /// The budget of `layer_pixels` (see [`super::MAX_GROUP_LAYER_PIXELS`]).
    pub(super) max_layer_pixels: u64,
    /// The mask work so far (see [`super::MAX_MASK_PIXELS`]).
    pub(super) mask_pixels: u64,
    /// The budget of `mask_pixels`.
    pub(super) max_mask_pixels: u64,
    /// The filter work so far (see [`super::MAX_FILTER_PIXELS`]).
    pub(super) filter_pixels: u64,
    /// The budget of `filter_pixels`.
    pub(super) max_filter_pixels: u64,
    /// The pixels of the transform layers so far (see
    /// [`super::MAX_TRANSFORM_PIXELS`]).
    pub(super) transform_pixels: u64,
    /// The budget of `transform_pixels`.
    pub(super) max_transform_pixels: u64,
    /// The work of SVG paths so far (see [`super::path::MAX_PATH_WORK`]).
    pub(super) path_work: f64,
    /// The budget of `path_work`.
    pub(super) max_path_work: f64,
    /// The items of the frames drawn so far (see
    /// [`super::frame::MAX_FRAME_ITEMS`]).
    pub(super) frame_items: u64,
    /// What the budgets left out.
    pub(super) skipped: Skipped,
    /// The most `layer_pixels` since the last mark of a raster cache entry
    /// (`raster/cache.rs`).
    pub(super) layer_high: u64,
    /// The path work charges since the last mark of a raster cache entry,
    /// in order; `None` when no entry is being made.
    pub(super) path_log: Option<Vec<f64>>,
    /// The part of the work that the other bands of the raster know of
    /// ([`super::share::Share::charge`]).
    pub(super) told: Work,
    /// The part of the charges that is no work of this band: of a layer that
    /// another band made, and of the parts of a layer that the others draw. Each
    /// band charges whole layers, so that it leaves out what one pass does.
    pub(super) elsewhere: Work,
}

/// The work of a raster so far, by budget, and the pixels of its open layers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Work {
    pub(super) mask: u64,
    pub(super) filter: u64,
    pub(super) transform: u64,
    pub(super) path: f64,
    pub(super) frame_items: u64,
    pub(super) open_layers: u64,
}

impl Budget {
    /// The work of this band so far.
    pub(super) fn work(&self) -> Work {
        let other = &self.elsewhere;
        Work {
            mask: self.mask_pixels.saturating_sub(other.mask),
            filter: self.filter_pixels.saturating_sub(other.filter),
            transform: self.transform_pixels.saturating_sub(other.transform),
            path: self.path_work - other.path,
            frame_items: self.frame_items.saturating_sub(other.frame_items),
            open_layers: self.layer_pixels.saturating_sub(other.open_layers),
        }
    }

    /// The most work of the bands of one raster together. Each band stays within
    /// the budgets of a raster by itself. Together they do more than one pass:
    /// the layers of the bands overlap (a blur reads the rows around its band),
    /// and layers that one pass has open one after the other are open at the
    /// same time. The factors bound the time and the memory.
    pub(super) fn most_of_bands(&self) -> Work {
        Work {
            mask: self.max_mask_pixels.saturating_mul(BANDS_WORK),
            filter: self.max_filter_pixels.saturating_mul(BANDS_WORK),
            transform: self.max_transform_pixels.saturating_mul(BANDS_WORK),
            path: self.max_path_work * BANDS_WORK as f64,
            frame_items: super::frame::MAX_FRAME_ITEMS * BANDS_WORK,
            open_layers: self.max_layer_pixels.saturating_mul(BANDS_OPEN_LAYERS),
        }
    }
}

/// The layer of an open opacity or mask group.
pub(super) struct Layer {
    /// The pixels; `None` if the group draws nothing visible (opacity 0,
    /// or bounds outside the clip) or draws directly. Drawing is then
    /// skipped, unless `direct`.
    pub(super) pixmap: Option<Pixmap>,
    /// True if the group draws onto the surface below it (an opacity group
    /// whose layer did not fit into the layer budget).
    pub(super) direct: bool,
    /// The position of the layer's top-left pixel on the target.
    pub(super) origin: (i32, i32),
    pub(super) opacity: f32,
    /// What the group does to its pixels when it ends.
    pub(super) kind: LayerKind,
    /// True if the layer did not fit into the budget and the group draws
    /// directly with a rectangle clip on `clips` (the fallback of a
    /// rounded overflow clip, see [`SvgClipLayer`]).
    pub(super) rect_clip: bool,
    /// False while nothing has drawn into the pixmap (and no pixmap of a
    /// nested group was composited onto it): a layer of an opacity group
    /// that is still clear at its end changes no pixel of its parent, so a
    /// raster of parts skips its composite (see `Rasterizer::pop_layer`).
    pub(super) drawn: bool,
}

impl Layer {
    /// A layer without a rectangle clip that counts as drawn: a temporary
    /// layer that its owner fills at once, a layer that draws directly, or
    /// one that draws nothing.
    pub(super) fn new(
        pixmap: Option<Pixmap>,
        direct: bool,
        origin: (i32, i32),
        opacity: f32,
        kind: LayerKind,
    ) -> Layer {
        Layer {
            pixmap,
            direct,
            origin,
            opacity,
            kind,
            rect_clip: false,
            drawn: true,
        }
    }
}

/// The kind of a group.
pub(super) enum LayerKind {
    /// An opacity group (also the temporary layer of a mask layer).
    Opacity,
    /// An opacity group that blends with the surface below it when it
    /// ends (`mix-blend-mode`, CSS Compositing and Blending 1 §3.2).
    Blend(MixBlendMode),
    /// The group is multiplied by the mask layers.
    Mask(Arc<[MaskLayer]>),
    /// The group is multiplied by the coverage of a clip path.
    SvgClip(SvgClipLayer),
    /// The `filter` functions change the group's pixels.
    Filter(Box<FilterLayer>),
}

/// An SVG clip path with the matrix from its coordinates to the list's,
/// and whether the group falls back to a rectangle clip when its layer or
/// coverage does not fit into the budgets (a rounded overflow clip),
/// instead of hiding its content.
pub(super) struct SvgClipLayer {
    pub(super) clip: Arc<swb_layout::svg::ClipPath>,
    /// The matrix from the clip path's coordinates to the display list's.
    pub(super) transform: Matrix,
    pub(super) rect_fallback: bool,
    /// True if the group is a backdrop root (see
    /// [`crate::display_list::DisplayItem::PushSvgClip`]).
    pub(super) backdrop_root: bool,
}

/// A group that `Rasterizer::push_layer` starts.
pub(super) struct NewLayer {
    pub(super) opacity: f32,
    /// The area that the group draws in (list coordinates).
    pub(super) bounds: Rect,
    /// The area of the group's content fixed to the viewport, at the
    /// viewport scroll offset.
    pub(super) fixed_bounds: Option<Rect>,
    pub(super) kind: LayerKind,
    /// True if the group contains content fixed to the viewport, which the
    /// enclosing clips do not clip.
    pub(super) escapes_clips: bool,
}

impl NewLayer {
    /// An opaque group of `kind` in `bounds`.
    pub(super) fn new(bounds: Rect, kind: LayerKind) -> NewLayer {
        NewLayer {
            opacity: 1.0,
            bounds,
            fixed_bounds: None,
            kind,
            escapes_clips: false,
        }
    }
}
