//! Radial gradients for the rasterizer (CSS Images 3 §3.2,
//! <https://www.w3.org/TR/css-images-3/#radial-gradients>).
//!
//! Unlike the linear gradient, which hands its stops to tiny-skia, a radial
//! gradient computes the color of each pixel itself: the pixel center gives
//! the position along the gradient ray, the position gives a color by the
//! stop list (`ramp.rs`). This keeps the ending ellipse (also a degenerate
//! one), the color hints, the repeating of a list whose first stop is not at
//! 0, and the interpolation of translucent stops in premultiplied space
//! exact, at the price of a square root and a search per pixel.
//! [`RadialShader::render`] gives the pixels of a rectangle; the caller
//! bounds its size.

use swb_style::{
    Color, GradientItem, LengthPercentage, PositionComponent, RadialExtent, RadialGradient,
    RadialShape, RadialSize, Rgba,
};
use tiny_skia::Pixmap;

use super::ramp::Ramp;

/// The radius that stands for zero in the degenerate cases of CSS Images 3
/// §3.2.3: "an arbitrary very small number greater than zero".
const TINY: f64 = 1e-6;

/// The radius that stands for "very large" in those cases.
const HUGE: f64 = 1e9;

/// The ending shape of a radial gradient in a box: its center and radii in
/// px, relative to the box's top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ending {
    pub(super) cx: f64,
    pub(super) cy: f64,
    pub(super) rx: f64,
    pub(super) ry: f64,
}

/// The center (`at <position>`, else the middle) of a gradient in a box of
/// `width` x `height` px, relative to the box's top left corner.
pub(super) fn center(
    position: Option<&[PositionComponent; 2]>,
    width: f32,
    height: f32,
) -> (f64, f64) {
    let [at_x, at_y] = position
        .cloned()
        .unwrap_or([PositionComponent::CENTER, PositionComponent::CENTER]);
    let axis = |component: &PositionComponent, size: f32| {
        let offset = f64::from(component.offset.resolve(size));
        if component.from_end {
            f64::from(size) - offset
        } else {
            offset
        }
    };
    (axis(&at_x, width), axis(&at_y, height))
}

/// The center and the radii of the ending shape of `gradient` in a box of
/// `width` x `height` px. A zero radius is replaced as CSS Images 3
/// §3.2.3 says: a circle of zero radius by a tiny circle, an ellipse of zero
/// width by a tiny and very high one, and one of zero height (and a width)
/// by a tiny and very wide one.
pub(super) fn ending_shape(gradient: &RadialGradient, width: f32, height: f32) -> Ending {
    let (box_width, box_height) = (f64::from(width), f64::from(height));
    let (cx, cy) = center(gradient.position.as_ref(), width, height);
    let sides = Sides::new(cx, cy, box_width, box_height);
    let circle = gradient.effective_shape() == RadialShape::Circle;
    let size = gradient
        .size
        .clone()
        .unwrap_or(RadialSize::Extent(RadialExtent::FarthestCorner));
    let lp = |v: &LengthPercentage, basis: f64| f64::from(v.resolve(basis as f32));
    let (rx, ry) = match size {
        RadialSize::Extent(extent) => sides.extent(circle, extent),
        RadialSize::Radius(radius) => {
            let radius = lp(&radius, 0.0);
            (radius, radius)
        }
        RadialSize::Radii(horizontal, vertical) => {
            (lp(&horizontal, box_width), lp(&vertical, box_height))
        }
    };
    let (rx, ry) = degenerate(circle, finite(rx), finite(ry));
    Ending { cx, cy, rx, ry }
}

/// The distances from the center to the sides of the box, nearest and
/// farthest, per axis.
struct Sides {
    near_x: f64,
    far_x: f64,
    near_y: f64,
    far_y: f64,
}

impl Sides {
    /// The distances from (`cx`, `cy`) to the lines of the sides of a box of
    /// `width` x `height` (a center outside the box has distances that grow
    /// away from it).
    fn new(cx: f64, cy: f64, width: f64, height: f64) -> Sides {
        let (left, right) = (cx.abs(), (width - cx).abs());
        let (top, bottom) = (cy.abs(), (height - cy).abs());
        Sides {
            near_x: left.min(right),
            far_x: left.max(right),
            near_y: top.min(bottom),
            far_y: top.max(bottom),
        }
    }

    /// The radii of the size keyword `extent` (CSS Images 3 §3.2.2).
    fn extent(&self, circle: bool, extent: RadialExtent) -> (f64, f64) {
        let Sides {
            near_x,
            far_x,
            near_y,
            far_y,
        } = *self;
        if circle {
            let radius = match extent {
                RadialExtent::ClosestSide => near_x.min(near_y),
                RadialExtent::FarthestSide => far_x.max(far_y),
                RadialExtent::ClosestCorner => near_x.hypot(near_y),
                RadialExtent::FarthestCorner => far_x.hypot(far_y),
            };
            return (radius, radius);
        }
        match extent {
            RadialExtent::ClosestSide => (near_x, near_y),
            RadialExtent::FarthestSide => (far_x, far_y),
            // The ellipse that passes through the corner with the
            // proportions of the side keyword has the factor sqrt(2).
            RadialExtent::ClosestCorner => (near_x * SQRT_2, near_y * SQRT_2),
            RadialExtent::FarthestCorner => (far_x * SQRT_2, far_y * SQRT_2),
        }
    }
}

const SQRT_2: f64 = std::f64::consts::SQRT_2;

/// Replaces zero radii by the values of CSS Images 3 §3.2.3.
fn degenerate(circle: bool, rx: f64, ry: f64) -> (f64, f64) {
    if circle && rx <= 0.0 {
        (TINY, TINY)
    } else if rx <= 0.0 {
        // Zero width, whatever the height: a very high, thin ellipse.
        (TINY, HUGE)
    } else if ry <= 0.0 {
        (HUGE, TINY)
    } else {
        (rx, ry)
    }
}

fn finite(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// A radial gradient in a box, ready to give the color of any point.
#[derive(Debug)]
pub(super) struct RadialShader {
    ending: Ending,
    ramp: Ramp,
}

impl RadialShader {
    /// The shader of `gradient` in a box of `width` x `height` px, or `None`
    /// for a gradient without color stops.
    pub(super) fn new(
        gradient: &RadialGradient,
        current: Rgba,
        width: f32,
        height: f32,
    ) -> Option<RadialShader> {
        let ending = ending_shape(gradient, width, height);
        // The length of the gradient ray, which the percentages and the
        // lengths of the stops are relative to: it ends at the ending shape
        // on the horizontal axis.
        let ray = ending.rx;
        let position = |p: &LengthPercentage| match p {
            LengthPercentage::Percent(f) => f64::from(*f),
            other => f64::from(other.resolve(ray as f32)) / ray,
        };
        // Each stop with its given position; a hint with its given position
        // after the stop before it.
        let mut colors: Vec<(Color, Option<f64>)> = Vec::new();
        let mut hints: Vec<Option<f64>> = Vec::new();
        for item in &gradient.items {
            match item {
                GradientItem::Stop(color, at) => {
                    colors.push((*color, at.as_ref().map(position)));
                    hints.push(None);
                }
                GradientItem::Hint(at) => {
                    if let Some(slot) = hints.last_mut() {
                        *slot = Some(position(at));
                    }
                }
            }
        }
        let ramp = Ramp::new(
            &colors,
            current,
            gradient.mixes_in(),
            hints,
            gradient.repeating,
        )?;
        Some(RadialShader { ending, ramp })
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
        let Ending { cx, cy, rx, ry } = self.ending;
        // The offsets from the center in radii, by multiplication and
        // addition (a division per pixel costs a third of the shading).
        let (dx_step, dx_first) = (step.0 / rx, (x0 + 0.5 * step.0 - cx) / rx);
        for (j, row) in pixmap.data_mut().chunks_exact_mut(columns * 4).enumerate() {
            let dy = (y0 + (j as f64 + 0.5) * step.1 - cy) / ry;
            let dy2 = dy * dy;
            let mut dx = dx_first;
            for pixel in row.as_chunks_mut::<4>().0 {
                *pixel = self.ramp.color_of((dx * dx + dy2).sqrt());
                dx += dx_step;
            }
        }
        Some(pixmap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swb_style::{Color, GradientItem};

    fn gradient(
        shape: Option<RadialShape>,
        size: Option<RadialSize>,
        position: Option<[PositionComponent; 2]>,
    ) -> RadialGradient {
        let red = Color::Rgba(Rgba::rgb(255, 0, 0));
        let blue = Color::Rgba(Rgba::rgb(0, 0, 255));
        RadialGradient {
            shape,
            size,
            interpolation: None,
            position,
            items: vec![
                GradientItem::Stop(red, None),
                GradientItem::Stop(blue, None),
            ],
            repeating: false,
        }
    }

    fn at(x: LengthPercentage, y: LengthPercentage) -> [PositionComponent; 2] {
        let part = |offset| PositionComponent {
            offset,
            from_end: false,
        };
        [part(x), part(y)]
    }

    #[track_caller]
    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} against {b}");
    }

    #[test]
    fn default_is_the_farthest_corner_ellipse_at_the_center() {
        // CSS Images 3 §3.2: the ellipse through the corners with the
        // proportions of the box: radii of the box's half sides times sqrt(2).
        let e = ending_shape(&gradient(None, None, None), 200.0, 100.0);
        near(e.cx, 100.0);
        near(e.cy, 50.0);
        near(e.rx, 100.0 * SQRT_2);
        near(e.ry, 50.0 * SQRT_2);
        let circle = ending_shape(
            &gradient(Some(RadialShape::Circle), None, None),
            200.0,
            100.0,
        );
        near(circle.rx, 100.0_f64.hypot(50.0));
        near(circle.ry, circle.rx);
    }

    #[test]
    fn size_keywords_of_a_circle_and_an_ellipse() {
        let pos = at(LengthPercentage::Px(30.0), LengthPercentage::Px(20.0));
        let shape = |s, e| gradient(Some(s), Some(RadialSize::Extent(e)), Some(pos.clone()));
        let c = |e| ending_shape(&shape(RadialShape::Circle, e), 200.0, 100.0);
        near(c(RadialExtent::ClosestSide).rx, 20.0);
        near(c(RadialExtent::FarthestSide).rx, 170.0);
        near(c(RadialExtent::ClosestCorner).rx, 30.0_f64.hypot(20.0));
        near(c(RadialExtent::FarthestCorner).rx, 170.0_f64.hypot(80.0));
        let el = |e| ending_shape(&shape(RadialShape::Ellipse, e), 200.0, 100.0);
        let side = el(RadialExtent::ClosestSide);
        near(side.rx, 30.0);
        near(side.ry, 20.0);
        let corner = el(RadialExtent::ClosestCorner);
        near(corner.rx, 30.0 * SQRT_2);
        near(corner.ry, 20.0 * SQRT_2);
        let far = el(RadialExtent::FarthestSide);
        near(far.rx, 170.0);
        near(far.ry, 80.0);
    }

    #[test]
    fn a_center_outside_the_box_measures_to_the_side_lines() {
        let pos = at(
            LengthPercentage::Percent(1.5),
            LengthPercentage::Percent(0.5),
        );
        let g = gradient(
            Some(RadialShape::Circle),
            Some(RadialSize::Extent(RadialExtent::ClosestSide)),
            Some(pos),
        );
        let e = ending_shape(&g, 200.0, 100.0);
        near(e.cx, 300.0);
        // The closest side line is the vertical one at the right, 100 px
        // away; the horizontal ones are 50 px away.
        near(e.rx, 50.0);
    }

    #[test]
    fn explicit_sizes_and_degenerate_ones() {
        let size = |s| ending_shape(&gradient(None, Some(s), None), 200.0, 100.0);
        let e = size(RadialSize::Radii(
            LengthPercentage::Percent(0.5),
            LengthPercentage::Px(10.0),
        ));
        near(e.rx, 100.0);
        near(e.ry, 10.0);
        let e = size(RadialSize::Radius(LengthPercentage::Px(0.0)));
        assert_eq!((e.rx, e.ry), (TINY, TINY));
        let e = size(RadialSize::Radii(
            LengthPercentage::Px(0.0),
            LengthPercentage::Px(30.0),
        ));
        assert_eq!((e.rx, e.ry), (TINY, HUGE));
        let e = size(RadialSize::Radii(
            LengthPercentage::Px(30.0),
            LengthPercentage::Px(0.0),
        ));
        assert_eq!((e.rx, e.ry), (HUGE, TINY));
    }

    fn shader(items: Vec<GradientItem>, repeating: bool) -> RadialShader {
        let g = RadialGradient {
            shape: Some(RadialShape::Circle),
            size: Some(RadialSize::Radius(LengthPercentage::Px(100.0))),
            interpolation: None,
            position: None,
            items,
            repeating,
        };
        RadialShader::new(&g, Rgba::BLACK, 200.0, 200.0).unwrap()
    }

    fn stop(r: u8, g: u8, b: u8, a: u8, at: Option<LengthPercentage>) -> GradientItem {
        GradientItem::Stop(Color::Rgba(Rgba::new(r, g, b, a)), at)
    }

    #[test]
    fn stops_are_spread_and_clamped() {
        let s = shader(
            vec![
                stop(255, 0, 0, 255, None),
                stop(0, 255, 0, 255, None),
                stop(0, 0, 255, 255, Some(LengthPercentage::Percent(0.5))),
            ],
            false,
        );
        let at = s.ramp.positions();
        assert_eq!(at, vec![0.0, 0.25, 0.5]);
        assert_eq!(s.ramp.color_of(0.0), [255, 0, 0, 255]);
        assert_eq!(s.ramp.color_of(0.25), [0, 255, 0, 255]);
        assert_eq!(s.ramp.color_of(0.375), [0, 128, 128, 255]);
        assert_eq!(s.ramp.color_of(7.0), [0, 0, 255, 255]);
    }

    #[test]
    fn translucent_stops_interpolate_premultiplied() {
        // `transparent, #f00` stays red with a changing alpha (measured in
        // Chromium 148: `rg-translucent-on-white`).
        let s = shader(
            vec![stop(0, 0, 0, 0, None), stop(255, 0, 0, 255, None)],
            false,
        );
        assert_eq!(s.ramp.color_of(0.5), [128, 0, 0, 128]);
        assert_eq!(s.ramp.color_of(1.0), [255, 0, 0, 255]);
    }

    #[test]
    fn hard_stops_and_hints() {
        let hard = shader(
            vec![
                stop(255, 0, 0, 255, Some(LengthPercentage::Percent(0.5))),
                stop(0, 0, 255, 255, Some(LengthPercentage::Percent(0.5))),
            ],
            false,
        );
        assert_eq!(hard.ramp.color_of(0.4999), [255, 0, 0, 255]);
        assert_eq!(hard.ramp.color_of(0.5), [0, 0, 255, 255]);
        // A hint at 25% between black and white: the color at the hint is
        // the average.
        let hinted = shader(
            vec![
                stop(0, 0, 0, 255, None),
                GradientItem::Hint(LengthPercentage::Percent(0.25)),
                stop(255, 255, 255, 255, None),
            ],
            false,
        );
        let at_hint = hinted.ramp.color_of(0.25);
        assert!((i32::from(at_hint[0]) - 128).abs() <= 1, "{at_hint:?}");
        // A hint at the first stop makes the second color start at once.
        let early = shader(
            vec![
                stop(0, 0, 0, 255, None),
                GradientItem::Hint(LengthPercentage::Percent(0.0)),
                stop(255, 255, 255, 255, None),
            ],
            false,
        );
        assert_eq!(early.ramp.color_of(0.01), [255, 255, 255, 255]);
    }

    #[test]
    fn repeating_lists_repeat_between_the_first_and_last_stop() {
        let s = shader(
            vec![
                stop(0, 0, 0, 255, Some(LengthPercentage::Px(20.0))),
                stop(255, 255, 255, 255, Some(LengthPercentage::Px(40.0))),
            ],
            true,
        );
        // 100 px is the ray: 20 px is 0.2.
        assert_eq!(s.ramp.color_of(0.2), [0, 0, 0, 255]);
        assert_eq!(s.ramp.color_of(0.4), [0, 0, 0, 255]);
        assert!(s.ramp.color_of(0.3)[0].abs_diff(128) <= 1);
        assert!(s.ramp.color_of(0.1)[0].abs_diff(128) <= 1);
        assert_eq!(s.solid(), None);
        let flat = shader(
            vec![
                stop(255, 0, 0, 255, Some(LengthPercentage::Px(10.0))),
                stop(0, 0, 255, 255, Some(LengthPercentage::Px(10.0))),
            ],
            true,
        );
        assert_eq!(flat.solid(), Some(Rgba::rgb(0, 0, 255)));
    }

    #[test]
    fn one_stop_paints_its_color() {
        let s = shader(vec![stop(10, 20, 30, 255, None)], false);
        assert_eq!(s.solid(), Some(Rgba::rgb(10, 20, 30)));
        let s = shader(vec![stop(10, 20, 30, 255, None)], true);
        assert_eq!(s.solid(), Some(Rgba::rgb(10, 20, 30)));
    }

    #[test]
    fn render_samples_the_pixel_centers() {
        let s = shader(
            vec![stop(0, 0, 0, 255, None), stop(255, 255, 255, 255, None)],
            false,
        );
        let pixmap = s.render((4, 1), (98.0, 99.5), (1.0, 1.0)).unwrap();
        // The pixels' centers are 98.5, 99.5, 100.5, 101.5 px on the row of
        // the center: 1.5, 0.5, 0.5 and 1.5 px from it.
        let reds: Vec<u8> = pixmap.pixels().iter().map(|p| p.red()).collect();
        assert_eq!(reds, vec![4, 1, 1, 4]);
    }
}
