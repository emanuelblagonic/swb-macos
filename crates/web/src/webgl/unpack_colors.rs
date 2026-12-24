//! `unpackColorSpace` (WebGL 1 §5.14.8, HTML "PredefinedColorSpace"): the
//! pixels of an image source of a texture upload, from sRGB to Display P3.
//!
//! swb keeps every canvas, image and video frame as sRGB, so a texture in
//! `srgb` takes the pixels as they are, and one in `display-p3` takes the same
//! colors with the coordinates of Display P3. Both spaces have the transfer
//! function of sRGB and the white point D65: linear light goes through one
//! matrix (CSS Color 4 §10.1). The conversion holds for straight pixels.

use std::sync::LazyLock;

/// Linear sRGB to linear Display P3: the inverse of the matrix from Display P3
/// to XYZ, times the one from sRGB to XYZ (both D65). A row adds up to 1:
/// a grey stays the same grey.
const TO_P3: [[f32; 3]; 3] = [
    [0.822_461_97, 0.177_538_03, 0.0],
    [0.033_194_2, 0.966_805_8, 0.0],
    [0.017_082_63, 0.072_397_44, 0.910_519_93],
];

/// The steps of [`Tables::encoded`]: one step is at most a fifth of a level
/// of 8 bits, at the dark end.
const STEPS: usize = 16_384;

struct Tables {
    /// Linear light of an 8-bit value.
    linear: [f32; 256],
    /// The 8-bit value of linear light, in [`STEPS`] steps from 0 to 1.
    encoded: Vec<u8>,
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| Tables {
    linear: std::array::from_fn(|i| {
        let c = i as f32 / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }),
    encoded: (0..=STEPS)
        .map(|i| {
            let c = i as f32 / STEPS as f32;
            let c = if c <= 0.003_130_8 {
                12.92 * c
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            };
            (c * 255.0).round() as u8
        })
        .collect(),
});

/// Converts straight RGBA pixels from sRGB to Display P3 in place.
pub(super) fn srgb_to_p3(rgba: &mut [u8]) {
    let tables = &*TABLES;
    // Neighbours are often equal: flat areas cost one conversion.
    let (mut last, mut converted) = ([0_u8; 3], [0_u8; 3]);
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let [r, g, b, a] = *pixel;
        if [r, g, b] != last {
            last = [r, g, b];
            let light = last.map(|c| tables.linear[usize::from(c)]);
            converted = TO_P3.map(|row| {
                let sum = row[0] * light[0] + row[1] * light[1] + row[2] * light[2];
                let step = (sum.clamp(0.0, 1.0) * STEPS as f32 + 0.5) as usize;
                tables.encoded.get(step).copied().unwrap_or(255)
            });
        }
        *pixel = [converted[0], converted[1], converted[2], a];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values of Chrome 159 for a canvas with these colors.
    #[test]
    fn colors_get_the_coordinates_of_display_p3() {
        for (srgb, p3) in [
            ([0, 255, 0], [117, 251, 76]),
            ([255, 0, 0], [234, 51, 35]),
            ([10, 200, 90], [91, 197, 103]),
            ([128, 128, 128], [128, 128, 128]),
            ([0, 0, 0], [0, 0, 0]),
            ([255, 255, 255], [255, 255, 255]),
        ] {
            let mut pixel = [srgb[0], srgb[1], srgb[2], 77];
            srgb_to_p3(&mut pixel);
            assert_eq!(pixel, [p3[0], p3[1], p3[2], 77], "{srgb:?}");
        }
    }

    #[test]
    fn greys_do_not_change() {
        for v in 0..=255 {
            let mut pixel = [v, v, v, 255];
            srgb_to_p3(&mut pixel);
            assert_eq!(pixel, [v, v, v, 255]);
        }
    }
}
