//! The picture of a frame at another scroll offset of the viewport, without the page
//! (see the module documentation of `scene`): a window can scroll a page whose script
//! is running.

use std::sync::Arc;

use swb_layout::Point;

use super::build::{Scene, SceneStep};
use super::tiles::{Area, Frame, quad};
use super::{Step, TextureId};

/// The layers of a frame with the tiles that they had then, also those that did not
/// show ([`SceneCache::moving`](super::SceneCache::moving)).
#[derive(Clone, Debug)]
pub struct MovingPicture {
    pub(super) scene: Arc<Scene>,
    pub(super) scale: f32,
    pub(super) size: (u32, u32),
    /// The lowest layer has pixels everywhere.
    pub(super) opaque: bool,
    /// The tiles with a texture of each layer, from the top down.
    pub(super) tiles: Vec<Vec<(Area, TextureId)>>,
}

/// What a [`MovingPicture`] shows.
#[derive(Clone, Debug, PartialEq)]
pub struct MovedPicture {
    /// The steps, as those of a [`Picture`](super::Picture).
    pub steps: Vec<Step>,
    /// The lowest layer has no tile for a part of the target.
    pub gaps: bool,
}

impl MovingPicture {
    /// The size of the target.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The picture with the viewport at `scroll` (CSS px). `None` if it cannot be put
    /// together there.
    pub fn at(&self, scroll: Point) -> Option<MovedPicture> {
        let frame = Frame::new(&self.scene, self.scale, self.size, scroll);
        let mut steps = Vec::new();
        let mut gaps = false;
        for step in &self.scene.steps {
            match step {
                SceneStep::Layer { layer, opacity } => {
                    let (Some(shown), Some(tiles)) =
                        (self.scene.layers.get(*layer), self.tiles.get(*layer))
                    else {
                        continue;
                    };
                    let opaque = self.opaque && *layer == 0;
                    let Some(visible) = frame.visible(shown, opaque).ok()? else {
                        continue;
                    };
                    if *opacity <= 0.0 {
                        continue;
                    }
                    let mut covered = 0;
                    for tile in tiles {
                        let Some(part) = tile.0.intersection(&visible.area) else {
                            continue;
                        };
                        covered += part.pixels();
                        let quad = quad(*tile, &visible.to_target, *opacity, &visible.clip);
                        steps.push(Step::Quad(quad));
                    }
                    gaps |= opaque && covered < visible.area.pixels();
                }
                SceneStep::Push => steps.push(Step::Push),
                SceneStep::Pop(opacity) => steps.push(Step::Pop(*opacity)),
                SceneStep::Backdrop(b) => {
                    steps.extend(frame.backdrop(b).ok()?.map(Step::Backdrop));
                }
            }
        }
        Some(MovedPicture { steps, gaps })
    }
}
