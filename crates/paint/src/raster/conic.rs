//! Conic gradients for the rasterizer (CSS Images 4 §3.4,
//! <https://www.w3.org/TR/css-images-4/#conic-gradients>): as for the radial
//! gradient (`radial.rs`), each pixel computes its color from its center: the
//! angle around the gradient center, clockwise from the top and from the
//! `from` angle, is the position on the stop list (`ramp.rs`), which is in
//! turns. Hard stops are not anti-aliased, as in Chromium 148 (measured: pie
//! charts in `tools/probes/css-conic-gradient.json`).
//!
//! The canvas has its own conic gradient (`swb_canvas`): it interpolates
//! without premultiplying and dithers, as HTML canvases do in Chromium.

use std::f64::consts::TAU;

use swb_style::{Color, ConicGradient, ConicItem, Rgba};
use tiny_skia::Pixmap;

use super::radial::center;
use super::ramp::{Ramp, fract_euclid};

/// A conic gradient in a box, ready to give the color of any point.
#[derive(Debug)]
pub(super) struct ConicShader {
    /// The center, px from the box's top left corner.
    cx: f64,
    cy: f64,
    /// The `from` angle in turns.
    from: f64,
    ramp: Ramp,
}

impl ConicShader {
    /// The shader of `gradient` in a box of `width` x `height` px, or `None`
    /// for a gradient without color stops.
    pub(super) fn new(
        gradient: &ConicGradient,
        current: Rgba,
        width: f32,
        height: f32,
    ) -> Option<ConicShader> {
        let (cx, cy) = center(gradient.position.as_ref(), width, height);
        let mut colors: Vec<(Color, Option<f64>)> = Vec::new();
        let mut hints: Vec<Option<f64>> = Vec::new();
        for item in &gradient.items {
            match item {
                ConicItem::Stop(color, at) => {
                    colors.push((*color, at.map(swb_style::ConicPosition::turns)));
                    hints.push(None);
                }
                ConicItem::Hint(at) => {
                    if let Some(slot) = hints.last_mut() {
                        *slot = Some(at.turns());
                    }
                }
            }
        }
        Some(ConicShader {
            cx,
            cy,
            // A hostile angle can be infinite after its unit conversion.
            from: Some(f64::from(gradient.from_deg) / 360.0)
                .filter(|v| v.is_finite())
                .unwrap_or(0.0),
            ramp: Ramp::new(
                &colors,
                current,
                gradient.mixes_in(),
                hints,
                gradient.repeating,
            )?,
        })
    }

    /// The color that paints the whole box, if there is one.
    pub(super) fn solid(&self) -> Option<Rgba> {
        self.ramp.solid()
    }

    /// The position on the stop list of the point at (`dx`, `dy`) from the
    /// center: 0 to 1 turns.
    fn position(&self, dx: f64, dy: f64) -> f64 {
        fract_euclid(dx.atan2(-dy) / TAU - self.from)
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
        let dx_first = x0 + 0.5 * step.0 - self.cx;
        for (j, row) in pixmap.data_mut().chunks_exact_mut(columns * 4).enumerate() {
            let dy = y0 + (j as f64 + 0.5) * step.1 - self.cy;
            let mut dx = dx_first;
            for pixel in row.as_chunks_mut::<4>().0 {
                *pixel = self.ramp.color_of(self.position(dx, dy));
                dx += step.0;
            }
        }
        Some(pixmap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swb_style::ConicPosition;

    fn shader(from_deg: f32, items: Vec<ConicItem>, repeating: bool) -> ConicShader {
        let gradient = ConicGradient {
            from_deg,
            interpolation: None,
            position: None,
            items,
            repeating,
        };
        ConicShader::new(&gradient, Rgba::BLACK, 100.0, 100.0).unwrap()
    }

    fn stop(c: Rgba, at: Option<f32>) -> ConicItem {
        ConicItem::Stop(Color::Rgba(c), at.map(ConicPosition::Degrees))
    }

    const RED: Rgba = Rgba::rgb(255, 0, 0);
    const BLUE: Rgba = Rgba::rgb(0, 0, 255);

    #[test]
    fn angles_go_clockwise_from_the_top() {
        let s = shader(0.0, vec![stop(RED, None), stop(BLUE, None)], false);
        assert!((s.position(0.0, -1.0) - 0.0).abs() < 1e-9);
        assert!((s.position(1.0, 0.0) - 0.25).abs() < 1e-9);
        assert!((s.position(0.0, 1.0) - 0.5).abs() < 1e-9);
        assert!((s.position(-1.0, 0.0) - 0.75).abs() < 1e-9);
        let turned = shader(-90.0, vec![stop(RED, None)], false);
        assert!((turned.position(1.0, 0.0) - 0.5).abs() < 1e-9);
        assert_eq!(turned.solid(), Some(RED));
    }

    #[test]
    fn a_pie_has_hard_edges() {
        let s = shader(
            0.0,
            vec![
                stop(RED, Some(0.0)),
                stop(RED, Some(90.0)),
                stop(BLUE, Some(0.0)),
            ],
            false,
        );
        let pixmap = s.render((100, 100), (0.0, 0.0), (1.0, 1.0)).unwrap();
        let at = |x: u32, y: u32| {
            let p = pixmap.pixel(x, y).unwrap();
            (p.red(), p.blue())
        };
        // The pixels next to both edges of the quarter.
        assert_eq!(at(50, 10), (255, 0));
        assert_eq!(at(49, 10), (0, 255));
        assert_eq!(at(90, 49), (255, 0));
        assert_eq!(at(90, 50), (0, 255));
    }

    #[test]
    fn repeating_and_negative_positions() {
        let s = shader(
            0.0,
            vec![stop(RED, Some(-45.0)), stop(BLUE, Some(45.0))],
            true,
        );
        assert_eq!(s.ramp.color_of(0.125)[2], 255 - s.ramp.color_of(0.125)[0]);
        assert_eq!(s.ramp.color_of(0.0), s.ramp.color_of(0.25));
    }
}
