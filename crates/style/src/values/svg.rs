//! Computed values of the SVG paint properties `fill` and `stroke`.
//!
//! <https://svgwg.org/svg2-draft/painting.html#SpecifyingPaint>

use std::sync::Arc;

use super::color::{Color, Rgba};
use super::shape::ShapeClip;

/// A computed `<paint>`: `none`, a color (which can be `currentColor`,
/// resolved against the element that paints) or a paint server reference.
#[derive(Clone, Debug, PartialEq)]
pub enum SvgPaint {
    /// `none`.
    None,
    /// A color.
    Color(Color),
    /// `url(...)` with an optional fallback: a paint server (ADR 0194). The
    /// fallback paints if there is none; without one the paint is `none`.
    Url {
        /// The reference as written.
        url: Arc<str>,
        /// The fallback color; `None` for no fallback or `none`.
        fallback: Option<Color>,
    },
}

/// A computed `clip-path`: `none`, a reference to a `clipPath` element, or
/// a basic shape and/or a geometry box (`shape()` is not supported: the
/// declaration is invalid).
/// <https://drafts.fxtf.org/css-masking/#the-clip-path>
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ClipPath {
    /// `none`.
    #[default]
    None,
    /// `url(...)`, as written (trimmed).
    Url(Arc<str>),
    /// A basic shape and/or a geometry box. Shared between the elements
    /// that a rule with absolute lengths styles.
    Shape(Arc<ShapeClip>),
}

impl ClipPath {
    /// True for `none`. Any other value makes the element a stacking context,
    /// also a reference to an element that does not exist.
    pub fn is_none(&self) -> bool {
        matches!(self, ClipPath::None)
    }
}

impl SvgPaint {
    /// The initial value of `fill`: black.
    pub const BLACK: SvgPaint = SvgPaint::Color(Color::Rgba(Rgba::BLACK));

    /// The color that this paint uses, given the painting element's
    /// `color`, or `None` if it paints nothing.
    pub fn used_color(&self, current_color: Rgba) -> Option<Rgba> {
        match self {
            SvgPaint::None => None,
            SvgPaint::Color(c) => Some(c.resolve(current_color)),
            SvgPaint::Url { fallback, .. } => fallback.map(|c| c.resolve(current_color)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn used_colors() {
        let red = Rgba::rgb(255, 0, 0);
        assert_eq!(SvgPaint::BLACK.used_color(red), Some(Rgba::BLACK));
        assert_eq!(
            SvgPaint::Color(Color::CurrentColor).used_color(red),
            Some(red)
        );
        assert_eq!(SvgPaint::None.used_color(red), None);
        let url = |fallback| SvgPaint::Url {
            url: Arc::from("#a"),
            fallback,
        };
        assert_eq!(url(None).used_color(red), None);
        assert_eq!(url(Some(Color::CurrentColor)).used_color(red), Some(red));
    }
}
