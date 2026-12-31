//! What the kinds of gradients share, and the computed `linear-gradient()`: the direction of its
//! line, and how the colors between two stops are mixed
//! (CSS Images 4 section 3, <https://www.w3.org/TR/css-images-4/#gradients>).

use super::color_mix::{HueMethod, Space, StopColor, Wide, space_text};
use super::{Color, LengthPercentage, Rgba};

/// The direction of a linear gradient as it is written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientDirection {
    /// An angle in degrees (0 is to the top, 90 to the right).
    Angle(f32),
    /// A side or a corner: `x` is -1 for `left` and 1 for `right`, `y` is -1 for `top` and 1 for
    /// `bottom`, 0 without one.
    Side {
        /// The horizontal side.
        x: i8,
        /// The vertical side.
        y: i8,
    },
}

impl GradientDirection {
    /// `to bottom`, the initial direction.
    pub const DOWN: GradientDirection = GradientDirection::Side { x: 0, y: 1 };

    /// The words of a side or corner.
    pub(crate) fn side_text(x: i8, y: i8) -> &'static str {
        match (x, y) {
            (-1, -1) => "left top",
            (-1, 0) => "left",
            (-1, _) => "left bottom",
            (0, -1) => "top",
            (0, _) => "bottom",
            (_, -1) => "right top",
            (_, 0) => "right",
            _ => "right bottom",
        }
    }
}

/// A computed `linear-gradient()`.
#[derive(Clone, Debug, PartialEq)]
pub struct LinearGradient {
    /// The direction of the gradient line.
    pub direction: GradientDirection,
    /// True for `-webkit-linear-gradient()`: a side or a corner is where the gradient starts, and an
    /// angle counts counter-clockwise from the right.
    pub prefixed: bool,
    /// How the colors between two stops are mixed, if it is not the default of the stops.
    pub interpolation: Option<Interpolation>,
    /// Color stops, positions as fractions of the gradient line (resolved
    /// at computed-value time when given as percentages; `None` means
    /// "distribute evenly").
    pub stops: Vec<(Color, Option<LengthPercentage>)>,
    /// The transition hints: the index of the color stop before each one,
    /// and its position. In order, at most one for each pair of stops.
    pub hints: Vec<(usize, LengthPercentage)>,
    /// True for `repeating-linear-gradient()`.
    pub repeating: bool,
}

impl LinearGradient {
    /// The method that mixes its colors, if it is not the one of 8-bit colors in sRGB.
    pub fn mixes_in(&self) -> Option<Interpolation> {
        Interpolation::of_stops(self.interpolation, self.stops.iter().map(|(c, _)| *c))
    }

    /// The angle of the gradient line in a box of `width` x `height`, in degrees (0 is to the top, 90
    /// to the right).
    ///
    /// The line toward a corner has the angle that gives the two corners beside it the color of
    /// the middle (<https://www.w3.org/TR/css-images-3/#linear-gradient-syntax>). The line of
    /// `-webkit-linear-gradient()` goes from corner to corner.
    pub fn angle_in(&self, width: f32, height: f32) -> f32 {
        let degrees = match (self.direction, self.prefixed) {
            (GradientDirection::Angle(a), false) => a,
            (GradientDirection::Angle(a), true) => 90.0 - a,
            (GradientDirection::Side { x, y }, prefixed) => {
                let (x, y) = if prefixed { (-x, -y) } else { (x, y) };
                match (x, y) {
                    (0, -1) => 0.0,
                    (1, 0) => 90.0,
                    (0, _) => 180.0,
                    (-1, 0) => 270.0,
                    _ => {
                        let (across, down) = if prefixed {
                            (width, height)
                        } else {
                            (height, width)
                        };
                        let (right, up) = (f32::from(x) * across, -f32::from(y) * down);
                        right.atan2(up).to_degrees()
                    }
                }
            }
        };
        degrees.rem_euclid(360.0)
    }
}

/// How a gradient mixes the colors of two stops: `in <color space> <hue method>`
/// (<https://www.w3.org/TR/css-images-4/#color-interpolation-method>).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interpolation {
    pub(crate) space: Space,
    pub(crate) hue: HueMethod,
}

impl Interpolation {
    /// The method of 8-bit colors.
    pub(crate) const SRGB: Interpolation = Interpolation {
        space: Space::Srgb,
        hue: HueMethod::Shorter,
    };
    /// The method if a stop is not a legacy color.
    pub const OKLAB: Interpolation = Interpolation {
        space: Space::Oklab,
        hue: HueMethod::Shorter,
    };

    /// The method that a gradient with the stops `colors` has if it names none.
    pub(crate) fn default_of(mut colors: impl Iterator<Item = Color>) -> Interpolation {
        if colors.any(|c| matches!(c, Color::Special(_))) {
            Interpolation::OKLAB
        } else {
            Interpolation::SRGB
        }
    }

    /// `given`, unless it is the one that the stops `colors` have without it (Chrome does not
    /// write it then).
    pub(crate) fn computed(
        given: Option<Interpolation>,
        colors: impl Iterator<Item = Color>,
    ) -> Option<Interpolation> {
        given.filter(|given| *given != Interpolation::default_of(colors))
    }

    /// The method that needs [`ColorPair`] for the stops `colors`: `None` for the
    /// mix of 8-bit colors in sRGB.
    pub(crate) fn of_stops(
        given: Option<Interpolation>,
        colors: impl Iterator<Item = Color>,
    ) -> Option<Interpolation> {
        let default = Interpolation::default_of(colors);
        let used = given.unwrap_or(default);
        (used != Interpolation::SRGB || default != Interpolation::SRGB).then_some(used)
    }

    /// The text after the direction: `in oklch longer hue`.
    pub(crate) fn text(self) -> String {
        space_text(self.space, self.hue)
    }

    /// The colors between two stops. `current` is the color of the element.
    pub fn between(self, from: Color, to: Color, current: Rgba) -> ColorPair {
        let wide = |color: Color| match color {
            Color::CurrentColor => Wide::from_rgba(current),
            Color::Rgba(c) => Wide::from_rgba(c),
            Color::Special(id) => id.get().resolve(Wide::from_rgba(current)),
        };
        let (from, to) = StopColor::pair(self.space, self.hue, wide(from), wide(to));
        ColorPair {
            space: self.space,
            from,
            to,
        }
    }
}

/// Two color stops in the space that mixes them.
#[derive(Clone, Copy, Debug)]
pub struct ColorPair {
    space: Space,
    from: StopColor,
    to: StopColor,
}

impl ColorPair {
    /// The color at `along` (0 to 1) of the way: red, green and blue in sRGB, premultiplied by the
    /// alpha, and the alpha, all 0 to 1.
    pub fn at(&self, along: f32) -> [f32; 4] {
        StopColor::mix(self.space, &self.from, &self.to, along)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The colors of Chrome 159 at the pixel 128 of 256 of
    /// `linear-gradient(90deg in <space>, red, blue)`.
    #[test]
    fn the_middle_of_red_and_blue() {
        use HueMethod::{Longer, Shorter};
        let (red, blue) = (Rgba::rgb(255, 0, 0), Rgba::rgb(0, 0, 255));
        for (space, hue, want) in [
            (Space::Oklab, Shorter, [140, 83, 162]),
            (Space::SrgbLinear, Shorter, [187, 0, 188]),
            (Space::Lab, Shorter, [192, 0, 136]),
            (Space::DisplayP3, Shorter, [127, 9, 145]),
            (Space::Oklch, Shorter, [185, 0, 194]),
            (Space::Oklch, Longer, [0, 146, 0]),
            (Space::Lch, Shorter, [244, 0, 134]),
            (Space::Hsl, Shorter, [254, 0, 255]),
            (Space::Hsl, Longer, [0, 255, 2]),
        ] {
            let method = Interpolation { space, hue };
            let pair = method.between(red.into(), blue.into(), Rgba::BLACK);
            let got = pair.at(128.5 / 256.0);
            for (got, want) in got.iter().zip(want) {
                let got = (got * 255.0).round() as i32;
                assert!((got - want).abs() <= 1, "{method:?}: {got}, {want}");
            }
            assert!((got[3] - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn a_missing_hue_and_transparency() {
        let oklch = Interpolation {
            space: Space::Oklch,
            hue: HueMethod::Shorter,
        };
        // `transparent` has no hue: the color stays red, premultiplied.
        let clear = Color::Rgba(Rgba::new(0, 0, 0, 0));
        let [r, g, b, a] = oklch
            .between(Rgba::rgb(255, 0, 0).into(), clear, Rgba::BLACK)
            .at(0.5);
        assert!((a - 0.5).abs() < 1e-6);
        assert!(r > 0.4 && r <= a && g < 0.1 && b < 0.1, "{r} {g} {b}");
        // Nothing is drawn, and nothing is not a number.
        assert_eq!(oklch.between(clear, clear, Rgba::BLACK).at(0.3), [0.0; 4]);
    }

    #[test]
    fn plain_colors_need_no_other_way() {
        let red = Color::Rgba(Rgba::rgb(255, 0, 0));
        let stops = || [red, Color::CurrentColor].into_iter();
        assert_eq!(Interpolation::of_stops(None, stops()), None);
        assert_eq!(
            Interpolation::of_stops(Some(Interpolation::SRGB), stops()),
            None
        );
        assert_eq!(
            Interpolation::of_stops(Some(Interpolation::OKLAB), stops()),
            Some(Interpolation::OKLAB)
        );
    }
}
