//! The composite operations of `globalCompositeOperation` (HTML "2D
//! context", compositing:
//! <https://html.spec.whatwg.org/multipage/canvas.html#compositing>; the
//! operators of Compositing and Blending Level 1,
//! <https://www.w3.org/TR/compositing-1/>) and the blend of one source pixel
//! with one destination pixel, in 8-bit premultiplied RGBA.
//!
//! The arithmetic is fitted to the measured tables of Chromium 148's bytes
//! (the 8 x 8 tables of `composite-*` in `tools/probes/canvas-2d.json`;
//! fitted in M18 step 2a, ADR 0051 section 4); it is not taken from any
//! source code. Three families:
//!
//! - `source-over` with a solid color: `S + (D * (256 - Sa)) >> 8`, and with
//!   a partial coverage `c` the source first scaled by `(c + 1) / 256`.
//! - The other Porter-Duff operators and the separable blend modes that are
//!   no division (`multiply`, `screen`, `overlay`, `darken`, `lighten`,
//!   `hard-light`, `difference`, `exclusion`): integer arithmetic on 0..255;
//!   a sum of products is divided by 255 as `(x + 255) >> 8`, the single
//!   product of `source-in`, `source-out`, `destination-over`,
//!   `destination-in`, `destination-out` and `screen` is rounded exactly;
//!   the alpha of a blend mode is `Sa + Da * (255 - Sa) / 255`.
//! - `color-dodge`, `color-burn`, `soft-light` and the non-separable modes:
//!   `f32` arithmetic on 0..1 with the source premultiplied in float, the
//!   result rounded to even (`round_ties_even`), the luminance with fused
//!   multiply-adds (the form that fits the tables).
//!
//! tiny-skia's blend modes give other bytes (it rounds the products), so
//! the canvas blends with this module, not with tiny-skia's.

/// A composite operation: the 26 names of the standard and `clear`, which
/// Chromium also accepts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Composite {
    /// `source-over`.
    #[default]
    SourceOver,
    /// `source-in`.
    SourceIn,
    /// `source-out`.
    SourceOut,
    /// `source-atop`.
    SourceAtop,
    /// `destination-over`.
    DestinationOver,
    /// `destination-in`.
    DestinationIn,
    /// `destination-out`.
    DestinationOut,
    /// `destination-atop`.
    DestinationAtop,
    /// `lighter` (plus).
    Lighter,
    /// `copy`.
    Copy,
    /// `xor`.
    Xor,
    /// `multiply`.
    Multiply,
    /// `screen`.
    Screen,
    /// `overlay`.
    Overlay,
    /// `darken`.
    Darken,
    /// `lighten`.
    Lighten,
    /// `color-dodge`.
    ColorDodge,
    /// `color-burn`.
    ColorBurn,
    /// `hard-light`.
    HardLight,
    /// `soft-light`.
    SoftLight,
    /// `difference`.
    Difference,
    /// `exclusion`.
    Exclusion,
    /// `hue`.
    Hue,
    /// `saturation`.
    Saturation,
    /// `color`.
    Color,
    /// `luminosity`.
    Luminosity,
    /// `clear` (not in the standard; Chromium accepts and returns it).
    Clear,
}

/// The names in the order of [`Composite`].
const NAMES: [(&str, Composite); 27] = [
    ("source-over", Composite::SourceOver),
    ("source-in", Composite::SourceIn),
    ("source-out", Composite::SourceOut),
    ("source-atop", Composite::SourceAtop),
    ("destination-over", Composite::DestinationOver),
    ("destination-in", Composite::DestinationIn),
    ("destination-out", Composite::DestinationOut),
    ("destination-atop", Composite::DestinationAtop),
    ("lighter", Composite::Lighter),
    ("copy", Composite::Copy),
    ("xor", Composite::Xor),
    ("multiply", Composite::Multiply),
    ("screen", Composite::Screen),
    ("overlay", Composite::Overlay),
    ("darken", Composite::Darken),
    ("lighten", Composite::Lighten),
    ("color-dodge", Composite::ColorDodge),
    ("color-burn", Composite::ColorBurn),
    ("hard-light", Composite::HardLight),
    ("soft-light", Composite::SoftLight),
    ("difference", Composite::Difference),
    ("exclusion", Composite::Exclusion),
    ("hue", Composite::Hue),
    ("saturation", Composite::Saturation),
    ("color", Composite::Color),
    ("luminosity", Composite::Luminosity),
    ("clear", Composite::Clear),
];

impl Composite {
    /// The operation of a name, or `None` for a name that the attribute
    /// ignores (case matters; `plus-lighter`, `darker` and names with
    /// spaces are invalid in Chromium).
    pub fn from_name(name: &str) -> Option<Composite> {
        NAMES.iter().find(|(n, _)| *n == name).map(|(_, op)| *op)
    }

    /// The name that the attribute returns.
    pub fn name(self) -> &'static str {
        NAMES
            .iter()
            .find(|(_, op)| *op == self)
            .map_or("source-over", |(n, _)| n)
    }

    /// True for the operations of the `f32` family (see the module comment):
    /// they read [`Source::float`].
    pub(crate) fn uses_float(self) -> bool {
        matches!(
            self,
            Composite::ColorDodge
                | Composite::ColorBurn
                | Composite::SoftLight
                | Composite::Hue
                | Composite::Saturation
                | Composite::Color
                | Composite::Luminosity
        )
    }

    /// True for the operations that change the destination outside the
    /// source shape (HTML: the shape is composited "with the rest of the
    /// canvas treated as transparent black"): there the source is
    /// transparent and these clear the destination.
    pub fn unbounded(self) -> bool {
        matches!(
            self,
            Composite::SourceIn
                | Composite::SourceOut
                | Composite::DestinationIn
                | Composite::DestinationAtop
                | Composite::Copy
        )
    }
}

/// A solid source: the color with the global alpha applied, in the forms
/// that the three families of operations read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Source {
    /// Premultiplied 8-bit RGBA, each color channel `round(c * a / 255)`.
    pub(crate) premul: [u8; 4],
    /// Premultiplied float RGBA in 0..1 (the float family).
    pub(crate) float: [f32; 4],
    /// True for a pixel of a gradient: `float` then holds its color after
    /// the dither and before any rounding, and [`blend`] computes the
    /// operations of [`graded_blend`] from it in float.
    pub(crate) graded: bool,
}

/// 1/255 in `f32`: multiplying by it fits the measured tables.
pub(crate) const INV255: f32 = 1.0 / 255.0;

impl Source {
    /// The source of the straight color `rgba` drawn with `global_alpha`.
    /// The alpha is `round(global_alpha * a)` in `f32` (measured: alpha 0.3
    /// gives 77, the `f32` product 76.500003).
    pub(crate) fn new(rgba: [u8; 4], global_alpha: f64) -> Source {
        Source::with_float(rgba, global_alpha, true)
    }

    /// [`Source::new`] that computes the float form only if `float` is true
    /// (the family of `color-dodge` and the non-separable modes reads it).
    pub(crate) fn with_float(rgba: [u8; 4], global_alpha: f64, float: bool) -> Source {
        Source::scaled_with_float(rgba, global_alpha, 256, float)
    }

    /// [`Source::new`] with the alpha then scaled by `scale / 256`,
    /// truncated (the width of a hairline, measured: alpha 153 at width 0.5,
    /// scale 128, gives 76).
    pub(crate) fn scaled(rgba: [u8; 4], global_alpha: f64, scale: u32) -> Source {
        Source::scaled_with_float(rgba, global_alpha, scale, true)
    }

    fn scaled_with_float(rgba: [u8; 4], global_alpha: f64, scale: u32, float: bool) -> Source {
        let [r, g, b, a] = rgba;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let alpha = ((global_alpha as f32) * f32::from(a) + 0.5)
            .floor()
            .clamp(0.0, 255.0) as u8;
        let alpha = if scale >= 256 {
            alpha
        } else {
            u8::try_from((u32::from(alpha) * scale) >> 8).unwrap_or(u8::MAX)
        };
        let premul = [
            crate::color::premultiply(r, alpha),
            crate::color::premultiply(g, alpha),
            crate::color::premultiply(b, alpha),
            alpha,
        ];
        let float = if float {
            let af = f32::from(alpha) * INV255;
            [
                f32::from(r) * INV255 * af,
                f32::from(g) * INV255 * af,
                f32::from(b) * INV255 * af,
                af,
            ]
        } else {
            [0.0; 4]
        };
        Source {
            premul,
            float,
            graded: false,
        }
    }

    /// The source of one pixel of an image: premultiplied 8-bit RGBA, as the
    /// image holds it, with each channel scaled by `scale` (1 for none) and
    /// rounded half up. The float form (the family of `color-dodge` and the
    /// non-separable modes) is the 8-bit value over 255, the "u8 source" that
    /// fits Chromium's `image` tables (ADR 0051 section 4); it is computed
    /// only when `float` is true (`Composite::uses_float`).
    pub(crate) fn from_premul(premul: [u8; 4], scale: f32, float: bool) -> Source {
        let premul = if scale < 1.0 {
            premul.map(|c| (f32::from(c) * scale + 0.5).floor().clamp(0.0, 255.0) as u8)
        } else {
            premul
        };
        let float = if float {
            premul.map(|c| f32::from(c) * INV255)
        } else {
            [0.0; 4]
        };
        Source {
            premul,
            float,
            graded: false,
        }
    }

    /// The transparent source (the outside of a shape).
    pub(crate) const TRANSPARENT: Source = Source {
        premul: [0; 4],
        float: [0.0; 4],
        graded: false,
    };

    /// True if the source is opaque.
    pub(crate) fn opaque(&self) -> bool {
        self.premul[3] == 255
    }
}

/// `x / 255` in the form that fits the measured tables.
#[inline]
fn div255(x: u32) -> u32 {
    (x + 255) >> 8
}

/// `a * b / 255` of two 8-bit values, as the operations of more than one
/// product compute it.
#[inline]
fn mul(a: u32, b: u32) -> u32 {
    div255(a * b)
}

/// `round(a * b / 255)`, as `source-in`, `source-out`, `destination-over`,
/// `destination-in`, `destination-out` and `screen` compute their one
/// product (measured: these fit only the exact rounding).
#[inline]
fn mul_round(a: u32, b: u32) -> u32 {
    ((a * b + 128) * 257) >> 16
}

/// The value of `x` as an 8-bit channel, clamped.
#[inline]
fn byte(x: u32) -> u8 {
    u8::try_from(x.min(255)).unwrap_or(u8::MAX)
}

/// `dst` after `op` with `src` at `coverage` (0..=255).
#[inline]
pub(crate) fn blend(op: Composite, src: &Source, dst: [u8; 4], coverage: u8) -> [u8; 4] {
    if src.graded
        && matches!(
            op,
            Composite::SourceOver
                | Composite::Lighter
                | Composite::Multiply
                | Composite::Screen
                | Composite::DestinationOut
        )
    {
        return graded_blend(op, src, dst, coverage);
    }
    match op {
        Composite::SourceOver => source_over(src.premul, dst, coverage),
        Composite::ColorDodge
        | Composite::ColorBurn
        | Composite::SoftLight
        | Composite::Hue
        | Composite::Saturation
        | Composite::Color
        | Composite::Luminosity => float_blend(op, src, dst, coverage),
        _ => {
            let full = integer_blend(op, src.premul, dst);
            if coverage == 255 {
                full
            } else {
                lerp(dst, full, coverage)
            }
        }
    }
}

/// `source-over` of a solid premultiplied color (fitted to the measured
/// tables: the destination scaled by `256 - Sa`, shifted by 8).
#[inline]
pub(crate) fn source_over(src: [u8; 4], dst: [u8; 4], coverage: u8) -> [u8; 4] {
    let s = if coverage == 255 {
        src
    } else {
        let scale = u32::from(coverage) + 1;
        src.map(|c| byte((u32::from(c) * scale) >> 8))
    };
    let keep = 256 - u32::from(s[3]);
    let mut out = [0u8; 4];
    for i in 0..4 {
        out[i] = byte(u32::from(s[i]) + ((u32::from(dst[i]) * keep) >> 8));
    }
    out
}

/// `dst + (blended - dst) * coverage` in the integer arithmetic.
#[inline]
fn lerp(dst: [u8; 4], blended: [u8; 4], coverage: u8) -> [u8; 4] {
    let c = u32::from(coverage);
    let mut out = [0u8; 4];
    for i in 0..4 {
        out[i] = byte(div255(
            u32::from(blended[i]) * c + u32::from(dst[i]) * (255 - c),
        ));
    }
    out
}

/// The Porter-Duff operators and the separable modes without a division,
/// at full coverage.
fn integer_blend(op: Composite, s: [u8; 4], d: [u8; 4]) -> [u8; 4] {
    let (sa, da) = (u32::from(s[3]), u32::from(d[3]));
    let inv = |x: u32| 255 - x;
    let mut out = [0u8; 4];
    for i in 0..4 {
        let (sc, dc) = (u32::from(s[i]), u32::from(d[i]));
        let alpha = i == 3;
        let v = match op {
            Composite::Clear => 0,
            Composite::Copy => sc,
            Composite::SourceIn => mul_round(sc, da),
            Composite::DestinationIn => mul_round(dc, sa),
            Composite::SourceOut => mul_round(sc, inv(da)),
            Composite::DestinationOut => mul_round(dc, inv(sa)),
            Composite::SourceAtop => div255(sc * da + dc * inv(sa)),
            Composite::DestinationAtop => div255(dc * sa + sc * inv(da)),
            Composite::DestinationOver => dc + mul_round(sc, inv(da)),
            Composite::Xor => div255(sc * inv(da) + dc * inv(sa)),
            Composite::Lighter => (sc + dc).min(255),
            Composite::Multiply => div255(sc * inv(da) + dc * inv(sa) + sc * dc),
            Composite::Screen => (sc + dc).saturating_sub(mul_round(sc, dc)),
            _ if alpha => sc + mul(dc, inv(sa)),
            Composite::Darken => (sc + dc).saturating_sub(mul(sc, da).max(mul(dc, sa))),
            Composite::Lighten => (sc + dc).saturating_sub(mul(sc, da).min(mul(dc, sa))),
            Composite::Difference => (sc + dc).saturating_sub(2 * mul(sc, da).min(mul(dc, sa))),
            Composite::Exclusion => (sc + dc).saturating_sub(2 * mul(sc, dc)),
            Composite::HardLight | Composite::Overlay => {
                let light = if op == Composite::HardLight {
                    2 * sc <= sa
                } else {
                    2 * dc <= da
                };
                let base = sc * inv(da) + dc * inv(sa);
                let mix = if light {
                    2 * sc * dc
                } else {
                    // `sa * da - 2 * (da - dc) * (sa - sc)`, never negative
                    // for premultiplied input.
                    (sa * da).saturating_sub(2 * (da.saturating_sub(dc)) * (sa.saturating_sub(sc)))
                };
                div255(base + mix)
            }
            // The float family and source-over do not come here.
            _ => dc,
        };
        out[i] = byte(v);
    }
    out
}

/// A float channel stored as 8 bits: clamped, times 255, rounded to even.
/// The rounding adds and subtracts 2^23: for a value in 0..=255 the sum's
/// unit is 1, so the addition rounds to the nearest whole number, ties to
/// even (the default rounding of IEEE 754), exactly as `round_ties_even`
/// does, without the library call that the baseline x86-64 target makes
/// for it (NaN stays NaN and gives 0).
#[inline]
fn store(x: f32) -> u8 {
    const SHIFT: f32 = 8_388_608.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let v = ((x.clamp(0.0, 1.0) * 255.0 + SHIFT) - SHIFT) as u8;
    v
}

/// `a * b + c` with one rounding.
#[inline]
fn fma(a: f32, b: f32, c: f32) -> f32 {
    a.mul_add(b, c)
}

/// The luminance of Compositing and Blending §9.1 (`Lum`).
fn lum(c: [f32; 3]) -> f32 {
    fma(c[0], 0.30, fma(c[1], 0.59, c[2] * 0.11))
}

/// The saturation (`Sat`).
fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

/// `SetSat`.
fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let (mn, mx) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    let range = mx - mn;
    c.map(|x| {
        if range > 0.0 {
            (x - mn) * s / range
        } else {
            0.0
        }
    })
}

/// `SetLum` without the clip.
fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let diff = l - lum(c);
    c.map(|x| x + diff)
}

/// `ClipColor` for premultiplied values with alpha `a`, and no channel
/// below 0.
fn clip_color(c: [f32; 3], a: f32) -> [f32; 3] {
    let (mn, mx) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    let l = lum(c);
    c.map(|mut x| {
        if mn < 0.0 && l - mn != 0.0 {
            x = l + (x - l) * l / (l - mn);
        }
        if mx > a && mx - l != 0.0 {
            x = l + (x - l) * (a - l) / (mx - l);
        }
        x.max(0.0)
    })
}

/// `color-dodge` of one premultiplied channel.
fn dodge(s: f32, d: f32, sa: f32, da: f32) -> f32 {
    if d == 0.0 {
        return s * (1.0 - da);
    }
    if s == sa {
        return s + d * (1.0 - sa);
    }
    sa * da.min(d * sa * (1.0 / (sa - s))) + s * (1.0 - da) + d * (1.0 - sa)
}

/// `color-burn` of one premultiplied channel.
fn burn(s: f32, d: f32, sa: f32, da: f32) -> f32 {
    if d == da {
        return d + s * (1.0 - da);
    }
    if s == 0.0 {
        return d * (1.0 - sa);
    }
    sa * (da - da.min((da - d) * sa * (1.0 / s))) + s * (1.0 - da) + d * (1.0 - sa)
}

/// `soft-light` of one premultiplied channel (Compositing and Blending
/// §9.1.4 in premultiplied form).
fn soft_light(s: f32, d: f32, sa: f32, da: f32) -> f32 {
    let m = if da > 0.0 { d / da } else { 0.0 };
    let s2 = 2.0 * s;
    let m4 = 4.0 * m;
    let dark_src = d * (sa + (s2 - sa) * (1.0 - m));
    let dark_dst = (m4 * m4 + m4) * (m - 1.0) + 7.0 * m;
    let lite_dst = m.max(0.0).sqrt() - m;
    let lite_src = d * sa + da * (s2 - sa) * if 4.0 * d <= da { dark_dst } else { lite_dst };
    s * (1.0 - da) + d * (1.0 - sa) + if s2 <= sa { dark_src } else { lite_src }
}

/// A gradient's source with `source-over`, `lighter`, `multiply`, `screen`
/// or `destination-out`, as Chromium computes it (ADR 0051 section 14): the
/// dithered color of the source is not rounded before the blend; the result
/// is stored with one rounding.
fn graded_blend(op: Composite, src: &Source, dst: [u8; 4], coverage: u8) -> [u8; 4] {
    if op == Composite::SourceOver {
        return graded_source_over(src.float, dst, coverage);
    }
    let s = src.float;
    let d = dst.map(|v| f32::from(v) * INV255);
    let (sa, da) = (s[3], d[3]);
    let full: [f32; 4] = [0, 1, 2, 3].map(|i| {
        let (sc, dc) = (s[i], d[i]);
        match op {
            Composite::Lighter => (sc + dc).min(1.0),
            Composite::DestinationOut => dc * (1.0 - sa),
            Composite::Multiply if i < 3 => sc * (1.0 - da) + dc * (1.0 - sa) + sc * dc,
            Composite::Screen if i < 3 => sc + dc - sc * dc,
            _ => sc + dc * (1.0 - sa),
        }
    });
    let c = f32::from(coverage) * INV255;
    [0, 1, 2, 3].map(|i| {
        store(if coverage == 255 {
            full[i]
        } else {
            full[i] * c + d[i] * (1.0 - c)
        })
    })
}

/// `source-over` of a gradient's source (`float` of a graded [`Source`]):
/// the arm of [`graded_blend`] for it, also the fast path of a gradient fill
/// (`Canvas::paint_graded`).
#[inline]
pub(crate) fn graded_source_over(s: [f32; 4], dst: [u8; 4], coverage: u8) -> [u8; 4] {
    let sa = s[3];
    let c = f32::from(coverage) * INV255;
    let mut out = [0u8; 4];
    // A plain loop over the channels (not `map`): the compiler makes it
    // vector code.
    for i in 0..4 {
        let d = f32::from(dst[i]) * INV255;
        let full = s[i] + d * (1.0 - sa);
        out[i] = store(if coverage == 255 {
            full
        } else {
            full * c + d * (1.0 - c)
        });
    }
    out
}

/// The float family: dodge, burn, soft-light and the non-separable modes.
fn float_blend(op: Composite, src: &Source, dst: [u8; 4], coverage: u8) -> [u8; 4] {
    let s = src.float;
    let d = dst.map(|v| f32::from(v) * INV255);
    let (sa, da) = (s[3], d[3]);
    let sc = [s[0], s[1], s[2]];
    let dc = [d[0], d[1], d[2]];
    let rgb: [f32; 3] = match op {
        Composite::ColorDodge => [0, 1, 2].map(|i| dodge(sc[i], dc[i], sa, da)),
        Composite::ColorBurn => [0, 1, 2].map(|i| burn(sc[i], dc[i], sa, da)),
        Composite::SoftLight => [0, 1, 2].map(|i| soft_light(sc[i], dc[i], sa, da)),
        _ => {
            let r = match op {
                Composite::Hue => {
                    let r = set_sat(sc.map(|x| x * sa), sat(dc) * sa);
                    set_lum(r, lum(dc) * sa)
                }
                Composite::Saturation => {
                    let r = set_sat(dc.map(|x| x * sa), sat(sc) * da);
                    set_lum(r, lum(dc) * sa)
                }
                Composite::Color => set_lum(sc.map(|x| x * da), lum(dc) * sa),
                _ => set_lum(dc.map(|x| x * sa), lum(sc) * da),
            };
            let r = clip_color(r, sa * da);
            [0, 1, 2].map(|i| sc[i] * (1.0 - da) + dc[i] * (1.0 - sa) + r[i])
        }
    };
    let alpha = sa + da - sa * da;
    let full = [rgb[0], rgb[1], rgb[2], alpha];
    let c = f32::from(coverage) * INV255;
    let mut out = [0u8; 4];
    for i in 0..4 {
        let v = if coverage == 255 {
            full[i]
        } else {
            full[i] * c + d[i] * (1.0 - c)
        };
        out[i] = store(v);
    }
    out
}

#[cfg(test)]
mod tests;
