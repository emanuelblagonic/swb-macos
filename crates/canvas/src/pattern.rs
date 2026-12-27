//! `CanvasPattern` (HTML "patterns",
//! <https://html.spec.whatwg.org/multipage/canvas.html#patterns>; ADR 0071):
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::px;
    use crate::{Canvas, DocumentCanvasState, FillStyle};

    /// A 4 x 4 tile: red top left 2 x 2, blue bottom right 2 x 2, the rest
    /// transparent.
    fn tile() -> Arc<Pixmap> {
        let mut pixmap = Pixmap::new(4, 4).expect("a pixmap");
        let data = pixmap.data_mut();
        for y in 0..4usize {
            for x in 0..4usize {
                let i = (y * 4 + x) * 4;
                let color = match (x < 2 && y < 2, x >= 2 && y >= 2) {
                    (true, _) => [255, 0, 0, 255],
                    (_, true) => [0, 0, 255, 255],
                    _ => [0, 0, 0, 0],
                };
                data[i..i + 4].copy_from_slice(&color);
            }
        }
        Arc::new(pixmap)
    }

    /// A canvas of 12 x 12 whose fill style is a pattern of the tile.
    fn filled(repeat: (bool, bool), transform: Option<Matrix>) -> Canvas {
        let mut c = Canvas::new(12, 12, false, &DocumentCanvasState::default());
        let pattern = Pattern::new(tile(), (1.0, 1.0), repeat, true);
        if let Some(m) = transform {
            pattern.set_transform(&m);
        }
        c.state_mut().fill = FillStyle {
            pattern: Some(PatternRef(pattern)),
            ..FillStyle::default()
        };
        c.state_mut().smoothing = false;
        c.fill_rect(0.0, 0.0, 12.0, 12.0);
        c
    }

    #[test]
    fn a_repeating_pattern_tiles_the_plane() {
        let c = filled((true, true), None);
        for (x, y, want) in [
            (0, 0, "ff0000ff"),
            (4, 4, "ff0000ff"),
            (9, 1, "ff0000ff"),
            (2, 2, "0000ffff"),
            (11, 11, "0000ffff"),
            (3, 0, "00000000"),
        ] {
            assert_eq!(px(&c, x, y), want, "({x}, {y})");
        }
    }

    #[test]
    fn the_repetitions_leave_the_other_directions_empty() {
        let x_only = filled((true, false), None);
        assert_eq!(px(&x_only, 4, 0), "ff0000ff");
        assert_eq!(px(&x_only, 0, 4), "00000000");
        let y_only = filled((false, true), None);
        assert_eq!(px(&y_only, 0, 4), "ff0000ff");
        assert_eq!(px(&y_only, 4, 0), "00000000");
        let neither = filled((false, false), None);
        assert_eq!(px(&neither, 0, 0), "ff0000ff");
        assert_eq!(px(&neither, 4, 4), "00000000");
        assert_eq!(px(&neither, 2, 2), "0000ffff");
    }

    #[test]
    fn the_transform_of_the_pattern_moves_and_scales_it() {
        let moved = filled(
            (true, true),
            Some(Matrix::new(1.0, 0.0, 0.0, 1.0, 1.0, 0.0)),
        );
        assert_eq!(px(&moved, 0, 0), "00000000");
        assert_eq!(px(&moved, 1, 0), "ff0000ff");
        let scaled = filled(
            (true, true),
            Some(Matrix::new(2.0, 0.0, 0.0, 2.0, 0.0, 0.0)),
        );
        assert_eq!(px(&scaled, 3, 3), "ff0000ff");
        assert_eq!(px(&scaled, 4, 4), "0000ffff");
        // A matrix with a non-finite number is ignored.
        let p = Pattern::new(tile(), (1.0, 1.0), (true, true), true);
        p.set_transform(&Matrix::new(f64::NAN, 0.0, 0.0, 1.0, 0.0, 0.0));
        assert!(p.paint(&Matrix::IDENTITY, false).is_some());
    }

    #[test]
    fn a_singular_matrix_paints_nothing_and_the_origin_flag_is_kept() {
        let p = Pattern::new(tile(), (1.0, 1.0), (true, true), false);
        assert!(!p.origin_clean());
        assert!(
            p.paint(&Matrix::new(0.0, 0.0, 0.0, 0.0, 0.0, 0.0), true)
                .is_none()
        );
        let clear = filled(
            (true, true),
            Some(Matrix::new(0.0, 0.0, 0.0, 1.0, 0.0, 0.0)),
        );
        assert_eq!(px(&clear, 0, 0), "00000000");
    }

    #[test]
    fn the_density_of_an_image_scales_the_tile() {
        let mut c = Canvas::new(8, 8, false, &DocumentCanvasState::default());
        // 2 image pixels per pattern unit: the tile is 2 units wide.
        let p = Pattern::new(tile(), (2.0, 2.0), (true, true), true);
        c.state_mut().fill.pattern = Some(PatternRef(p));
        c.state_mut().smoothing = false;
        c.fill_rect(0.0, 0.0, 8.0, 8.0);
        assert_eq!(px(&c, 0, 0), "ff0000ff");
        assert_eq!(px(&c, 1, 1), "0000ffff");
        assert_eq!(px(&c, 2, 2), "ff0000ff");
    }

    #[test]
    fn the_saved_states_hold_their_patterns() {
        let mut c = Canvas::new(4, 4, false, &DocumentCanvasState::default());
        let p = PatternRef(Pattern::new(tile(), (1.0, 1.0), (true, true), true));
        let id = p.id();
        c.state_mut().stroke.pattern = Some(p);
        assert!(c.pattern_ids().contains(&id));
        c.save();
        c.state_mut().stroke = FillStyle::default();
        assert!(c.pattern_ids().contains(&id));
        c.restore();
        c.restore();
        assert!(c.pattern_ids().contains(&id));
        c.state_mut().stroke = FillStyle::default();
        assert!(c.pattern_ids().is_empty());
    }

    #[test]
    fn a_pattern_of_another_origin_taints_by_the_flag_only() {
        let mut c = Canvas::new(4, 4, false, &DocumentCanvasState::default());
        assert!(c.origin_clean());
        c.taint();
        assert!(!c.origin_clean());
    }

    #[test]
    fn the_charge_of_the_pixels_is_shared_by_the_patterns_of_one_image() {
        let budget = DocumentCanvasState::new(1 << 20);
        let pixels = tile();
        let a = budget.charge_shared(&pixels).expect("a charge");
        let b = budget.charge_shared(&pixels).expect("a charge");
        assert_eq!(budget.used(), 64);
        drop(a);
        assert_eq!(budget.used(), 64);
        drop(b);
        assert_eq!(budget.used(), 0);
        let big = Arc::new(Pixmap::new(1000, 1000).expect("a pixmap"));
        assert!(budget.charge_shared(&big).is_none());
    }
}
