//! Display list construction, rasterization and image decoding.
//!
//! [`build_display_list`] turns a fragment tree into drawing commands;
//! [`rasterize`] draws them into a pixmap with tiny-skia, a tall target
//! (a full-page screenshot) in strips ([`rasterize_in_strips`]). The display list
//! does not depend on tiny-skia, so another backend can replace the
//! rasterizer. Images are raster images or SVG images (`svg`), which are
//! rendered at the size they are drawn at. Large raster images are drawn
//! from reduced levels (`reduce`). Masks (`mask`) multiply a group of
//! drawing commands by images or gradients. Form controls (`control`) and
//! media controls (`media`) have their own look. `group_bounds` finds the
//! bounds of the transform, opacity and mask groups of a finished list.
//!
//! Frames that change little (ADR 0044 section 18): `damage` compares the
//! display list of a frame with the last one and gives the device
//! rectangles that changed; [`rasterize_region`] draws only those, with the
//! pixels of a full raster. A [`RasterCache`] keeps the coverage of clips
//! and the layers of composited groups (the transform groups of running
//! `transform` and `opacity` animations) between rasters (ADR 0044 section
//! 19).
//!
//! Inline SVG (ADR 0023): `inline_svg` turns the layout of an `<svg>`
//! element into drawing commands, `hit_path` tests points against its
//! shapes, and `path_cost` is the cost model that bounds the
//! rasterization of paths (shared with the estimate for SVG images).

mod animation_bounds;
mod avif;
mod background;
mod border_image;
mod box_shadow;
mod canvas_export;
mod clip_path;
mod control;
mod control_parts;
mod corner_shape;
mod damage;
mod display_list;
mod filter;
mod group_bounds;
mod hit_path;
mod image;
mod image_animation;
mod ink;
mod inline_svg;
mod mask;
mod media;
mod missing_image;
mod path_cost;
mod raster;
mod reduce;
mod resize_handle;
mod rope;
pub mod scene;
mod scroll_indicator;
mod svg;
mod visible_images;

pub use animation_bounds::{AnimationBounds, Keys, Pivot, animation_bounds, rotation_bound};
pub use border_image::{BorderImage, BorderImageSource};
pub use canvas_export::{CanvasFilter, encode_jpeg, encode_webp};
pub use damage::{
    Damage, ListDamage, MAX_RECTS, MAX_SCROLL_RECTS, MediaKeys, Shift, Side, backdrop_boxes,
    hold_backdrop_boxes, list_damage, media_keys, merge_damage, merge_scroll_damage,
    overlay_damage, scroll_damage,
};
pub use display_list::{
    CaretRect, DisplayItem, DisplayList, Highlights, Hit, ImageRef, ImageSizes, NoHighlights,
    Radii, SELECTION_BACKGROUND, Scrolling, SpinState, SvgText, build_display_list,
};
pub use group_bounds::transform_ends;
pub use hit_path::HitWork;
pub use image::{
    DecodedImage, ImageError, SVG_MIME_TYPE, decode, decode_in_document, decode_straight,
    decode_with_type, is_supported_image_type, raster_size,
};
pub use image_animation::{Animation, Plays, Position, Timing};
pub use mask::{MaskLayer, MaskLayerImage};
pub use raster::{
    CacheStats, CullCounts, FrameContent, ImageSource, PixelRect, RasterCache, RasterParams,
    RasterReport, cull_counts, rasterize, rasterize_frame, rasterize_in_strips, rasterize_region,
};
pub use reduce::reduced_copy;
pub use scroll_indicator::{ScrollThumb, scroll_indicators_in, scroll_thumbs};
pub use svg::{CountBudget, VectorCache};
pub use tiny_skia::Pixmap;
pub use visible_images::images_near;

/// Fills the whole pixmap with one color.
pub fn fill(target: &mut Pixmap, color: swb_style::Rgba) {
    target.fill(tiny_skia::Color::from_rgba8(
        color.r, color.g, color.b, color.a,
    ));
}
