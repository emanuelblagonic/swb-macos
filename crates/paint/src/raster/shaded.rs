//! The gradients whose pixels swb computes itself (radial, conic, and linear in a color space): one type
//! for the drawing code (`gradient_layer.rs`).

use swb_style::Rgba;
use tiny_skia::Pixmap;

use super::conic::ConicShader;
use super::gradient::GradientRef;
use super::linear::LinearShader;
use super::radial::RadialShader;

/// A gradient in a box.
#[derive(Debug)]
pub(super) enum PointShader {
    Linear(LinearShader),
    Radial(RadialShader),
    Conic(ConicShader),
}

impl PointShader {
    /// The shader of `gradient` in a box of `width` x `height` px; `None`
    /// for a linear gradient of plain colors in sRGB and for one without color stops.
    pub(super) fn new(
        gradient: GradientRef<'_>,
        current: Rgba,
        width: f32,
        height: f32,
    ) -> Option<PointShader> {
        match gradient {
            GradientRef::Linear(g) => {
                LinearShader::new(g, current, width, height).map(PointShader::Linear)
            }
            GradientRef::Radial(g) => {
                RadialShader::new(g, current, width, height).map(PointShader::Radial)
            }
            GradientRef::Conic(g) => {
                ConicShader::new(g, current, width, height).map(PointShader::Conic)
            }
        }
    }

    /// The color that paints the whole box, if there is one.
    pub(super) fn solid(&self) -> Option<Rgba> {
        match self {
            PointShader::Linear(s) => s.solid(),
            PointShader::Radial(s) => s.solid(),
            PointShader::Conic(s) => s.solid(),
        }
    }

    /// The pixels of a pixmap of `size` whose first pixel starts at `start`
    /// px of the box, with `step` px per pixel.
    pub(super) fn render(
        &self,
        size: (u32, u32),
        start: (f64, f64),
        step: (f64, f64),
    ) -> Option<Pixmap> {
        match self {
            PointShader::Linear(s) => s.render(size, start, step),
            PointShader::Radial(s) => s.render(size, start, step),
            PointShader::Conic(s) => s.render(size, start, step),
        }
    }
}
