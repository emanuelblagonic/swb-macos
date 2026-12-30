//! Frame composition (ADR 0040 section 5): the page's pixels, the toolbar
//! and the status bubble, kept between frames.
//!
//! A [`Composer`] holds two pixmaps for one window size and scale:
//!
//! - `page`: the page area, rasterized by `Page::render` when the layers
//!   are new (or the window changed), else by `Page::render_update` when
//!   the page is outdated: then only the damage of the frame is rasterized
//!   into the kept pixels (ADR 0044 section 18);
//! - `chrome`: window-sized, but only the rows of the toolbar and the
//!   rectangle of the status bubble are used.
//!
//! The toolbar is rasterized into `chrome` only when its state changed, the
//! bubble only when its text changed or the page was drawn again. The
//! window's pixels are the rows of `chrome` (toolbar) and of `page`, with
//! the bubble's rectangle of `chrome` over them; [`Composer::write_buffer`]
//! converts them in one pass. When the bubble goes away, the page's pixels
//! under it are in `page` and need no new raster.
//!
//! The composer also keeps the window rows that changed since the window
//! buffer was last written ([`Composer::take_changed_rows`]): the damage of
//! the page, the toolbar's rows, the bubble's old and new rows. A window
//! buffer that still holds the last frame (`gui/screen.rs`) gets
//! only those rows ([`Composer::write_buffer`] with `rows`, ADR 0044 section 19).
//!
//! On macOS the page's pixels come from its thread as a frame (`frame.rs`, ADR 0191).
//! The layers can be textures that the graphics card puts together (`layers.rs`, ADR
//! 0187); then `chrome` holds the toolbar and the bubble over nothing, and `page` is not
//! used.
//!
//! [`compose_window`] is the simple path (headless `--with-chrome`
//! screenshots): fresh pixmaps, the page copied with `draw_pixmap`. The tests
//! compare the two.

#[cfg(any(target_os = "macos", test))]
pub(super) mod layers;

#[cfg(any(not(target_os = "macos"), test))]
use std::time::Instant;

use anyhow::{Context, Result};
use swb_engine::{FontContext, FrameDamage, Page, Pixmap, Size, TextEdit};
use swb_layout::{Point, Rect};
use swb_paint::{DecodedImage, ImageRef, ImageSource, RasterParams, VectorCache};

use super::chrome::Look;
#[cfg(target_os = "macos")]
use super::frame::{PAGE, PageFrame, TextureChange};
use super::overlay::Overlay;
use super::toolbar::{Notice, TOOLBAR_HEIGHT, Toolbar, ToolbarState, zoom_percent};

/// Bytes per pixel in `Pixmap` data (RGBA, 8 bits per channel).
const BYTES_PER_PIXEL: usize = 4;

/// The top byte of a pixel of the window buffer: alpha on macOS, unused in
/// softbuffer's format.
const OPAQUE: u32 = if cfg!(target_os = "macos") {
    0xFF00_0000
} else {
    0
};

/// Extra pixels around the bubble that are copied from the page before the
/// bubble is drawn (anti-aliased edges blend with them).
const BUBBLE_MARGIN: usize = 2;

struct NoImages;

impl ImageSource for NoImages {
    fn image(&self, _image: &ImageRef) -> Option<&DecodedImage> {
        None
    }

    fn vector_cache(&self) -> Option<&VectorCache> {
        None
    }
}

/// What the toolbar's pixels depend on: the one list of the toolbar's
/// inputs, for the layer cache and for the frame key.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ToolbarKey {
    state: ToolbarState,
    address: TextEdit,
    focused: bool,
    look: Look,
}

/// What the browser draws around the page and over it, and the fonts for it.
pub(super) struct Ui<'a> {
    pub(super) toolbar: &'a Toolbar,
    pub(super) state: ToolbarState,
    /// The text of the status bubble.
    pub(super) status: Option<String>,
    pub(super) fonts: &'a mut FontContext,
}

impl<'a> Ui<'a> {
    /// The UI for a page on this thread, with its fonts.
    fn of(page: &'a mut Page, toolbar: &'a Toolbar) -> Ui<'a> {
        Ui {
            toolbar,
            state: toolbar_state(page),
            status: page.hovered_link().map(|url| url.as_str().to_owned()),
            fonts: page.fonts(),
        }
    }
}

impl ToolbarKey {
    /// The inputs of the toolbar.
    pub(super) fn of(state: ToolbarState, toolbar: &Toolbar) -> Self {
        ToolbarKey {
            state,
            address: toolbar.address.clone(),
            focused: toolbar.focused,
            look: toolbar.look.clone(),
        }
    }
}

/// A rectangle of window pixels: columns `x0..x1`, rows `y0..y1`.
#[derive(Clone, Copy, Debug)]
struct PixelRect {
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
}

/// The status bubble in `chrome`.
struct Bubble {
    status: String,
    /// The pixels it covers.
    rect: PixelRect,
}

/// How many times each layer was rasterized (for the tests).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Rasters {
    pub(super) page: u32,
    pub(super) toolbar: u32,
    pub(super) bubble: u32,
    pub(super) notice: u32,
}

/// The kept layers of a window of one size and scale.
pub(super) struct Composer {
    size: (u32, u32),
    scale: f32,
    /// False while a document is fullscreen: the window shows the page only
    /// (ADR 0048 section 10, "The GUI"), the toolbar has no rows.
    toolbar_visible: bool,
    /// Rows of the toolbar (device pixels).
    toolbar_rows: usize,
    /// 1 if the toolbar's edge covers part of the first page row (a scale
    /// for which `TOOLBAR_HEIGHT * scale` is not a whole number of pixels
    /// and rounds down), else 0. That row belongs to `chrome`.
    edge: usize,
    chrome: Pixmap,
    page: Pixmap,
    page_current: bool,
    /// The window is a picture of textures (`layers.rs`).
    layered: bool,
    toolbar_key: Option<ToolbarKey>,
    bubble: Option<Bubble>,
    /// The notice that shows ([`Composer::set_notice`]), the one that its
    /// pixels in `chrome` show, and the pixels of the notice or of the overlay
    /// with the overlay that they show.
    notice_on: Option<Notice>,
    notice_drawn: Option<Notice>,
    notice: Option<PixelRect>,
    overlay: Option<Overlay>,
    pub(super) rasters: Rasters,
    /// What the page raster of the last composition drew (`None`: the page
    /// was not drawn), for the frame log.
    pub(super) damage: Option<FrameDamage>,
    /// The last composition showed a part of the page that is not drawn yet
    /// (`compose_layers`).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "macOS only"))]
    pub(super) gaps: bool,
    /// The window rows that changed since the window buffer was last
    /// written, as ranges (`None`: all of them).
    changed: Option<Vec<std::ops::Range<usize>>>,
}

/// The toolbar's height in device pixels.
pub(super) fn toolbar_rows(scale: f32) -> usize {
    (TOOLBAR_HEIGHT * scale).round() as usize
}

/// The size of a window of `window` CSS px at `scale`, in device pixels.
pub(super) fn device_size(window: Size, scale: f32) -> (u32, u32) {
    (
        (window.width * scale).round() as u32,
        (window.height * scale).round() as u32,
    )
}

impl Composer {
    /// Layers for a window of `size` device pixels at `scale`, with its
    /// toolbar (the window uses [`Composer::with_toolbar`]).
    #[cfg(test)]
    pub(super) fn new(size: (u32, u32), scale: f32) -> Result<Self> {
        Self::with_toolbar(size, scale, true)
    }

    /// Layers for a window of `size` device pixels at `scale`; without the
    /// toolbar (`toolbar_visible` false) the page fills the window.
    pub(super) fn with_toolbar(
        size: (u32, u32),
        scale: f32,
        toolbar_visible: bool,
    ) -> Result<Self> {
        let (width, height) = size;
        let rows = if toolbar_visible {
            toolbar_rows(scale)
        } else {
            0
        };
        let (_, content_h) = page_area(size, scale, toolbar_visible);
        Ok(Composer {
            size,
            scale,
            toolbar_visible,
            toolbar_rows: rows,
            edge: usize::from(toolbar_visible && TOOLBAR_HEIGHT * scale > rows as f32),
            chrome: Pixmap::new(width, height).context("cannot allocate frame")?,
            page: Pixmap::new(width, content_h).context("cannot allocate page")?,
            page_current: false,
            layered: false,
            toolbar_key: None,
            bubble: None,
            notice_on: None,
            notice_drawn: None,
            notice: None,
            overlay: None,
            rasters: Rasters::default(),
            damage: None,
            gaps: false,
            changed: None,
        })
    }

    /// True if these layers are for a window of `size` at `scale`.
    pub(super) fn fits(&self, size: (u32, u32), scale: f32) -> bool {
        self.size == size && self.scale == scale
    }

    /// True if the layers have a toolbar's rows (they are not for a window
    /// that shows a fullscreen page).
    pub(super) fn has_toolbar(&self) -> bool {
        self.toolbar_visible
    }

    /// Shows a notice, or none, from the next composition on (the GUI shows
    /// one for a few seconds after a document enters fullscreen or locks the
    /// pointer).
    pub(super) fn set_notice(&mut self, notice: Option<Notice>) {
        self.notice_on = notice;
    }

    fn width(&self) -> usize {
        self.size.0 as usize
    }

    fn height(&self) -> usize {
        self.size.1 as usize
    }

    /// The rows of the toolbar and of the page row that it covers in part.
    fn chrome_rows(&self) -> usize {
        (self.toolbar_rows + self.edge).min(self.height())
    }

    /// Brings the layers up to date with the page and the toolbar. Returns
    /// the time at which the page raster ended (for the frame log).
    #[cfg(any(not(target_os = "macos"), test))]
    pub(super) fn compose(&mut self, page: &mut Page, toolbar: &Toolbar) -> Instant {
        let page_drawn = !self.page_current || page.frame_outdated();
        self.damage = None;
        if page_drawn {
            // The page's pixels hold its last frame once they were drawn:
            // the next frames draw only their damage. A new composer (a new
            // window size or scale) draws everything; so does the page on
            // the first frame of a document.
            if self.page_current {
                self.damage = Some(page.render_update(&mut self.page));
            } else {
                page.render(&mut self.page);
                self.damage = Some(FrameDamage::full((self.page.width(), self.page.height())));
            }
            self.page_current = true;
            self.rasters.page += 1;
        }
        let rendered = Instant::now();
        self.compose_ui(&mut Ui::of(page, toolbar), page_drawn);
        rendered
    }

    /// [`Composer::compose`] with the frames that the page drew since the last call.
    #[cfg(target_os = "macos")]
    pub(super) fn compose_frames(&mut self, frames: &[PageFrame], ui: &mut Ui<'_>) {
        self.damage = None;
        if !self.page_current {
            self.page.data_mut().fill(0xFF);
            self.page_current = true;
        }
        for frame in frames {
            if frame.size != (self.page.width(), self.page.height()) {
                continue;
            }
            for change in &frame.changes {
                if let TextureChange::Write(PAGE, at, pixels) = change {
                    copy_into(&mut self.page, at, pixels);
                }
            }
            self.damage = Some(frame.damage.clone());
            self.rasters.page += 1;
        }
        self.compose_ui(ui, self.damage.is_some());
    }

    /// The window shows no page until the next frame.
    #[cfg(target_os = "macos")]
    pub(super) fn forget_page(&mut self) {
        self.page_current = false;
        self.changed = None;
    }

    /// Brings the rest of the window up to date. `page_drawn`: the page has new pixels.
    fn compose_ui(&mut self, ui: &mut Ui<'_>, page_drawn: bool) {
        if self.bubble_over_toolbar_changes(ui, page_drawn) {
            self.toolbar_key = None;
        }
        let toolbar_drawn = self.draw_toolbar(ui, page_drawn);
        let (old_bubble, bubbles) = (self.bubble.as_ref().map(|b| b.rect), self.rasters.bubble);
        self.draw_bubble(ui, page_drawn || toolbar_drawn);
        let (old_notice, notices) = (self.notice, self.rasters.notice);
        self.draw_notice(ui, page_drawn || toolbar_drawn);
        // The rows that changed.
        if let Some(damage) = self.damage.clone() {
            if damage.changes_every_row() {
                self.note_changed(self.toolbar_rows..self.height());
            }
            for r in &damage.rects {
                let top = self.toolbar_rows + r.y as usize;
                self.note_changed(top..top + r.height as usize);
            }
        }
        if toolbar_drawn {
            self.note_changed(0..self.chrome_rows());
        }
        let new_bubble = self.bubble.as_ref().map(|b| b.rect);
        if self.rasters.bubble != bubbles
            || old_bubble.map(|r| (r.x1, r.y0)) != new_bubble.map(|r| (r.x1, r.y0))
        {
            for r in [old_bubble, new_bubble].into_iter().flatten() {
                self.note_changed(r.y0..r.y1);
            }
        }
        let new_notice = self.notice;
        if self.rasters.notice != notices || old_notice.is_some() != new_notice.is_some() {
            for r in [old_notice, new_notice].into_iter().flatten() {
                self.note_changed(r.y0..r.y1);
            }
        }
    }

    /// Adds the window rows `rows` to the rows that changed.
    fn note_changed(&mut self, rows: std::ops::Range<usize>) {
        let rows = rows.start.min(self.height())..rows.end.min(self.height());
        if let Some(changed) = &mut self.changed
            && !rows.is_empty()
        {
            changed.push(rows);
        }
    }

    /// The window rows that changed since the last call (merged, in
    /// order), or `None` if all of them may have (new layers); the next
    /// call starts from an empty set.
    pub(super) fn take_changed_rows(&mut self) -> Option<Vec<std::ops::Range<usize>>> {
        let changed = self.changed.replace(Vec::new())?;
        let mut rows = changed;
        rows.sort_by_key(|r| r.start);
        let mut merged: Vec<std::ops::Range<usize>> = Vec::new();
        for r in rows {
            match merged.last_mut() {
                Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
                _ => merged.push(r),
            }
        }
        Some(merged)
    }

    /// True if the bubble that is shown reaches into the toolbar's rows (a
    /// window lower than the toolbar and the bubble) and is about to go
    /// away, change, or be drawn again over a new page: it was drawn over
    /// the toolbar's pixels in `chrome`, so the toolbar must be drawn again
    /// under it first (review of M11 feature 3).
    fn bubble_over_toolbar_changes(&self, ui: &Ui<'_>, page_drawn: bool) -> bool {
        let Some(bubble) = &self.bubble else {
            return false;
        };
        if bubble.rect.y0 >= self.chrome_rows() {
            return false;
        }
        page_drawn || ui.status.as_ref() != Some(&bubble.status)
    }

    /// The row `y` of the window's page area, in the page's pixmap.
    fn page_row(&self, y: usize) -> Option<&[u8]> {
        let row_bytes = self.width() * BYTES_PER_PIXEL;
        let from = y.checked_sub(self.toolbar_rows)? * row_bytes;
        self.page.data().get(from..from + row_bytes)
    }

    /// Rasterizes the toolbar into `chrome` if its state changed (or the
    /// page row under its edge did). Returns true if it did.
    fn draw_toolbar(&mut self, ui: &mut Ui<'_>, page_drawn: bool) -> bool {
        if !self.toolbar_visible {
            return false;
        }
        let key = ToolbarKey::of(ui.state.clone(), ui.toolbar);
        let edge_changed = page_drawn && self.edge > 0;
        if self.toolbar_key.as_ref() == Some(&key) && !edge_changed {
            return false;
        }
        let row_bytes = self.width() * BYTES_PER_PIXEL;
        let chrome_rows = self.chrome_rows();
        // The toolbar draws over transparent pixels (and over the page's
        // first row at its edge), as in a fresh frame.
        let edge_row = self
            .page_row(self.toolbar_rows)
            .filter(|_| !self.layered)
            .map(<[u8]>::to_vec);
        let data = self.chrome.data_mut();
        data[..chrome_rows * row_bytes].fill(0);
        if let Some(row) = edge_row.filter(|_| self.edge > 0) {
            let from = self.toolbar_rows * row_bytes;
            if let Some(dst) = data.get_mut(from..from + row_bytes) {
                dst.copy_from_slice(&row);
            }
        }
        let (css_w, _) = self.css_size();
        let list = ui
            .toolbar
            .display_list(ui.fonts, css_w, self.scale, &key.state);
        self.rasterize(&list, ui.fonts);
        self.toolbar_key = Some(key);
        self.rasters.toolbar += 1;
        true
    }

    /// Draws the status bubble of the hovered link if it is new or if the
    /// layers under it were drawn again (`under_changed`). With no link,
    /// the bubble is gone, and the page's pixels show again at once.
    fn draw_bubble(&mut self, ui: &mut Ui<'_>, under_changed: bool) {
        let Some(status) = &ui.status else {
            self.bubble = None;
            return;
        };
        if !under_changed && self.bubble.as_ref().is_some_and(|b| b.status == *status) {
            return;
        }
        let (css_w, css_h) = self.css_size();
        let (list, rect) = Toolbar::status_list(ui.fonts, status, css_w, css_h, self.scale);
        let pixels = self.pixel_rect(rect, true);
        self.copy_page_under(pixels);
        self.rasterize(&list, ui.fonts);
        self.bubble = Some(Bubble {
            status: status.clone(),
            rect: pixels,
        });
        self.rasters.bubble += 1;
    }

    /// Draws the notice, or else the overlay, if it shows and is new or if the
    /// layers under it were drawn again (`under_changed`). When it ends, the
    /// page's pixels show again at once. The notice sits 16 CSS px below the
    /// top of the page area.
    fn draw_notice(&mut self, ui: &mut Ui<'_>, under_changed: bool) {
        // The notice comes first: it says how to get the cursor or the window back.
        let kind = self.notice_on;
        let overlay = ui
            .toolbar
            .overlay()
            .filter(|_| self.toolbar_visible && kind.is_none());
        let current = self.overlay == overlay && self.notice_drawn == kind;
        if !under_changed && self.notice.is_some() && current {
            return;
        }
        let (css_w, _) = self.css_size();
        let (list, rect) = match (&overlay, kind) {
            (Some(overlay), _) => overlay.display_list(ui.fonts, &ui.toolbar.look, css_w),
            (None, Some(kind)) => {
                let top = if self.toolbar_visible {
                    TOOLBAR_HEIGHT + 16.0
                } else {
                    16.0
                };
                Toolbar::notice_list(ui.fonts, kind, css_w, top)
            }
            (None, None) => {
                self.notice = None;
                self.overlay = None;
                self.notice_drawn = None;
                return;
            }
        };
        let pixels = self.pixel_rect(rect, false);
        self.copy_page_under(pixels);
        self.rasterize(&list, ui.fonts);
        self.overlay = overlay;
        self.notice = Some(pixels);
        self.notice_drawn = kind;
        self.rasters.notice += 1;
    }

    /// The window size in CSS px.
    fn css_size(&self) -> (f32, f32) {
        (
            self.size.0 as f32 / self.scale,
            self.size.1 as f32 / self.scale,
        )
    }

    /// The pixels that a rectangle in CSS px touches, with a margin on each
    /// side. With `from_left_edge` (the status bubble) the pixels run from the
    /// window's left edge and down to its bottom edge.
    fn pixel_rect(&self, rect: Rect, from_left_edge: bool) -> PixelRect {
        let x0 = (rect.x * self.scale).floor().max(0.0) as usize;
        let x1 = ((rect.x + rect.width) * self.scale).ceil().max(0.0) as usize;
        let y0 = (rect.y * self.scale).floor().max(0.0) as usize;
        let y1 = ((rect.y + rect.height) * self.scale).ceil().max(0.0) as usize;
        PixelRect {
            x0: if from_left_edge {
                0
            } else {
                x0.saturating_sub(BUBBLE_MARGIN)
            },
            x1: (x1 + BUBBLE_MARGIN).min(self.width()),
            y0: y0.saturating_sub(BUBBLE_MARGIN),
            y1: if from_left_edge {
                self.height()
            } else {
                (y1 + BUBBLE_MARGIN).min(self.height())
            },
        }
    }

    /// Copies the page's pixels under `rect` into `chrome`, for the rows
    /// that are below the toolbar. For a texture, `rect` gets transparent.
    fn copy_page_under(&mut self, rect: PixelRect) {
        let row_bytes = self.width() * BYTES_PER_PIXEL;
        let from = rect.x0 * BYTES_PER_PIXEL;
        let to = rect.x1 * BYTES_PER_PIXEL;
        if self.layered {
            for y in rect.y0..rect.y1 {
                let row = y * row_bytes + from..y * row_bytes + to;
                if let Some(row) = self.chrome.data_mut().get_mut(row) {
                    row.fill(0);
                }
            }
            return;
        }
        for y in rect.y0.max(self.chrome_rows())..rect.y1 {
            let Some(src) = self.page_row(y).and_then(|row| row.get(from..to)) else {
                continue;
            };
            let src = src.to_vec();
            if let Some(dst) = self
                .chrome
                .data_mut()
                .get_mut(y * row_bytes + from..y * row_bytes + to)
            {
                dst.copy_from_slice(&src);
            }
        }
    }

    /// Rasterizes a display list of the window chrome into `chrome`.
    fn rasterize(&mut self, list: &swb_paint::DisplayList, fonts: &mut FontContext) {
        swb_paint::rasterize(
            list,
            &mut self.chrome,
            RasterParams {
                scroll: Point::default(),
                viewport_scroll: Point::default(),
                scale: self.scale,
            },
            fonts,
            &NoImages,
        );
    }

    /// Calls `put(row, first_column, premultiplied RGBA bytes)` for the
    /// window's pixels: each row, then the bubble's rows again (its
    /// columns), which go over the first.
    fn each_row(&self, mut put: impl FnMut(usize, usize, &[u8])) {
        let row_bytes = self.width() * BYTES_PER_PIXEL;
        let chrome_rows = self.chrome_rows();
        let chrome = self.chrome.data();
        for y in 0..self.height() {
            let row = if y < chrome_rows {
                chrome.get(y * row_bytes..(y + 1) * row_bytes)
            } else {
                self.page_row(y)
            };
            if let Some(row) = row {
                put(y, 0, row);
            }
        }
        let layers = [self.bubble.as_ref().map(|b| b.rect), self.notice];
        for rect in layers.into_iter().flatten() {
            let from = rect.x0 * BYTES_PER_PIXEL;
            let to = rect.x1 * BYTES_PER_PIXEL;
            for y in rect.y0..rect.y1 {
                if let Some(part) = chrome.get(y * row_bytes + from..y * row_bytes + to) {
                    put(y, rect.x0, part);
                }
            }
        }
    }

    /// Converts the window's pixels into the buffer of the screen
    /// (`OPAQUE | 0xRRGGBB`), one pass over the rows. `out` has `stride`
    /// values for each row, at least one per window pixel. With
    /// `rows`, only those window rows: `out` holds the window's pixels of
    /// the last frame in the other rows.
    pub(super) fn write_buffer(
        &self,
        out: &mut [u32],
        stride: usize,
        rows: Option<&[std::ops::Range<usize>]>,
    ) {
        self.each_row(|y, x0, bytes| {
            if rows.is_some_and(|rows| !rows.iter().any(|r| r.contains(&y))) {
                return;
            }
            let (pixels, _) = bytes.as_chunks::<4>();
            let start = y * stride + x0;
            if let Some(dst) = out.get_mut(start..start + pixels.len()) {
                for (dst, src) in dst.iter_mut().zip(pixels) {
                    *dst = OPAQUE
                        | (u32::from(src[0]) << 16)
                        | (u32::from(src[1]) << 8)
                        | u32::from(src[2]);
                }
            }
        });
    }

    /// The window's pixels as a pixmap (for the tests).
    #[cfg(test)]
    pub(super) fn to_pixmap(&self) -> Pixmap {
        let mut pixmap = Pixmap::new(self.size.0, self.size.1).expect("the layers fit");
        let row_bytes = self.width() * BYTES_PER_PIXEL;
        let data = pixmap.data_mut();
        self.each_row(|y, x0, bytes| {
            let from = y * row_bytes + x0 * BYTES_PER_PIXEL;
            data[from..from + bytes.len()].copy_from_slice(bytes);
        });
        pixmap
    }
}

/// Copies `pixels`, the rows of `at` without space between them.
#[cfg(target_os = "macos")]
fn copy_into(target: &mut Pixmap, at: &swb_paint::PixelRect, pixels: &[u8]) {
    let stride = target.width() as usize * BYTES_PER_PIXEL;
    let row = at.width as usize * BYTES_PER_PIXEL;
    let first = at.y as usize * stride + at.x as usize * BYTES_PER_PIXEL;
    let rows = pixels.chunks_exact(row.max(1)).enumerate();
    for (y, pixels) in rows {
        let from = first + y * stride;
        if let Some(target) = target.data_mut().get_mut(from..from + row) {
            target.copy_from_slice(pixels);
        }
    }
}

/// The toolbar's view of the page's state.
fn toolbar_state(page: &Page) -> ToolbarState {
    ToolbarState {
        can_go_back: page.can_go_back(),
        can_go_forward: page.can_go_forward(),
        loading: page.is_loading(),
        javascript: page.javascript(),
        javascript_allowed: page.javascript_available(),
        zoom_percent: zoom_percent(page.zoom()),
    }
}

/// Renders a whole window frame the simple way: fresh pixmaps, the page
/// below the toolbar copied with `draw_pixmap`, then the toolbar and the
/// status bubble. Sizes are in device pixels.
pub(super) fn compose_window(
    page: &mut Page,
    toolbar: &Toolbar,
    size: (u32, u32),
    scale: f32,
) -> Result<Pixmap> {
    let (width, height) = page_area(size, scale, true);
    let mut content = Pixmap::new(width, height).context("cannot allocate page")?;
    page.render_viewport(&mut content);
    let ui = &mut Ui::of(page, toolbar);
    compose_picture(&content, ui, size, scale)
}

/// The size of the page area in a window of this size, with the toolbar or without, in
/// device pixels.
pub(super) fn page_area(
    (width, height): (u32, u32),
    scale: f32,
    toolbar_visible: bool,
) -> (u32, u32) {
    let rows = if toolbar_visible {
        toolbar_rows(scale)
    } else {
        0
    };
    (width, height.saturating_sub(rows as u32).max(1))
}

/// [`compose_window`] with the pixels of the page.
pub(super) fn compose_picture(
    content: &Pixmap,
    ui: &mut Ui<'_>,
    (width, height): (u32, u32),
    scale: f32,
) -> Result<Pixmap> {
    let mut frame = Pixmap::new(width, height).context("cannot allocate frame")?;
    let toolbar_px = toolbar_rows(scale) as u32;
    frame.draw_pixmap(
        0,
        toolbar_px as i32,
        content.as_ref(),
        &tiny_skia::PixmapPaint::default(),
        tiny_skia::Transform::identity(),
        None,
    );
    let css_width = width as f32 / scale;
    let css_height = height as f32 / scale;
    let toolbar = ui.toolbar;
    let mut lists = vec![toolbar.display_list(ui.fonts, css_width, scale, &ui.state)];
    if let Some(status) = &ui.status {
        lists.push(Toolbar::status_list(ui.fonts, status, css_width, css_height, scale).0);
    }
    if let Some(overlay) = toolbar.overlay() {
        lists.push(overlay.display_list(ui.fonts, &toolbar.look, css_width).0);
    }
    for list in &lists {
        swb_paint::rasterize(
            list,
            &mut frame,
            RasterParams {
                scroll: Point::default(),
                viewport_scroll: Point::default(),
                scale,
            },
            ui.fonts,
            &NoImages,
        );
    }
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use swb_engine::{PageConfig, Url};

    use super::super::frame::{PageFrame, Painter, Target};
    use super::layers::PageTextures;
    use super::*;

    const HTML: &str = "<!doctype html><style>body{margin:0;font:16px sans-serif}\
        a{display:block;height:80px;background:#9cf}</style>\
        <a href='https://example.test/target'>link</a><p>text</p>";

    /// A page for `HTML` in a window of `window` CSS px at `scale`, with
    /// the toolbar that the window starts with.
    fn with_window(window: Size, scale: f32, test: impl FnOnce(&mut Page, &mut Toolbar) + Send) {
        with_page(HTML, window, scale, test);
    }

    /// A page for `html` in a window of `window` CSS px at `scale`, with
    /// the toolbar that the window starts with.
    fn with_page(
        html: &str,
        window: Size,
        scale: f32,
        test: impl FnOnce(&mut Page, &mut Toolbar) + Send,
    ) {
        // One file per call: tests run in parallel, and a test removes its
        // file at the end (a name per scale let one test remove the file
        // of another before it loaded).
        static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("swb-compose-{}-{call}.html", std::process::id()));
        std::fs::write(&path, html).expect("the temporary directory is writable");
        let url = Url::from_file_path(&path).expect("an absolute path");
        crate::stack::on_page_thread(|| {
            let config = PageConfig {
                fetcher: Arc::new(swb_net::NetworkFetcher::new()),
                notify: Arc::new(|| {}),
                network_threads: 1,
                scripts_allowed: false,
            };
            let mut page = Page::new(config, FontContext::for_tests(), window, scale);
            page.set_scroll_indicators(true);
            page.set_viewport(
                Size::new(window.width, window.height - TOOLBAR_HEIGHT),
                scale,
            );
            page.navigate(url);
            assert!(page.wait_until_loaded(Duration::from_secs(10)));
            let mut toolbar = Toolbar::default();
            toolbar.address.set_text("https://example.test/");
            test(&mut page, &mut toolbar);
        })
        .expect("the page thread runs");
        std::fs::remove_file(&path).ok();
    }

    /// Composes a frame and checks that it equals the simple path's.
    fn compose_and_check(composer: &mut Composer, page: &mut Page, toolbar: &Toolbar) {
        composer.compose(page, toolbar);
        let reference = compose_window(page, toolbar, composer.size, composer.scale)
            .expect("the reference frame fits");
        let frame = composer.to_pixmap();
        assert!(frame.data() == reference.data(), "the frames differ");
        // The buffer conversion gives the same pixels.
        let mut buffer = vec![0xDEAD_BEEF_u32; frame.width() as usize * frame.height() as usize];
        composer.write_buffer(&mut buffer, composer.width(), None);
        let converted: Vec<u32> = reference
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| OPAQUE | (u32::from(p[0]) << 16) | (u32::from(p[1]) << 8) | u32::from(p[2]))
            .collect();
        assert!(buffer == converted, "the buffers differ");
        // A window buffer kept from the last frame and given only the rows
        // that changed (as the GUI does with a buffer of age 1) holds the
        // same pixels.
        thread_local! {
            static KEPT: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        let changed = composer.take_changed_rows();
        KEPT.with(|kept| {
            let mut kept = kept.borrow_mut();
            match changed {
                Some(rows) if kept.len() == buffer.len() => {
                    composer.write_buffer(&mut kept, composer.width(), Some(&rows));
                }
                _ => {
                    *kept = vec![0xDEAD_BEEF_u32; buffer.len()];
                    composer.write_buffer(&mut kept, composer.width(), None);
                }
            }
            assert!(*kept == converted, "the kept buffer differs");
        });
    }

    /// The window as a picture of textures against the simple path: the page has
    /// a fixed bar, a blurred backdrop, a turned box and rounded clips. The
    /// toolbar, a notice, the bubble, scrolls and a page without layers change.
    #[test]
    fn a_window_of_textures_looks_like_the_simple_path() {
        use swb_paint::scene::software::Software;
        window_of_textures(|| {
            let mut software = Software::default();
            Box::new(move |composer, page, (frames, scroll), ui| {
                let picture = composer.compose_layers(page, &mut software, (frames, scroll), ui);
                software.draw(&picture).expect("a picture")
            })
        });
    }

    /// The same on the graphics card.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_window_on_the_graphics_card_looks_like_the_simple_path() {
        use crate::gui::card::{Card, frame_of};
        window_of_textures(|| {
            let mut card = swb_macos::Compositor::offscreen().expect("a graphics card");
            Box::new(move |composer, page, (frames, scroll), ui| {
                let mut textures = Card(&mut card);
                let picture = composer.compose_layers(page, &mut textures, (frames, scroll), ui);
                let pixels = card.pixels(&frame_of(&picture)).expect("a frame");
                let size = tiny_skia::IntSize::from_wh(picture.size.0, picture.size.1);
                Pixmap::from_vec(pixels, size.expect("a size")).expect("all pixels")
            })
        });
    }

    type Draw = dyn FnMut(
        &mut Composer,
        &mut PageTextures,
        (Vec<PageFrame>, Option<Point>),
        &mut Ui<'_>,
    ) -> Pixmap;

    /// Checks the frames of a function that `new_draw` makes on the thread of the
    /// page.
    fn window_of_textures(new_draw: impl FnOnce() -> Box<Draw> + Send) {
        let html = "<!doctype html><style>body{margin:0;font:16px sans-serif;height:2000px}\
            .bar{position:fixed;top:0;left:0;right:0;height:50px;background:#fffa;\
            backdrop-filter:blur(6px)}\
            a{display:block;height:80px;margin:70px 20px;background:linear-gradient(red,blue)}\
            .turned{width:90px;height:60px;background:#393;transform:rotate(20deg);\
            will-change:transform;margin:40px}\
            .round{width:200px;height:90px;border-radius:30px;overflow:hidden;background:#fc9}\
            .plain #x{mix-blend-mode:multiply}</style><div class=bar>Bar</div>\
            <a href='https://example.test/t'>link</a><div class=round><div class=turned>\
            text</div></div><p id=x>paragraph</p>";
        let window = Size::new(400.0, 300.0);
        let scale = 2.0;
        with_page(html, window, scale, |page, toolbar| {
            let mut draw = new_draw();
            let size = device_size(window, scale);
            let mut textures = PageTextures::default();
            let mut painter = Painter::default();
            let target = Target {
                size: page_area(size, scale, true),
                layered: true,
                max_side: 8192,
            };
            let mut first = true;
            let mut composer = Composer::new(size, scale).expect("a small window");
            let mut check = |what: &str, composer: &mut Composer, page: &mut Page, toolbar: &_| {
                let outdated = std::mem::take(&mut first) || page.frame_outdated();
                let frame = outdated.then(|| painter.draw(page, target, 1));
                let frames = (frame.into_iter().collect(), None);
                let got = draw(composer, &mut textures, frames, &mut Ui::of(page, toolbar));
                let mut want =
                    compose_window(page, toolbar, size, scale).expect("the reference frame fits");
                if let Some(rect) = composer.notice {
                    copy_rect(&got, &mut want, rect);
                }
                let strange = strange(&got, &want);
                assert!(strange <= 40, "{what}: {strange} pixels");
            };
            check("first", &mut composer, page, toolbar);
            assert_eq!(composer.rasters, rasters(1, 1, 0));
            check("again", &mut composer, page, toolbar);
            assert_eq!(composer.rasters, rasters(1, 1, 0));
            page.mouse_move(40.0, 100.0);
            assert!(page.hovered_link().is_some());
            check("bubble", &mut composer, page, toolbar);
            assert_eq!(composer.rasters, rasters(1, 1, 1));
            toolbar.address.set_text("https://example.test/typed");
            check("address", &mut composer, page, toolbar);
            assert_eq!(composer.rasters, rasters(1, 2, 1));
            for by in [30.0, 45.0, 400.0, -200.0] {
                page.wheel(20.0, 250.0, 0.0, by);
                check("scroll", &mut composer, page, toolbar);
            }
            composer.set_notice(Some(Notice::PointerLock));
            check("notice", &mut composer, page, toolbar);
            composer.set_notice(None);
            // Another window: the textures of the page stay.
            let mut composer = Composer::new(size, scale).expect("a small window");
            check("a new composer", &mut composer, page, toolbar);
            page.mouse_leave();
            check("no bubble", &mut composer, page, toolbar);
            // The window scrolls, the page follows.
            let mut frames = vec![painter.draw(page, target, 1)];
            while let Some(ahead) = painter.draw_ahead(page, target, 1) {
                frames.push(ahead);
            }
            let from = page.scroll_position();
            for (by, gaps) in [(-90.0, false), (-100_000.0, false), (100_000.0, true)] {
                let moving = frames.last().and_then(|f: &PageFrame| f.moving.clone());
                let moving = moving.expect("layers");
                let (document, to) = (moving.document(), moving.scrolled(from, (0.0, by)));
                let taken = std::mem::take(&mut frames);
                let ui = &mut Ui::of(page, toolbar);
                let got = draw(&mut composer, &mut textures, (taken, Some(to)), ui);
                assert_eq!(composer.gaps, gaps, "by {by}");
                page.wheel_moved(document, None, (0.0, 0.0), (0.0, to.y - from.y));
                assert_eq!(page.scroll_position(), to);
                let want = compose_window(page, toolbar, size, scale).expect("the frame fits");
                let strange = strange(&got, &want);
                // The page is white at its end, as its canvas.
                assert!(strange <= 40, "the window by {by}: {strange} pixels");
                frames.push(painter.draw(page, target, 1));
                page.wheel_moved(document, None, (0.0, 0.0), (0.0, from.y - to.y));
                frames.push(painter.draw(page, target, 1));
            }
        });
    }

    fn copy_rect(from: &Pixmap, to: &mut Pixmap, rect: PixelRect) {
        let row = from.width() as usize * BYTES_PER_PIXEL;
        for y in rect.y0..rect.y1 {
            let part = y * row + rect.x0 * BYTES_PER_PIXEL..y * row + rect.x1 * BYTES_PER_PIXEL;
            to.data_mut()[part.clone()].copy_from_slice(&from.data()[part]);
        }
    }

    /// The pixels of `got` that are far from every pixel of `want` around them:
    /// a layer that is turned or moved by a part of a pixel has other edges.
    fn strange(got: &Pixmap, want: &Pixmap) -> usize {
        let (width, height) = (want.width() as usize, want.height() as usize);
        assert_eq!((got.width(), got.height()), (want.width(), want.height()));
        let px = want.data().as_chunks::<4>().0;
        let is_strange = |(i, p): (usize, &[u8; 4])| {
            let (x, y) = (i % width, i / width);
            let near = (y.saturating_sub(1)..(y + 2).min(height))
                .flat_map(|y| (x.saturating_sub(1)..(x + 2).min(width)).map(move |x| (x, y)));
            let near: Vec<&[u8; 4]> = near.map(|(x, y)| &px[y * width + x]).collect();
            (0..4).any(|c| {
                let low = near.iter().map(|p| p[c]).min().unwrap_or(0);
                let high = near.iter().map(|p| p[c]).max().unwrap_or(255);
                p[c] < low.saturating_sub(24) || p[c] > high.saturating_add(24)
            })
        };
        let got = got.data().as_chunks::<4>().0;
        got.iter().enumerate().filter(|p| is_strange(*p)).count()
    }

    /// A zoom draws the page at the page scale below a toolbar of the same
    /// rows, and the toolbar shows the percent button (ADR 0063 section 6).
    #[test]
    fn a_zoom_changes_the_page_and_adds_the_button_under_the_same_toolbar() {
        let window = Size::new(400.0, 300.0);
        with_window(window, 1.0, |page, toolbar| {
            page.set_viewport(Size::new(400.0, 300.0 - TOOLBAR_HEIGHT), 1.0);
            let mut composer = Composer::new((400, 300), 1.0).expect("a small window");
            composer.compose(page, toolbar);
            let plain = composer.to_pixmap();
            let first = composer.rasters;
            page.set_zoom(2.0);
            composer.compose(page, toolbar);
            let zoomed = composer.to_pixmap();
            assert_eq!(composer.rasters.page, first.page + 1);
            assert_eq!(composer.rasters.toolbar, first.toolbar + 1);
            // The link's box: 80 CSS px high at zoom 1, 160 device px at 200 %.
            let rows = TOOLBAR_HEIGHT as u32;
            let blue = |pixmap: &Pixmap, y: u32| {
                let p = pixmap.pixel(10, y).expect("inside the window");
                [p.red(), p.green(), p.blue()]
            };
            assert_eq!(blue(&plain, rows + 79), [0x99, 0xCC, 0xFF]);
            assert_ne!(blue(&plain, rows + 81), [0x99, 0xCC, 0xFF]);
            assert_eq!(blue(&zoomed, rows + 159), [0x99, 0xCC, 0xFF]);
            assert_ne!(blue(&zoomed, rows + 161), [0x99, 0xCC, 0xFF]);
            if crate::gui::BROWSER_UI {
                return;
            }
            // The toolbar's rows keep their height: its line is at row 39.
            let line = |pixmap: &Pixmap| {
                let p = pixmap.pixel(200, 39).expect("inside the window");
                [p.red(), p.green(), p.blue()]
            };
            assert_eq!(line(&plain), line(&zoomed));
            assert_eq!(line(&zoomed), [0xC8, 0xC8, 0xC8]);
            // The button's gray at the right end of the field, only when zoomed.
            let button = |pixmap: &Pixmap| {
                let p = pixmap.pixel(400 - 58 + 6, 20).expect("inside the window");
                p.red()
            };
            assert_eq!(button(&plain), 0xFF);
            assert_eq!(button(&zoomed), 0xE6);
        });
    }

    fn rasters(page: u32, toolbar: u32, bubble: u32) -> Rasters {
        Rasters {
            page,
            toolbar,
            bubble,
            notice: 0,
        }
    }

    /// The fullscreen window (no toolbar rows) shows the notice "Press Esc
    /// to exit full screen" centered near the top while it is on, over the
    /// page, and the page's pixels come back when it ends; a frame that
    /// changes nothing draws it no more than once.
    #[test]
    fn the_fullscreen_notice_shows_and_goes_away() {
        let window = Size::new(400.0, 300.0);
        with_window(window, 1.0, |page, toolbar| {
            page.set_viewport(window, 1.0);
            let mut composer =
                Composer::with_toolbar((400, 300), 1.0, false).expect("a small window");
            assert!(!composer.has_toolbar());
            composer.compose(page, toolbar);
            let plain = composer.to_pixmap();
            assert!(composer.notice.is_none());
            // The first call starts the record of the rows that change.
            assert!(composer.take_changed_rows().is_none());

            composer.set_notice(Some(Notice::Fullscreen));
            composer.compose(page, toolbar);
            assert_eq!(composer.rasters.notice, 1);
            let rect = composer.notice.expect("the notice");
            let rows = composer.take_changed_rows().expect("rows");
            assert!(
                rows.iter().any(|r| r.start <= rect.y0 && r.end >= rect.y1),
                "{rows:?}"
            );
            // Centered, near the top, dark.
            assert!(
                (rect.x0 + rect.x1).abs_diff(400) <= 4,
                "{} {}",
                rect.x0,
                rect.x1
            );
            assert!(rect.y1 < 60, "{}", rect.y1);
            let shown = composer.to_pixmap();
            let (x, y) = (rect.x0 as u32 + 10, 32);
            let at = |pixmap: &Pixmap| {
                let p = pixmap.pixel(x, y).expect("inside the window");
                [p.red(), p.green(), p.blue()]
            };
            assert_eq!(at(&shown), [0x20, 0x21, 0x24]);
            assert_ne!(at(&plain), [0x20, 0x21, 0x24]);

            // Nothing changed: the notice is not drawn again.
            composer.compose(page, toolbar);
            assert_eq!(composer.rasters.notice, 1);

            // After the 4 s: the page's pixels are back, with no raster of
            // the page.
            composer.set_notice(None);
            composer.compose(page, toolbar);
            assert!(composer.notice.is_none());
            assert_eq!(composer.rasters.page, 1);
            assert!(
                composer.to_pixmap().data() == plain.data(),
                "the page's pixels differ"
            );
        });
    }

    /// The pointer lock's notice sits below the toolbar (it must not cover
    /// the address field), a change of the notice draws it again, and the
    /// page's pixels come back when it ends.
    #[test]
    fn the_pointer_lock_notice_sits_below_the_toolbar() {
        let window = Size::new(400.0, 300.0);
        with_window(window, 1.0, |page, toolbar| {
            page.set_viewport(Size::new(400.0, 260.0), 1.0);
            let mut composer = Composer::with_toolbar((400, 300), 1.0, true).expect("a window");
            composer.compose(page, toolbar);
            let plain = composer.to_pixmap();
            composer.set_notice(Some(Notice::PointerLock));
            composer.compose(page, toolbar);
            assert_eq!(composer.rasters.notice, 1);
            let rect = composer.notice.expect("the notice");
            assert!(rect.y0 >= 40, "{}", rect.y0);
            let toolbar_rows = 40 * 400 * 4;
            assert!(
                composer.to_pixmap().data()[..toolbar_rows] == plain.data()[..toolbar_rows],
                "the toolbar's pixels differ"
            );
            // Another notice is drawn again.
            composer.set_notice(Some(Notice::Fullscreen));
            composer.compose(page, toolbar);
            assert_eq!(composer.rasters.notice, 2);
            composer.set_notice(None);
            composer.compose(page, toolbar);
            assert!(composer.notice.is_none());
            assert_eq!(composer.to_pixmap().data(), plain.data());
        });
    }

    /// The first frame, a toolbar change, a hovered link that appears and
    /// goes away, and frames that change nothing.
    fn toolbar_and_bubble(scale: f32) {
        let window = Size::new(400.0, 300.0);
        with_window(window, scale, |page, toolbar| {
            let mut composer =
                Composer::new(device_size(window, scale), scale).expect("a small window");
            compose_and_check(&mut composer, page, toolbar);
            assert_eq!(composer.rasters, rasters(1, 1, 0));

            // Nothing changed: no raster.
            compose_and_check(&mut composer, page, toolbar);
            assert_eq!(composer.rasters, rasters(1, 1, 0));

            // The address field only: the toolbar, not the page.
            toolbar.focused = true;
            toolbar.address.set_text("https://example.test/typed");
            toolbar.address.select_all();
            compose_and_check(&mut composer, page, toolbar);
            assert_eq!(composer.rasters, rasters(1, 2, 0));

            // A hovered link: the bubble over the page's pixels, the page
            // and the toolbar kept (the link changes no pixel of the page).
            page.mouse_move(20.0, 20.0);
            assert!(page.hovered_link().is_some());
            assert!(!page.frame_outdated(), "the link is not a page input");
            compose_and_check(&mut composer, page, toolbar);
            assert_eq!(composer.rasters, rasters(1, 2, 1));
            assert!(composer.bubble.is_some());
            compose_and_check(&mut composer, page, toolbar);
            assert_eq!(composer.rasters, rasters(1, 2, 1), "the same bubble");

            // The bubble goes away: the page's pixels come back, with no
            // raster of the page, the toolbar or the bubble.
            page.mouse_move(20.0, 200.0);
            assert!(page.hovered_link().is_none());
            compose_and_check(&mut composer, page, toolbar);
            assert_eq!(composer.rasters, rasters(1, 2, 1));
            assert!(composer.bubble.is_none());

            // A change of the page draws the page again; a bubble that is
            // shown is drawn again over the new pixels.
            page.mouse_move(20.0, 20.0);
            compose_and_check(&mut composer, page, toolbar);
            assert_eq!(composer.rasters, rasters(1, 2, 2));
            page.set_viewport(Size::new(window.width, window.height - 41.0), scale);
            assert!(page.frame_outdated());
            compose_and_check(&mut composer, page, toolbar);
            assert_eq!(composer.rasters.page, 2);
            assert_eq!(composer.rasters.bubble, 3);
        });
    }

    #[test]
    fn a_kept_window_buffer_gets_the_rows_that_changed() {
        let html = "<!doctype html><style>body{margin:0;font:16px sans-serif}\
            a{display:block;height:40px;margin-top:100px;background:#9cf}\
            a:hover{background:#fc9}</style><a href='https://example.test/t'>link</a>\
            <div style='height:2000px'></div>";
        let window = Size::new(400.0, 300.0);
        with_page(html, window, 1.0, |page, toolbar| {
            let mut composer =
                Composer::new(device_size(window, 1.0), 1.0).expect("a small window");
            compose_and_check(&mut composer, page, toolbar);
            // The hover: the link's rows (with the bubble's).
            page.mouse_move(20.0, 120.0);
            composer.compose(page, toolbar);
            let rows = composer.changed.clone().expect("rows");
            let top = composer.toolbar_rows + 100;
            assert!(
                rows.iter().any(|r| r.start <= top && r.end >= top + 40),
                "{rows:?}"
            );
            assert!(
                !rows
                    .iter()
                    .any(|r| r.contains(&(composer.toolbar_rows + 60)))
            );
            compose_and_check(&mut composer, page, toolbar);
            page.mouse_move(20.0, 250.0);
            compose_and_check(&mut composer, page, toolbar);
            page.wheel(20.0, 250.0, 0.0, 30.0);
            compose_and_check(&mut composer, page, toolbar);
        });
    }

    #[test]
    fn toolbar_and_bubble_frames_equal_full_frames() {
        toolbar_and_bubble(1.0);
    }

    #[test]
    fn toolbar_and_bubble_at_a_scale_with_an_edge_row() {
        // 40 * 41/32 = 51.25 px (macOS: 82 * 41/32 = 105.06 px): the toolbar
        // covers a part of the page's first row.
        let scale = 1.28125;
        assert!((toolbar_rows(scale) as f32) < TOOLBAR_HEIGHT * scale);
        toolbar_and_bubble(scale);
    }

    #[test]
    fn toolbar_and_bubble_at_a_scale_of_two() {
        toolbar_and_bubble(2.0);
    }

    #[test]
    fn a_new_size_or_scale_makes_new_layers() {
        let window = Size::new(400.0, 300.0);
        with_window(window, 1.0, |page, toolbar| {
            let mut composer = Composer::new((400, 300), 1.0).expect("a small window");
            assert!(composer.fits((400, 300), 1.0));
            assert!(!composer.fits((401, 300), 1.0));
            assert!(!composer.fits((400, 300), 2.0));
            compose_and_check(&mut composer, page, toolbar);

            // A resize: the page's viewport changes, so the page draws.
            page.set_viewport(Size::new(500.0, 200.0), 1.0);
            let mut composer = Composer::new((500, 240), 1.0).expect("a small window");
            compose_and_check(&mut composer, page, toolbar);
            assert_eq!(composer.rasters, rasters(1, 1, 0));

            // A scale change.
            page.set_viewport(Size::new(500.0, 200.0), 1.5);
            let mut composer = Composer::new((750, 360), 1.5).expect("a small window");
            compose_and_check(&mut composer, page, toolbar);
            assert_eq!(composer.rasters, rasters(1, 1, 0));
        });
    }

    #[test]
    fn a_bubble_over_the_toolbar_goes_away_with_its_pixels() {
        // A window of 41 px: the bubble at its bottom reaches into the
        // toolbar's rows (found in the review: it stayed on the toolbar).
        let window = Size::new(200.0, 41.0);
        with_window(window, 1.0, |page, toolbar| {
            let mut composer = Composer::new((200, 41), 1.0).expect("a small window");
            compose_and_check(&mut composer, page, toolbar);
            page.mouse_move(20.0, 0.5);
            assert!(page.hovered_link().is_some());
            compose_and_check(&mut composer, page, toolbar);
            assert!(composer.bubble.is_some());
            // Drawn again over a new page: not over its own old pixels.
            page.set_viewport(Size::new(200.0, 2.0), 1.0);
            compose_and_check(&mut composer, page, toolbar);
            // Gone.
            page.mouse_leave();
            assert!(page.hovered_link().is_none());
            compose_and_check(&mut composer, page, toolbar);
            assert!(composer.bubble.is_none());
        });
    }

    #[test]
    fn a_window_lower_than_the_toolbar_does_not_panic() {
        let window = Size::new(100.0, 300.0);
        with_window(window, 1.0, |page, toolbar| {
            for height in [1, 20, 40, 41, 62] {
                let mut composer = Composer::new((100, height), 1.0).expect("a small window");
                page.mouse_move(20.0, 20.0);
                composer.compose(page, toolbar);
                let mut buffer = vec![0; 100 * height as usize];
                composer.write_buffer(&mut buffer, composer.width(), None);
            }
        });
    }
}
