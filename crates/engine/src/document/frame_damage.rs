//! Frames that rasterize only what changed (ADR 0044 section 18): the
//! document keeps what its last frame drew ([`LastFrame`]: the display
//! list, its media keys, the viewport indicators, the raster parameters),
//! and the next frame into the same pixels compares its list with it
//! (`swb_paint::list_damage`) and rasterizes only the damage
//! (`swb_paint::rasterize_region`).
//!
//! The inputs of a frame that are not in the display list, and their rules:
//!
//! - the viewport size and the scale: in the raster parameters; a change
//!   gives a full raster;
//! - the scroll offset of the viewport: after a scroll by a whole number of
//!   device px on both axes, the kept pixels move by it, and the damage is
//!   the exposed strips and what a full raster at the new offset draws
//!   differently (`swb_paint::scroll_damage`, ADR 0075). The offsets are
//!   whole device px at every scale (ADR 0063), so every scroll of the
//!   viewport moves the pixels; another one gives a full raster;
//! - the scroll offsets of scroll containers, the caret, the selection, the
//!   focus ring: in the list (the builder moves the content and draws
//!   them), so the diff sees them;
//! - images: the media key of each `Image` item (the decoded image and its
//!   content generation), so a load, a decode or a new video frame is
//!   damage;
//! - frame documents: the media key of each `Frame` item (the paint stamps
//!   of the frame's documents, their viewports and canvases): a change
//!   damages the frame's rectangle;
//! - the viewport scroll indicators, drawn over the page after the raster:
//!   their items are compared as a second list, and they are drawn again
//!   in every rectangle of damage;
//! - work that a budget left out or drew coarser (`RasterReport`): the
//!   next frame is a full raster;
//! - the pixels of the target: the caller says that they are those of the
//!   last frame of this document (`kept`); else, and on the first frame, a
//!   full raster.

use std::sync::Arc;
use std::time::Instant;

use swb_layout::{Point, Rect};
use swb_paint::{
    Damage, DisplayList, ImageSource, MediaKeys, PixelRect, Pixmap, RasterParams, RasterReport,
    Shift, Side,
};
use swb_text::FontContext;

use super::DocumentState;
use crate::frames::Frames;
use crate::frames::paint::FrameSource;
use crate::scrollers::scroll_range_scaled;

/// What the last frame of a document drew.
pub(crate) struct LastFrame {
    list: Arc<DisplayList>,
    keys: MediaKeys,
    /// The viewport scroll indicators, drawn over the page.
    indicators: DisplayList,
    params: RasterParams,
    /// The target size in device px.
    size: (u32, u32),
    /// A budget left something out: the next frame draws everything.
    incomplete: bool,
}

/// How a frame of the page was drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameDamage {
    /// True if the whole viewport was rasterized.
    pub full: bool,
    /// The rectangles of damage that were rasterized (none for a full
    /// raster and for a frame without damage).
    pub rects: Vec<PixelRect>,
    /// How far the kept pixels moved before the rectangles were rasterized,
    /// after a scroll of the viewport (`None` for a full raster and without
    /// a scroll). Then every row of the viewport can have new pixels, also
    /// outside `rects`.
    pub shift: Option<Shift>,
    /// The device pixels of the viewport.
    pub viewport_pixels: u64,
    /// The pixels that a frame of layers (ADR 0187) drew into textures. Then
    /// `full`, `rects` and `shift` say nothing.
    pub layer_pixels: Option<u64>,
}

impl FrameDamage {
    /// The damage of a full raster of a target of `size`.
    pub fn full((width, height): (u32, u32)) -> FrameDamage {
        FrameDamage {
            full: true,
            rects: Vec::new(),
            shift: None,
            viewport_pixels: u64::from(width) * u64::from(height),
            layer_pixels: None,
        }
    }

    /// The damage of a frame of layers on a target of `size` that drew `drawn`
    /// pixels.
    pub fn layers(size: (u32, u32), drawn: u64) -> FrameDamage {
        FrameDamage {
            full: false,
            layer_pixels: Some(drawn),
            ..FrameDamage::full(size)
        }
    }

    /// True if pixels can have changed in every row of the viewport: a full
    /// raster, or a scroll that moved the kept pixels.
    pub fn changes_every_row(&self) -> bool {
        self.full || self.shift.is_some()
    }

    /// The device pixels that were rasterized.
    pub fn pixels(&self) -> u64 {
        if let Some(drawn) = self.layer_pixels {
            drawn
        } else if self.full {
            self.viewport_pixels
        } else {
            self.rects.iter().map(PixelRect::area).sum()
        }
    }
}

impl DocumentState {
    /// Renders the viewport into `target` as the page's frame and keeps
    /// what it drew. With `kept`, `target` holds the pixels of the last
    /// frame of this document: only the damage is rasterized, if the last
    /// frame can be compared (see the module documentation).
    pub(crate) fn render_frame(
        &mut self,
        target: &mut Pixmap,
        kept: bool,
        fonts: &mut FontContext,
        frames: &Frames,
    ) -> FrameDamage {
        self.update_display_list(fonts);
        let params = RasterParams {
            scroll: self.scroll,
            viewport_scroll: self.scroll,
            scale: self.view.scale,
        };
        let size = (target.width(), target.height());
        let Some(list) = self.display_list.clone() else {
            self.last_frame = None;
            swb_paint::fill(target, swb_style::Rgba::WHITE);
            self.draw_indicators(target, None, fonts);
            return FrameDamage::full(size);
        };
        let started = Instant::now();
        let indicators = self.viewport_indicators();
        let images = &FrameSource::new(&self.images, frames);
        let keys = swb_paint::media_keys(&list, images);
        // The last frame, if the kept pixels are its pixels.
        let last = self.last_frame.as_deref().filter(|_| kept);
        let new = (&*list, &keys, &indicators);
        let (damage, shift) = damage_since(last, new, (params, size), images);
        self.timings.damage = started.elapsed();
        let started = Instant::now();
        let (report, drawn) = match &damage {
            Damage::None => (
                RasterReport::default(),
                FrameDamage {
                    viewport_pixels: FrameDamage::full(size).viewport_pixels,
                    ..FrameDamage::default()
                },
            ),
            Damage::Full => {
                let white = swb_style::Rgba::WHITE;
                let report =
                    swb_paint::rasterize_frame(&list, target, params, white, fonts, images);
                (report, FrameDamage::full(size))
            }
            Damage::Rects(rects) => {
                if let Some(shift) = shift {
                    shift.apply(target);
                }
                let report = swb_paint::rasterize_region(
                    &list,
                    target,
                    params,
                    rects,
                    Some(swb_style::Rgba::WHITE),
                    fonts,
                    images,
                );
                let drawn = FrameDamage {
                    full: false,
                    rects: rects.clone(),
                    shift,
                    ..FrameDamage::full(size)
                };
                (report, drawn)
            }
        };
        self.timings.raster = started.elapsed();
        log::debug!(
            "raster: {:?} (damage {:?})",
            self.timings.raster,
            self.timings.damage
        );
        match &damage {
            Damage::None => {}
            Damage::Full => self.draw_indicators(target, None, fonts),
            Damage::Rects(rects) => self.draw_indicators(target, Some(rects), fonts),
        }
        self.last_frame = Some(Box::new(LastFrame {
            list,
            keys,
            indicators,
            params,
            size,
            incomplete: report.incomplete,
        }));
        drawn
    }

    /// The overlay scroll indicators of the viewport (the same indicators
    /// as those of scroll containers), in viewport coordinates; none
    /// without layout or when the GUI does not show them.
    pub(crate) fn viewport_indicators(&self) -> DisplayList {
        let none = DisplayList::default();
        if !self.view.indicators {
            return none;
        }
        let Some(fragments) = &self.fragments else {
            return none;
        };
        if fragments.viewport_scrollbar_hidden {
            return none;
        }
        let viewport = self.view.viewport;
        let port = Rect::new(0.0, 0.0, viewport.width, viewport.height);
        // No indicator on axes with `overflow: hidden`.
        let user = self.viewport_user_axes();
        let colors = fragments.viewport_scrollbar_colors;
        let size = fragments.scroll_size;
        DisplayList {
            // The range that the viewport scrolls by: whole device px.
            items: swb_paint::scroll_indicators_in(
                port,
                size,
                self.scroll,
                scroll_range_scaled(size, viewport, self.view.scale),
                user,
                colors,
            ),
        }
    }

    /// Draws the viewport scroll indicators over the page: everywhere, or
    /// in `rects` only.
    pub(super) fn draw_indicators(
        &self,
        target: &mut Pixmap,
        rects: Option<&[PixelRect]>,
        fonts: &mut FontContext,
    ) {
        let list = self.viewport_indicators();
        if list.items.is_empty() {
            return;
        }
        let params = indicator_params(self.view.scale);
        match rects {
            None => {
                swb_paint::rasterize(&list, target, params, fonts, &self.images.pictures());
            }
            Some(rects) => {
                swb_paint::rasterize_region(
                    &list,
                    target,
                    params,
                    rects,
                    None,
                    fonts,
                    &self.images.pictures(),
                );
            }
        }
    }

    /// Rasterizes the parts `rects` of the viewport into `target` (see
    /// `Page::render_regions`), with the viewport indicators; the parts
    /// grow to hold the boxes of the backdrop filters that they touch.
    pub(crate) fn render_regions(
        &mut self,
        target: &mut Pixmap,
        rects: &[PixelRect],
        fonts: &mut FontContext,
        frames: &Frames,
    ) {
        self.update_display_list(fonts);
        let Some(list) = self.display_list.clone() else {
            return;
        };
        let params = RasterParams {
            scroll: self.scroll,
            viewport_scroll: self.scroll,
            scale: self.view.scale,
        };
        let images = &FrameSource::new(&self.images, frames);
        // The parts hold the boxes of the backdrop filters that they touch,
        // as the damage of a frame does.
        let keys = swb_paint::media_keys(&list, images);
        let boxes = swb_paint::backdrop_boxes(&list, &keys, params);
        let size = (target.width(), target.height());
        let rects = swb_paint::hold_backdrop_boxes(rects, &boxes, size);
        let white = Some(swb_style::Rgba::WHITE);
        swb_paint::rasterize_region(&list, target, params, &rects, white, fonts, images);
        self.draw_indicators(target, Some(&rects), fonts);
    }
}

/// The raster parameters of the viewport indicators (viewport
/// coordinates).
fn indicator_params(scale: f32) -> RasterParams {
    RasterParams {
        scroll: Point::default(),
        viewport_scroll: Point::default(),
        scale,
    }
}

/// The damage of a frame drawn with `params` into a target of `size`
/// that holds the pixels of `last` (`None`: of no frame that can be
/// compared), and the shift of the kept pixels after a scroll of the
/// viewport (ADR 0075): against the new list, its media keys and the new
/// viewport indicators, with the images of the new list.
fn damage_since(
    last: Option<&LastFrame>,
    new: (&DisplayList, &MediaKeys, &DisplayList),
    (params, size): (RasterParams, (u32, u32)),
    images: &dyn ImageSource,
) -> (Damage, Option<Shift>) {
    let comparable = last
        .filter(|last| last.size == size && !last.incomplete)
        .and_then(|last| Some((last, Shift::between(last.params, params)?)));
    let Some((last, shift)) = comparable else {
        log::debug!(
            "damage: full raster (last frame: {}, comparable: false)",
            last.is_some()
        );
        return (Damage::Full, None);
    };
    if last.params == params {
        return (frame_damage(last, new, params, size), None);
    }
    let damage = scrolled_damage(last, new, (params, shift, size), images);
    (damage, Some(shift))
}

/// The damage after a scroll of the viewport that moves the pixels of the
/// last frame by `shift`: against the new list, its media keys and the new
/// viewport indicators, drawn with `params` into a target of `size`, with
/// the images of the new list.
fn scrolled_damage(
    last: &LastFrame,
    (list, keys, indicators): (&DisplayList, &MediaKeys, &DisplayList),
    (params, shift, size): (RasterParams, Shift, (u32, u32)),
    images: &dyn ImageSource,
) -> Damage {
    if !shift.keeps_pixels(size) {
        return Damage::Full;
    }
    let mut found = swb_paint::scroll_damage(
        Side {
            list: &last.list,
            keys: &last.keys,
        },
        Side { list, keys },
        (last.params, params),
        (shift, size),
        images,
    );
    if found.full {
        log::debug!(
            "damage: full raster (the groups of a list do not nest, or the damage of the \
             scroll covers more than three quarters of the viewport)"
        );
        return Damage::Full;
    }
    let bars = swb_paint::overlay_damage(&last.indicators, indicators, shift, params.scale);
    found.rects.extend(bars);
    let boxes = swb_paint::backdrop_boxes(list, keys, params);
    let merged = swb_paint::merge_scroll_damage(&found.rects, &boxes, shift, size);
    if merged == Damage::Full {
        log::debug!(
            "damage: full raster ({} rectangles after a scroll cover too much of the viewport)",
            found.rects.len()
        );
        log::trace!(
            "damage: the rectangles after the scroll {shift:?}: {:?}",
            found.rects
        );
    }
    merged
}

/// The damage between the last frame and the new list, its media keys and
/// the new viewport indicators.
fn frame_damage(
    last: &LastFrame,
    (list, keys, indicators): (&DisplayList, &MediaKeys, &DisplayList),
    params: RasterParams,
    size: (u32, u32),
) -> Damage {
    let mut found = swb_paint::list_damage(
        Side {
            list: &last.list,
            keys: &last.keys,
        },
        Side { list, keys },
        params,
    );
    let no_keys = MediaKeys::default();
    let bars = swb_paint::list_damage(
        Side {
            list: &last.indicators,
            keys: &no_keys,
        },
        Side {
            list: indicators,
            keys: &no_keys,
        },
        indicator_params(params.scale),
    );
    if found.full || bars.full {
        log::debug!("damage: full raster (the groups of a list do not nest)");
        return Damage::Full;
    }
    found.rects.extend(bars.rects);
    let boxes = swb_paint::backdrop_boxes(list, keys, params);
    let merged = swb_paint::merge_damage(&found.rects, &boxes, size);
    if merged == Damage::Full {
        log::debug!(
            "damage: full raster ({} rectangles cover more than half of the viewport)",
            found.rects.len()
        );
    }
    merged
}
