//! Drawing a [`Picture`] on the CPU, pixel by pixel: slow and simple, to test
//! the division into layers against a raster of the whole page, and the
//! drawing on the graphics card against this one.

use std::collections::HashMap;

use swb_layout::Point;
use swb_style::Rgba;
use tiny_skia::{FillRule, Mask, Pixmap, PremultipliedColorU8, Transform};

use super::{
    Backdrop, ColorStep, FilterStep, Picture, PictureClip, Quad, Step, TextureId, Textures,
};
use crate::PixelRect;
use crate::filter;
use crate::raster::rounded_rect_path;

/// Textures in memory.
#[derive(Debug, Default)]
pub struct Software {
    textures: HashMap<TextureId, Pixmap>,
}

impl Software {
    /// The number of px of a texture.
    #[cfg(test)]
    pub(super) fn pixels(&self, id: TextureId) -> u32 {
        self.textures.get(&id).map_or(0, |t| t.width() * t.height())
    }
}

impl Textures for Software {
    fn create(&mut self, id: TextureId, width: u32, height: u32) -> bool {
        let pixmap = Pixmap::new(width, height);
        let made = pixmap.is_some();
        self.textures.extend(pixmap.map(|p| (id, p)));
        made
    }

    fn write(&mut self, id: TextureId, at: PixelRect, pixels: &[u8], stride: usize) {
        let Some(texture) = self.textures.get_mut(&id) else {
            return;
        };
        let width = texture.width() as usize * 4;
        let bytes = at.width as usize * 4;
        for row in 0..at.height as usize {
            let to = (at.y as usize + row) * width + at.x as usize * 4;
            let from = row * stride;
            if let (Some(to), Some(from)) = (
                texture.data_mut().get_mut(to..to + bytes),
                pixels.get(from..from + bytes),
            ) {
                to.copy_from_slice(from);
            }
        }
    }

    fn remove(&mut self, id: TextureId) {
        self.textures.remove(&id);
    }
}

/// Where a step draws: the pixels, and how much of each one is inside its clip.
struct Coverage {
    area: PixelRect,
    masks: Vec<Mask>,
}

impl Coverage {
    fn new(clip: &PictureClip, (width, height): (u32, u32)) -> Option<Coverage> {
        let r = clip.rect;
        let edge = |v: f32| v.max(0.0) as u32;
        let area = PixelRect::from_edges(edge(r.x), edge(r.y), edge(r.right()), edge(r.bottom()));
        let masks = clip
            .rounded
            .iter()
            .map(|(rect, radii)| {
                let mut mask = Mask::new(width, height)?;
                if let Some(path) = rounded_rect_path(*rect, radii) {
                    mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
                }
                Some(mask)
            })
            .collect::<Option<Vec<Mask>>>()?;
        Some(Coverage {
            area: area.clamp_to(width, height),
            masks,
        })
    }

    fn at(&self, index: usize) -> f32 {
        self.masks
            .iter()
            .map(|m| m.data().get(index).map_or(0.0, |&c| f32::from(c) / 255.0))
            .product()
    }
}

/// Draws `color` (premultiplied, 0 to 255) times `alpha` over `pixel`.
fn over(pixel: &mut PremultipliedColorU8, color: [f32; 4], alpha: f32) {
    let below = [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()];
    let rest = 1.0 - color[3] * alpha / 255.0;
    let mut out = [0u8; 4];
    for ((out, below), color) in out.iter_mut().zip(below).zip(color) {
        *out = (color * alpha + f32::from(below) * rest)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
    let [r, g, b, a] = out;
    if let Some(drawn) = PremultipliedColorU8::from_rgba(r.min(a), g.min(a), b.min(a), a) {
        *pixel = drawn;
    }
}

/// The color of `texture` at `p`, bilinear; transparent outside.
fn sample(texture: &Pixmap, p: Point) -> [f32; 4] {
    let (x, y) = (p.x - 0.5, p.y - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let mut out = [0.0; 4];
    for (dx, dy, weight) in [
        (0.0, 0.0, (1.0 - fx) * (1.0 - fy)),
        (1.0, 0.0, fx * (1.0 - fy)),
        (0.0, 1.0, (1.0 - fx) * fy),
        (1.0, 1.0, fx * fy),
    ] {
        let (x, y) = (x0 + dx, y0 + dy);
        if x < 0.0 || y < 0.0 {
            continue;
        }
        if let Some(c) = texture.pixel(x as u32, y as u32) {
            let color = [c.red(), c.green(), c.blue(), c.alpha()];
            for (out, c) in out.iter_mut().zip(color) {
                *out += f32::from(c) * weight;
            }
        }
    }
    out
}

impl Software {
    /// The pixels of a picture; `None` if there is no memory for them.
    pub fn draw(&self, picture: &Picture) -> Option<Pixmap> {
        let (width, height) = picture.size;
        let mut target = Pixmap::new(width, height)?;
        crate::fill(&mut target, Rgba::WHITE);
        let mut surfaces = vec![target];
        for step in &picture.steps {
            match step {
                Step::Quad(quad) => self.quad(quad, surfaces.last_mut()?),
                Step::Push => surfaces.push(Pixmap::new(width, height)?),
                Step::Pop(opacity) => {
                    if surfaces.len() < 2 {
                        continue;
                    }
                    let group = surfaces.pop()?;
                    let below = surfaces.last_mut()?;
                    for (to, from) in below.pixels_mut().iter_mut().zip(group.pixels()) {
                        let color = [from.red(), from.green(), from.blue(), from.alpha()];
                        over(to, color.map(f32::from), *opacity);
                    }
                }
                Step::Backdrop(backdrop) => filter_below(backdrop, &mut surfaces)?,
            }
        }
        surfaces.into_iter().next()
    }

    fn quad(&self, quad: &Quad, target: &mut Pixmap) {
        let size = (target.width(), target.height());
        let (Some(texture), Some(inverse), Some(coverage)) = (
            self.textures.get(&quad.texture),
            quad.matrix.invert(),
            Coverage::new(&quad.clip, size),
        ) else {
            return;
        };
        let source = quad.source;
        let exact = quad.matrix.is_translation();
        let area = coverage.area;
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                let at = Point::new(x as f32 + 0.5, y as f32 + 0.5);
                let Some(p) = inverse.apply_visible(at) else {
                    continue;
                };
                let inside = p.x >= source.x
                    && p.y >= source.y
                    && p.x < source.right()
                    && p.y < source.bottom();
                if !inside {
                    continue;
                }
                let color = match texture.pixel(p.x as u32, p.y as u32) {
                    Some(c) if exact && p.x.fract() == 0.5 && p.y.fract() == 0.5 => {
                        [c.red(), c.green(), c.blue(), c.alpha()].map(f32::from)
                    }
                    _ => sample(texture, p),
                };
                let index = y as usize * size.0 as usize + x as usize;
                let alpha = quad.opacity * coverage.at(index);
                if let Some(pixel) = target.pixels_mut().get_mut(index) {
                    over(pixel, color, alpha);
                }
            }
        }
    }
}

/// Draws a filtered backdrop. `None` if there is no memory.
fn filter_below(backdrop: &Backdrop, surfaces: &mut [Pixmap]) -> Option<()> {
    let r = backdrop.rect;
    let (x0, y0) = (r.x.max(0.0) as u32, r.y.max(0.0) as u32);
    let from = surfaces.len().checked_sub(1 + backdrop.below as usize)?;
    let size = {
        let root = surfaces.get(from)?;
        (root.width(), root.height())
    };
    let area = PixelRect::from_edges(x0, y0, r.right() as u32, r.bottom() as u32);
    let area = area.clamp_to(size.0, size.1);
    if area.is_empty() {
        return Some(());
    }
    let mut pixels = Pixmap::new(area.width, area.height)?;
    let root = surfaces.get(from)?;
    let row = area.width as usize;
    for (y, to) in pixels.pixels_mut().chunks_exact_mut(row).enumerate() {
        for (x, to) in to.iter_mut().enumerate() {
            *to = root.pixel(area.x + x as u32, area.y + y as u32)?;
        }
    }
    let ops: Vec<filter::Op> = backdrop.filter.iter().map(op).collect();
    filter::apply_mirrored(pixels.data_mut(), row, area.height as usize, &ops);
    let coverage = Coverage::new(&backdrop.clip, size)?;
    let target = surfaces.last_mut()?;
    for (index, from) in pixels.pixels().iter().enumerate() {
        let (x, y) = (area.x + (index % row) as u32, area.y + (index / row) as u32);
        let shown = coverage.area;
        if x < shown.x || y < shown.y || x >= shown.right() || y >= shown.bottom() {
            continue;
        }
        let index = y as usize * size.0 as usize + x as usize;
        let color = [from.red(), from.green(), from.blue(), from.alpha()];
        let alpha = backdrop.opacity * coverage.at(index);
        if let Some(pixel) = target.pixels_mut().get_mut(index) {
            over(pixel, color.map(f32::from), alpha);
        }
    }
    Some(())
}

fn op(step: &FilterStep) -> filter::Op {
    match step {
        FilterStep::Blur(sigma) => filter::Op::Blur(*sigma),
        FilterStep::Colors(steps) => filter::Op::Colors(
            steps
                .iter()
                .map(|step| match *step {
                    ColorStep::Linear { slope, intercept } => {
                        filter::ColorStep::Linear { slope, intercept }
                    }
                    ColorStep::Matrix(m) => filter::ColorStep::Matrix(m),
                    ColorStep::Opacity(a) => filter::ColorStep::Opacity(a),
                })
                .collect(),
        ),
    }
}
