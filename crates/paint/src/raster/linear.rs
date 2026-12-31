//! Linear gradients that mix their colors in another space than sRGB (CSS Images 4 §3.1,
//! `linear-gradient(in oklab, …)`, and stops that are not legacy colors), and those with many stops:
//! as for the radial gradient (`radial.rs`), each pixel computes its color from its center. The other
//! gradients of plain sRGB colors go through tiny-skia's shader (`gradient.rs`).

use swb_layout::Rect;
use swb_style::{Color, Rgba};
use tiny_skia::Pixmap;

use super::gradient::{gradient_line, is_shaded};
use super::ramp::Ramp;

/// A linear gradient in a box, ready to give the color of any point.
#[derive(Debug)]
pub(super) struct LinearShader {
    /// The start of the gradient line, px from the box's top left corner.
    start: (f64, f64),
    /// How far a px to the right and a px down are along the line (1 is the whole line).
    along: (f64, f64),
    ramp: Ramp,
}

impl LinearShader {
    /// The shader of `gradient` in a box of `width` x `height` px; `None` if tiny-skia's shader paints it
    /// ([`is_shaded`]), or if it has no color stops.
    pub(super) fn new(
        gradient: &swb_style::LinearGradient,
        current: Rgba,
        width: f32,
        height: f32,
    ) -> Option<LinearShader> {
        if !is_shaded(gradient) {
            return None;
        }
        let (start, end, length) = gradient_line(
            Rect::new(0.0, 0.0, width, height),
            gradient.angle_in(width, height),
        );
        let position = |p: &swb_style::LengthPercentage| {
            if length > 0.0 {
                f64::from(p.resolve(length) / length)
            } else {
                0.0
            }
        };
        let colors: Vec<(Color, Option<f64>)> = gradient
            .stops
            .iter()
            .map(|(color, at)| (*color, at.as_ref().map(position)))
            .collect();
        let mut hints = vec![None; colors.len()];
        for (after, at) in &gradient.hints {
            if let Some(slot) = hints.get_mut(*after) {
                *slot = Some(position(at));
            }
        }
        let ramp = Ramp::new(
            &colors,
            current,
            gradient.mixes_in(),
            hints,
            gradient.repeating,
        )?;
        let line = (f64::from(end.x - start.x), f64::from(end.y - start.y));
        let square = (line.0 * line.0 + line.1 * line.1).max(1e-12);
        Some(LinearShader {
            start: (f64::from(start.x), f64::from(start.y)),
            along: (line.0 / square, line.1 / square),
            ramp,
        })
    }

    /// The color that paints the whole box, if there is one.
    pub(super) fn solid(&self) -> Option<Rgba> {
        self.ramp.solid()
    }

    /// The pixels of a `width` x `height` pixmap: pixel (`i`, `j`) has the
    /// color at (`x0 + (i + 0.5) * step.0`, `y0 + (j + 0.5) * step.1`) px of
    /// the box. `None` if the pixmap would be empty.
    pub(super) fn render(
        &self,
        (width, height): (u32, u32),
        (x0, y0): (f64, f64),
        step: (f64, f64),
    ) -> Option<Pixmap> {
        let mut pixmap = Pixmap::new(width, height)?;
        let columns = width as usize;
        let first = (x0 + 0.5 * step.0 - self.start.0) * self.along.0;
        let across = step.0 * self.along.0;
        let down = |j: usize| (y0 + (j as f64 + 0.5) * step.1 - self.start.1) * self.along.1;
        // How far the position changes over the whole pixmap, along a row and from row to row; an angle such
        // as 180° has a sine that is not quite 0.
        let same = |change: f64, count: u32| (change * f64::from(count)).abs() < 1e-6;
        let mut rows = pixmap.data_mut().chunks_exact_mut(columns * 4);
        if same(step.1 * self.along.1, height) {
            // To the right or to the left: all rows are the first one.
            let one = rows.next()?;
            for (i, pixel) in one.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *pixel = self.ramp.color_of(first + down(0) + across * i as f64);
            }
            for row in rows {
                row.copy_from_slice(one);
            }
            return Some(pixmap);
        }
        for (j, row) in rows.enumerate() {
            let pixels = row.as_chunks_mut::<4>().0;
            if same(across, width) {
                // To the top or to the bottom.
                pixels.fill(self.ramp.color_of(first + down(j)));
                continue;
            }
            let start = first + down(j);
            for (i, pixel) in pixels.iter_mut().enumerate() {
                *pixel = self.ramp.color_of(start + across * i as f64);
            }
        }
        Some(pixmap)
    }
}
