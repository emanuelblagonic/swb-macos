//! Font smoothing: the bolder text of macOS.
//!
//! Chrome on macOS lets the system thicken its text, unless the page says
//! `-webkit-font-smoothing: antialiased`. swb does the same there; on other
//! systems text has plain coverage. Both parts were measured in Chrome 159 on
//! macOS 26 with a font of rectangles (black box, ADR 0021):
//!
//! 1. The outline grows by [`growth`] on each side, and moves up by the same
//!    amount: the lower edges stay, the upper edges grow twice.
//! 2. The coverage of a pixel then goes through one of four curves. The color
//!    of the text selects the curve: light text gets the strongest one.

/// How much the system thickens text of one color.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Smoothing(Option<u8>);

impl Smoothing {
    /// Plain coverage: `-webkit-font-smoothing: antialiased`, and every text
    /// on other systems.
    pub const NONE: Smoothing = Smoothing(None);

    /// The smoothing of text in the color (`r`, `g`, `b`).
    pub fn for_color(r: u8, g: u8, b: u8) -> Smoothing {
        if cfg!(target_os = "macos") {
            Smoothing(Some(curve_of(r, g, b)))
        } else {
            Smoothing::NONE
        }
    }

    /// The curve, 0 to 3, or `None` for plain coverage.
    pub(crate) fn curve(self) -> Option<u8> {
        self.0
    }

    /// The smoothing with a curve, on every system.
    #[cfg(test)]
    pub(crate) fn with_curve(curve: u8) -> Smoothing {
        Smoothing(Some(curve))
    }
}

/// The curve of each color class. A class is the upper two bits of red, green
/// and blue, in this order from the highest bit.
const CURVES: [u8; 64] = [
    0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 2, 2, 2, 2, // red 0 to 63
    0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, // red 64 to 127
    0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 3, 3, // red 128 to 191
    0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, // red 192 to 255
];

fn curve_of(r: u8, g: u8, b: u8) -> u8 {
    let class = (r >> 6) << 4 | (g >> 6) << 2 | b >> 6;
    CURVES.get(usize::from(class)).copied().unwrap_or(0)
}

/// The growth of an outline on each side, in pixels, at a font size of `size`
/// device pixels.
pub(crate) fn growth(size: f32) -> f32 {
    const PER_PIXEL: f32 = 0.005_83;
    const MAX: f32 = 0.2985;
    (size * PER_PIXEL).min(MAX)
}

/// The four curves at the coverages 0, 8, 16, … 248 and 256.
const POINTS: [[u8; 33]; 4] = [
    [
        0, 7, 14, 21, 28, 36, 43, 50, 58, 65, 73, 80, 88, 96, 103, 111, 120, 127, 136, 143, 151,
        160, 169, 177, 186, 196, 204, 213, 221, 233, 242, 255, 255,
    ],
    [
        0, 8, 17, 25, 34, 42, 50, 59, 67, 76, 85, 94, 102, 111, 121, 130, 138, 146, 157, 165, 174,
        182, 192, 201, 209, 219, 227, 234, 240, 247, 251, 255, 255,
    ],
    [
        0, 9, 21, 31, 42, 52, 62, 72, 82, 92, 102, 113, 122, 133, 142, 153, 162, 170, 180, 189,
        198, 205, 214, 221, 228, 234, 240, 243, 247, 251, 254, 255, 255,
    ],
    [
        0, 14, 27, 40, 52, 65, 77, 89, 101, 112, 123, 134, 145, 155, 164, 174, 184, 191, 200, 207,
        214, 220, 226, 232, 237, 242, 245, 248, 250, 253, 254, 255, 255,
    ],
];

/// Applies a curve to the coverage values of a mask.
pub(crate) fn apply(curve: u8, data: &mut [u8]) {
    let points = &POINTS[usize::from(curve.min(3))];
    let table: [u8; 256] = std::array::from_fn(|c| {
        let (i, rest) = (c / 8, c % 8);
        let (a, b) = (usize::from(points[i]), usize::from(points[i + 1]));
        ((a * (8 - rest) + b * rest + 4) / 8) as u8
    });
    for c in data {
        *c = table[usize::from(*c)];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_select_curves() {
        for (color, curve) in [
            ((0, 0, 0), 0),
            ((63, 63, 63), 0),
            ((64, 64, 64), 1),
            ((130, 130, 130), 2),
            ((255, 255, 255), 3),
            ((255, 0, 0), 0),
            ((0, 255, 0), 2),
            ((0, 0, 255), 0),
            ((255, 255, 0), 3),
            ((0, 85, 204), 1),
        ] {
            assert_eq!(curve_of(color.0, color.1, color.2), curve, "{color:?}");
        }
    }

    #[test]
    fn only_macos_smooths() {
        let on = Smoothing::for_color(0, 0, 0) != Smoothing::NONE;
        assert_eq!(on, cfg!(target_os = "macos"));
    }

    #[test]
    fn curves_keep_the_ends_and_rise() {
        for curve in 0..4 {
            let mut data: Vec<u8> = (0..=255).collect();
            apply(curve, &mut data);
            assert_eq!((data[0], data[255]), (0, 255));
            assert!(data.is_sorted());
        }
        let mut half = [128];
        apply(3, &mut half);
        assert_eq!(half, [184]);
    }

    #[test]
    fn growth_stops_at_large_sizes() {
        assert!((growth(16.0) - 0.0933).abs() < 0.001);
        assert_eq!(growth(64.0), growth(400.0));
    }
}
