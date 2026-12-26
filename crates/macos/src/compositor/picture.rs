//! What a [`Compositor`](super::Compositor) draws: plain data in the order of
//! painting.
//!
//! All positions are in px of the target (device px, y down). All colors are
//! sRGB values as they are, without a conversion to linear light.

/// The name of a texture; the caller chooses it.
pub type TextureId = u64;

/// The most rounded boxes of a [`Clip`]. A clip with more draws nothing.
pub const MAX_ROUNDED: usize = 4;

/// A rectangle of a texture, in its px.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelArea {
    /// The left edge.
    pub x: u32,
    /// The top edge.
    pub y: u32,
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
}

/// A rectangle of the target, in whole px.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetArea {
    /// The left edge.
    pub x: i32,
    /// The top edge.
    pub y: i32,
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
}

/// One frame: the steps in paint order, on an opaque background.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    /// The width and height in px.
    pub size: (u32, u32),
    /// Non-premultiplied sRGB, 0 to 1.
    pub background: [f32; 3],
    /// What is drawn on the background.
    pub steps: Vec<Step>,
}

/// One step of a [`Picture`].
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Draws a part of a texture.
    Quad(Quad),
    /// Starts a group: the next steps draw into a transparent surface of their
    /// own, up to the matching `Pop`. Groups may nest up to 32 deep; a deeper
    /// one draws nothing.
    Push {
        /// The part of the target that the group can draw to. What is outside
        /// the enclosing group is cut off.
        bounds: TargetArea,
    },
    /// Ends the group: its surface is drawn over what is below it. The end of
    /// the picture ends the groups that are open, with an opacity of 1.
    Pop {
        /// Multiplies all four channels of the group.
        opacity: f32,
        /// Where the group is visible.
        clip: Clip,
    },
    /// Filters what is below and draws the result over it.
    Backdrop(Backdrop),
}

/// A part of a texture on the target.
#[derive(Clone, Debug, PartialEq)]
pub struct Quad {
    /// The texture. An unknown one draws nothing.
    pub texture: TextureId,
    /// The part of the texture, in its px: x, y, width, height.
    pub source: [f32; 4],
    /// Row-major 3 x 3: maps px of the texture to px of the target,
    /// `x' = (m0 x + m1 y + m2) / w`, `y' = (m3 x + m4 y + m5) / w`,
    /// `w = m6 x + m7 y + m8`. What has a `w` of 0 or less is behind the
    /// viewer and not drawn.
    pub matrix: [f32; 9],
    /// Multiplies all four channels.
    pub opacity: f32,
    /// Where the quad is visible.
    pub clip: Clip,
    /// Nearest pixel, not bilinear.
    pub nearest: bool,
}

/// Where drawing is visible, in px of the target.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// Left, top, right, bottom: whole px, hard edges.
    pub rect: [i32; 4],
    /// Rounded boxes with anti-aliased edges; the drawing is inside all of them.
    /// At most [`MAX_ROUNDED`].
    pub rounded: Vec<RoundedBox>,
}

/// A box with elliptic corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundedBox {
    /// Left, top, right, bottom.
    pub rect: [f32; 4],
    /// The horizontal and vertical radius of the corners: top-left, top-right,
    /// bottom-right, bottom-left. Radii that do not fit are made smaller, as
    /// CSS does (<https://drafts.csswg.org/css-backgrounds-3/#corner-overlap>).
    pub radii: [(f32, f32); 4],
}

/// A filter of what is below.
#[derive(Clone, Debug, PartialEq)]
pub struct Backdrop {
    /// Left, top, right, bottom in whole px: the filter sees only the pixels
    /// inside, mirrored at the edges. The part outside the surface that it
    /// reads is cut off first.
    pub rect: [i32; 4],
    /// The functions in order. Those after the 32nd are left out.
    pub steps: Vec<FilterStep>,
    /// Multiplies all four channels of the result.
    pub opacity: f32,
    /// Where the result is visible.
    pub clip: Clip,
    /// How many of the open groups the filter reads through: 0 reads the
    /// innermost surface, 1 the one below it. More than there are draws nothing.
    pub below: u32,
}

/// A function of a filter.
#[derive(Clone, Debug, PartialEq)]
pub enum FilterStep {
    /// Gaussian blur, the standard deviation in px of the target (at most 256).
    Blur(f32),
    /// Color functions in a row (at most 64).
    Colors(Vec<ColorStep>),
}

/// A function of the color without the alpha. The result is clamped to 0..1
/// after each step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorStep {
    /// `c' = slope · c + intercept` for each channel.
    Linear {
        /// The factor.
        slope: f32,
        /// What is added.
        intercept: f32,
    },
    /// The red, green and blue as a 3 by 3 matrix, row by row.
    Matrix([f32; 9]),
    /// The alpha times a factor.
    Opacity(f32),
}
