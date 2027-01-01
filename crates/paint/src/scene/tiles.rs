//! The pixels of the layers of a [`Scene`], in tiles that are kept between frames
//! (see the module documentation of `scene`).
//!
//! - A layer has a grid of [`TILE`] px, which starts at the origin of its
//!   coordinates, so that neither scrolling nor new content elsewhere moves it.
//! - A frame draws the tiles that show, where they are new or changed. The
//!   change comes from the comparison of the layer's list with that of the
//!   frame before ([`list_damage`]); a tile that does not show remembers what
//!   changed until it shows.
//! - The parts of a layer that a frame draws are one raster of parts
//!   (`rasterize_part`), on several threads if it is large.
//! - A tile without a pixel that shows has no texture.
//! - Tiles near the viewport are drawn before they show, while the page has nothing to
//!   do ([`SceneCache::draw_ahead`]), so that a scroll finds them ready.
//! - Tiles that do not show are kept until the textures are larger than
//!   [`SceneCache::limit`]; then the ones that have not shown for the longest time
//!   go first.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use swb_layout::{Matrix, Point, Rect};
use swb_style::Rgba;
use swb_text::FontContext;
use tiny_skia::Pixmap;

use super::build::{Layer, LayerKey, SceneBackdrop, SceneStep, live_items};
use super::{
    Backdrop, MovingPicture, Picture, PictureClip, Quad, Scene, Scrolls, Step, TextureId, Textures,
    filter_steps,
};
use crate::damage::{MediaKeys, Side, backdrop_boxes, list_damage, media_keys};
use crate::display_list::DisplayList;
use crate::filter;
use crate::raster::{
    ImageSource, PixelRect, RasterParams, rasterize_part, scale_radii, snap, snap_out,
};

/// The size of a tile. Wide, because pages scroll down: a row of tiles is drawn at
/// once.
const TILE: (i32, i32) = (1024, 256);

/// The px of the neighbours around a tile, for bilinear sampling at its edge.
const BORDER: i32 = 1;

/// A tile at the edge of its layer holds a multiple of this many px, so that it
/// does not change with every px that the layer grows.
const GRAIN: i32 = 64;

/// The most pixels that a layer may show in a frame, as a multiple of the
/// target: a layer that is drawn much smaller than it is.
const MAX_SHOWN: u64 = 6;

/// The most tiles of all layers that a frame may show.
const MAX_TILES: usize = 4096;

/// The most pixels of textures that a frame may show, as a multiple of the
/// target, and the pixels that it always may.
const MAX_COVERED: (u64, u64) = (12, 128 << 20);

/// After a page with too many pixels in its layers, this many frames do not try
/// layers.
const PAUSE: u32 = 30;

/// After a page that has too many pixels in its layers only with those for videos and canvases,
/// this many frames do not try these.
const LIVE_PAUSE: u32 = 1800;

/// The most parts of one raster.
const MAX_PARTS: usize = 24;

/// The bytes of textures that are always kept.
const MIN_LIMIT: u64 = 256 << 20;

/// A tile that does not show is drawn again when nothing in it changed for this time: a
/// video there would be drawn for nobody.
pub(super) const QUIET: Duration = Duration::from_millis(300);

/// A tile that does not show is not drawn again after so many drawings that left
/// something out: a budget that is too small stays too small.
const MAX_LEFT_OUT: u8 = 3;

/// A rectangle of layer px.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Area {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

impl Area {
    /// The whole px that `r` touches; `None` if it is empty or not finite.
    fn around(r: Rect) -> Option<Area> {
        // f32 has whole numbers up to 2^24.
        const FAR: f32 = 16_000_000.0;
        let r = snap_out(r);
        let edge = |v: f32| v.clamp(-FAR, FAR) as i32;
        let area = Area {
            x0: edge(r.x),
            y0: edge(r.y),
            x1: edge(r.right()),
            y1: edge(r.bottom()),
        };
        let finite = [r.x, r.y, r.right(), r.bottom()]
            .iter()
            .all(|v| !v.is_nan());
        (finite && !area.is_empty()).then_some(area)
    }

    fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    pub(super) fn intersection(&self, other: &Area) -> Option<Area> {
        let area = Area {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        (!area.is_empty()).then_some(area)
    }

    fn union(&self, other: &Area) -> Area {
        Area {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    fn outset(&self, by: i32) -> Area {
        Area {
            x0: self.x0 - by,
            y0: self.y0 - by,
            x1: self.x1 + by,
            y1: self.y1 + by,
        }
    }

    fn contains(&self, other: &Area) -> bool {
        self.union(other) == *self
    }

    fn width(&self) -> u32 {
        self.x1.saturating_sub(self.x0).max(0) as u32
    }

    fn height(&self) -> u32 {
        self.y1.saturating_sub(self.y0).max(0) as u32
    }

    pub(super) fn pixels(&self) -> u64 {
        u64::from(self.width()) * u64::from(self.height())
    }

    /// The rectangle in a pixmap whose first pixel is (`x`, `y`).
    fn within(&self, (x, y): (i32, i32)) -> PixelRect {
        let edge = |v: i32, from: i32| v.saturating_sub(from).max(0) as u32;
        PixelRect::from_edges(
            edge(self.x0, x),
            edge(self.y0, y),
            edge(self.x1, x),
            edge(self.y1, y),
        )
    }
}

/// A tile of a layer.
#[derive(Debug)]
struct Tile {
    /// `None`: all its pixels are transparent.
    texture: Option<TextureId>,
    /// What it holds, without the border.
    area: Area,
    /// What the texture has not got yet (with the border).
    stale: Option<Area>,
    /// The frame that showed it last.
    shown: u64,
    /// When its content changed.
    changed: Option<Instant>,
    /// How often in a row a budget left something of it out since then.
    left_out: u8,
}

impl Tile {
    /// `part` of its content changed at `time`.
    fn change(&mut self, part: Area, time: Instant) {
        self.stale = Some(self.stale.map_or(part, |s| s.union(&part)));
        self.changed = Some(time);
        self.left_out = 0;
    }

    /// Its part `stale` is drawn; `incomplete`: not all of it.
    fn drawn(&mut self, stale: Area, incomplete: bool) {
        self.stale = incomplete.then_some(stale);
        self.left_out = if incomplete {
            self.left_out.saturating_add(1)
        } else {
            0
        };
    }

    fn bytes(&self) -> u64 {
        self.texture
            .map_or(0, |_| self.area.outset(BORDER).pixels() * 4)
    }
}

/// The kept pixels of a layer.
#[derive(Debug)]
struct Kept {
    scale: f32,
    /// What the pixels show.
    list: Arc<DisplayList>,
    keys: MediaKeys,
    tiles: HashMap<(i32, i32), Tile>,
    /// The frame that had the layer last.
    seen: u64,
}

/// What the last frame did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneStats {
    /// The layers of the scene.
    pub layers: usize,
    /// The px that were drawn.
    pub drawn: u64,
    /// The bytes of all textures.
    pub bytes: u64,
    /// A budget left something out. The next frame that shows these tiles tries
    /// again.
    pub incomplete: bool,
}

/// What a frame shows.
#[derive(Clone, Copy, Debug)]
pub struct SceneInput<'a> {
    /// The display list of the page.
    pub list: &'a DisplayList,
    /// A number that the list has alone, so that the scene of a list that did not
    /// change is used again; `None` for none.
    pub version: Option<u64>,
    /// `scroll` and `viewport_scroll` are equal here.
    pub params: RasterParams,
    /// The size of the target.
    pub size: (u32, u32),
    /// Where the page can scroll.
    pub scrolls: Scrolls,
    /// True for a page on its white background; false for a list on what the
    /// caller draws below it.
    pub opaque: bool,
}

/// A scene and what it was made for.
#[derive(Debug)]
struct Divided {
    version: u64,
    scale: f32,
    scrolls: Scrolls,
    /// The videos and canvases with a layer of their own.
    live: Vec<usize>,
    scene: Arc<Scene>,
}

/// The pixels of a page's layers, kept between frames.
#[derive(Debug, Default)]
pub struct SceneCache {
    layers: HashMap<LayerKey, Kept>,
    divided: Option<Divided>,
    next: TextureId,
    frame: u64,
    stats: SceneStats,
    scratch: Option<Pixmap>,
    /// The tiles that this frame shows, and their pixels.
    covered: (usize, u64),
    /// The next frames that do not try layers.
    pause: u32,
    /// The next frames that do not try layers for videos and canvases.
    live_pause: u32,
    /// See [`SceneCache::ahead_due`].
    ahead_due: Option<Instant>,
}

/// Why a page is drawn as one picture.
pub(super) struct Unfit(&'static str);

/// The parts of a frame that every step needs.
pub(super) struct Frame<'a> {
    scene: &'a Scene,
    scale: f32,
    /// The size of the target.
    size: (u32, u32),
    /// From the coordinates of each space to target px.
    places: Vec<Matrix>,
}

/// What a frame shows of a layer.
pub(super) struct Visible {
    pub(super) clip: PictureClip,
    /// From layer px to target px.
    pub(super) to_target: Matrix,
    /// Where the layer has pixels.
    extent: Area,
    /// The part of `extent` that shows.
    pub(super) area: Area,
}

impl SceneCache {
    /// Creates a cache whose textures have names from `first` on.
    pub fn new(first: TextureId) -> SceneCache {
        SceneCache {
            next: first,
            ..SceneCache::default()
        }
    }

    /// What the last frame did.
    pub fn stats(&self) -> SceneStats {
        self.stats
    }

    /// The textures that are kept for a target of `size`, in bytes.
    fn limit(size: (u32, u32)) -> u64 {
        MIN_LIMIT.max(u64::from(size.0) * u64::from(size.1) * 4 * 4)
    }

    /// Forgets all pixels.
    pub fn clear(&mut self, textures: &mut dyn Textures) {
        for (_, kept) in self.layers.drain() {
            remove_tiles(kept.tiles, textures);
        }
        self.divided = None;
        self.scratch = None;
        self.stats = SceneStats::default();
        self.pause = 0;
        self.live_pause = 0;
    }

    /// Draws what changed since the last frame into `textures`, and gives the
    /// picture of this frame. `None` if the list cannot be divided into layers or
    /// there is no memory: the caller draws the page as one picture.
    pub fn frame(
        &mut self,
        input: SceneInput<'_>,
        fonts: &mut FontContext,
        images: &dyn ImageSource,
        textures: &mut dyn Textures,
    ) -> Option<Picture> {
        self.frame += 1;
        self.stats = SceneStats::default();
        if self.pause > 0 {
            self.pause -= 1;
            return None;
        }
        self.live_pause = self.live_pause.saturating_sub(1);
        match self.layered(&input, fonts, images, textures) {
            Ok(steps) => {
                self.evict(input.size, textures);
                Some(Picture {
                    size: input.size,
                    steps,
                })
            }
            Err(Unfit(why)) => {
                log::debug!("scene: one picture ({why})");
                let pauses = (self.pause, self.live_pause);
                self.clear(textures);
                (self.pause, self.live_pause) = pauses;
                None
            }
        }
    }

    /// The steps of a frame. Sets `pause` if the list has layers, but too many or too large ones.
    fn layered(
        &mut self,
        input: &SceneInput<'_>,
        fonts: &mut FontContext,
        images: &dyn ImageSource,
        textures: &mut dyn Textures,
    ) -> Result<Vec<Step>, Unfit> {
        let scene = self.divide(input, images)?;
        let steps = self.steps(input, &scene, fonts, images, textures);
        if steps.is_err() && scene.live {
            self.clear(textures);
            self.live_pause = LIVE_PAUSE;
            return self.layered(input, fonts, images, textures);
        }
        if steps.is_err() {
            self.pause = PAUSE;
        }
        steps
    }

    /// The layers of the list.
    fn divide(
        &mut self,
        input: &SceneInput<'_>,
        images: &dyn ImageSource,
    ) -> Result<Arc<Scene>, Unfit> {
        let (scale, scrolls) = (input.params.scale, input.scrolls);
        // A canvas can get its first pixels without a new list.
        let live = if self.live_pause > 0 {
            Vec::new()
        } else {
            live_items(&input.list.items, images)
        };
        let same = self.divided.as_ref().filter(|d| {
            Some(d.version) == input.version
                && d.scale == scale
                && d.scrolls == scrolls
                && d.live == live
        });
        if let Some(divided) = same {
            return Ok(Arc::clone(&divided.scene));
        }
        let scroll = input.params.viewport_scroll;
        let scene = Scene::build(input.list, scale, scroll, scrolls, &live);
        let scene = Arc::new(scene.map_err(|why| Unfit(why.reason()))?);
        self.divided = input.version.map(|version| Divided {
            version,
            scale,
            scrolls,
            live,
            scene: Arc::clone(&scene),
        });
        Ok(scene)
    }

    fn steps(
        &mut self,
        input: &SceneInput<'_>,
        scene: &Scene,
        fonts: &mut FontContext,
        images: &dyn ImageSource,
        textures: &mut dyn Textures,
    ) -> Result<Vec<Step>, Unfit> {
        let frame = Frame::new(
            scene,
            input.params.scale,
            input.size,
            input.params.viewport_scroll,
        );
        self.stats.layers = scene.layers.len();
        self.covered = (0, 0);
        for layer in &scene.layers {
            self.compare(layer, images);
        }
        let mut steps = Vec::new();
        for step in &scene.steps {
            match step {
                SceneStep::Layer { layer, opacity } => {
                    if let Some(shown) = scene.layers.get(*layer) {
                        let opaque = input.opaque && *layer == 0;
                        let picture = (&mut steps, *opacity, opaque);
                        self.show(&frame, shown, picture, (fonts, images), textures)?;
                    }
                }
                SceneStep::Push => steps.push(Step::Push),
                SceneStep::Pop(opacity) => steps.push(Step::Pop(*opacity)),
                SceneStep::Backdrop(b) => {
                    if let Some(b) = frame.backdrop(b)? {
                        steps.push(Step::Backdrop(b));
                    }
                }
            }
        }
        let now = self.frame;
        self.layers.retain(|_, kept| {
            let keep = kept.seen == now;
            if !keep {
                remove_tiles(std::mem::take(&mut kept.tiles), textures);
            }
            keep
        });
        Ok(steps)
    }

    /// Notes what changed in the tiles of `layer`.
    fn compare(&mut self, layer: &Layer, images: &dyn ImageSource) {
        let keys = media_keys(&layer.list, images);
        let now = self.frame;
        let kept = self.layers.entry(layer.key).or_insert_with(|| Kept {
            scale: layer.scale,
            list: Arc::clone(&layer.list),
            keys: MediaKeys::default(),
            tiles: HashMap::new(),
            seen: now,
        });
        kept.seen = now;
        let time = Instant::now();
        let all = |kept: &mut Kept| {
            for tile in kept.tiles.values_mut() {
                tile.change(tile.area.outset(BORDER), time);
            }
        };
        let same = Arc::ptr_eq(&kept.list, &layer.list) && kept.keys == keys;
        if kept.scale != layer.scale {
            all(kept);
        } else if !kept.tiles.is_empty() && !same {
            let old = Side {
                list: &kept.list,
                keys: &kept.keys,
            };
            let new = Side {
                list: &layer.list,
                keys: &keys,
            };
            let damage = list_damage(old, new, layer_params(layer.scale));
            if damage.full {
                all(kept);
            } else {
                // The damage is not rounded; one px more for what is.
                let changed = damage.rects.iter();
                for area in changed.filter_map(|r| Area::around(r.outset(1.0))) {
                    for tile in kept.tiles.values_mut() {
                        if let Some(part) = tile.area.outset(BORDER).intersection(&area) {
                            tile.change(part, time);
                        }
                    }
                }
            }
        }
        kept.scale = layer.scale;
        kept.list = Arc::clone(&layer.list);
        kept.keys = keys;
    }

    /// Draws what shows of a layer and is not in its tiles yet, and adds its
    /// quads to the picture.
    fn show(
        &mut self,
        frame: &Frame<'_>,
        layer: &Layer,
        (steps, opacity, opaque): (&mut Vec<Step>, f32, bool),
        (fonts, images): (&mut FontContext, &dyn ImageSource),
        textures: &mut dyn Textures,
    ) -> Result<(), Unfit> {
        let Some(kept) = self.layers.get_mut(&layer.key) else {
            return Ok(());
        };
        let Some(visible) = frame.visible(layer, opaque)? else {
            return Ok(());
        };
        let Visible {
            clip,
            to_target,
            extent,
            area: visible,
        } = visible;
        let target = u64::from(frame.size.0) * u64::from(frame.size.1);
        if visible.pixels() > (target * MAX_SHOWN).max(1 << 24) {
            return Err(Unfit("a layer is drawn much smaller than it is"));
        }
        self.covered.0 += count_tiles(&visible);
        if self.covered.0 > MAX_TILES {
            return Err(Unfit("too many tiles"));
        }
        let cells = tiles_of(&visible);
        for &cell in &cells {
            kept.make_tile(cell, &extent, opaque, self.frame, textures);
        }
        // An invisible layer is drawn once, so that it is ready when it fades in.
        let hidden = opacity <= 0.0;
        let stale: Vec<Area> = cells
            .iter()
            .filter_map(|cell| kept.tiles.get(cell))
            .filter(|tile| !hidden || tile.stale == Some(tile.area.outset(BORDER)))
            .filter_map(|tile| tile.stale)
            .collect();
        if !stale.is_empty() {
            let mut draw = Draw {
                kept,
                scratch: &mut self.scratch,
                next: &mut self.next,
                stats: &mut self.stats,
                opaque,
            };
            draw.parts(&cells, stale, (fonts, images), textures)?;
        }
        let shown = cells.iter().filter_map(|cell| kept.tiles.get(cell));
        self.covered.1 += shown.map(Tile::bytes).sum::<u64>() / 4;
        if self.covered.1 > (target * MAX_COVERED.0).max(MAX_COVERED.1) {
            return Err(Unfit("too many pixels in the layers"));
        }
        if hidden {
            return Ok(());
        }
        for cell in &cells {
            if let Some(tile) = kept.tiles.get(cell)
                && let Some(texture) = tile.texture
            {
                let place = (tile.area, texture);
                steps.push(Step::Quad(quad(place, &to_target, opacity, &clip)));
            }
        }
        Ok(())
    }

    /// The last frame ([`SceneCache::frame`] of `input`) as a picture that can scroll.
    /// `None` for an `input` without a version, and if the page is one picture.
    pub fn moving(&self, input: &SceneInput<'_>) -> Option<MovingPicture> {
        let divided = self.divided.as_ref()?;
        if Some(divided.version) != input.version {
            return None;
        }
        let tiles = |layer: &Layer| {
            let kept = self.layers.get(&layer.key);
            let tiles = kept.into_iter().flat_map(|kept| kept.tiles.values());
            let mut tiles: Vec<_> = tiles.filter_map(|t| Some((t.area, t.texture?))).collect();
            tiles.sort_unstable_by_key(|(area, _)| (area.y0, area.x0));
            tiles
        };
        Some(MovingPicture {
            scene: Arc::clone(&divided.scene),
            scale: input.params.scale,
            size: input.size,
            opaque: input.opaque,
            tiles: divided.scene.layers.iter().map(tiles).collect(),
        })
    }

    /// Draws the first row of tiles that is missing or old and that would show with the
    /// viewport at one of `offsets` (CSS px). `input` is that of the last frame. False
    /// if there is none, or no room for more tiles.
    pub fn draw_ahead(
        &mut self,
        input: &SceneInput<'_>,
        offsets: &[Point],
        (fonts, images): (&mut FontContext, &dyn ImageSource),
        textures: &mut dyn Textures,
    ) -> bool {
        self.ahead_due = None;
        let now = Instant::now();
        let same = |d: &&Divided| Some(d.version) == input.version;
        let Some(divided) = self.divided.as_ref().filter(same) else {
            return false;
        };
        let scene = Arc::clone(&divided.scene);
        let target = u64::from(input.size.0) * u64::from(input.size.1);
        if self.stats.bytes > SceneCache::limit(input.size) / 4 * 3 {
            return false;
        }
        for offset in offsets {
            let frame = Frame::new(&scene, input.params.scale, input.size, *offset);
            for (number, layer) in scene.layers.iter().enumerate() {
                let opaque = input.opaque && number == 0;
                let Ok(Some(visible)) = frame.visible(layer, opaque) else {
                    continue;
                };
                let Some(kept) = self.layers.get_mut(&layer.key) else {
                    continue;
                };
                if visible.area.pixels() > target * 2 {
                    continue;
                }
                let cells = tiles_of(&visible.area);
                let mut row = None;
                for &cell in &cells {
                    match kept.wants(cell, now) {
                        Some(due) if due <= now => {
                            row = Some(cell.1);
                            break;
                        }
                        Some(due) => {
                            let first = self.ahead_due.map_or(due, |first| first.min(due));
                            self.ahead_due = Some(first);
                        }
                        None => {}
                    }
                }
                let Some(row) = row else {
                    continue;
                };
                let cells: Vec<_> = cells.into_iter().filter(|cell| cell.1 == row).collect();
                let before = kept.bytes();
                for &cell in &cells {
                    kept.make_tile(cell, &visible.extent, opaque, self.frame, textures);
                }
                let tiles = cells.iter().filter_map(|cell| kept.tiles.get(cell));
                let stale = tiles.filter_map(|tile| tile.stale).collect();
                let mut draw = Draw {
                    kept,
                    scratch: &mut self.scratch,
                    next: &mut self.next,
                    stats: &mut self.stats,
                    opaque,
                };
                let drawn = draw.parts(&cells, stale, (fonts, images), textures);
                self.stats.bytes = (self.stats.bytes + kept.bytes()).saturating_sub(before);
                return drawn.is_ok();
            }
        }
        false
    }

    /// When [`SceneCache::draw_ahead`], which has just returned false, has something to
    /// draw again: a tile that changed a moment ago.
    pub fn ahead_due(&self) -> Option<Instant> {
        self.ahead_due
    }

    /// Drops the tiles that have not shown for the longest time while there are
    /// too many.
    fn evict(&mut self, size: (u32, u32), textures: &mut dyn Textures) {
        let mut bytes = self.layers.values().map(Kept::bytes).sum::<u64>();
        let limit = SceneCache::limit(size);
        if bytes > limit {
            let mut old: Vec<(u64, LayerKey, (i32, i32))> = Vec::new();
            for (key, kept) in &self.layers {
                let hidden = kept.tiles.iter().filter(|(_, t)| t.shown < self.frame);
                old.extend(hidden.map(|(cell, tile)| (tile.shown, *key, *cell)));
            }
            old.sort_unstable_by_key(|(shown, _, cell)| (*shown, *cell));
            for (_, key, cell) in old {
                if bytes <= limit {
                    break;
                }
                let tile = self
                    .layers
                    .get_mut(&key)
                    .and_then(|k| k.tiles.remove(&cell));
                if let Some(tile) = tile {
                    bytes -= tile.bytes().min(bytes);
                    if let Some(texture) = tile.texture {
                        textures.remove(texture);
                    }
                }
            }
        }
        self.stats.bytes = bytes;
    }
}

/// The step that shows a tile.
pub(super) fn quad(
    (area, texture): (Area, TextureId),
    to_target: &Matrix,
    opacity: f32,
    clip: &PictureClip,
) -> Quad {
    let border = BORDER as f32;
    let corner = Matrix::translate((area.x0 - BORDER) as f32, (area.y0 - BORDER) as f32);
    Quad {
        texture,
        source: Rect::new(border, border, area.width() as f32, area.height() as f32),
        matrix: to_target.multiply(&corner),
        opacity,
        clip: clip.clone(),
    }
}

/// The raster parameters of a layer: it does not scroll.
fn layer_params(scale: f32) -> RasterParams {
    RasterParams {
        scroll: Point::default(),
        viewport_scroll: Point::default(),
        scale,
    }
}

fn remove_tiles(tiles: HashMap<(i32, i32), Tile>, textures: &mut dyn Textures) {
    for texture in tiles.into_values().filter_map(|tile| tile.texture) {
        textures.remove(texture);
    }
}

/// The number of cells of the grid that `area` touches.
fn count_tiles(area: &Area) -> usize {
    let cells = |from: i32, to: i32, size: i32| {
        ((to - 1).div_euclid(size) - from.div_euclid(size) + 1).max(0) as usize
    };
    cells(area.x0, area.x1, TILE.0).saturating_mul(cells(area.y0, area.y1, TILE.1))
}

/// The cells of the grid that `area` touches, row by row.
fn tiles_of(area: &Area) -> Vec<(i32, i32)> {
    let columns = area.x0.div_euclid(TILE.0)..=(area.x1 - 1).div_euclid(TILE.0);
    let rows = area.y0.div_euclid(TILE.1)..=(area.y1 - 1).div_euclid(TILE.1);
    rows.flat_map(|y| columns.clone().map(move |x| (x, y)))
        .collect()
}

impl Kept {
    /// The bytes of the textures.
    fn bytes(&self) -> u64 {
        self.tiles.values().map(Tile::bytes).sum()
    }

    /// From when on the tile `cell`, which does not show, needs a drawing: it is not
    /// there, or old. `None`: it needs none.
    fn wants(&self, cell: (i32, i32), now: Instant) -> Option<Instant> {
        match self.tiles.get(&cell) {
            None => Some(now),
            Some(tile) if tile.stale.is_none() || tile.left_out >= MAX_LEFT_OUT => None,
            Some(tile) => Some(tile.changed.map_or(now, |at| at + QUIET)),
        }
    }

    /// Makes the tile `cell` hold the part of `extent` in it.
    fn make_tile(
        &mut self,
        cell: (i32, i32),
        extent: &Area,
        opaque: bool,
        now: u64,
        textures: &mut dyn Textures,
    ) {
        let (x, y) = (cell.0 * TILE.0, cell.1 * TILE.1);
        let whole = Area {
            x0: x,
            y0: y,
            x1: x + TILE.0,
            y1: y + TILE.1,
        };
        let down = |v: i32| v.div_euclid(GRAIN) * GRAIN;
        let up = |v: i32| -down(-v);
        let area = if opaque {
            whole
        } else {
            let grown = Area {
                x0: down(extent.x0),
                y0: down(extent.y0),
                x1: up(extent.x1),
                y1: up(extent.y1),
            };
            whole.intersection(&grown).unwrap_or(whole)
        };
        if let Some(tile) = self.tiles.get_mut(&cell)
            && tile.area.contains(&area)
        {
            tile.shown = now;
            return;
        }
        let tile = Tile {
            texture: None,
            area,
            stale: Some(area.outset(BORDER)),
            shown: now,
            changed: None,
            left_out: 0,
        };
        let old = self.tiles.insert(cell, tile);
        if let Some(texture) = old.and_then(|tile| tile.texture) {
            textures.remove(texture);
        }
    }
}

/// The drawing of a layer's tiles.
struct Draw<'a> {
    kept: &'a mut Kept,
    scratch: &'a mut Option<Pixmap>,
    next: &'a mut TextureId,
    stats: &'a mut SceneStats,
    opaque: bool,
}

impl Draw<'_> {
    /// Draws `parts` and copies them into the textures of the tiles `cells`.
    fn parts(
        &mut self,
        cells: &[(i32, i32)],
        parts: Vec<Area>,
        (fonts, images): (&mut FontContext, &dyn ImageSource),
        textures: &mut dyn Textures,
    ) -> Result<(), Unfit> {
        let params = layer_params(self.kept.scale);
        let boxes: Vec<Area> = backdrop_boxes(&self.kept.list, &self.kept.keys, params)
            .into_iter()
            .filter_map(|b| Area::around(b.outset(1.0)))
            .collect();
        for near in near_parts(join(hold(parts, &boxes))) {
            self.near_parts(cells, &near, (&mut *fonts, images), textures)?;
        }
        Ok(())
    }

    /// Draws `parts` in one raster, whose surface holds all of them.
    fn near_parts(
        &mut self,
        cells: &[(i32, i32)],
        parts: &[Area],
        (fonts, images): (&mut FontContext, &dyn ImageSource),
        textures: &mut dyn Textures,
    ) -> Result<(), Unfit> {
        let params = layer_params(self.kept.scale);
        let Some(all) = parts.iter().copied().reduce(|a, b| a.union(&b)) else {
            return Ok(());
        };
        let (width, height) = (all.width(), all.height());
        let fits = |p: &Pixmap| (p.width(), p.height()) == (width, height);
        let target = self.scratch.take().filter(fits);
        let mut target = target
            .or_else(|| Pixmap::new(width, height))
            .ok_or(Unfit("no memory for a layer"))?;
        let origin = (all.x0, all.y0);
        let rects: Vec<PixelRect> = parts.iter().map(|p| p.within(origin)).collect();
        let background = if self.opaque {
            Rgba::WHITE
        } else {
            Rgba::new(0, 0, 0, 0)
        };
        let report = rasterize_part(
            &self.kept.list,
            (&mut target, Some(origin)),
            params,
            &rects,
            Some(background),
            fonts,
            images,
        );
        self.stats.drawn += rects.iter().map(PixelRect::area).sum::<u64>();
        self.stats.incomplete |= report.incomplete;
        for cell in cells {
            let Some(tile) = self.kept.tiles.get_mut(cell) else {
                continue;
            };
            // A tile that did not change can have the px of a part, too.
            let Some(stale) = tile.stale else {
                continue;
            };
            if !parts.iter().any(|p| p.contains(&stale)) {
                continue;
            }
            let from = stale.within(origin);
            if tile.texture.is_none() {
                if !self.opaque && is_blank(&target, from) {
                    // What it did not hold before is transparent too.
                    tile.drawn(stale, report.incomplete);
                    continue;
                }
                let id = *self.next;
                *self.next += 1;
                let size = tile.area.outset(BORDER);
                if !textures.create(id, size.width(), size.height()) {
                    return Err(Unfit("no memory for a texture"));
                }
                tile.texture = Some(id);
            }
            if let Some(texture) = tile.texture {
                let border = tile.area.outset(BORDER);
                let at = stale.within((border.x0, border.y0));
                let stride = width as usize * 4;
                let first = from.y as usize * stride + from.x as usize * 4;
                if let Some(pixels) = target.data().get(first..) {
                    textures.write(texture, at, pixels, stride);
                }
            }
            tile.drawn(stale, report.incomplete);
        }
        *self.scratch = Some(target);
        Ok(())
    }
}

/// `parts` in groups of near ones. A group of effects (a filter, a mask) is drawn
/// as large as the box around all parts of a raster, so two small parts far from
/// each other cost much less in two rasters.
fn near_parts(parts: Vec<Area>) -> Vec<Vec<Area>> {
    let mut groups: Vec<(Vec<Area>, Area)> = Vec::new();
    let size = |a: &Area| u64::from(a.width()) * u64::from(a.height());
    for part in parts {
        // Parts of one group do not leave more than half of their box empty.
        let near = groups.iter_mut().find(|(members, around)| {
            let filled: u64 = members.iter().chain([&part]).map(size).sum();
            size(&around.union(&part)) <= filled.saturating_mul(2)
        });
        match near {
            Some((members, around)) => {
                *around = around.union(&part);
                members.push(part);
            }
            None => groups.push((vec![part], part)),
        }
    }
    groups.into_iter().map(|(members, _)| members).collect()
}

/// True if all pixels of `part` are transparent.
fn is_blank(pixmap: &Pixmap, part: PixelRect) -> bool {
    let row = pixmap.width() as usize * 4;
    let (from, to) = (part.x as usize * 4, part.right() as usize * 4);
    pixmap
        .data()
        .chunks_exact(row.max(1))
        .skip(part.y as usize)
        .take(part.height as usize)
        .all(|row| {
            row.get(from..to)
                .is_some_and(|row| row.iter().all(|&byte| byte == 0))
        })
}

/// `parts`, each one grown to hold the boxes that it touches: a filter of the
/// pixels below reads the whole box.
fn hold(mut parts: Vec<Area>, boxes: &[Area]) -> Vec<Area> {
    // A box can touch another one: as many rounds as there are boxes.
    for _ in 0..boxes.len() {
        let mut grew = false;
        for part in &mut parts {
            for b in boxes {
                if part.intersection(b).is_some() && !part.contains(b) {
                    *part = part.union(b);
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }
    parts
}

/// Fewer parts that hold `parts`: neighbours become one.
fn join(mut parts: Vec<Area>) -> Vec<Area> {
    let touch = |a0: i32, a1: i32, b0: i32, b1: i32| a0 <= b1 && b0 <= a1;
    parts.sort_unstable_by_key(|p| (p.y0, p.y1, p.x0));
    parts.dedup_by(|b, a| {
        let joined = (a.y0, a.y1) == (b.y0, b.y1) && touch(a.x0, a.x1, b.x0, b.x1);
        if joined {
            *a = a.union(b);
        }
        joined
    });
    parts.sort_unstable_by_key(|p| (p.x0, p.x1, p.y0));
    parts.dedup_by(|b, a| {
        let joined = (a.x0, a.x1) == (b.x0, b.x1) && touch(a.y0, a.y1, b.y0, b.y1);
        if joined {
            *a = a.union(b);
        }
        joined
    });
    if parts.len() > MAX_PARTS {
        let whole = parts.iter().copied().reduce(|a, b| a.union(&b));
        parts = whole.into_iter().collect();
    }
    parts
}

impl<'a> Frame<'a> {
    /// The frame of a target of `size` px with the viewport at `scroll`.
    pub(super) fn new(scene: &'a Scene, scale: f32, size: (u32, u32), scroll: Point) -> Frame<'a> {
        // The page moves by whole px, and what is fixed or sticky with it.
        let whole = |v: f32| (v * scale).round() / scale;
        let scroll = Point::new(whole(scroll.x), whole(scroll.y));
        let (x, y) = (-scroll.x * scale, -scroll.y * scale);
        let to_target = Matrix::new(scale, 0.0, 0.0, scale, x, y);
        let places = scene.places(scroll);
        Frame {
            scene,
            scale,
            size,
            places: places.iter().map(|m| to_target.multiply(m)).collect(),
        }
    }

    fn screen(&self) -> Rect {
        Rect::new(0.0, 0.0, self.size.0 as f32, self.size.1 as f32)
    }

    /// What shows of `layer`; `None` if nothing does. `opaque`: it is the lowest
    /// layer of a page.
    pub(super) fn visible(&self, layer: &Layer, opaque: bool) -> Result<Option<Visible>, Unfit> {
        let clip = self.clip(layer.clip)?;
        let k = 1.0 / layer.scale;
        let to_target = self
            .place(layer.space)
            .multiply(&Matrix::new(k, 0.0, 0.0, k, 0.0, 0.0));
        let to_target = self.on_pixels(layer.space, to_target);
        let screen = self.screen();
        let extent = if opaque {
            // The background of the page is everywhere.
            to_target.invert().map(|m| m.map_visible(&screen))
        } else {
            // One px more for the smooth edge of a resampled layer.
            let b = layer.bounds;
            let s = layer.scale;
            Some(Rect::new(b.x * s, b.y * s, b.width * s, b.height * s).outset(1.0))
        };
        let Some(extent) = extent.and_then(Area::around) else {
            return Ok(None);
        };
        // One px more for bilinear sampling.
        let area = clip.rect.intersection(&screen).and_then(|shown| {
            let shown = to_target.invert()?.map_visible(&shown);
            Area::around(shown.outset(1.0))?.intersection(&extent)
        });
        Ok(area.map(|area| Visible {
            clip,
            to_target,
            extent,
            area,
        }))
    }

    /// From the coordinates of `space` to target px.
    fn place(&self, space: usize) -> Matrix {
        self.places.get(space).copied().unwrap_or(Matrix::IDENTITY)
    }

    /// `to_target` (layer px of `space` to target px) moved to whole px, if it
    /// only moves: the layer keeps its sharp text. A box that an animation moves
    /// goes from px to px, too.
    fn on_pixels(&self, space: usize, to_target: Matrix) -> Matrix {
        let resampled = self.scene.spaces.get(space).is_some_and(|s| s.resampled);
        let near = |v: f32, to: f32| (v - to).abs() < 1e-4;
        let m = &to_target;
        let moves = m.is_affine() && near(m.a, 1.0) && near(m.d, 1.0);
        if resampled && !(moves && near(m.b, 0.0) && near(m.c, 0.0)) {
            return to_target;
        }
        Matrix::translate(m.e.round(), m.f.round())
    }

    /// The clip `clip` with those around it, in target px.
    fn clip(&self, clip: Option<usize>) -> Result<PictureClip, Unfit> {
        let mut rect = self.screen();
        let mut rounded = Vec::new();
        let mut next = clip;
        while let Some(clip) = next.and_then(|c| self.scene.clips.get(c)) {
            let shown = self
                .place(clip.space)
                .multiply(&clip.local)
                .map_rect(&clip.rect);
            let edges = match clip.radii {
                None => snap(shown),
                Some(radii) => {
                    rounded.push((shown, scale_radii(&radii, self.scale)));
                    snap_out(shown)
                }
            };
            rect = rect.intersection(&edges).unwrap_or_default();
            next = clip.outer;
        }
        if rounded.len() > super::MAX_ROUNDED {
            return Err(Unfit("too many rounded clips"));
        }
        Ok(PictureClip { rect, rounded })
    }

    /// A `backdrop-filter`; `None` if it does not show.
    pub(super) fn backdrop(&self, b: &SceneBackdrop) -> Result<Option<Backdrop>, Unfit> {
        let scale = self.scale;
        let ops = filter::device_ops(&b.filter, b.current_color, scale, Point::default());
        let mut clip = self.clip(b.clip)?;
        let shown = self.place(b.space).multiply(&b.local).map_rect(&b.rect);
        let rect = if b.radii.is_some() {
            snap_out(shown)
        } else {
            snap(shown)
        };
        if let Some(radii) = &b.radii {
            clip.rounded.push((shown, scale_radii(radii, scale)));
        }
        let screen = self.screen();
        let shows = clip.rect.intersection(&rect).is_some();
        let Some(rect) = rect.intersection(&screen).filter(|_| shows) else {
            return Ok(None);
        };
        if ops.is_empty() {
            return Ok(None);
        }
        let filter = filter_steps(&ops).ok_or(Unfit("a shadow of what is below"))?;
        Ok(Some(Backdrop {
            rect,
            filter,
            opacity: b.opacity,
            clip,
            below: b.below,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_far_from_each_other_are_drawn_apart() {
        let area = |x0, y0, x1, y1| Area { x0, y0, x1, y1 };
        let column = area(0, 0, 100, 900);
        let near = area(100, 0, 180, 900);
        let caret = area(1700, 400, 1704, 440);
        let groups = near_parts(vec![column, near, caret]);
        assert_eq!(groups, [vec![column, near], vec![caret]]);
    }
}
