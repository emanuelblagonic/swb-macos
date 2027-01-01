//! The layers of a frame (ADR 0187): the display list of a page divided into
//! the parts that move against each other, so that a frame after a scroll, or of
//! an animation, puts kept pixels together again and does not draw them.
//!
//! - [`Scene`] (`scene/build.rs`) divides a list. A *mover* starts a layer of its
//!   own: a composited transform group (an element whose transform or opacity
//!   is animated), a box that is fixed to the viewport, a sticky box. What
//!   is painted between and above them goes to the lowest layer that keeps the
//!   paint order. A `backdrop-filter` is a step between the layers.
//! - [`SceneCache`] (`scene/tiles.rs`) keeps the pixels of the layers between
//!   frames, in tiles. For a frame it draws the tiles that show and that are new
//!   or whose content changed ([`crate::list_damage`] of the layer's last list),
//!   hands them to a [`Textures`], and gives the [`Picture`]: what to put
//!   where, in paint order.
//! - The caller draws the picture: on macOS with Metal (`swb-macos`,
//!   `Compositor`); [`software::Software`] does it on the CPU, for the tests and to compare.
//!
//! - [`MovingPicture`] is a frame that a window can show at another scroll offset without
//!   the page, whose script may be running.
//!
//! Not every list can be divided: what reads the pixels below it (blend modes)
//! or is drawn as one group (filters, masks) must not have movers inside or
//! below it. [`SceneCache::frame`] gives `None` then, and the caller draws the
//! page as one picture ([`crate::rasterize_frame`]).

mod build;
mod moving;
pub mod software;
#[cfg(test)]
mod tests;
mod tiles;

use swb_layout::{Matrix, Rect};

use crate::display_list::Radii;
use crate::filter;

pub use build::Scene;
pub use moving::{MovedPicture, MovingPicture};
pub use tiles::{SceneCache, SceneInput, SceneStats};

/// The directions in which a page can scroll.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scrolls {
    /// From left to right.
    pub x: bool,
    /// Down.
    pub y: bool,
}

/// The name of a texture.
pub type TextureId = u64;

/// Where the pixels of the layers are kept.
pub trait Textures {
    /// Makes the texture `id`, transparent, of `width` x `height` pixels. False
    /// if there is no memory for it.
    fn create(&mut self, id: TextureId, width: u32, height: u32) -> bool;
    /// Writes a rectangle of a texture: premultiplied RGBA8 rows, `stride` bytes
    /// apart.
    fn write(&mut self, id: TextureId, at: crate::PixelRect, pixels: &[u8], stride: usize);
    /// Removes a texture.
    fn remove(&mut self, id: TextureId);
}

/// One frame: steps in paint order over a white background, in target px.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    /// The size of the target.
    pub size: (u32, u32),
    /// The steps.
    pub steps: Vec<Step>,
}

/// One step of a [`Picture`].
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Draws a part of a texture.
    Quad(Quad),
    /// Starts a group: the steps up to its `Pop` draw into a transparent surface.
    Push,
    /// Ends a group: its surface is drawn with this opacity.
    Pop(f32),
    /// Filters what is below and draws the result over it.
    Backdrop(Backdrop),
}

/// A part of a texture and its place.
#[derive(Clone, Debug, PartialEq)]
pub struct Quad {
    /// The texture.
    pub texture: TextureId,
    /// The part of it, in its px. There is a border of 1 px around it with the
    /// pixels of the neighbours, for bilinear sampling.
    pub source: Rect,
    /// From px of the texture to target px.
    pub matrix: Matrix,
    /// The opacity.
    pub opacity: f32,
    /// Where it is visible.
    pub clip: PictureClip,
}

/// Where a step is visible, in target px.
#[derive(Clone, Debug, PartialEq)]
pub struct PictureClip {
    /// Whole px, hard edges.
    pub rect: Rect,
    /// Rounded boxes with smooth edges (at most [`MAX_ROUNDED`]).
    pub rounded: Vec<(Rect, Radii)>,
}

/// The most rounded clips of a step.
pub const MAX_ROUNDED: usize = 4;

/// A filtered backdrop.
#[derive(Clone, Debug, PartialEq)]
pub struct Backdrop {
    /// Whole px: the filter sees only the pixels inside, mirrored at the edges.
    pub rect: Rect,
    /// The steps of the filter.
    pub filter: Vec<FilterStep>,
    /// The opacity of the result.
    pub opacity: f32,
    /// Where it is visible.
    pub clip: PictureClip,
    /// How many of the open groups the filter reads through.
    pub below: u32,
}

/// A step of a backdrop filter.
#[derive(Clone, Debug, PartialEq)]
pub enum FilterStep {
    /// A blur with this standard deviation (target px).
    Blur(f32),
    /// Changes of non-premultiplied colors, each clamped to 0..1.
    Colors(Vec<ColorStep>),
}

/// A change of a non-premultiplied color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorStep {
    /// Each channel times the slope plus the intercept.
    Linear {
        /// The slope.
        slope: f32,
        /// The intercept.
        intercept: f32,
    },
    /// A matrix over red, green and blue, by rows.
    Matrix([f32; 9]),
    /// The alpha times this.
    Opacity(f32),
}

/// The steps of a filter for a [`Backdrop`]; `None` if one of them is a shadow or a
/// `filter` element.
fn filter_steps(ops: &[filter::Op]) -> Option<Vec<FilterStep>> {
    let color = |step: &filter::ColorStep| match *step {
        filter::ColorStep::Linear { slope, intercept } => ColorStep::Linear { slope, intercept },
        filter::ColorStep::Matrix(m) => ColorStep::Matrix(m),
        filter::ColorStep::Opacity(a) => ColorStep::Opacity(a),
    };
    ops.iter()
        .map(|op| match op {
            filter::Op::Blur(sigma) => Some(FilterStep::Blur(*sigma)),
            filter::Op::Colors(steps) => {
                Some(FilterStep::Colors(steps.iter().map(color).collect()))
            }
            filter::Op::Shadow(_) | filter::Op::Graph(_) => None,
        })
        .collect()
}
