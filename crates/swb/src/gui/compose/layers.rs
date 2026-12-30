//! The window as a picture of textures (ADR 0187): the layers of the page, and
//! one texture each for the toolbar, the status bubble and the notice. The
//! graphics card puts them together, so a frame draws only what is new in one of
//! them.
//!
//! The pixels of the toolbar, the bubble and the notice are drawn into `chrome`
//! as in the other composition, but over nothing, and copied into their texture
//! at once. So they do not depend on the page below them, and change without it.

use std::collections::HashMap;
use std::sync::Arc;

use swb_engine::MovingPage;
use swb_layout::{Matrix, Point, Rect};
use swb_paint::scene::{MovedPicture, Picture, PictureClip, Quad, Step, TextureId, Textures};
use swb_style::Rgba;

use super::super::frame::{PAGE, PageFrame, TextureChange};
use super::{BYTES_PER_PIXEL, Composer, PixelRect, Ui};

const TOOLBAR: TextureId = PAGE + 1;
const BUBBLE: TextureId = PAGE + 2;
const NOTICE: TextureId = PAGE + 3;
/// One color: the page where it is not drawn yet.
const CANVAS: TextureId = PAGE + 4;
/// The side of its texture: the px in the middle have the same px around them.
const CANVAS_SIDE: u32 = 4;

/// What the graphics card has of the page. It lives as long as the textures, also when
/// the window gets another size, and shows the page of the last tab until the next one
/// has a frame.
#[derive(Debug, Default)]
pub(in crate::gui) struct PageTextures {
    run: u32,
    /// The names of the textures there. Two pages use the same names, so the window
    /// has its own.
    names: HashMap<TextureId, TextureId>,
    last: TextureId,
    /// The page in the last frame, in px of the page area.
    steps: Vec<Step>,
    /// The same as a picture that can scroll, with the names of the page.
    moving: Option<Arc<MovingPage>>,
    /// The color of the texture [`CANVAS`].
    canvas: Option<Rgba>,
}

impl PageTextures {
    /// Brings the textures up to date with `frame`.
    pub(in crate::gui) fn take(&mut self, frame: PageFrame, textures: &mut dyn Textures) {
        if frame.run != self.run {
            self.clear(textures);
            self.run = frame.run;
        }
        for change in frame.changes {
            match change {
                TextureChange::Create(name, width, height) => {
                    let own = *self.names.entry(name).or_insert_with(|| {
                        self.last += 1;
                        self.last
                    });
                    if !textures.create(own, width, height) {
                        self.names.remove(&name);
                    }
                }
                TextureChange::Write(name, at, pixels) => {
                    if let Some(own) = self.names.get(&name) {
                        let stride = at.width as usize * BYTES_PER_PIXEL;
                        textures.write(*own, at, &pixels, stride);
                    }
                }
                TextureChange::Remove(name) => {
                    if let Some(own) = self.names.remove(&name) {
                        textures.remove(own);
                    }
                }
            }
        }
        if !frame.ahead {
            self.steps = self.named(frame.steps);
        }
        self.moving = frame.moving;
    }

    /// The steps of the page with the names of the window.
    fn named(&self, steps: Vec<Step>) -> Vec<Step> {
        let named = |step| match step {
            Step::Quad(quad) => {
                let texture = *self.names.get(&quad.texture)?;
                Some(Step::Quad(Quad { texture, ..quad }))
            }
            step => Some(step),
        };
        steps.into_iter().filter_map(named).collect()
    }

    /// The steps of the page with the viewport at `scroll`, and whether a part of it is
    /// not drawn yet.
    fn at(&mut self, scroll: Option<Point>, textures: &mut dyn Textures) -> (Vec<Step>, bool) {
        let moving = self.moving.clone();
        let moving = moving
            .zip(scroll)
            .filter(|(m, scroll)| m.scroll() != *scroll);
        let moved = moving.and_then(|(m, scroll)| Some((m.canvas(), m.at(scroll)?)));
        let Some((color, MovedPicture { steps, gaps })) = moved else {
            return (self.steps.clone(), false);
        };
        if gaps && self.canvas != Some(color) {
            let side = CANVAS_SIDE;
            self.canvas = textures.create(CANVAS, side, side).then_some(color);
            let pixel = [color.r, color.g, color.b, 255];
            let whole = swb_paint::PixelRect::from_edges(0, 0, side, side);
            let pixels = pixel.repeat((side * side) as usize);
            textures.write(CANVAS, whole, &pixels, side as usize * BYTES_PER_PIXEL);
        }
        (self.named(steps), gaps)
    }

    /// The page area is empty until the next frame.
    pub(in crate::gui) fn clear(&mut self, textures: &mut dyn Textures) {
        for (_, own) in self.names.drain() {
            textures.remove(own);
        }
        self.steps.clear();
        self.moving = None;
    }
}

impl Composer {
    /// Brings the textures up to date with the frames of the page and with the UI.
    /// Returns the picture of the window, with the page at `scroll` if it can be moved
    /// there.
    pub(in crate::gui) fn compose_layers(
        &mut self,
        page: &mut PageTextures,
        textures: &mut dyn Textures,
        (frames, scroll): (Vec<PageFrame>, Option<Point>),
        ui: &mut Ui<'_>,
    ) -> Picture {
        self.layered = true;
        self.damage = None;
        for frame in frames {
            if !frame.ahead {
                self.damage = Some(frame.damage.clone());
                self.rasters.page += 1;
            }
            page.take(frame, textures);
        }
        let before = self.rasters;
        self.draw_toolbar(ui, false);
        if self.rasters.toolbar != before.toolbar {
            self.copy_chrome(TOOLBAR, self.toolbar_rect(), textures);
        }
        self.draw_bubble(ui, false);
        if self.rasters.bubble != before.bubble
            && let Some(bubble) = &self.bubble
        {
            self.copy_chrome(BUBBLE, bubble.rect, textures);
        }
        self.draw_notice(ui, false);
        if self.rasters.notice != before.notice
            && let Some(notice) = self.notice
        {
            self.copy_chrome(NOTICE, notice, textures);
        }
        let area = self.window(self.toolbar_rows);
        let (its_steps, gaps) = page.at(scroll, textures);
        self.gaps = gaps;
        let mut steps = Vec::with_capacity(its_steps.len() + 4);
        if gaps {
            steps.push(canvas(area));
        }
        steps.extend(its_steps.into_iter().map(|step| moved(step, &area)));
        let toolbar = self.toolbar_visible.then(|| self.toolbar_rect());
        let bubble = self.bubble.as_ref().map(|b| b.rect);
        let over = [(TOOLBAR, toolbar), (BUBBLE, bubble), (NOTICE, self.notice)];
        for (texture, rect) in over {
            steps.extend(rect.map(|rect| self.quad(texture, rect)));
        }
        let size = self.size;
        Picture { size, steps }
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
}

/// The page area in the color of the page.
fn canvas(area: Rect) -> Step {
    let inner = CANVAS_SIDE as f32 / 2.0;
    let from = inner / 2.0;
    let (x, y) = (area.width / inner, area.height / inner);
    let scale = Matrix::new(x, 0.0, 0.0, y, area.x, area.y);
    Step::Quad(Quad {
        texture: CANVAS,
        source: Rect::new(from, from, inner, inner),
        matrix: scale.multiply(&Matrix::translate(-from, -from)),
        opacity: 1.0,
        clip: PictureClip {
            rect: area,
            rounded: Vec::new(),
        },
    })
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
