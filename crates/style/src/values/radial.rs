//! The computed `radial-gradient()` and `repeating-radial-gradient()`
//! (CSS Images 3 §3.2, <https://www.w3.org/TR/css-images-3/#radial-gradients>).
//! The paint crate resolves the shape, the size and the position against the
//! gradient box.

use super::{Color, Interpolation, LengthPercentage, PositionComponent};

/// The ending shape of a radial gradient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadialShape {
    /// `circle`
    Circle,
    /// `ellipse`
    Ellipse,
}

/// The size keywords of a radial gradient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadialExtent {
    /// `closest-side`
    ClosestSide,
    /// `closest-corner`
    ClosestCorner,
    /// `farthest-side`
    FarthestSide,
    /// `farthest-corner`
    FarthestCorner,
}

/// The size of the ending shape of a radial gradient.
#[derive(Clone, Debug, PartialEq)]
pub enum RadialSize {
    /// A keyword.
    Extent(RadialExtent),
    /// The radius of a circle (a length; a `calc()` resolves with a zero
    /// basis).
    Radius(LengthPercentage),
    /// The horizontal and the vertical radius of an ellipse.
    Radii(LengthPercentage, LengthPercentage),
}

/// One item of a color stop list: a color stop with its optional position,
/// or a transition hint.
#[derive(Clone, Debug, PartialEq)]
pub enum GradientItem {
    /// A color stop. `None` means that the position is spread evenly. A
    /// stop with two positions in the source is two items.
    Stop(Color, Option<LengthPercentage>),
    /// A transition hint: the position of the midpoint between the stops
    /// next to it.
    Hint(LengthPercentage),
}

/// A computed radial gradient. The shape, the size and the position are
/// `None` where the source omits them (the serialization keeps the omission).
#[derive(Clone, Debug, PartialEq)]
pub struct RadialGradient {
    /// The ending shape, if given.
    pub shape: Option<RadialShape>,
    /// The size, if given.
    pub size: Option<RadialSize>,
    /// The center (`at <position>`), if given.
    pub position: Option<[PositionComponent; 2]>,
    /// How the colors between two stops are mixed, if it is not the default of the stops.
    pub interpolation: Option<Interpolation>,
    /// The color stops and the transition hints.
    pub items: Vec<GradientItem>,
    /// True for `repeating-radial-gradient()`.
    pub repeating: bool,
}

impl RadialGradient {
    /// The method that mixes its colors, if it is not the one of 8-bit colors in sRGB.
    pub fn mixes_in(&self) -> Option<Interpolation> {
        let colors = self.items.iter().filter_map(|item| match item {
            GradientItem::Stop(color, _) => Some(*color),
            GradientItem::Hint(_) => None,
        });
        Interpolation::of_stops(self.interpolation, colors)
    }

    /// The ending shape: the given one, else a circle for the size of one
    /// length and an ellipse otherwise.
    pub fn effective_shape(&self) -> RadialShape {
        match (self.shape, &self.size) {
            (Some(shape), _) => shape,
            (None, Some(RadialSize::Radius(_))) => RadialShape::Circle,
            (None, _) => RadialShape::Ellipse,
        }
    }
}
