//! The computed `conic-gradient()` and `repeating-conic-gradient()`
//! (CSS Images 4 §3.4, <https://www.w3.org/TR/css-images-4/#conic-gradients>).
//! The paint crate resolves the center against the gradient box.

use super::{Color, PositionComponent};

/// A position around the circle of a conic gradient: an `<angle>` or a
/// `<percentage>` of one turn. A `calc()` that mixes both computes to
/// degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ConicPosition {
    /// An angle in degrees.
    Degrees(f32),
    /// A percentage as a fraction of one turn.
    Percent(f32),
}

impl ConicPosition {
    /// The position as a fraction of one turn.
    pub fn turns(self) -> f64 {
        match self {
            ConicPosition::Degrees(d) => f64::from(d) / 360.0,
            ConicPosition::Percent(f) => f64::from(f),
        }
    }
}

/// One item of the color stop list of a conic gradient.
#[derive(Clone, Debug, PartialEq)]
pub enum ConicItem {
    /// A color stop. `None` means that the position is spread evenly. A
    /// stop with two positions in the source is two items.
    Stop(Color, Option<ConicPosition>),
    /// A transition hint: the position of the midpoint between the stops
    /// next to it.
    Hint(ConicPosition),
}

/// A computed conic gradient.
#[derive(Clone, Debug, PartialEq)]
pub struct ConicGradient {
    /// The angle of `from <angle>` in degrees, clockwise from the top; 0 if
    /// the source omits it.
    pub from_deg: f32,
    /// The center (`at <position>`), if given.
    pub position: Option<[PositionComponent; 2]>,
    /// The color stops and the transition hints.
    pub items: Vec<ConicItem>,
    /// True for `repeating-conic-gradient()`.
    pub repeating: bool,
}
