//! `CanvasPattern` (HTML "patterns",
//! <https://html.spec.whatwg.org/multipage/canvas.html#patterns>; ADR 0067):
//! a snapshot of an image that a fill or stroke style tiles, with the
//! transform of the pattern under the transform of the context.
//!
//! A pixel takes the color of the image at the pattern point under its
//! center: bilinear between the four nearest image pixels with smoothing, the
//! nearest one without. Across the edge of a tile the pixels of the other
//! side are used when the pattern repeats in that direction, transparent
//! pixels when not.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use tiny_skia::Pixmap;

use crate::composite::Source;
use crate::matrix::Matrix;

/// A pattern.
#[derive(Debug)]
pub struct Pattern {
    pixmap: Arc<Pixmap>,
    /// Image pixels per CSS pixel (the density of an image).
    scale: (f64, f64),
    repeat: (bool, bool),
    /// `setTransform()`.
    transform: Cell<Matrix>,
    origin_clean: bool,
}

impl Pattern {
    /// A pattern of `pixmap` that repeats along x and y as `repeat` says.
    /// The image has `scale` pixels per pattern unit.
    pub fn new(
        pixmap: Arc<Pixmap>,
        scale: (f64, f64),
        repeat: (bool, bool),
        origin_clean: bool,
    ) -> Rc<Pattern> {
        Rc::new(Pattern {
            pixmap,
            scale,
            repeat,
            transform: Cell::new(Matrix::IDENTITY),
            origin_clean,
        })
    }

    /// False if the image came from another origin.
    pub fn origin_clean(&self) -> bool {
        self.origin_clean
    }

    /// The bytes of the image.
    pub fn bytes(&self) -> usize {
        self.pixmap.data().len()
    }

    /// `setTransform()`: a matrix with a non-finite number is ignored.
    pub fn set_transform(&self, m: &Matrix) {
        if m.is_finite() {
            self.transform.set(*m);
        }
    }

    /// The paint of the pattern under the context transform `ctm`, or `None`
    /// if the combined matrix has no inverse (nothing is painted).
    pub(crate) fn paint(&self, ctm: &Matrix, smoothing: bool) -> Option<PatternPaint<'_>> {
        let user = ctm.then_before(&self.transform.get());
        let unit = Matrix::new(1.0 / self.scale.0, 0.0, 0.0, 1.0 / self.scale.1, 0.0, 0.0);
        let inverse = user.then_before(&unit).inverse()?;
        // A whole translation reads pixels exactly.
        let whole = inverse.a == 1.0
            && inverse.d == 1.0
            && inverse.b == 0.0
            && inverse.c == 0.0
            && inverse.e.fract() == 0.0
            && inverse.f.fract() == 0.0;
        Some(PatternPaint {
            pattern: self,
            inverse,
            smoothing: smoothing && !whole,
        })
    }
}

/// A shared pattern: two references are equal if they are the same pattern.
#[derive(Clone, Debug)]
pub struct PatternRef(pub Rc<Pattern>);

impl PatternRef {
    /// A number that identifies the pattern while a reference to it lives.
    pub fn id(&self) -> usize {
        Rc::as_ptr(&self.0) as usize
    }
}

impl PartialEq for PatternRef {
    fn eq(&self, other: &PatternRef) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for PatternRef {}

/// A pattern under a transform.
pub(crate) struct PatternPaint<'a> {
    pattern: &'a Pattern,
    /// Device to image pixels.
    inverse: Matrix,
    smoothing: bool,
}

impl PatternPaint<'_> {
    /// The source of the device pixel `(x, y)`, its alpha times `alpha`.
    pub(crate) fn at(&self, x: u32, y: u32, alpha: f32, float: bool) -> Source {
        let (u, v) = self.inverse.apply(f64::from(x) + 0.5, f64::from(y) + 0.5);
        Source::from_premul(self.sample(u, v), alpha, float)
    }

    /// The premultiplied color at the image point `(u, v)`.
    fn sample(&self, u: f64, v: f64) -> [u8; 4] {
        if !(u.is_finite() && v.is_finite()) {
            return [0; 4];
        }
        let pixmap = &self.pattern.pixmap;
        let (w, h) = (f64::from(pixmap.width()), f64::from(pixmap.height()));
        let (rx, ry) = self.pattern.repeat;
        // Outside the tile without a repeat, and nothing to blend with.
        let reach = if self.smoothing { 0.5 } else { 0.0 };
        if (!rx && (u < -reach || u >= w + reach)) || (!ry && (v < -reach || v >= h + reach)) {
            return [0; 4];
        }
        let u = if rx { u.rem_euclid(w) } else { u };
        let v = if ry { v.rem_euclid(h) } else { v };
        if !self.smoothing {
            return self.texel(u.floor() as i64, v.floor() as i64);
        }
        let (u, v) = (u - 0.5, v - 0.5);
        let (x0, y0) = (u.floor(), v.floor());
        let (fx, fy) = ((u - x0) as f32, (v - y0) as f32);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let taps = [
            (self.texel(x0, y0), (1.0 - fx) * (1.0 - fy)),
            (self.texel(x0 + 1, y0), fx * (1.0 - fy)),
            (self.texel(x0, y0 + 1), (1.0 - fx) * fy),
            (self.texel(x0 + 1, y0 + 1), fx * fy),
        ];
        std::array::from_fn(|i| {
            let value: f32 = taps.iter().map(|(p, k)| f32::from(p[i]) * k).sum();
            (value + 0.5).clamp(0.0, 255.0) as u8
        })
    }

    /// The image pixel `(x, y)`, wrapped or transparent outside the image.
    fn texel(&self, x: i64, y: i64) -> [u8; 4] {
        let pixmap = &self.pattern.pixmap;
        let (w, h) = (i64::from(pixmap.width()), i64::from(pixmap.height()));
        let (rx, ry) = self.pattern.repeat;
        let x = if rx { x.rem_euclid(w) } else { x };
        let y = if ry { y.rem_euclid(h) } else { y };
        if x < 0 || y < 0 || x >= w || y >= h {
            return [0; 4];
        }
        let i = ((y * w + x) * 4) as usize;
        pixmap
            .data()
            .get(i..i + 4)
            .map_or([0; 4], |p| [p[0], p[1], p[2], p[3]])
    }
}
