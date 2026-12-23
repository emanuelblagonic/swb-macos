//! Gradients (HTML "`CanvasGradient`",
//! <https://html.spec.whatwg.org/multipage/canvas.html#canvasgradient>): the
//! linear, radial (two-circle) and conic gradients that `fillStyle` can hold,
//! and the color of a point.
//!
//! The coordinates of a gradient are in the transform at the time of the fill
//! (measured: `gradient-linear-directions-and-transform`), so a draw maps the
//! center of each device pixel back by the inverse of the current matrix.
//! The colors are interpolated in non-premultiplied sRGB, 8 bit per channel
//! (measured: `transparent_black_end`: a red-to-transparent gradient keeps
//! the color's red while its alpha falls); outside the first and last stop
//! the color of that stop continues. A gradient without stops, a degenerate
//! linear one (a point), and the two equal circles of a radial one paint
//! nothing; one stop paints its color everywhere.
//!
//! Chromium dithers the color channels of gradients with an 8 x 8 ordered
//! pattern (the alpha channel is rounded); so does swb, with the pattern that
//! the cases `gradient-dither-*` of `canvas-2d.json` measured ([`DITHER`],
//! ADR 0051 section 14).

use std::cell::{Cell, Ref, RefCell};
use std::f64::consts::TAU;
use std::rc::Rc;

use crate::Matrix;
use crate::composite::{INV255, Source};

/// The most color stops of one gradient; further stops are ignored.
pub const MAX_STOPS: usize = 1 << 18;

/// The shape of a gradient, in the coordinates of its creation.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Linear {
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
    },
    Radial {
        x0: f64,
        y0: f64,
        r0: f64,
        x1: f64,
        y1: f64,
        r1: f64,
    },
    Conic {
        x: f64,
        y: f64,
        start: f64,
    },
}

/// A color stop: the offset and the straight RGBA color (0..255 per channel).
#[derive(Clone, Copy, Debug)]
struct Stop {
    offset: f64,
    color: [f32; 4],
}

/// A `CanvasGradient`: the shape and the stops, shared by the script's
/// object and the fill styles that hold it.
#[derive(Debug)]
pub struct Gradient {
    kind: Kind,
    /// The stops in the order of the calls; sorted by offset (a stable sort:
    /// equal offsets keep their order) before a draw reads them.
    stops: RefCell<Vec<Stop>>,
    /// False once a stop was added with an offset below the last one.
    sorted: Cell<bool>,
}

/// A gradient held as a fill style; two are equal if they are the same
/// gradient.
#[derive(Clone, Debug)]
pub struct GradientRef(pub Rc<Gradient>);

impl PartialEq for GradientRef {
    fn eq(&self, other: &GradientRef) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl GradientRef {
    /// A number that tells this gradient from the others that are alive (its
    /// address).
    pub fn id(&self) -> usize {
        Rc::as_ptr(&self.0).addr()
    }
}

impl Gradient {
    fn new(kind: Kind) -> Rc<Gradient> {
        Rc::new(Gradient {
            kind,
            stops: RefCell::new(Vec::new()),
            sorted: Cell::new(true),
        })
    }

    /// The bytes that the stops hold (up to [`MAX_STOPS`] stops of 24
    /// bytes): the script heap counts them with the object of the gradient.
    pub fn heap_bytes(&self) -> usize {
        self.stops.borrow().capacity() * size_of::<Stop>()
    }

    /// `createLinearGradient(x0, y0, x1, y1)`.
    pub fn linear(x0: f64, y0: f64, x1: f64, y1: f64) -> Rc<Gradient> {
        Gradient::new(Kind::Linear { x0, y0, x1, y1 })
    }

    /// `createRadialGradient(x0, y0, r0, x1, y1, r1)`; the caller has
    /// checked that the radii are not negative.
    pub fn radial(x0: f64, y0: f64, r0: f64, x1: f64, y1: f64, r1: f64) -> Rc<Gradient> {
        Gradient::new(Kind::Radial {
            x0,
            y0,
            r0,
            x1,
            y1,
            r1,
        })
    }

    /// `createConicGradient(startAngle, x, y)`.
    pub fn conic(start: f64, x: f64, y: f64) -> Rc<Gradient> {
        Gradient::new(Kind::Conic { x, y, start })
    }

    /// The mean of the colors of the stops, without their offsets: Chrome
    /// selects the font smoothing of text by it (measured).
    pub(crate) fn mean_color(&self) -> [u8; 3] {
        let stops = self.stops.borrow();
        let count = stops.len().max(1) as f32;
        [0, 1, 2].map(|i| {
            let sum: f32 = stops.iter().map(|s| s.color[i]).sum();
            (sum / count).round() as u8
        })
    }

    /// `addColorStop(offset, color)` with the straight RGBA color; the
    /// caller has checked that `offset` is in 0..=1. A stop goes after the
    /// stops with the same or a smaller offset (so equal offsets keep their
    /// order: a hard edge). False if the gradient has [`MAX_STOPS`] already.
    /// Adding is constant time: the stops are sorted when a draw needs them.
    pub fn add_color_stop(&self, offset: f64, rgba: [u8; 4]) -> bool {
        let mut stops = self.stops.borrow_mut();
        if stops.len() >= MAX_STOPS {
            return false;
        }
        if stops.last().is_some_and(|last| last.offset > offset) {
            self.sorted.set(false);
        }
        stops.push(Stop {
            offset,
            color: rgba.map(f32::from),
        });
        true
    }

    /// The gradient for a draw under the matrix `inverse` of the current
    /// transform (device to user space).
    pub(crate) fn paint(&self, inverse: Matrix) -> Paint<'_> {
        // The offset along a linear gradient is affine in the device point:
        // `t = a * x + b * y + c`.
        let linear = match self.kind {
            Kind::Linear { x0, y0, x1, y1 } => {
                let (dx, dy) = (x1 - x0, y1 - y0);
                let length = dx * dx + dy * dy;
                (length != 0.0).then(|| {
                    (
                        (inverse.a * dx + inverse.b * dy) / length,
                        (inverse.c * dx + inverse.d * dy) / length,
                        ((inverse.e - x0) * dx + (inverse.f - y0) * dy) / length,
                    )
                })
            }
            _ => None,
        };
        if !self.sorted.replace(true) {
            self.stops
                .borrow_mut()
                .sort_by(|a, b| a.offset.total_cmp(&b.offset));
        }
        Paint {
            kind: self.kind,
            inverse,
            linear,
            stops: self.stops.borrow(),
        }
    }
}

/// A gradient prepared for a draw.
pub(crate) struct Paint<'a> {
    kind: Kind,
    inverse: Matrix,
    linear: Option<(f64, f64, f64)>,
    stops: Ref<'a, Vec<Stop>>,
}

/// The colors in the table of a fill: the offsets 0 to 1 in this many steps
/// (the color changes by at most 1/4 level per step for a black to white
/// gradient).
const TABLE: usize = 1024;

/// A fill that has at least this many pixels reads its colors from a table
/// (making the table costs about 2,000 pixels' worth).
const TABLE_PIXELS: u64 = 4096;

impl Paint<'_> {
    /// True if the gradient paints nothing (no stops, or a degenerate
    /// shape).
    pub(crate) fn is_empty(&self) -> bool {
        if self.stops.is_empty() {
            return true;
        }
        match self.kind {
            Kind::Linear { x0, y0, x1, y1 } => x0 == x1 && y0 == y1,
            Kind::Radial {
                x0,
                y0,
                r0,
                x1,
                y1,
                r1,
            } => x0 == x1 && y0 == y1 && r0 == r1,
            Kind::Conic { .. } => false,
        }
    }

    /// The work of one pixel in units of a solid fill's pixel (measured in a
    /// release build with the table of colors: 12, 26 and 36 ns a pixel
    /// against about 3 ns for a solid fill; ADR 0051 section 10).
    pub(crate) fn weight(&self) -> u64 {
        match self.kind {
            Kind::Linear { .. } => 4,
            Kind::Radial { .. } => 9,
            Kind::Conic { .. } => 12,
        }
    }

    /// The straight RGBA color of the center of device pixel `(x, y)`;
    /// `None` where the gradient paints nothing.
    #[cfg(test)]
    pub(crate) fn at(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        self.color_at(self.offset_at(x, y)?)
    }

    /// The sources of the pixels of a fill of `pixels` pixels with the global
    /// alpha `ga`; `float` if the composite operation reads the float
    /// form of a source. A large fill reads the colors from a table.
    pub(crate) fn sources(&self, ga: f64, float: bool, pixels: u64) -> Sources<'_, '_> {
        let table = (pixels >= TABLE_PIXELS).then(|| {
            (0..TABLE)
                .map(|i| self.shade_at_offset(i as f64 / (TABLE - 1) as f64, ga))
                .collect()
        });
        Sources {
            paint: self,
            ga,
            float,
            table,
        }
    }

    /// The color at offset `t` with the global alpha `ga`, premultiplied, as
    /// floats (0..255 per channel and the alpha before its rounding); zeros
    /// where the gradient paints nothing.
    fn shade_at_offset(&self, t: f64, ga: f64) -> [f32; 4] {
        let Some([r, g, b, a]) = self.color_f(t) else {
            return [0.0; 4];
        };
        let alpha = (ga as f32) * a;
        let k = alpha * INV255;
        [r * k, g * k, b * k, alpha]
    }

    /// The position along the gradient (not yet clamped to 0..=1) of the
    /// center of device pixel `(x, y)`.
    #[inline]
    fn offset_at(&self, x: u32, y: u32) -> Option<f64> {
        let (fx, fy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
        match self.kind {
            Kind::Linear { .. } => self.linear.map(|(a, b, c)| a * fx + b * fy + c),
            Kind::Radial {
                x0,
                y0,
                r0,
                x1,
                y1,
                r1,
            } => {
                let (ux, uy) = self.inverse.apply(fx, fy);
                radial_offset((x0, y0, r0), (x1, y1, r1), (ux, uy))
            }
            Kind::Conic { x, y, start } => {
                let (ux, uy) = self.inverse.apply(fx, fy);
                let angle = (uy - y).atan2(ux - x) - start;
                Some((angle / TAU).rem_euclid(1.0))
            }
        }
    }

    /// The straight RGBA color at offset `t`, clamped to the first and last
    /// stop, before its rounding to 8 bits.
    fn color_f(&self, t: f64) -> Option<[f32; 4]> {
        let stops: &[Stop] = &self.stops;
        let first = stops.first()?;
        let last = stops.last()?;
        if !t.is_finite() {
            return None;
        }
        let i = stops.partition_point(|s| s.offset <= t);
        let color = if i == 0 {
            first.color
        } else if i == stops.len() {
            last.color
        } else {
            let (a, b) = (stops.get(i - 1)?, stops.get(i)?);
            let f = ((t - a.offset) / (b.offset - a.offset)) as f32;
            let mut c = [0f32; 4];
            for (k, out) in c.iter_mut().enumerate() {
                *out = a.color[k] + (b.color[k] - a.color[k]) * f;
            }
            c
        };
        Some(color)
    }

    /// The straight RGBA color at offset `t` in 8 bits.
    #[cfg(test)]
    fn color_at(&self, t: f64) -> Option<[u8; 4]> {
        let color = self.color_f(t)?;
        Some(color.map(|v| (v + 0.5).floor().clamp(0.0, 255.0) as u8))
    }
}

/// The sources that a gradient gives the pixels of one fill.
pub(crate) struct Sources<'p, 'a> {
    paint: &'p Paint<'a>,
    ga: f64,
    float: bool,
    /// The premultiplied colors at `TABLE` offsets from 0 to 1, for a large
    /// fill (see [`Paint::shade_at_offset`]).
    table: Option<Vec<[f32; 4]>>,
}

/// The dither thresholds of Chromium's gradients (measured with the cases
/// `gradient-dither-*` of `tools/probes/canvas-2d.json`: a gradient of one
/// level over 1e5 px, placed at 65 fractions): the value of the cell is the
/// first of 64 equal steps of the fraction that turns the cell's channel up
/// to the next level. The pattern has the period 8 in both directions.
const DITHER: [[u8; 8]; 8] = [
    [64, 16, 52, 4, 61, 13, 49, 1],
    [32, 48, 20, 36, 29, 45, 17, 33],
    [56, 8, 60, 12, 53, 5, 57, 9],
    [24, 40, 28, 44, 21, 37, 25, 41],
    [62, 14, 50, 2, 63, 15, 51, 3],
    [30, 46, 18, 34, 31, 47, 19, 35],
    [54, 6, 58, 10, 55, 7, 59, 11],
    [22, 38, 26, 42, 23, 39, 27, 43],
];

/// The dither of device pixel `(x, y)`: what is added to a premultiplied
/// color channel (in levels) before it is cut down to its whole part.
#[inline]
fn dither(x: u32, y: u32) -> f32 {
    let k = DITHER[(y & 7) as usize][(x & 7) as usize];
    (64.5 - f32::from(k)) * (1.0 / 64.0)
}

impl Sources<'_, '_> {
    /// The source of device pixel `(x, y)`: transparent where the gradient
    /// paints nothing. The color channels are dithered, the alpha is
    /// rounded (measured: Chromium does not dither it).
    #[inline]
    pub(crate) fn at(&self, x: u32, y: u32) -> Source {
        let Some((shade, d)) = self.shade(x, y) else {
            return Source::TRANSPARENT;
        };
        let alpha = alpha_byte(shade[3]);
        let channel = |v: f32| channel_byte(v, d, alpha);
        let premul = [
            channel(shade[0]),
            channel(shade[1]),
            channel(shade[2]),
            alpha,
        ];
        if self.float {
            return Source::from_premul(premul, 1.0, true);
        }
        Source {
            premul,
            float: graded(shade, d),
            graded: true,
        }
    }

    /// The positions along the gradient of the pixels `x0..` of line `y`,
    /// one for each element of `out` (`None` where the gradient paints
    /// nothing): [`Paint::offset_at`] of each, in a loop of its own, so
    /// that the square roots and divisions of many pixels overlap.
    pub(crate) fn offsets(&self, x0: u32, y: u32, out: &mut [Option<f64>]) {
        // A loop for the radial kind (the hit flash of the voxel game), with
        // the arithmetic of `offset_at` inlined: its terms that do not
        // depend on the pixel are computed once, with the same values.
        if let Kind::Radial {
            x0: cx0,
            y0: cy0,
            r0,
            x1,
            y1,
            r1,
        } = self.paint.kind
        {
            let fy = f64::from(y) + 0.5;
            for (t, x) in out.iter_mut().zip(x0..) {
                let (ux, uy) = self.paint.inverse.apply(f64::from(x) + 0.5, fy);
                *t = radial_offset((cx0, cy0, r0), (x1, y1, r1), (ux, uy));
            }
            return;
        }
        for (t, x) in out.iter_mut().zip(x0..) {
            *t = self.paint.offset_at(x, y);
        }
    }

    /// The `float` of the source of device pixel `(x, y)` at the position
    /// `t` along the gradient ([`Sources::offsets`]), for the operations of
    /// `graded_blend`: [`Sources::at`] without the bytes.
    #[inline]
    pub(crate) fn graded_at(&self, t: f64, x: u32, y: u32) -> [f32; 4] {
        graded(self.shade_at(t), dither(x, y))
    }

    /// The premultiplied color (as floats, before any rounding) and the
    /// dither of device pixel `(x, y)`; `None` where the gradient paints
    /// nothing.
    #[inline]
    fn shade(&self, x: u32, y: u32) -> Option<([f32; 4], f32)> {
        let t = self.paint.offset_at(x, y)?;
        Some((self.shade_at(t), dither(x, y)))
    }

    /// The premultiplied color (as floats, before any rounding) at the
    /// position `t` along the gradient.
    #[inline]
    fn shade_at(&self, t: f64) -> [f32; 4] {
        match &self.table {
            Some(table) if t.is_finite() => table_shade(table, t),
            _ => self.paint.shade_at_offset(t, self.ga),
        }
    }
}

/// `floor(a + 0.5)` clamped to 0..=255 (the alpha of a gradient's pixel):
/// the cast truncates, which is the floor of a number that is not negative,
/// and saturates (a negative number and NaN give 0), without the call of the
/// library's `floor` that the baseline x86-64 target makes.
#[inline]
fn alpha_byte(a: f32) -> u8 {
    (a + 0.5) as u8
}

/// `floor(v + d)` clamped to `0..=alpha` (a dithered color channel), the
/// same way as [`alpha_byte`].
#[inline]
fn channel_byte(v: f32, d: f32, alpha: u8) -> u8 {
    ((v + d) as u32).min(u32::from(alpha)) as u8
}

/// What the operations of `graded_blend` read of a gradient's pixel: the
/// color after the dither `d` (the threshold's offset from the middle of a
/// level), cut to the alpha, and not rounded; the alpha over 255.
#[inline]
fn graded(shade: [f32; 4], d: f32) -> [f32; 4] {
    let offset = d - 0.5;
    let cut = |v: f32| (v + offset).clamp(0.0, shade[3]) * INV255;
    [
        cut(shade[0]),
        cut(shade[1]),
        cut(shade[2]),
        shade[3] * INV255,
    ]
}

/// The color at offset `t` from a table of `TABLE` equal steps, interpolated
/// between the two nearest entries.
#[inline]
fn table_shade(table: &[[f32; 4]], t: f64) -> [f32; 4] {
    let x = t.clamp(0.0, 1.0) * (TABLE - 1) as f64;
    let i = (x as usize).min(TABLE - 2);
    let f = (x - i as f64) as f32;
    match (table.get(i), table.get(i + 1)) {
        (Some(a), Some(b)) => [
            a[0] + (b[0] - a[0]) * f,
            a[1] + (b[1] - a[1]) * f,
            a[2] + (b[2] - a[2]) * f,
            a[3] + (b[3] - a[3]) * f,
        ],
        _ => [0.0; 4],
    }
}

/// The offset of the point on the two-circle gradient (HTML "createRadial
/// Gradient": the largest `w` for which the circle at `w` contains the point
/// and has a radius of at least 0); `None` if there is none or the circles
/// are the same.
#[inline]
fn radial_offset(
    (x0, y0, r0): (f64, f64, f64),
    (x1, y1, r1): (f64, f64, f64),
    (ux, uy): (f64, f64),
) -> Option<f64> {
    let (dx, dy, dr) = (x1 - x0, y1 - y0, r1 - r0);
    let (px, py) = (ux - x0, uy - y0);
    let a = dx * dx + dy * dy - dr * dr;
    let b = px * dx + py * dy + r0 * dr;
    let c = px * px + py * py - r0 * r0;
    let radius_ok = |w: f64| w.is_finite() && r0 + w * dr >= 0.0;
    if a == 0.0 {
        if b == 0.0 {
            return None;
        }
        let w = c / (2.0 * b);
        return radius_ok(w).then_some(w);
    }
    let disc = b * b - a * c;
    if disc < 0.0 {
        return None;
    }
    let root = disc.sqrt();
    let (w1, w2) = ((b + root) / a, (b - root) / a);
    let (high, low) = if w1 >= w2 { (w1, w2) } else { (w2, w1) };
    if radius_ok(high) {
        Some(high)
    } else if radius_ok(low) {
        Some(low)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paint(g: &Gradient) -> Paint<'_> {
        g.paint(Matrix::IDENTITY)
    }

    #[test]
    fn a_linear_gradient_interpolates_and_extends() {
        let g = Gradient::linear(0.0, 0.0, 32.0, 0.0);
        g.add_color_stop(0.0, [0, 0, 0, 255]);
        g.add_color_stop(1.0, [255, 255, 255, 255]);
        let p = paint(&g);
        assert_eq!(p.at(0, 0), Some([4, 4, 4, 255]));
        assert_eq!(p.at(31, 5), Some([251, 251, 251, 255]));
        let g = Gradient::linear(8.0, 0.0, 12.0, 0.0);
        g.add_color_stop(0.0, [255, 0, 0, 255]);
        g.add_color_stop(1.0, [0, 0, 255, 255]);
        let p = paint(&g);
        assert_eq!(p.at(0, 0), Some([255, 0, 0, 255]));
        assert_eq!(p.at(20, 0), Some([0, 0, 255, 255]));
    }

    /// Chromium's answer (case `gradient-dither-opaque`): a gradient from 100 to 101
    /// that is at 100.5 in the pixels shows 101 in a checkerboard (the odd
    /// columns of the even rows; row 0 of the measured tile: `23232323`).
    #[test]
    fn a_gradient_is_dithered_with_chromiums_pattern() {
        let g = Gradient::linear(-50_000.0, 0.0, 50_000.0, 0.0);
        g.add_color_stop(0.0, [100, 100, 100, 255]);
        g.add_color_stop(1.0, [101, 101, 101, 255]);
        let p = paint(&g);
        for pixels in [64, 1 << 20] {
            let sources = p.sources(1.0, false, pixels);
            for y in 0..8 {
                for x in 0..8 {
                    let source = sources.at(x, y);
                    assert_eq!(source.premul[3], 255);
                    assert_eq!(source.premul[0] == 101, (x + y) % 2 == 1, "{x},{y}");
                }
            }
        }
    }

    #[test]
    fn stops_keep_their_order_and_sort_by_offset() {
        let g = Gradient::linear(0.0, 0.0, 32.0, 0.0);
        g.add_color_stop(1.0, [0, 0, 255, 255]);
        g.add_color_stop(0.0, [255, 0, 0, 255]);
        g.add_color_stop(0.5, [0, 255, 0, 255]);
        g.add_color_stop(0.5, [255, 255, 255, 255]);
        let p = paint(&g);
        assert_eq!(p.at(1, 0).map(|c| c[0] > 200), Some(true));
        // Before the hard edge: green; after it: white.
        assert_eq!(p.at(15, 0).map(|c| c[1] > 240 && c[0] < 20), Some(true));
        assert_eq!(p.at(16, 0).map(|c| c[0] > 240 && c[2] > 250), Some(true));
    }

    #[test]
    fn degenerate_gradients_paint_nothing() {
        let g = Gradient::linear(5.0, 5.0, 5.0, 5.0);
        g.add_color_stop(0.0, [255, 0, 0, 255]);
        assert!(paint(&g).is_empty());
        let g = Gradient::linear(0.0, 0.0, 5.0, 5.0);
        assert!(paint(&g).is_empty());
        let g = Gradient::radial(8.0, 8.0, 5.0, 8.0, 8.0, 5.0);
        g.add_color_stop(0.0, [255, 0, 0, 255]);
        assert!(paint(&g).is_empty());
        let g = Gradient::radial(8.0, 8.0, 0.0, 8.0, 8.0, 0.0);
        g.add_color_stop(0.0, [255, 0, 0, 255]);
        assert_eq!(paint(&g).at(8, 8), None);
    }

    #[test]
    fn one_stop_paints_everywhere() {
        let g = Gradient::linear(0.0, 0.0, 32.0, 0.0);
        g.add_color_stop(0.5, [255, 0, 0, 255]);
        let p = paint(&g);
        assert_eq!(p.at(0, 0), Some([255, 0, 0, 255]));
        assert_eq!(p.at(31, 0), Some([255, 0, 0, 255]));
    }

    #[test]
    fn a_radial_gradient_grows_from_the_inner_circle() {
        let g = Gradient::radial(8.0, 8.0, 0.0, 8.0, 8.0, 8.0);
        g.add_color_stop(0.0, [255, 255, 255, 255]);
        g.add_color_stop(1.0, [0, 0, 0, 255]);
        let p = paint(&g);
        let centre = p.at(8, 8).map(|c| c[0]);
        let edge = p.at(15, 8).map(|c| c[0]);
        assert!(centre > Some(225), "{centre:?}");
        assert!(edge < Some(20), "{edge:?}");
        // Outside the outer circle: the last stop continues.
        assert_eq!(p.at(0, 0), Some([0, 0, 0, 255]));
        // With an inner circle, the inside is the first stop.
        let g = Gradient::radial(8.0, 8.0, 3.0, 8.0, 8.0, 8.0);
        g.add_color_stop(0.0, [255, 255, 255, 255]);
        g.add_color_stop(1.0, [0, 0, 0, 255]);
        assert_eq!(paint(&g).at(8, 8), Some([255, 255, 255, 255]));
    }

    #[test]
    fn transparent_stops_interpolate_without_premultiplication() {
        let g = Gradient::linear(0.0, 0.0, 32.0, 0.0);
        g.add_color_stop(0.0, [255, 0, 0, 255]);
        g.add_color_stop(1.0, [0, 0, 0, 0]);
        let c = paint(&g).at(12, 0).unwrap_or_default();
        // The red falls with the alpha: both are about 255 * (1 - 12.5 / 32).
        assert!((i32::from(c[0]) - i32::from(c[3])).abs() <= 1, "{c:?}");
    }

    #[test]
    fn a_conic_gradient_turns_around_its_center() {
        let g = Gradient::conic(0.0, 8.0, 8.0);
        g.add_color_stop(0.0, [0, 0, 0, 255]);
        g.add_color_stop(1.0, [255, 255, 255, 255]);
        let p = paint(&g);
        // Just below the center is a quarter turn (a little less, the pixel
        // center is off the axis): a quarter of the way.
        let c = p.at(8, 12).map_or(0, |c| c[0]);
        assert!((55..=64).contains(&c), "{c}");
    }

    #[test]
    fn the_stops_are_bounded() {
        let g = Gradient::linear(0.0, 0.0, 1.0, 0.0);
        let mut accepted = 0;
        for i in 0..(MAX_STOPS + 10) {
            if g.add_color_stop(i as f64 / (MAX_STOPS as f64 + 10.0), [0, 0, 0, 255]) {
                accepted += 1;
            }
        }
        assert_eq!(accepted, MAX_STOPS);
    }

    /// M23 step 6: the bytes of a gradient's pixel equal the floors they replace, for the
    /// levels, the values next to them, negative and large values and NaN.
    #[test]
    fn the_bytes_equal_the_floors() {
        let mut values = vec![-1.0, -0.5, -0.0, 0.0, 255.5, 256.0, 1e9, f32::NAN];
        for k in 0..=1100u16 {
            let v = f32::from(k) / 4.0 - 0.5;
            values.extend([v, v.next_up(), v.next_down()]);
        }
        for &a in &values {
            let alpha = (a + 0.5).floor().clamp(0.0, 255.0) as u8;
            assert_eq!(alpha_byte(a), alpha, "alpha {a:e}");
            for d in (1..=64u8).map(|k| (64.5 - f32::from(k)) * (1.0 / 64.0)) {
                for alpha in [0, 1, 128, 255] {
                    let floor = ((a + d).floor().clamp(0.0, f32::from(alpha))) as u8;
                    assert_eq!(channel_byte(a, d, alpha), floor, "channel {a:e} {d}");
                }
            }
        }
    }
}
