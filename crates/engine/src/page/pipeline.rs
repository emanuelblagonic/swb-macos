//! Rendering of the page: the document's pipeline (style, layout, display
//! list, raster; in `crate::document`) driven for frames and screenshots;
//! the viewport, its accepted limits, and screenshots.

use std::time::Instant;

use swb_layout::Size;
use swb_paint::Pixmap;
use swb_paint::scene::{Picture, Textures};

use super::{FlushCounters, Page, StageTimings};
use crate::document::{DocumentState, FrameDamage, MovingPage, PageLayers, PaintStamp, Rendering};
use crate::frames::FrameId;

/// The inputs of a render of the page (see [`Page::frame_outdated`]): the
/// stamp of the page's document and of the frame documents that the
/// render drew. (The hovered link is not an input: the page does not draw
/// it; the shell's status bubble does.)
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FrameRecord {
    top: Option<PaintStamp>,
    /// The frames with a box, in tree order: the viewport and the stamp
    /// of the document.
    frames: Vec<(FrameId, Size, Option<PaintStamp>)>,
}

impl Page {
    /// Brings styles and layout up to date: of the document, then of the
    /// frame documents, each in the viewport that its parent's layout
    /// gives it (ADR 0031 section 4). Rendering waits for stylesheets:
    /// until they are loaded, there is no layout. After the first layout
    /// of a document, scrolls to the fragment or to the restored position.
    pub fn update_layout(&mut self) {
        self.catch_up_animations();
        if let Some((doc, fonts)) = self.parts() {
            doc.update_layout(fonts);
        }
        self.layout_frames();
        self.check_loaded_without_script();
    }

    /// Renders the viewport into `target` (device pixels). The target size
    /// should be the viewport size times the scale factor.
    ///
    /// The render is the page's frame: it records the inputs that
    /// [`Page::frame_outdated`] compares. A screenshot does not record
    /// them (it is not what the window shows).
    pub fn render(&mut self, target: &mut Pixmap) {
        self.render_frame(target, false);
    }

    /// Renders the viewport into `target` as [`Page::render`] does, but
    /// rasterizes only what changed since the last render (ADR 0044 section
    /// 18): `target` must hold the pixels of the last [`Page::render`] or
    /// `render_update` of this page, at the same size. The first frame of a
    /// document, a frame after a change of the viewport or the scale, and a
    /// frame whose damage covers more than half of the viewport rasterize
    /// everything. After a scroll of the viewport by whole device px the
    /// kept pixels move first, and the frame still equals a full render
    /// (ADR 0075). Returns what was rasterized.
    pub fn render_update(&mut self, target: &mut Pixmap) -> FrameDamage {
        self.render_frame(target, true)
    }

    /// Renders a frame: in full, or with `kept` only the damage.
    fn render_frame(&mut self, target: &mut Pixmap, kept: bool) -> FrameDamage {
        self.catch_up_animations();
        self.sync_media_frames();
        self.request_canvas_frames();
        self.sync_canvas_frames();
        let damage = match self.parts() {
            None => {
                swb_paint::fill(target, swb_style::Rgba::WHITE);
                FrameDamage::full((target.width(), target.height()))
            }
            Some((doc, fonts)) => {
                doc.update_display_list(fonts);
                self.prepare_frames();
                self.check_loaded_without_script();
                match self.doc.as_deref_mut() {
                    Some(doc) => doc.render_frame(target, kept, &mut self.fonts, &self.frames),
                    None => FrameDamage::default(),
                }
            }
        };
        self.drawn = Some(self.frame_record());
        damage
    }

    /// Renders the frame as a picture of layers (ADR 0187): draws what changed
    /// in them since the last call into `textures`, and returns the picture for
    /// a target of `size` device pixels, which the caller puts together. The
    /// render is the page's frame, as in [`Page::render`]. `None` without a
    /// document, or if the page cannot be divided into layers: then `layers` is
    /// empty, and the caller renders the frame with [`Page::render`] or
    /// [`Page::render_update`].
    pub fn render_layers(
        &mut self,
        layers: &mut PageLayers,
        size: (u32, u32),
        textures: &mut dyn Textures,
    ) -> Option<Picture> {
        self.catch_up_animations();
        self.sync_media_frames();
        self.request_canvas_frames();
        self.sync_canvas_frames();
        let (doc, fonts) = self.parts()?;
        doc.update_display_list(fonts);
        self.prepare_frames();
        self.check_loaded_without_script();
        let doc = self.doc.as_deref_mut()?;
        let picture = doc.render_layers(layers, size, textures, &mut self.fonts, &self.frames);
        if picture.is_some() {
            self.drawn = Some(self.frame_record());
        } else {
            layers.clear(textures);
        }
        picture
    }

    /// The last frame of [`Page::render_layers`], with the same arguments, as a picture
    /// that a window can scroll without the page (ADR 0192). `None` if the page is one
    /// picture or has changed since.
    pub fn moving_page(&mut self, layers: &mut PageLayers, size: (u32, u32)) -> Option<MovingPage> {
        self.update_wheel_regions(layers);
        self.doc.as_deref()?.moving_page(layers, size)
    }

    /// Prepares what a window needs to scroll the last frame of [`Page::render_layers`]
    /// further: one row of tiles, for example. True if there is a new
    /// [`Page::moving_page`]; false if there is nothing more to do now. For a page that
    /// is not outdated and has nothing else to do.
    pub fn draw_ahead(
        &mut self,
        layers: &mut PageLayers,
        size: (u32, u32),
        textures: &mut dyn Textures,
    ) -> bool {
        let regions = self.update_wheel_regions(layers);
        let Some(doc) = self.doc.as_deref_mut() else {
            return false;
        };
        doc.draw_ahead(layers, size, textures, &mut self.fonts, &self.frames) || regions
    }

    /// When [`Page::draw_ahead`] has something to do again although nothing happens;
    /// `None` if it has nothing.
    pub fn ahead_due(&self, layers: &PageLayers) -> Option<Instant> {
        let doc = self.doc.as_deref()?;
        let due = [self.wheel_regions_due(layers), doc.ahead_due(layers)];
        due.into_iter().flatten().min()
    }

    fn wheel_regions_due(&self, layers: &PageLayers) -> Option<Instant> {
        let script = self.frame_runtime(FrameId::TOP);
        let serial = script.map_or(0, |(script, _)| script.wheel_serial());
        self.doc.as_deref()?.wheel_regions_due(layers, serial)
    }

    /// True if there are new ones.
    fn update_wheel_regions(&mut self, layers: &mut PageLayers) -> bool {
        let started = Instant::now();
        if self
            .wheel_regions_due(layers)
            .is_none_or(|due| due > Instant::now())
        {
            return false;
        }
        let script = self.frame_runtime(FrameId::TOP);
        let listeners = script.map(|(script, _)| script.blocking_wheel_listeners());
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.update_wheel_regions(layers, &listeners.unwrap_or_default(), started);
        }
        true
    }

    /// Rasterizes the parts `rects` (device px) of the viewport into
    /// `target`, which holds a rendering of the viewport, and leaves its
    /// other pixels (`swb_paint::rasterize_region`). A part that touches the
    /// box of a `backdrop-filter` grows to hold it, as the damage of a frame
    /// does. Records no frame. For the oracle of the region raster: the
    /// parts must equal a full render bit for bit.
    pub fn render_regions(&mut self, target: &mut Pixmap, rects: &[swb_paint::PixelRect]) {
        self.catch_up_animations();
        self.sync_media_frames();
        self.request_canvas_frames();
        self.sync_canvas_frames();
        let Some((doc, fonts)) = self.parts() else {
            return;
        };
        doc.update_display_list(fonts);
        self.prepare_frames();
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.render_regions(target, rects, &mut self.fonts, &self.frames);
        }
    }

    /// Switches the raster caches of the page's documents on or off (ADR
    /// 0044 section 19): while they are off, renders draw everything, as
    /// without them. For the oracle that compares frames drawn with and
    /// without them.
    pub fn set_raster_cache(&mut self, enabled: bool) {
        if let Some(doc) = self.doc.as_deref() {
            doc.images.enable_raster_cache(enabled);
        }
        self.maker.raster.set_enabled(enabled);
    }

    /// Empties the raster caches of the page's documents (ADR 0044 section
    /// 19), so that the next renders start cold: `--bench` compares two
    /// scroll stages with equal work.
    pub fn clear_raster_cache(&mut self) {
        if let Some(doc) = self.doc.as_deref() {
            doc.images.clear_raster_cache();
        }
        self.maker.raster.clear();
    }

    /// The counts of the raster cache of the page's document (ADR 0044
    /// section 19): its bytes, the most bytes it held, its entries, hits and
    /// misses. Zero without a document.
    pub fn raster_cache_stats(&self) -> swb_paint::CacheStats {
        self.doc
            .as_deref()
            .map_or_else(swb_paint::CacheStats::default, |d| {
                d.images.raster_cache_stats()
            })
    }

    /// Notes that the pixels of the image of the element `node` changed
    /// without a new decode (a video frame, M14; tests): its content
    /// generation goes up, the frame is outdated, and the damage of the next
    /// frame covers the image.
    pub fn bump_image_generation(&mut self, node: swb_dom::NodeId) {
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.images.bump_generation(swb_paint::ImageRef::Node(node));
        }
    }

    /// Renders the viewport into `target` without recording a frame: for a
    /// picture of it that is not what the window shows.
    pub fn render_viewport(&mut self, target: &mut Pixmap) {
        let rows = target.height();
        self.render_in_strips(target, rows, Rendering::Viewport);
    }

    /// True if a render now would draw something other than the last
    /// [`Page::render`] drew (ADR 0040 section 2). It compares the inputs
    /// of that render with the current ones and runs no style, layout or
    /// paint: the identity of the display lists of the page's documents
    /// and frame documents, their scroll offsets (of the viewport and of
    /// the scroll containers), the viewport and the scale. The hovered link
    /// is not one of them (the shell draws the status bubble over the
    /// page's pixels; ADR 0040 section 5). It is also true if the pipeline
    /// has work that can change the pixels (changes of the DOM that it has
    /// not taken, outdated styles, layout or display lists), if a painted
    /// video has a converted frame due that it does not show (M14 feature
    /// 7b; it takes and converts nothing), and before the first render.
    /// False negatives would leave a stale window; false positives cost a
    /// frame.
    pub fn frame_outdated(&self) -> bool {
        let Some(drawn) = &self.drawn else {
            return true;
        };
        *drawn != self.frame_record()
            || self.render_pending()
            || self.media_frame_due()
            || self.canvas_drawn()
    }

    /// The bytes of the canvas bitmaps of the top-level document (tests).
    #[doc(hidden)]
    pub fn canvas_bytes(&self) -> u64 {
        self.doc.as_deref().map_or(0, DocumentState::canvas_bytes)
    }

    /// True if a script drew on a canvas of a document of the page since the
    /// last render (ADR 0051 section 6).
    fn canvas_drawn(&self) -> bool {
        self.doc.as_deref().is_some_and(|d| d.canvases.drawn())
            || self.frames.count() > 0
                && self
                    .frames
                    .tree_order()
                    .into_iter()
                    .skip(1)
                    .any(|id| self.doc_of(id).is_some_and(|d| d.canvases.drawn()))
    }

    /// True if a placeholder canvas of a document of the page got a frame
    /// since the last rendering update: the update gives the element the
    /// size of the frame (ADR 0183 section 3).
    pub(super) fn placeholder_sizes_due(&self) -> bool {
        self.doc.as_deref().is_some_and(|d| d.canvases.sizes_due())
            || self.frames.count() > 0
                && self
                    .frames
                    .tree_order()
                    .into_iter()
                    .skip(1)
                    .any(|id| self.doc_of(id).is_some_and(|d| d.canvases.sizes_due()))
    }

    /// Step 1 of the present of the WebGL canvases of the page's documents
    /// (ADR 0060 section 4): the GPU process starts to copy the frames of
    /// the contexts that drew. At the start of a render and at the end of a
    /// rendering update. Nothing in a task (the document is lent).
    pub(super) fn request_canvas_frames(&self) {
        if self.lent {
            return;
        }
        if let Some(doc) = self.doc.as_deref() {
            doc.request_canvas_frames();
        }
        if self.frames.count() > 0 {
            for id in self.frames.tree_order().into_iter().skip(1) {
                if let Some(doc) = self.doc_of(id) {
                    doc.request_canvas_frames();
                }
            }
        }
    }

    /// Gives the images of the page's documents the bitmaps of their
    /// canvases that changed (ADR 0051 section 6), with the frames of their
    /// WebGL canvases. Before the display lists: they take the natural size
    /// of a canvas's image (`object-fit`). Nothing in a task (the document
    /// is lent).
    fn sync_canvas_frames(&mut self) {
        if self.lent {
            return;
        }
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.sync_canvas_images();
        }
        if self.frames.count() > 0 {
            for id in self.frames.tree_order().into_iter().skip(1) {
                if let Some(doc) = self.doc_of_mut(id) {
                    doc.sync_canvas_images();
                }
            }
        }
    }

    /// The inputs of a render now.
    fn frame_record(&self) -> FrameRecord {
        let top = self.doc.as_deref().map(DocumentState::paint_stamp);
        let frames = self
            .frames
            .tree_order()
            .into_iter()
            .skip(1)
            .filter_map(|id| {
                let frame = self.frames.get(id).filter(|f| f.has_box)?;
                let stamp = frame.doc.as_deref().map(DocumentState::paint_stamp);
                Some((id, frame.viewport, stamp))
            })
            .collect();
        FrameRecord { top, frames }
    }

    /// True if the pipeline of a document that a render draws has work
    /// (see [`DocumentState::paint_pending`]).
    fn render_pending(&self) -> bool {
        if self.lent {
            return true;
        }
        if self
            .doc
            .as_deref()
            .is_some_and(DocumentState::paint_pending)
        {
            return true;
        }
        self.frames.tree_order().into_iter().skip(1).any(|id| {
            self.frames
                .get(id)
                .filter(|f| f.has_box)
                .and_then(|f| f.doc.as_deref())
                .is_some_and(DocumentState::paint_pending)
        })
    }

    /// Renders `what` into `target` in strips of `strip_rows` device rows
    /// (see [`crate::document::DocumentState`]); white without a document.
    /// The display lists come first, of the document and of the frame
    /// documents: a frame's viewport comes from the layout of its parent,
    /// so that the first paint shows the frames (ADR 0031 section 4).
    fn render_in_strips(&mut self, target: &mut Pixmap, strip_rows: u32, what: Rendering) {
        self.catch_up_animations();
        self.sync_media_frames();
        self.request_canvas_frames();
        self.sync_canvas_frames();
        let Some((doc, fonts)) = self.parts() else {
            swb_paint::fill(target, swb_style::Rgba::WHITE);
            return;
        };
        doc.update_display_list(fonts);
        self.prepare_frames();
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.render_in_strips(target, strip_rows, what, &mut self.fonts, &self.frames);
        }
    }

    /// The duration of each pipeline stage, the last time it ran.
    pub fn timings(&self) -> StageTimings {
        self.doc
            .as_ref()
            .map_or_else(StageTimings::default, |d| d.timings)
    }

    /// The style and layout runs of the current document (zero without
    /// one).
    pub fn flush_counters(&self) -> FlushCounters {
        self.doc
            .as_ref()
            .map_or_else(FlushCounters::default, |d| d.flushes)
    }

    /// Discards the parsed stylesheets, the styles, the layout and the
    /// display list, so that the next render runs all stages again. For
    /// benchmarks.
    pub fn restart_pipeline(&mut self) {
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.restart_pipeline();
        }
    }

    /// Renders a screenshot: the viewport, or with `full_page` the whole
    /// content height (limited to [`MAX_SCREENSHOT_PIXELS`] device pixels)
    /// from the top of the page, with the layout of the viewport and fixed
    /// and sticky boxes where they are at the current scroll offset (as
    /// Chromium's full-page screenshots). A full page is rasterized in equal strips of
    /// at most the viewport's height or [`MIN_STRIP_PIXELS`], whichever is
    /// more: the rasterizer's budgets (group layers, masks, transform
    /// layers) apply to each strip as to a window.
    pub fn screenshot(&mut self, full_page: bool) -> Result<Pixmap, ScreenshotError> {
        self.settle_media_for_screenshot();
        let (viewport, scale) = (self.view.viewport, self.view.scale);
        let size = if full_page {
            let content = self.content_size();
            // One row less than the limit, so that rounding cannot exceed
            // it.
            let device_width = f64::from((viewport.width * scale).round().max(1.0));
            let max_height =
                (((MAX_SCREENSHOT_PIXELS / device_width).floor() - 1.0) / f64::from(scale)) as f32;
            if content.height > max_height {
                log::warn!(
                    "the page is {} px high; the screenshot shows the first {max_height:.0} px",
                    content.height
                );
            }
            Size::new(viewport.width, content.height.min(max_height).max(1.0))
        } else {
            viewport
        };
        let (w, h) = device_size(size, scale)?;
        // tiny-skia aborts the process when an allocation fails, so the
        // size is checked first (`device_size`).
        let mut pixmap = Pixmap::new(w, h).ok_or(ScreenshotError::TooLarge(w, h))?;
        if size == viewport {
            self.render_viewport(&mut pixmap);
        } else {
            // As in Chromium: the layout keeps the viewport, and the page is
            // drawn from its top with fixed and sticky boxes where they are
            // at the current scroll offset; the viewport does not clip them.
            let min_rows = (MIN_STRIP_PIXELS / f64::from(w)).ceil() as f32;
            let strip_rows = (viewport.height * scale).round().max(min_rows).max(1.0) as u32;
            self.render_in_strips(&mut pixmap, strip_rows, Rendering::Page);
        }
        Ok(pixmap)
    }

    /// Changes the viewport size (CSS px) and scale factor, those of the
    /// window at zoom 1: with a page zoom the document sees the viewport
    /// divided by the zoom and the scale times it (`zoom.rs`).
    pub fn set_viewport(&mut self, viewport: Size, scale: f32) {
        if viewport == self.zoom.base_viewport
            && (scale - self.zoom.base_scale).abs() < f32::EPSILON
        {
            return;
        }
        self.zoom.base_viewport = viewport;
        self.zoom.base_scale = scale;
        self.apply_view();
    }

    /// Changes `prefers-color-scheme` (light by default). The styles are
    /// computed again, and the next frame evaluates the media queries of
    /// scripts.
    pub fn set_color_scheme(&mut self, dark: bool) {
        let scheme = if dark {
            swb_css::ColorScheme::Dark
        } else {
            swb_css::ColorScheme::Light
        };
        if scheme == self.view.color_scheme {
            return;
        }
        self.view.color_scheme = scheme;
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.set_view(self.view);
        }
        self.request_frame();
    }

    /// Shows or hides the overlay scroll indicators of the scroll
    /// containers and the viewport (the GUI shows them; screenshots for
    /// comparisons with Chromium do not).
    pub fn set_scroll_indicators(&mut self, show: bool) {
        self.view.indicators = show;
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.set_view(self.view);
        }
    }
}

/// The largest viewport width or height in CSS px that the front ends
/// accept from users (`--size`, `page.setViewport`).
pub const MAX_VIEWPORT_SIDE: f32 = 16_384.0;

/// The largest scale factor that the front ends accept from users.
pub const MAX_SCALE: f32 = 8.0;

/// A viewport size or scale factor outside the accepted range.
#[derive(Debug, thiserror::Error)]
pub enum ViewportError {
    /// The width or height is not between 1 and [`MAX_VIEWPORT_SIDE`].
    #[error("width and height must be between 1 and {}", MAX_VIEWPORT_SIDE)]
    Size,
    /// The scale factor is 0 or less, or above [`MAX_SCALE`].
    #[error("the scale must be above 0 and at most {}", MAX_SCALE)]
    Scale,
}

/// Checks a viewport size (CSS px) from a user.
pub fn check_viewport_size(size: Size) -> Result<(), ViewportError> {
    let valid = |v: f32| (1.0..=MAX_VIEWPORT_SIDE).contains(&v);
    if valid(size.width) && valid(size.height) {
        Ok(())
    } else {
        Err(ViewportError::Size)
    }
}

/// Checks a scale factor from a user.
pub fn check_scale(scale: f32) -> Result<(), ViewportError> {
    if scale > 0.0 && scale <= MAX_SCALE {
        Ok(())
    } else {
        Err(ViewportError::Scale)
    }
}

/// The largest screenshot in device pixels: 128 Mpx, 512 MiB of RGBA.
pub const MAX_SCREENSHOT_PIXELS: f64 = 128.0 * 1024.0 * 1024.0;

/// The pixels of the strips that a full-page screenshot is split into, if
/// the viewport has fewer (16 Mpx). The rasterizer makes the strips equal,
/// so they can be smaller, but there are no more of them than if they had
/// this size. The rasterizer's budgets have a floor per strip, so the
/// number of strips bounds the total work: the largest screenshot has at
/// most 8 strips.
const MIN_STRIP_PIXELS: f64 = 16.0 * 1024.0 * 1024.0;

/// Why a screenshot failed.
#[derive(Debug, thiserror::Error)]
pub enum ScreenshotError {
    /// The screenshot would be larger than [`MAX_SCREENSHOT_PIXELS`], or
    /// the memory could not be allocated.
    #[error("a {0}x{1} screenshot is too large")]
    TooLarge(u32, u32),
}

/// The size in device pixels of `size` CSS px at a scale factor, if it is
/// within [`MAX_SCREENSHOT_PIXELS`].
pub fn device_size(size: Size, scale: f32) -> Result<(u32, u32), ScreenshotError> {
    let w = (size.width * scale).round().max(1.0);
    let h = (size.height * scale).round().max(1.0);
    if f64::from(w) * f64::from(h) > MAX_SCREENSHOT_PIXELS {
        return Err(ScreenshotError::TooLarge(w as u32, h as u32));
    }
    Ok((w as u32, h as u32))
}
