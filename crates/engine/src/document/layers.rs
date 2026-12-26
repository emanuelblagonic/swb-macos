//! Frames as a picture of layers (ADR 0187): the document's display list is
//! divided into layers whose pixels stay between frames, in textures of the
//! caller (`swb_paint::scene`). The caller puts the picture together, on the
//! graphics card.
//!
//! What a frame draws comes from the comparison of each layer's list with that
//! of the frame before, as the damage of a raster frame does
//! (`frame_damage.rs`); images, videos, canvases and frame documents count with
//! their media keys.

use std::time::Instant;

use swb_layout::Point;
use swb_paint::RasterParams;
use swb_paint::scene::{Picture, SceneCache, SceneInput, SceneStats, Scrolls, TextureId, Textures};
use swb_text::FontContext;

use super::DocumentState;
use super::paint_stamp::next_list_serial;
use crate::frames::Frames;
use crate::frames::paint::FrameSource;
use crate::scrollers::scroll_range_scaled;

/// The first name for the textures of the scroll indicators. Those of the page
/// start at 1, and the caller has the names from [`PageLayers::NAMES`] on.
const INDICATORS: TextureId = 1 << 60;

/// The layers of the page that a window shows, kept between its frames
/// ([`Page::render_layers`](crate::Page::render_layers)). The pixels are in the
/// textures of the caller, who gives the same ones each time.
#[derive(Debug)]
pub struct PageLayers {
    page: SceneCache,
    /// The scroll indicators of the viewport, over the page.
    indicators: SceneCache,
    /// The document of the layers ([`DocumentState::layers_id`]).
    document: u64,
}

impl Default for PageLayers {
    fn default() -> Self {
        PageLayers {
            page: SceneCache::new(1),
            indicators: SceneCache::new(INDICATORS),
            document: 0,
        }
    }
}

impl PageLayers {
    /// The names of textures from this one on are free for the caller.
    pub const NAMES: TextureId = 1 << 61;

    /// Removes all textures.
    pub fn clear(&mut self, textures: &mut dyn Textures) {
        self.page.clear(textures);
        self.indicators.clear(textures);
    }

    /// What the last frame did. `layers` counts those of the page.
    pub fn stats(&self) -> SceneStats {
        let (page, indicators) = (self.page.stats(), self.indicators.stats());
        SceneStats {
            layers: page.layers,
            drawn: page.drawn + indicators.drawn,
            bytes: page.bytes + indicators.bytes,
            incomplete: page.incomplete || indicators.incomplete,
        }
    }
}

impl DocumentState {
    /// Draws what changed in the layers of the viewport into `textures`, and
    /// gives the picture of the frame for a target of `size`. `None` if the
    /// page is drawn as one picture (`render_frame`).
    pub(crate) fn render_layers(
        &mut self,
        layers: &mut PageLayers,
        size: (u32, u32),
        textures: &mut dyn Textures,
        fonts: &mut FontContext,
        frames: &Frames,
    ) -> Option<Picture> {
        self.update_display_list(fonts);
        if self.layers_id == 0 {
            self.layers_id = next_list_serial();
        }
        if layers.document != self.layers_id {
            layers.clear(textures);
            layers.document = self.layers_id;
        }
        let list = self.display_list.clone()?;
        let started = Instant::now();
        let scale = self.view.scale;
        let range = self
            .fragments
            .as_ref()
            .map(|f| scroll_range_scaled(f.scroll_size, self.view.viewport, scale));
        let scrolls = range.map_or(Scrolls::default(), |range| Scrolls {
            x: range.x > 0.0,
            y: range.y > 0.0,
        });
        let page = SceneInput {
            list: &list,
            version: Some(self.list_serial),
            params: RasterParams {
                scroll: self.scroll,
                viewport_scroll: self.scroll,
                scale,
            },
            size,
            scrolls,
            opaque: true,
        };
        let images = &FrameSource::new(&self.images, frames);
        let mut picture = layers.page.frame(page, fonts, images, textures)?;
        let indicators = SceneInput {
            list: &self.viewport_indicators(),
            version: None,
            params: RasterParams {
                scroll: Point::default(),
                viewport_scroll: Point::default(),
                scale,
            },
            size,
            scrolls: Scrolls::default(),
            opaque: false,
        };
        let images = &self.images.pictures();
        let over = layers
            .indicators
            .frame(indicators, fonts, images, textures)?;
        picture.steps.extend(over.steps);
        self.timings.raster = started.elapsed();
        self.timings.damage = std::time::Duration::ZERO;
        log::debug!("layers: {:?} {:?}", self.timings.raster, layers.stats());
        Some(picture)
    }
}
