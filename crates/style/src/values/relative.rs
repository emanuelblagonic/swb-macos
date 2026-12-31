//! Colors that are made of another color and depend on `currentcolor`: relative colors, `alpha()` and
//! `contrast-color()` (CSS Color 5, ADR 0208). One whose origin is known is computed when it is parsed.
//!
//! <https://www.w3.org/TR/css-color-5/#relative-colors>

use std::hash::{Hash, Hasher};

use swb_css::ComponentValue;

use super::color_mix::{Item, Space, Wide};
use crate::parse::relative_color::evaluate;

/// What a function makes of its origin color.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ColorFunction {
    /// `rgb()`: channels from 0 to 255.
    Rgb,
    /// `hsl()`, `lab()`, `color()` and so on: the channels of the space.
    In(Space),
    /// `alpha()`: only another alpha.
    Alpha,
    /// `contrast-color()`: black or white.
    Contrast,
}

/// The text length that takes one unit of the color table.
const UNIT_LENGTH: usize = 16;

/// A color that waits for `currentcolor`.
#[derive(Clone, Debug)]
pub(crate) struct Relative {
    function: ColorFunction,
    origin: Item,
    /// What follows the origin color (and the color space).
    args: Vec<ComponentValue>,
    /// The name of the function in lower case and all its arguments: the specified value. Its text needs
    /// the colors in it parsed again, which a color at each level of a nested one must not do.
    source: (String, Vec<ComponentValue>),
    /// The arguments as written: what makes two colors the same.
    key: String,
}

impl Relative {
    pub(crate) fn new(
        function: ColorFunction,
        origin: Item,
        args: Vec<ComponentValue>,
        source: (String, Vec<ComponentValue>),
    ) -> Relative {
        let key = swb_css::serialize_component_values(&source.1);
        Relative {
            function,
            origin,
            args,
            source,
            key,
        }
    }

    /// The specified value as Chrome writes it.
    pub(crate) fn text(&self) -> String {
        crate::cssom::color_function_text(&self.source.0, &self.source.1)
    }

    /// The room in the color table (`Special::units`).
    pub(super) fn units(&self) -> usize {
        1 + self.key.len() / UNIT_LENGTH + self.origin.units()
    }

    /// The color with `currentcolor` as `current`.
    pub(super) fn resolve(&self, current: Wide) -> Wide {
        // The arguments were valid for another origin, and what is valid does not depend on it.
        evaluate(self.function, self.origin.resolve(current), &self.args)
            .unwrap_or(Wide::TRANSPARENT)
    }
}

/// The arguments have the origin color.
impl PartialEq for Relative {
    fn eq(&self, other: &Relative) -> bool {
        self.function == other.function && self.key == other.key
    }
}

impl Eq for Relative {}

impl Hash for Relative {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.function.hash(state);
        self.key.hash(state);
    }
}
