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

use swb_layout::{Point, Rect};
use swb_paint::scene::{
    Picture, SceneCache, SceneInput, SceneStats, Scrolls, Step, TextureId, Textures,
};
use swb_paint::{DisplayList, RasterParams, ScrollThumb};
use swb_text::FontContext;

use super::DocumentState;
use super::moving::Regions;
use super::paint_stamp::next_list_serial;
use crate::frames::Frames;
use crate::frames::paint::FrameSource;

/// The first names for the textures of the horizontal and the vertical scroll
/// indicator. Those of the page start at 1, and the caller has the names from
/// [`PageLayers::NAMES`] on.
const INDICATORS: [TextureId; 2] = [1 << 60, 3 << 59];

/// The layers of the page that a window shows, kept between its frames
/// ([`Page::render_layers`](crate::Page::render_layers)). The pixels are in the
/// textures of the caller, who gives the same ones each time.
#[derive(Debug)]
pub struct PageLayers {
    pub(super) page: SceneCache,
    /// The scroll indicators of the viewport, over the page: the horizontal and the
    /// vertical one.
    pub(super) indicators: [Indicator; 2],
    /// The document of the layers ([`DocumentState::layers_id`]).
    pub(super) document: u64,
    /// The scroll offset of the last frame, and where the last scroll went: a sign for
    /// each axis, 0 before the first one.
    pub(super) scroll: Point,
    pub(super) heading: (f32, f32),
    pub(super) regions: Regions,
}

/// A scroll indicator of the viewport.
#[derive(Debug)]
pub(super) struct Indicator {
    cache: SceneCache,
    /// The steps of the last frame.
    pub(super) steps: Vec<Step>,
    /// [`ScrollThumb::travel`].
    pub(super) travel: f32,
}

impl Default for PageLayers {
    fn default() -> Self {
        PageLayers {
            page: SceneCache::new(1),
            indicators: INDICATORS.map(|names| Indicator {
                cache: SceneCache::new(names),
                steps: Vec::new(),
                travel: 0.0,
            }),
            document: 0,
            scroll: Point::default(),
            heading: (0.0, 0.0),
            regions: Regions::default(),
        }
    }
}

impl PageLayers {
    /// The names of textures from this one on are free for the caller.
    pub const NAMES: TextureId = 1 << 61;

    /// Removes all textures.
    pub fn clear(&mut self, textures: &mut dyn Textures) {
        self.page.clear(textures);
        for indicator in &mut self.indicators {
            indicator.cache.clear(textures);
            indicator.steps.clear();
        }
    }

    /// See [`SceneCache::ahead_due`].
    pub(crate) fn ahead_due(&self) -> Option<Instant> {
        self.page.ahead_due()
    }

    /// What the last frame did. `layers` counts those of the page.
    pub fn stats(&self) -> SceneStats {
        let mut stats = self.page.stats();
        for indicator in &self.indicators {
            let its = indicator.cache.stats();
            stats.drawn += its.drawn;
            stats.bytes += its.bytes;
            stats.incomplete |= its.incomplete;
        }
        stats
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
            layers.heading = (0.0, 0.0);
            layers.regions = Regions::default();
        } else if layers.scroll != self.scroll {
            let sign = |now: f32, before: f32| if now < before { -1.0 } else { 1.0 };
            layers.heading = (
                sign(self.scroll.x, layers.scroll.x),
                sign(self.scroll.y, layers.scroll.y),
            );
        }
        layers.scroll = self.scroll;
        let list = self.display_list.clone()?;
        let started = Instant::now();
        let images = &FrameSource::new(&self.images, frames);
        let input = self.page_input(&list, size);
        let mut picture = layers.page.frame(input, fonts, images, textures)?;
        let images = &self.images.pictures();
        let thumbs = self.viewport_thumbs();
        for (indicator, thumb) in layers.indicators.iter_mut().zip(thumbs) {
            let (items, travel) = thumb.map_or((Vec::new(), 0.0), |t| (t.items, t.travel));
            let input = SceneInput {
                list: &DisplayList { items },
                version: None,
                params: RasterParams {
                    scroll: Point::default(),
                    viewport_scroll: Point::default(),
                    scale: self.view.scale,
                },
                size,
                scrolls: Scrolls::default(),
                opaque: false,
            };
            let over = indicator.cache.frame(input, fonts, images, textures)?;
            picture.steps.extend(over.steps.iter().cloned());
            indicator.steps = over.steps;
            indicator.travel = travel;
        }
        self.timings.raster = started.elapsed();
        self.timings.damage = std::time::Duration::ZERO;
        log::debug!("layers: {:?} {:?}", self.timings.raster, layers.stats());
        Some(picture)
    }

    /// The page for its layers.
    pub(super) fn page_input<'a>(&self, list: &'a DisplayList, size: (u32, u32)) -> SceneInput<'a> {
        let range = self.viewport_range().unwrap_or_default();
        SceneInput {
            list,
            version: Some(self.list_serial),
            params: RasterParams {
                scroll: self.scroll,
                viewport_scroll: self.scroll,
                scale: self.view.scale,
            },
            size,
            scrolls: Scrolls {
                x: range.x > 0.0,
                y: range.y > 0.0,
            },
            opaque: true,
        }
    }

    /// The overlay scroll indicators of the viewport (the same indicators as those of
    /// scroll containers), in viewport coordinates: the horizontal and the vertical one.
    /// None without layout or when the GUI does not show them.
    pub(super) fn viewport_thumbs(&self) -> [Option<ScrollThumb>; 2] {
        let shown = self
            .fragments
            .as_ref()
            .filter(|fragments| self.view.indicators && !fragments.viewport_scrollbar_hidden);
        let (Some(fragments), Some(range)) = (shown, self.viewport_range()) else {
            return [None, None];
        };
        let viewport = self.view.viewport;
        swb_paint::scroll_thumbs(
            Rect::new(0.0, 0.0, viewport.width, viewport.height),
            fragments.scroll_size,
            self.scroll,
            // The range that the viewport scrolls by: whole device px.
            range,
            // No indicator on axes with `overflow: hidden`.
            self.viewport_user_axes(),
            fragments.viewport_scrollbar_colors,
        )
    }
}
