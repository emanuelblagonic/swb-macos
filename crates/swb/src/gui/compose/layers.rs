//! The window as a picture of textures (ADR 0187): the layers of the page, and
//! one texture each for the toolbar, the status bubble and the notice. The
//! graphics card puts them together, so a frame draws only what is new in one of
//! them.
//!
//! The pixels of the toolbar, the bubble and the notice are drawn into `chrome`
//! as in the other composition, but over nothing, and copied into their texture
//! at once. So they do not depend on the page below them.
//!
//! A page that cannot be divided into layers is one texture: the kept pixels of
//! the other composition, of which a frame writes the damage.

use std::ops::Range;
use std::time::Instant;

use swb_engine::{Page, PageLayers};
use swb_layout::{Matrix, Rect};
use swb_paint::scene::{Picture, PictureClip, Quad, Step, TextureId, Textures};

use super::{BYTES_PER_PIXEL, Composer, FrameDamage, PixelRect, Toolbar};

/// The page as one texture.
const PAGE: TextureId = PageLayers::NAMES;
const TOOLBAR: TextureId = PAGE + 1;
const BUBBLE: TextureId = PAGE + 2;
const NOTICE: TextureId = PAGE + 3;

/// What stays between frames besides the pixels of the [`Composer`]: it lives as
/// long as the textures, also when the window gets another size or tab.
#[derive(Debug, Default)]
pub(in crate::gui) struct Layers {
    page: PageLayers,
    /// The page in the last frame, in px of the window.
    steps: Vec<Step>,
    /// The size of the texture of the page, while it is one.
    whole: Option<(u32, u32)>,
}

impl Composer {
    /// Brings the textures up to date with the page and the toolbar. Returns
    /// the picture of the window, and the time at which the page was drawn (for
    /// the frame log).
    pub(in crate::gui) fn compose_layers(
        &mut self,
        layers: &mut Layers,
        textures: &mut dyn Textures,
        page: &mut Page,
        toolbar: &Toolbar,
    ) -> (Picture, Instant) {
        self.layered = true;
        let page_drawn = !self.page_current || page.frame_outdated();
        self.damage = None;
        if page_drawn {
            layers.steps = self.draw_page_layers(layers, textures, page);
            self.page_current = true;
            self.rasters.page += 1;
        }
        let rendered = Instant::now();
        let before = self.rasters;
        self.draw_toolbar(page, toolbar, false);
        if self.rasters.toolbar != before.toolbar {
            self.copy_chrome(TOOLBAR, self.toolbar_rect(), textures);
        }
        self.draw_bubble(page, false);
        if self.rasters.bubble != before.bubble
            && let Some(bubble) = &self.bubble
        {
            self.copy_chrome(BUBBLE, bubble.rect, textures);
        }
        self.draw_notice(page, toolbar, false);
        if self.rasters.notice != before.notice
            && let Some(notice) = self.notice
        {
            self.copy_chrome(NOTICE, notice, textures);
        }
        let mut steps = layers.steps.clone();
        let toolbar = self.toolbar_visible.then(|| self.toolbar_rect());
        let bubble = self.bubble.as_ref().map(|b| b.rect);
        let over = [(TOOLBAR, toolbar), (BUBBLE, bubble), (NOTICE, self.notice)];
        for (texture, rect) in over {
            steps.extend(rect.map(|rect| self.quad(texture, rect)));
        }
        let size = self.size;
        (Picture { size, steps }, rendered)
    }

    /// The rows of `chrome` that the toolbar is drawn into.
    fn toolbar_rect(&self) -> PixelRect {
        PixelRect {
            x0: 0,
            x1: self.width(),
            y0: 0,
            y1: self.chrome_rows(),
        }
    }

    /// A texture with the pixels of `rect`, where they are in the window.
    fn quad(&self, texture: TextureId, rect: PixelRect) -> Step {
        let (width, height) = (rect.x1 - rect.x0, rect.y1 - rect.y0);
        Step::Quad(Quad {
            texture,
            source: Rect::new(0.0, 0.0, width as f32, height as f32),
            matrix: Matrix::translate(rect.x0 as f32, rect.y0 as f32),
            opacity: 1.0,
            clip: PictureClip {
                rect: self.window(0),
                rounded: Vec::new(),
            },
        })
    }

    /// The window below the row `top`.
    fn window(&self, top: usize) -> Rect {
        let height = self.height().saturating_sub(top);
        Rect::new(0.0, top as f32, self.width() as f32, height as f32)
    }

    /// Makes `texture` anew with the pixels `rect` of `chrome`.
    fn copy_chrome(&self, texture: TextureId, rect: PixelRect, textures: &mut dyn Textures) {
        let (width, height) = ((rect.x1 - rect.x0) as u32, (rect.y1 - rect.y0) as u32);
        if width == 0 || height == 0 || !textures.create(texture, width, height) {
            return;
        }
        let stride = self.width() * BYTES_PER_PIXEL;
        let first = rect.y0 * stride + rect.x0 * BYTES_PER_PIXEL;
        if let Some(pixels) = self.chrome.data().get(first..) {
            let whole = swb_paint::PixelRect::from_edges(0, 0, width, height);
            textures.write(texture, whole, pixels, stride);
        }
    }

    /// Draws the page's frame. Returns its steps, in px of the window.
    fn draw_page_layers(
        &mut self,
        layers: &mut Layers,
        textures: &mut dyn Textures,
        page: &mut Page,
    ) -> Vec<Step> {
        let size = (self.page.width(), self.page.height());
        let Some(picture) = page.render_layers(&mut layers.page, size, textures) else {
            return self.draw_whole_page(layers, textures, page);
        };
        if layers.whole.take().is_some() {
            textures.remove(PAGE);
        }
        self.damage = Some(FrameDamage::layers(size, layers.page.stats().drawn));
        let area = self.window(self.toolbar_rows);
        let steps = picture.steps.into_iter();
        steps.map(|step| moved(step, &area)).collect()
    }

    /// Draws the page's frame as one picture, and copies the damage into the
    /// texture.
    fn draw_whole_page(
        &mut self,
        layers: &mut Layers,
        textures: &mut dyn Textures,
        page: &mut Page,
    ) -> Vec<Step> {
        let size = (self.page.width(), self.page.height());
        let damage = if self.page_pixels {
            page.render_update(&mut self.page)
        } else {
            page.render(&mut self.page);
            FrameDamage::full(size)
        };
        self.page_pixels = true;
        let known = layers.whole == Some(size);
        if !known {
            layers.whole = textures.create(PAGE, size.0, size.1).then_some(size);
        }
        let all = 0..size.1;
        let stride = size.0 as usize * BYTES_PER_PIXEL;
        let mut write = |x: Range<u32>, y: Range<u32>| {
            let first = y.start as usize * stride + x.start as usize * BYTES_PER_PIXEL;
            if let Some(pixels) = self.page.data().get(first..) {
                let at = swb_paint::PixelRect::from_edges(x.start, y.start, x.end, y.end);
                textures.write(PAGE, at, pixels, stride);
            }
        };
        if !known || damage.changes_every_row() {
            write(0..size.0, all);
        } else {
            for r in &damage.rects {
                write(r.x..r.right(), r.y..r.bottom());
            }
        }
        self.damage = Some(damage);
        let rect = PixelRect {
            x0: 0,
            x1: size.0 as usize,
            y0: self.toolbar_rows,
            y1: self.toolbar_rows + size.1 as usize,
        };
        vec![self.quad(PAGE, rect)]
    }
}

/// `step` of the page, in px of the window: the page fills `area`.
fn moved(step: Step, area: &Rect) -> Step {
    let place = |r: Rect| Rect::new(r.x + area.x, r.y + area.y, r.width, r.height);
    let clipped = |clip: PictureClip| PictureClip {
        rect: place(clip.rect).intersection(area).unwrap_or_default(),
        rounded: clip
            .rounded
            .into_iter()
            .map(|(rect, radii)| (place(rect), radii))
            .collect(),
    };
    match step {
        Step::Quad(quad) => Step::Quad(Quad {
            matrix: Matrix::translate(area.x, area.y).multiply(&quad.matrix),
            clip: clipped(quad.clip),
            ..quad
        }),
        Step::Backdrop(mut backdrop) => {
            backdrop.rect = place(backdrop.rect);
            backdrop.clip = clipped(backdrop.clip);
            Step::Backdrop(backdrop)
        }
        Step::Push | Step::Pop(_) => step,
    }
}
