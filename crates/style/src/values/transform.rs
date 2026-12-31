//! Computed values of `transform` and `transform-origin` (CSS Transforms 1,
//! <https://www.w3.org/TR/css-transforms-1/>) and of `clip` (CSS 2.2
//! §11.1.2, <https://www.w3.org/TR/CSS22/visufx.html#clipping>).

use std::sync::Arc;

use super::{LengthPercentage, Matrix4};

/// A transform function (CSS Transforms 1 §9,
/// <https://www.w3.org/TR/css-transforms-1/#two-d-transform-functions>, and
/// 2 §10, <https://drafts.csswg.org/css-transforms-2/#three-d-transform-functions>).
/// Lengths are in px; percentages of `translate()` refer to the size of
/// the border box. A 3D function whose effect is 2D (`translateZ(0)`,
/// `rotateZ()`) is the 2D function.
#[derive(Clone, Debug, PartialEq)]
pub enum TransformFunction {
    /// `matrix(a, b, c, d, e, f)`: the matrix `[a c e; b d f; 0 0 1]`.
    Matrix([f32; 6]),
    /// `translate()`, `translateX()`, `translateY()`.
    Translate(LengthPercentage, LengthPercentage),
    /// `scale()`, `scaleX()`, `scaleY()`.
    Scale(f32, f32),
    /// `rotate()`, clockwise, in degrees.
    Rotate(f32),
    /// `skew()`, `skewX()`, `skewY()`: the angles in degrees.
    Skew(f32, f32),
    /// `translate3d()`, `translateZ()`: the last value is z.
    Translate3d(LengthPercentage, LengthPercentage, f32),
    /// `scale3d()`, `scaleZ()`.
    Scale3d([f32; 3]),
    /// `rotate3d()`, `rotateX()`, `rotateY()`: the axis as written, and the
    /// angle in degrees.
    Rotate3d([f32; 3], f32),
    /// `perspective()`: the distance; `None` for `none`.
    Perspective(Option<f32>),
    /// `matrix3d()`.
    Matrix3d(Arc<Matrix4>),
    /// The value between two lists that interpolate as matrices but have a
    /// percentage, which needs the reference box (ADR 0044 section 4): it
    /// becomes a matrix at layout and in `getComputedStyle`.
    Interpolated(Arc<InterpolatedTransform>),
}

impl TransformFunction {
    /// True for the functions that can leave the plane of the box.
    pub fn is_3d(&self) -> bool {
        match self {
            TransformFunction::Translate3d(..)
            | TransformFunction::Scale3d(_)
            | TransformFunction::Rotate3d(..)
            | TransformFunction::Perspective(_)
            | TransformFunction::Matrix3d(_) => true,
            TransformFunction::Interpolated(i) => i.is_3d(),
            _ => false,
        }
    }

    /// The matrix in the reference box `(width, height)`; without a box,
    /// `None` for a function with a percentage.
    pub fn matrix(&self, reference: Option<(f32, f32)>) -> Option<Matrix4> {
        let resolve = |v: &LengthPercentage, basis: Option<f32>| match v {
            LengthPercentage::Px(px) => Some(f64::from(*px)),
            _ => basis.map(|b| f64::from(v.resolve(b))),
        };
        let (width, height) = (reference.map(|r| r.0), reference.map(|r| r.1));
        // The turns come off first: they are exact in degrees, and not in radians.
        let tan = |degrees: f32| f64::from(degrees % 360.0).to_radians().tan();
        Some(match self {
            TransformFunction::Matrix(m) => Matrix4::affine(m.map(f64::from)),
            TransformFunction::Translate(x, y) => {
                Matrix4::translate(resolve(x, width)?, resolve(y, height)?, 0.0)
            }
            TransformFunction::Translate3d(x, y, z) => {
                Matrix4::translate(resolve(x, width)?, resolve(y, height)?, f64::from(*z))
            }
            TransformFunction::Scale(x, y) => Matrix4::scale(f64::from(*x), f64::from(*y), 1.0),
            TransformFunction::Scale3d(v) => {
                let [x, y, z] = v.map(f64::from);
                Matrix4::scale(x, y, z)
            }
            TransformFunction::Rotate(deg) => {
                let (sin, cos) = super::matrix4::sin_cos(f64::from(*deg));
                Matrix4::affine([cos, sin, -sin, cos, 0.0, 0.0])
            }
            TransformFunction::Rotate3d(axis, deg) => {
                Matrix4::rotate(axis.map(f64::from), f64::from(*deg))
            }
            TransformFunction::Skew(x, y) => {
                Matrix4::affine([1.0, tan(*y), tan(*x), 1.0, 0.0, 0.0])
            }
            TransformFunction::Perspective(d) => Matrix4::perspective(d.map(f64::from)),
            TransformFunction::Matrix3d(m) => **m,
            TransformFunction::Interpolated(i) => {
                let (width, height) = reference?;
                i.matrix(width, height)
            }
        })
    }
}

/// Two transform lists and a progress between them, made into a matrix when
/// the reference box is known ([`InterpolatedTransform::matrix`]: both lists
/// as matrices, decomposed, interpolated, recomposed). A list may hold
/// another such value (a transition that starts from an animated value);
/// [`InterpolatedTransform::nodes`] bounds the nesting.
#[derive(Clone, Debug, PartialEq)]
pub struct InterpolatedTransform {
    /// The list at progress 0.
    pub from: Arc<[TransformFunction]>,
    /// The list at progress 1.
    pub to: Arc<[TransformFunction]>,
    /// The progress (finite; may be outside 0 to 1).
    pub progress: f64,
    /// The number of interpolated values in this one, itself included: the
    /// cost of making the matrix. At most
    /// `animation::interpolate::transform::MAX_NODES`.
    pub nodes: u32,
}

/// The computed `transform-origin`: the point the transform is applied
/// around, relative to the border box.
#[derive(Clone, Debug, PartialEq)]
pub struct TransformOrigin {
    /// Horizontal offset from the left border edge.
    pub x: LengthPercentage,
    /// Vertical offset from the top border edge.
    pub y: LengthPercentage,
    /// The z offset in px.
    pub z: f32,
}

impl Default for TransformOrigin {
    /// `50% 50%`.
    fn default() -> Self {
        TransformOrigin {
            x: LengthPercentage::Percent(0.5),
            y: LengthPercentage::Percent(0.5),
            z: 0.0,
        }
    }
}

/// The computed `clip: rect(top, right, bottom, left)`: offsets in px
/// from the top-left corner of the border box; `None` for `auto`, which
/// is the matching edge of the border box.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ClipRect {
    /// The top edge.
    pub top: Option<f32>,
    /// The right edge, measured from the left border edge.
    pub right: Option<f32>,
    /// The bottom edge, measured from the top border edge.
    pub bottom: Option<f32>,
    /// The left edge.
    pub left: Option<f32>,
}
