//! The computed values of the `border-image` longhands (CSS Backgrounds 3
//! §6, <https://drafts.csswg.org/css-backgrounds-3/#border-images>).

use super::length::LengthPercentage;

/// One value of `border-image-slice`: a distance from an edge of the image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SliceEdge {
    /// Pixels of the image.
    Number(f32),
    /// A fraction of the size of the image.
    Percentage(f32),
}

/// `border-image-slice`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderImageSlice {
    /// Top, right, bottom, left.
    pub edges: [SliceEdge; 4],
    /// `fill`: the middle part paints too.
    pub fill: bool,
}

impl Default for BorderImageSlice {
    fn default() -> Self {
        BorderImageSlice {
            edges: [SliceEdge::Percentage(1.0); 4],
            fill: false,
        }
    }
}

/// One value of `border-image-width` or `border-image-outset` (which has no
/// `auto`); `L` is the type of a length.
#[derive(Clone, Debug, PartialEq)]
pub enum BorderImageSide<L = LengthPercentage> {
    /// The size of the slice of the image.
    Auto,
    /// A multiple of the border width.
    Number(f32),
    /// A length; a percentage is of the border image area.
    Length(L),
}

impl<L> BorderImageSide<L> {
    /// The same value with another type of length.
    pub(crate) fn map<M>(&self, f: impl Fn(&L) -> M) -> BorderImageSide<M> {
        match self {
            BorderImageSide::Auto => BorderImageSide::Auto,
            BorderImageSide::Number(n) => BorderImageSide::Number(*n),
            BorderImageSide::Length(l) => BorderImageSide::Length(f(l)),
        }
    }
}
