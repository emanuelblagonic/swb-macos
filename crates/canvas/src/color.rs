//! Premultiplied and straight 8-bit colors: the conversions of
//! `putImageData` (straight to premultiplied) and `getImageData`
//! (premultiplied to straight) with Chromium's rounding (measured: the
//! round trip of every alpha for four colors in
//! `imagedata-premultiplied-roundtrip-by-alpha`, ADR 0051 section 4).

use crate::composite::INV255;

/// `round(c * a / 255)`, halves up: the premultiplied channel (the same
/// value as `(c * a + 127) / 255` in integers).
#[inline]
pub fn premultiply(c: u8, a: u8) -> u8 {
    let v = (2 * u32::from(c) * u32::from(a) + 255) / 510;
    u8::try_from(v).unwrap_or(u8::MAX)
}

/// The straight channel of the premultiplied channel `c` with alpha `a`, as
/// the measured round trips give: `f32` steps `c / 255 * (1 / (a / 255)) *
/// 255` rounded to even and clamped fit all of them (a value exactly between
/// two levels goes either way, by the rounding of the `f32` steps: `(15, 30)`
/// gives 127, `(1, 2)` gives 128). Alpha 0 gives 0.
#[inline]
pub(crate) fn unpremultiply(c: u8, a: u8) -> u8 {
    if a == 0 {
        return 0;
    }
    if a == 255 {
        return c;
    }
    let inv = 1.0 / (f32::from(a) * INV255);
    let x = (f32::from(c) * INV255) * inv * 255.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let v = x.round_ties_even().clamp(0.0, 255.0) as u8;
    v
}

/// The straight RGBA of a premultiplied pixel.
#[inline]
pub(crate) fn straight(p: [u8; 4]) -> [u8; 4] {
    let a = p[3];
    if a == 0 {
        return [0; 4];
    }
    [
        unpremultiply(p[0], a),
        unpremultiply(p[1], a),
        unpremultiply(p[2], a),
        a,
    ]
}

/// The premultiplied pixel of straight RGBA.
#[inline]
pub(crate) fn premultiplied(s: [u8; 4]) -> [u8; 4] {
    let a = s[3];
    [
        premultiply(s[0], a),
        premultiply(s[1], a),
        premultiply(s[2], a),
        a,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The integer form `(c * a + 127) / 255` that the WebGL uploads used
    /// before they called `premultiply`.
    #[test]
    fn premultiply_is_the_integer_rounding() {
        for c in 0..=255u32 {
            for a in 0..=255u32 {
                assert_eq!(
                    u32::from(premultiply(c as u8, a as u8)),
                    (c * a + 127) / 255
                );
            }
        }
    }

    #[test]
    fn the_round_trip_follows_chromium() {
        // `put 255,128,1` at alpha 1, 2, 3, 30 and 60 (the probe answers).
        assert_eq!(straight(premultiplied([255, 128, 1, 1])), [255, 255, 0, 1]);
        assert_eq!(straight(premultiplied([255, 128, 1, 2])), [255, 128, 0, 2]);
        assert_eq!(straight(premultiplied([255, 128, 1, 3])), [255, 170, 0, 3]);
        assert_eq!(
            straight(premultiplied([255, 128, 1, 30])),
            [255, 127, 0, 30]
        );
        assert_eq!(
            straight(premultiplied([255, 128, 1, 60])),
            [255, 127, 0, 60]
        );
        assert_eq!(
            straight(premultiplied([255, 128, 1, 124])),
            [255, 128, 0, 124]
        );
        // `imagedata-put-get-translucent-grid`.
        assert_eq!(straight(premultiplied([245, 37, 9, 11])), [255, 46, 0, 11]);
        assert_eq!(
            straight(premultiplied([235, 74, 18, 21])),
            [231, 73, 12, 21]
        );
        assert_eq!(straight(premultiplied([1, 2, 3, 0])), [0, 0, 0, 0]);
    }
}
