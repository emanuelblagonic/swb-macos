//! The steps of an SVG `filter` element (Filter Effects 1 §8 and §9,
//! <https://drafts.fxtf.org/filter-effects-1/#FilterElement>), resolved for one element
//! (ADR 0215).
//!
//! A style has only the reference ([`super::FilterFunction::Url`]). Layout finds the
//! element, resolves its units and puts a [`FilterGraph`] into the list of the functions
//! that the display list takes.
//!
//! The distances and points are in the user space of the element. The axes of the space in
//! which the group with the filter is drawn are the same, with a scale for each of them and
//! another origin: a point `p` of the user space is at `origin + p · scale`
//! ([`FilterGraph::scale`]).

use std::sync::Arc;

use super::{MixBlendMode, Rgba};

/// A rectangle: x, y, width and height.
pub type FilterArea = [f32; 4];

/// The steps of a filter. The last one is the result; without steps the result is empty.
#[derive(Clone, Debug, PartialEq)]
pub struct FilterGraph {
    /// What the filter shows: it clips each step.
    pub region: FilterArea,
    /// Px of the group per user unit on each axis; negative if the axis is mirrored.
    pub scale: [f32; 2],
    /// The origin of the user space in the group.
    pub origin: [f32; 2],
    /// True to move the origin to the next whole device px, as a box of HTML is painted.
    pub snapped: bool,
    /// The steps, in the order in which they are applied.
    pub steps: Arc<[FilterStep]>,
}

/// One filter primitive.
#[derive(Clone, Debug, PartialEq)]
pub struct FilterStep {
    /// The primitive subregion: the result is empty outside.
    pub area: FilterArea,
    /// True for `color-interpolation-filters: linearRGB`.
    pub linear: bool,
    /// What the step does.
    pub primitive: FilterPrimitive,
}

/// What a step reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterInput {
    /// `SourceGraphic`: what the element draws.
    Source,
    /// `SourceAlpha`: its alpha, in black.
    SourceAlpha,
    /// The result of an earlier step, by its index.
    Step(usize),
}

/// The kinds of filter primitive, with their parameters in px.
#[derive(Clone, Debug, PartialEq)]
pub enum FilterPrimitive {
    /// A result without pixels: a primitive with an error.
    Empty,
    /// `feGaussianBlur`: the standard deviations of both axes.
    Blur(FilterInput, [f32; 2]),
    /// `feOffset`.
    Offset(FilterInput, [f32; 2]),
    /// `feDropShadow`.
    Shadow {
        /// What has the shadow.
        input: FilterInput,
        /// How far the shadow is from it.
        offset: [f32; 2],
        /// The standard deviations.
        sigma: [f32; 2],
        /// The color of the shadow.
        color: FilterColor,
    },
    /// `feFlood`.
    Flood(FilterColor),
    /// `feBlend`: the input, what is below it, the mode.
    Blend(FilterInput, FilterInput, MixBlendMode),
    /// `feComposite`: `in`, `in2` and the operator.
    Composite(FilterInput, FilterInput, CompositeStep),
    /// `feMerge`, from the bottom to the top.
    Merge(Arc<[FilterInput]>),
    /// `feColorMatrix`: four rows of five numbers.
    Matrix(FilterInput, Box<[f32; 20]>),
    /// `feComponentTransfer`: the functions of red, green, blue and alpha.
    Transfer(FilterInput, Arc<[TransferFunction; 4]>),
    /// `feMorphology`: `dilate` if true, and the radii.
    Morphology(FilterInput, bool, [f32; 2]),
    /// `feDisplacementMap`.
    Displacement {
        /// What is moved.
        input: FilterInput,
        /// The colors that say how far.
        map: FilterInput,
        /// The distance of the full range of a channel, on each axis.
        scale: [f32; 2],
        /// The channel (0 to 3, red to alpha) for each axis.
        channels: [u8; 2],
    },
    /// `feTile`: the input, and its area, which the result repeats.
    Tile(FilterInput, FilterArea),
    /// `feTurbulence`.
    Turbulence(Turbulence),
    /// `feConvolveMatrix`.
    Convolve(FilterInput, Arc<Convolution>),
    /// `feDiffuseLighting` and `feSpecularLighting`.
    Lighting(FilterInput, Box<Lighting>),
}

/// A color with an opacity that is not rounded to 8 bits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterColor {
    /// The color, with its own alpha.
    pub color: Rgba,
    /// `flood-opacity`, which multiplies the alpha.
    pub opacity: f32,
}

/// The operators of `feComposite`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CompositeStep {
    /// `over`, the initial one.
    Over,
    /// `in`.
    In,
    /// `out`.
    Out,
    /// `atop`.
    Atop,
    /// `xor`.
    Xor,
    /// `lighter`.
    Lighter,
    /// `arithmetic` with `k1` to `k4`.
    Arithmetic([f32; 4]),
}

/// A function of `feComponentTransfer` for one channel.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum TransferFunction {
    /// `identity`.
    #[default]
    Identity,
    /// `table`, with at least one value.
    Table(Arc<[f32]>),
    /// `discrete`, with at least one value.
    Discrete(Arc<[f32]>),
    /// `linear`: the slope and the intercept.
    Linear(f32, f32),
    /// `gamma`: the amplitude, the exponent and the offset.
    Gamma(f32, f32, f32),
}

/// `feTurbulence`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turbulence {
    /// The frequencies of both axes, in 1 per user unit.
    pub frequency: [f32; 2],
    /// The number of octaves.
    pub octaves: u32,
    /// The seed.
    pub seed: f32,
    /// `type="fractalNoise"`.
    pub fractal: bool,
    /// `stitchTiles="stitch"`: the size of the tile, in user units.
    pub stitch: Option<[f32; 2]>,
}

/// What `feConvolveMatrix` reads beyond the edge of its input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConvolveEdge {
    /// The nearest pixel.
    #[default]
    Duplicate,
    /// The other side.
    Wrap,
    /// Nothing.
    None,
}

/// `feConvolveMatrix`.
#[derive(Clone, Debug, PartialEq)]
pub struct Convolution {
    /// The columns and the rows of the matrix.
    pub order: [usize; 2],
    /// The matrix, row by row, as written.
    pub kernel: Vec<f32>,
    /// What divides the sum; not 0.
    pub divisor: f32,
    /// What is added to it.
    pub bias: f32,
    /// The place of the pixel in the matrix.
    pub target: [usize; 2],
    /// What is around the input.
    pub edge: ConvolveEdge,
    /// True to keep the alpha and to take the colors without it.
    pub preserve_alpha: bool,
}

/// `feDiffuseLighting` or `feSpecularLighting`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lighting {
    /// The light.
    pub light: Light,
    /// `lighting-color`.
    pub color: Rgba,
    /// The height of a pixel with the alpha 1, in px.
    pub surface: f32,
    /// `diffuseConstant` or `specularConstant`.
    pub constant: f32,
    /// The `specularExponent` of a specular light.
    pub specular: Option<f32>,
}

/// A light source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Light {
    /// `feDistantLight`: the direction to the light, of length 1.
    Distant([f32; 3]),
    /// `fePointLight`: the place.
    Point([f32; 3]),
    /// `feSpotLight`.
    Spot {
        /// The place of the light.
        from: [f32; 3],
        /// The point that it points at.
        at: [f32; 3],
        /// How much it is focused.
        exponent: f32,
        /// The cosine of the limiting cone; `None` without one.
        cone: Option<f32>,
    },
}

impl FilterPrimitive {
    /// What the step reads.
    pub fn inputs(&self) -> Vec<FilterInput> {
        match self {
            FilterPrimitive::Empty | FilterPrimitive::Flood(_) | FilterPrimitive::Turbulence(_) => {
                Vec::new()
            }
            FilterPrimitive::Blur(input, _)
            | FilterPrimitive::Offset(input, _)
            | FilterPrimitive::Shadow { input, .. }
            | FilterPrimitive::Matrix(input, _)
            | FilterPrimitive::Transfer(input, _)
            | FilterPrimitive::Morphology(input, ..)
            | FilterPrimitive::Tile(input, _)
            | FilterPrimitive::Convolve(input, _)
            | FilterPrimitive::Lighting(input, _) => vec![*input],
            FilterPrimitive::Blend(a, b, _)
            | FilterPrimitive::Composite(a, b, _)
            | FilterPrimitive::Displacement {
                input: a, map: b, ..
            } => vec![*a, *b],
            FilterPrimitive::Merge(inputs) => inputs.to_vec(),
        }
    }
}

/// The matrix of `saturate(s)` and of the type `saturate` of `feColorMatrix`, row by row
/// (<https://drafts.fxtf.org/filter-effects-1/#feColorMatrixElement>).
pub fn saturate_matrix(s: f32) -> [f32; 9] {
    [
        0.213 + 0.787 * s,
        0.715 - 0.715 * s,
        0.072 - 0.072 * s,
        0.213 - 0.213 * s,
        0.715 + 0.285 * s,
        0.072 - 0.072 * s,
        0.213 - 0.213 * s,
        0.715 - 0.715 * s,
        0.072 + 0.928 * s,
    ]
}

/// The matrix of `hue-rotate()` and of the type `hueRotate` of `feColorMatrix` for an
/// angle in degrees: the sum of a constant, a cosine and a sine part.
pub fn hue_rotate_matrix(degrees: f32) -> [f32; 9] {
    let (sin, cos) = (degrees % 360.0).to_radians().sin_cos();
    [
        0.213 + cos * 0.787 - sin * 0.213,
        0.715 - cos * 0.715 - sin * 0.715,
        0.072 - cos * 0.072 + sin * 0.928,
        0.213 - cos * 0.213 + sin * 0.143,
        0.715 + cos * 0.285 + sin * 0.140,
        0.072 - cos * 0.072 - sin * 0.283,
        0.213 - cos * 0.213 - sin * 0.787,
        0.715 - cos * 0.715 + sin * 0.715,
        0.072 + cos * 0.928 + sin * 0.072,
    ]
}
