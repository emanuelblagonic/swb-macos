//! The arithmetic of the blits that the layer does itself on macOS (ADR
//! 0181 section 6): the destination pixels that a blit writes, the pixels
//! of the read buffer that each of them takes, and the sRGB conversions.
//! No driver calls.
//!
//! OpenGL ES 3.0.6 §4.3.3 gives the rules: the pixels of the read buffer
//! are stretched over the destination rectangle, with the filter of the
//! call; where the source rectangle leaves the read buffer, the
//! corresponding pixels of the destination stay as they are; an sRGB read
//! buffer is decoded before the filter, and an sRGB draw buffer encoded
//! after it (§3.8.16 and §4.1.8). The edge rule is the one measured in
//! Chrome 159: the blit writes the pixels between the rounded images of
//! the two edges of the read buffer, where a half rounds up (so a pixel
//! whose centre is the image of an edge is written at the high edge and
//! not at the low one).
//!
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/es_spec_3.0.pdf>

/// The quotient of `n` by `d` rounded down; `d` is not 0.
fn floor_div(n: i128, d: i128) -> i128 {
    if d > 0 {
        n.div_euclid(d)
    } else {
        (-n).div_euclid(-d)
    }
}

/// The pixels of the read buffer that one destination pixel takes on one
/// axis: `first` with the weight `1 - weight`, `second` with `weight`.
/// With the filter `NEAREST` the two are the same pixel and the weight is
/// 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tap {
    pub(crate) first: u32,
    pub(crate) second: u32,
    pub(crate) weight: f32,
}

/// One axis of a blit: the source edge `s0` goes to the destination edge
/// `d0`, and a step of `b` destination pixels is a step of `a` source
/// pixels (the other edges are `s0 + a` and `d0 + b`; each can be below
/// its first edge). The values are those of four `i32`, so no product
/// below leaves an `i128`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Axis {
    s0: i128,
    a: i128,
    d0: i128,
    b: i128,
}

impl Axis {
    /// The axis from `s0..s1` to `d0..d1`; `None` for an empty source or
    /// destination (the blit writes nothing).
    pub(crate) fn new(s0: i32, s1: i32, d0: i32, d1: i32) -> Option<Axis> {
        if s0 == s1 || d0 == d1 {
            return None;
        }
        Some(Axis {
            s0: i128::from(s0),
            a: i128::from(s1) - i128::from(s0),
            d0: i128::from(d0),
            b: i128::from(d1) - i128::from(d0),
        })
    }

    /// True when a source pixel covers one destination pixel: the filter
    /// `LINEAR` then takes one pixel each.
    pub(crate) fn same_scale(&self) -> bool {
        self.a.abs() == self.b.abs()
    }

    /// The destination pixels of the rectangle, `low..high`.
    pub(crate) fn destination(&self) -> (i64, i64) {
        let (low, high) = (self.d0.min(self.d0 + self.b), self.d0.max(self.d0 + self.b));
        (low as i64, high as i64)
    }

    /// The image of the source edge `k` in the destination, rounded (a
    /// half goes up): `d0 + (k - s0) * b / a`.
    fn edge(&self, k: i128) -> i128 {
        self.d0 + floor_div(2 * (k - self.s0) * self.b + self.a, 2 * self.a)
    }

    /// The destination pixels `low..high` that the blit writes when the
    /// read buffer has `size` pixels on this axis (the module docs);
    /// `low == high` for none.
    pub(crate) fn written(&self, size: u32) -> (i64, i64) {
        let (first, second) = (self.edge(0), self.edge(i128::from(size)));
        let (low, high) = self.destination();
        let low = i128::from(low).max(first.min(second));
        let high = i128::from(high).min(first.max(second)).max(low);
        (low as i64, high as i64)
    }

    /// The source point of the centre of destination pixel `x`, as a
    /// fraction with a positive denominator:
    /// `s0 + (x + 1/2 - d0) * a / b`.
    fn point(&self, x: i64) -> (i128, i128) {
        let numerator = 2 * self.b * self.s0 + (2 * (i128::from(x) - self.d0) + 1) * self.a;
        let denominator = 2 * self.b;
        if denominator < 0 {
            (-numerator, -denominator)
        } else {
            (numerator, denominator)
        }
    }

    /// What destination pixel `x` takes of a read buffer of `size` pixels
    /// (at least 1) on this axis: the pixel that holds the source point,
    /// or with `linear` the two pixels around it with their weights. The
    /// pixels are clamped to the read buffer (OpenGL ES 3.0.6 §4.3.3:
    /// `CLAMP_TO_EDGE`).
    pub(crate) fn tap(&self, x: i64, size: u32, linear: bool) -> Tap {
        let last = i128::from(size.max(1) - 1);
        let clamp = |index: i128| index.clamp(0, last) as u32;
        let (numerator, denominator) = self.point(x);
        if !linear {
            let index = clamp(floor_div(numerator, denominator));
            return Tap {
                first: index,
                second: index,
                weight: 0.0,
            };
        }
        // The point less half a pixel: the centres of the two pixels are
        // around it.
        let (numerator, denominator) = (2 * numerator - denominator, 2 * denominator);
        let first = floor_div(numerator, denominator);
        let rest = numerator - first * denominator;
        Tap {
            first: clamp(first),
            second: clamp(first + 1),
            weight: (rest as f64 / denominator as f64) as f32,
        }
    }
}

/// An sRGB component as a linear one (OpenGL ES 3.0.6 §3.8.16, equation
/// 3.26).
pub(crate) fn decode(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// The linear values of the 256 values of an sRGB byte.
pub(crate) fn decode_table() -> [f32; 256] {
    let mut table = [0.0; 256];
    for (byte, value) in table.iter_mut().enumerate() {
        *value = decode(byte as f32 / 255.0);
    }
    table
}

/// A linear component as an sRGB one (OpenGL ES 3.0.6 §4.1.8), from 0 to
/// 1; a value that is no number gives 0.
pub(crate) fn encode(value: f32) -> f32 {
    if value.is_nan() || value <= 0.0 {
        0.0
    } else if value < 0.003_130_8 {
        12.92 * value
    } else if value < 1.0 {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    } else {
        1.0
    }
}

/// A component from 0 to 1 as a byte, rounded; outside values are clamped
/// and a value that is no number gives 0.
fn byte(value: f32) -> u8 {
    // A float to integer cast saturates and gives 0 for no number.
    (value * 255.0 + 0.5) as u8
}

/// Rows of the read buffer as linear RGBA values, from the column `x0`
/// and the row `y0` on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rows<'a> {
    /// Four values a pixel, `width` pixels a row.
    pub(crate) pixels: &'a [f32],
    pub(crate) width: usize,
    pub(crate) x0: u32,
    pub(crate) y0: u32,
}

impl Rows<'_> {
    /// The pixel of the column `x` and the row `y` of the read buffer;
    /// zeros for one that the rows do not hold.
    fn pixel(&self, x: u32, y: u32) -> [f32; 4] {
        let at = |x: u32, y: u32| {
            let column = usize::try_from(x.checked_sub(self.x0)?).ok()?;
            let row = usize::try_from(y.checked_sub(self.y0)?).ok()?;
            if column >= self.width {
                return None;
            }
            let start = row
                .checked_mul(self.width)?
                .checked_add(column)?
                .checked_mul(4)?;
            let pixel = self.pixels.get(start..start.checked_add(4)?)?;
            <[f32; 4]>::try_from(pixel).ok()
        };
        at(x, y).unwrap_or([0.0; 4])
    }

    /// The pixel that the taps `column` and `row` give.
    fn filtered(&self, column: Tap, row: Tap) -> [f32; 4] {
        let along = |y: u32| {
            let first = self.pixel(column.first, y);
            if column.weight == 0.0 {
                return first;
            }
            mix(first, self.pixel(column.second, y), column.weight)
        };
        let first = along(row.first);
        if row.weight == 0.0 {
            return first;
        }
        mix(first, along(row.second), row.weight)
    }

    /// One row of the destination: a pixel for each tap of `columns`,
    /// with the tap `row`, added to `out`.
    pub(crate) fn filter_row(&self, columns: &[Tap], row: Tap, out: &mut Vec<f32>) {
        for &column in columns {
            out.extend_from_slice(&self.filtered(column, row));
        }
    }
}

/// `first * (1 - weight) + second * weight` for each component.
fn mix(first: [f32; 4], second: [f32; 4], weight: f32) -> [f32; 4] {
    let mut out = [0.0; 4];
    for ((out, a), b) in out.iter_mut().zip(first).zip(second) {
        *out = a * (1.0 - weight) + b * weight;
    }
    out
}

/// The pixels of an sRGB read buffer (`RGBA`, `UNSIGNED_BYTE`) as linear
/// values: the colors decoded with `table` ([`decode_table`]), the alpha
/// as it is.
pub(crate) fn linear_of_srgb_bytes(bytes: &[u8], table: &[f32; 256]) -> Vec<f32> {
    let mut out = Vec::with_capacity(bytes.len());
    for &[red, green, blue, alpha] in bytes.as_chunks::<4>().0 {
        let color = |value: u8| table[usize::from(value)];
        out.extend_from_slice(&[
            color(red),
            color(green),
            color(blue),
            f32::from(alpha) / 255.0,
        ]);
    }
    out
}

/// The values of a read (`RGBA`, `FLOAT`) from the bytes that the driver
/// wrote.
pub(crate) fn floats_of_bytes(bytes: &[u8]) -> Vec<f32> {
    let values = bytes.as_chunks::<4>().0;
    values
        .iter()
        .map(|&value| f32::from_ne_bytes(value))
        .collect()
}

/// Linear pixels as the bytes of an sRGB image (`RGBA`, `UNSIGNED_BYTE`):
/// the colors encoded, the alpha as it is.
pub(crate) fn srgb_bytes(linear: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(linear.len());
    for &[red, green, blue, alpha] in linear.as_chunks::<4>().0 {
        let color = |value: f32| byte(encode(value));
        out.extend_from_slice(&[color(red), color(green), color(blue), byte(alpha)]);
    }
    out
}

/// Pixels as the bytes of an upload of `RGBA`, `FLOAT`.
pub(crate) fn float_bytes(pixels: &[f32]) -> Vec<u8> {
    pixels
        .iter()
        .flat_map(|value| value.to_ne_bytes())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(s: [i32; 2], d: [i32; 2]) -> Axis {
        Axis::new(s[0], s[1], d[0], d[1]).expect("an axis that is not empty")
    }

    /// The cases of the probe `blit-outside` with a read buffer of 8
    /// pixels; the answers are Chrome's.
    #[test]
    fn the_pixels_that_a_blit_writes() {
        let cases = [
            ([-2, 4], [1, 4], (2, 4)),
            ([-2, 4], [1, 7], (3, 7)),
            ([0, 6], [7, 10], (7, 10)),
            ([-2, 4], [10, 2], (2, 7)),
            ([4, -2], [1, 7], (1, 5)),
            ([2, 12], [0, 5], (0, 3)),
            ([-3, 11], [0, 8], (2, 6)),
            ([6, 20], [0, 7], (0, 1)),
            // None: the two ends are equal.
            ([-8, -1], [0, 8], (9, 9)),
            ([0, 8], [0, 8], (0, 8)),
            ([-100_000, 100_000], [0, 8], (4, 4)),
            // A pixel whose centre is the image of an edge of the read
            // buffer: written at the high edge only.
            ([-1, 7], [0, 4], (1, 4)),
            ([7, -1], [0, 4], (0, 4)),
            ([1, 9], [0, 4], (0, 4)),
            ([9, 1], [0, 4], (1, 4)),
            ([1, 9], [4, 0], (1, 4)),
            ([-1, 7], [4, 0], (0, 4)),
            ([-2, 10], [0, 3], (1, 3)),
            ([10, -2], [0, 3], (1, 3)),
            ([0, i32::MAX], [0, 8], (0, 0)),
            ([i32::MIN, i32::MAX], [i32::MIN, i32::MAX], (0, 8)),
        ];
        for (s, d, expected) in cases {
            assert_eq!(axis(s, d).written(8), expected, "{s:?} to {d:?}");
        }
        assert_eq!(Axis::new(3, 3, 0, 8), None);
        assert_eq!(Axis::new(0, 8, 2, 2), None);
    }

    #[test]
    fn the_source_pixels_of_a_destination_pixel() {
        // 4 pixels over 8: the centres at 0.25, 0.75, 1.25, ...
        let double = axis([0, 4], [0, 8]);
        let taps: Vec<Tap> = (0..8).map(|x| double.tap(x, 4, false)).collect();
        let nearest: Vec<u32> = taps.iter().map(|t| t.first).collect();
        assert_eq!(nearest, [0, 0, 1, 1, 2, 2, 3, 3]);
        let linear: Vec<(u32, u32, f32)> = (0..4)
            .map(|x| double.tap(x, 4, true))
            .map(|t| (t.first, t.second, t.weight))
            .collect();
        assert_eq!(
            linear,
            [(0, 0, 0.75), (0, 1, 0.25), (0, 1, 0.75), (1, 2, 0.25)]
        );
        // Reversed, and over the high edge: clamped.
        let reversed = axis([4, 0], [0, 8]);
        assert_eq!(reversed.tap(0, 4, false).first, 3);
        let high = reversed.tap(0, 4, true);
        assert_eq!((high.first, high.second, high.weight), (3, 3, 0.25));
        // Half the size: a centre on the edge of two pixels takes both.
        let half = axis([0, 8], [0, 4]).tap(1, 8, true);
        assert_eq!((half.first, half.second, half.weight), (2, 3, 0.5));
        assert_eq!(axis([0, 8], [0, 4]).tap(1, 8, false).first, 3);
        // The largest values do not overflow.
        let wide = axis([i32::MIN, i32::MAX], [i32::MAX, i32::MIN]);
        assert_eq!(wide.tap(i64::from(i32::MAX) - 1, 8, false).first, 0);
        assert!(axis([0, 4], [0, 4]).same_scale() && axis([4, 0], [0, 4]).same_scale());
        assert!(!double.same_scale());
    }

    #[test]
    fn srgb_conversions() {
        let table = decode_table();
        assert_eq!(table[0], 0.0);
        assert_eq!(table[255], 1.0);
        assert!((table[128] - 0.215_86).abs() < 1e-4);
        assert!((encode(0.215_86) * 255.0 - 128.0).abs() < 0.01);
        assert_eq!(encode(-1.0), 0.0);
        assert_eq!(encode(f32::NAN), 0.0);
        assert_eq!(encode(7.0), 1.0);
        // Every byte comes back.
        for (value, &linear) in table.iter().enumerate() {
            assert_eq!(srgb_bytes(&[linear, linear, linear, 0.5])[0], value as u8);
        }
        assert_eq!(srgb_bytes(&[0.0, 1.0, f32::NAN, 0.5]), [0, 255, 0, 128]);
        assert_eq!(
            linear_of_srgb_bytes(&[0, 255, 128, 51], &table),
            [0.0, 1.0, table[128], 0.2]
        );
        let floats = [0.25, -1.5, f32::INFINITY, 1.0];
        assert_eq!(floats_of_bytes(&float_bytes(&floats)), floats);
    }

    #[test]
    fn a_filtered_row() {
        // 2 x 2 pixels from the column 3 and the row 5 on; the red values.
        let mut pixels = Vec::new();
        for red in [0.0, 1.0, 2.0, 3.0] {
            pixels.extend_from_slice(&[red, 0.0, 0.0, 1.0]);
        }
        let rows = Rows {
            pixels: &pixels,
            width: 2,
            x0: 3,
            y0: 5,
        };
        let tap = |first, second, weight| Tap {
            first,
            second,
            weight,
        };
        let mut out = Vec::new();
        let columns = [tap(3, 3, 0.0), tap(3, 4, 0.5), tap(4, 4, 0.0)];
        rows.filter_row(&columns, tap(5, 6, 0.25), &mut out);
        let red: Vec<f32> = out.as_chunks::<4>().0.iter().map(|p| p[0]).collect();
        assert_eq!(red, [0.5, 1.0, 1.5]);
        // One pixel takes no part of an infinite neighbour.
        let infinite = [1.0, 0.0, 0.0, 1.0, f32::INFINITY, 0.0, 0.0, 1.0];
        let rows = Rows {
            pixels: &infinite,
            width: 2,
            x0: 0,
            y0: 0,
        };
        assert_eq!(rows.filtered(tap(0, 0, 0.0), tap(0, 0, 0.0))[0], 1.0);
        // A pixel outside the rows is zeros, not a panic.
        assert_eq!(rows.filtered(tap(9, 9, 0.0), tap(7, 7, 0.0)), [0.0; 4]);
    }
}
