//! Filter groups (`filter`, Filter Effects 1 §5): the group is drawn into a
//! layer, the filter steps (`crate::filter`) change the layer's pixels when
//! the group ends, and the result is composited into the surface below.
//!
//! The content of the group is drawn without the enclosing clips, because
//! the filter applies to the whole element, also to what the clips hide:
//! the blur of a box at the edge of a clip reads the pixels behind the edge.
//! The clips apply to the result. The layer covers the part of the
//! output that can be visible, and around it what the steps read
//! (`crate::filter::needed`), inside the area that the content and
//! the filter can reach. The groups inside the layer draw in a
//! larger visible area than the enclosing one. The steps count against the
//! layer budget (the layer, and the buffers of the steps) and the
//! filter work budget (`MAX_FILTER_PIXELS`); a group that does not fit
//! draws its content without the filter.

use swb_layout::{Point, Rect};
use swb_style::{FilterFunction, Rgba};
use tiny_skia::{Pixmap, PixmapPaint, Transform};

use super::cache::RasterCache;
use super::region::Region;
use super::{Layer, LayerKind, Rasterizer, layer_rect, part_of, snap_out};
use crate::filter::{self, Op, grow};

/// What a filter group needs when it ends.
pub(super) struct FilterLayer {
    /// The steps, in device px.
    ops: Vec<Op>,
    /// The clips around the group, which apply to its result.
    clips: Vec<Rect>,
    /// The area of the rasterizer that culls the items of the group, before
    /// the group.
    visible: Rect,
    /// The region of the rasterizer before the group.
    region: Option<Region>,
    /// True if the group contains content fixed to the viewport, which the
    /// enclosing clips do not clip.
    escapes_clips: bool,
    /// The pixels of the buffers of the steps that the budget holds.
    reserved: u64,
}

impl Rasterizer<'_> {
    /// Starts a filter group of the functions `list`. `bounds` is the
    /// area of its content (list coordinates), `fixed` the area of its
    /// content fixed to the viewport.
    pub(super) fn push_filter(
        &mut self,
        list: &[FilterFunction],
        current_color: Rgba,
        bounds: Rect,
        fixed: Option<Rect>,
        escapes_clips: bool,
    ) {
        self.mask = None;
        let origin = self.to_device_point(Point::default());
        let ops = filter::device_ops(list, current_color, self.params.scale, origin);
        if ops.is_empty() {
            self.layers.push(passthrough());
            return;
        }
        let visible = if escapes_clips {
            self.fixed_area()
        } else {
            self.visible_area()
        };
        // The content of the group, and its content fixed to the viewport
        // where it is at the viewport scroll offset.
        let non_empty = |r: &Rect| r.width > 0.0 && r.height > 0.0;
        let mut content = Some(bounds).filter(non_empty).map(|b| self.to_device(b));
        if let Some(fixed) = fixed.filter(non_empty) {
            let saved = std::mem::take(&mut self.translation);
            let at = self.to_device(fixed.translate(self.fixed_origin));
            self.translation = saved;
            content = Some(content.map_or(at, |c| c.union(&at)));
        }
        let content = content.map(snap_out);
        // The layer holds what the steps read, and the results of the steps
        // on the way (a shadow is blurred before it is moved).
        let (output, working) = filter::output_areas(&ops, content);
        let shown = visible
            .zip(output)
            .and_then(|(v, o)| o.intersection(&v))
            .filter(|r| r.width >= 1.0 && r.height >= 1.0);
        let (Some(shown), Some(working)) = (shown, working) else {
            self.layers.push(hidden());
            return;
        };
        let area = filter::needed(&ops, shown)
            .intersection(&working)
            .unwrap_or(shown);
        match self.filter_layer(&ops, area) {
            Some((pixmap, reserved)) => {
                // In a raster of parts, the content is drawn where the
                // steps read it for the part.
                let content = self
                    .region
                    .as_ref()
                    .map(|r| r.grown(filter::backward_reach(&ops), area));
                let content_area = match &content {
                    None => area,
                    Some(Some(region)) => region.bounds(),
                    Some(None) => Rect::new(area.x, area.y, 0.0, 0.0),
                };
                let layer = FilterLayer {
                    ops,
                    clips: std::mem::take(&mut self.clips),
                    visible: self.visible,
                    region: self.region.take(),
                    escapes_clips,
                    reserved,
                };
                self.visible = self.visible_for(content_area);
                self.region = match content {
                    None => None,
                    Some(Some(region)) => Some(region),
                    // Nothing of the content can reach the region: the
                    // layer draws nothing that matters.
                    Some(None) => Region::new(vec![Rect::new(area.x, area.y, 1.0, 1.0)]),
                };
                self.layers.push(Layer::new(
                    Some(pixmap),
                    false,
                    (area.x as i32, area.y as i32),
                    1.0,
                    LayerKind::Filter(Box::new(layer)),
                ));
            }
            None => self.layers.push(passthrough()),
        }
    }

    /// The layer of a group in `area` (target device px) and the pixels of other
    /// buffers that the budget holds for it, if the steps fit into the budgets.
    pub(super) fn filter_layer(&mut self, ops: &[Op], area: Rect) -> Option<(Pixmap, u64)> {
        let pixels = (area.width as u64).saturating_mul(area.height as u64);
        let work = filter::work(ops, pixels);
        let reserve = pixels.saturating_mul(filter::buffers(ops));
        if self.budget.filter_pixels.saturating_add(work) > self.budget.max_filter_pixels
            || self
                .budget
                .layer_pixels
                .saturating_add(pixels)
                .saturating_add(reserve)
                > self.budget.max_layer_pixels
        {
            if self.budget.filter_pixels.saturating_add(work) > self.budget.max_filter_pixels {
                self.budget.skipped.filters = true;
            } else {
                self.budget.skipped.layers = true;
            }
            return None;
        }
        let pixmap = self.layer_pixmap(area.width as u32, area.height as u32)?;
        self.add_layer_pixels(reserve);
        self.budget.filter_pixels += work;
        Some((pixmap, reserve))
    }

    /// `area` (target device px) as the area that culls items: in the
    /// coordinates of the list, as `visible` is, one px larger on every
    /// side.
    fn visible_for(&self, area: Rect) -> Rect {
        let s = self.params.scale;
        let scroll = self.params.scroll;
        Rect::new(
            (area.x + self.origin.x) / s + scroll.x - 1.0 / s,
            (area.y + self.origin.y) / s + scroll.y - 1.0 / s,
            area.width / s + 2.0 / s,
            area.height / s + 2.0 / s,
        )
    }

    /// Ends the filter group `layer`: applies the steps and draws the
    /// result into the surface below, inside the clips around the group.
    pub(super) fn pop_filter(
        &mut self,
        mut layer: Layer,
        filter: FilterLayer,
        cache: Option<&RasterCache>,
    ) {
        let FilterLayer {
            mut ops,
            clips,
            visible,
            region,
            escapes_clips,
            reserved,
        } = filter;
        self.visible = visible;
        self.region = region;
        let Some(mut pixmap) = layer.pixmap.take() else {
            self.clips = clips;
            return;
        };
        self.release(&pixmap);
        self.budget.layer_pixels = self.budget.layer_pixels.saturating_sub(reserved);
        let mut origin = layer.origin;
        if let Some(region) = &self.region {
            // Only what the steps read for the pixels that matter: the result
            // there does not depend on the pixels farther away.
            let whole = layer_rect(&pixmap, origin);
            let read = region
                .bounds()
                .intersection(&whole)
                .and_then(|shown| grow(shown, filter::backward_reach(&ops)).intersection(&whole));
            let Some(read) = read else {
                self.clips = clips;
                return;
            };
            if read != whole {
                let Some(part) = part_of(&pixmap, origin, read) else {
                    self.clips = clips;
                    return;
                };
                pixmap = part;
                origin = (read.x as i32, read.y as i32);
            }
        }
        filter::move_to(&mut ops, origin.0, origin.1);
        apply_cached(&mut pixmap, reserved > 0, &ops, cache);
        if escapes_clips {
            // Only the viewport of an enclosing frame clips the result.
            self.clips.clear();
            self.clips.extend(self.viewport_clip);
            self.mask = None;
            self.composite_filtered(&pixmap, origin);
            self.clips = clips;
        } else {
            self.clips = clips;
            self.composite_filtered(&pixmap, origin);
        }
        self.mask = None;
    }

    /// Draws the layer `pixmap` at `origin` (target device px) into the
    /// surface, inside the open clip.
    fn composite_filtered(&mut self, pixmap: &Pixmap, origin: (i32, i32)) {
        let Some(parent) = self.surface_rect() else {
            return;
        };
        let device = Rect::new(
            origin.0 as f32,
            origin.1 as f32,
            pixmap.width() as f32,
            pixmap.height() as f32,
        );
        // The mask of a clip of whole pixels is 255 inside and 0 outside:
        // the blend inside the clip rectangle gives the same pixels.
        let clip = self.clips.last().copied();
        if clip.is_none_or(|clip| whole_pixels(clip, parent)) {
            let area = clip.map_or(Some(device), |clip| clip.intersection(&device));
            if let Some(area) = area {
                self.blend_layer(pixmap, origin, &[area]);
            }
            return;
        }
        let x = origin.0 - parent.x as i32;
        let y = origin.1 - parent.y as i32;
        self.draw(device, |surface, _, mask| {
            surface.draw_pixmap(
                x,
                y,
                pixmap.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                mask,
            );
        });
    }
}

/// True if the clip rectangle `clip` is on whole pixels of the surface
/// rectangle `parent`.
fn whole_pixels(clip: Rect, parent: Rect) -> bool {
    let whole = |v: f32| v.fract() == 0.0 && v.abs() < 1.0e6;
    [
        clip.x - parent.x,
        clip.y - parent.y,
        clip.width,
        clip.height,
    ]
    .into_iter()
    .all(whole)
}

/// Applies the steps `ops` to the pixels of `pixmap`: with the result that
/// the cache kept for these pixels and steps if it has one (see
/// `filter_cache.rs`), else by `filter::apply`, which the cache may keep.
/// `buffers` is true if the steps need buffers.
fn apply_cached(pixmap: &mut Pixmap, buffers: bool, ops: &[Op], cache: Option<&RasterCache>) {
    let (width, height) = (pixmap.width() as usize, pixmap.height() as usize);
    let filters = cache.map(RasterCache::filters);
    // Only the steps that need the buffer (blurs, shadows) are worth a
    // lookup: a color pass costs about as much.
    let key = filters
        .filter(|_| buffers)
        .and_then(|f| f.key(ops, pixmap.data(), width, height));
    if let (Some(f), Some(key)) = (filters, &key)
        && let Some(output) = f.find(key)
        && output.len() == pixmap.data().len()
    {
        pixmap.data_mut().copy_from_slice(&output);
        return;
    }
    let scratch = if filter::uses_scratch(ops) {
        width * height * 4
    } else {
        0
    };
    let mut buffer = vec![0_u8; scratch];
    filter::apply(pixmap.data_mut(), &mut buffer, width, height, ops);
    drop(buffer);
    if let (Some(f), Some(key)) = (filters, key) {
        f.keep(key, pixmap.data());
    }
}

/// A layer that draws its content directly (a group without painted
/// steps, or one that did not fit into the budgets).
fn passthrough() -> Layer {
    Layer::new(None, true, (0, 0), 1.0, LayerKind::Opacity)
}

/// A layer that draws nothing (the group is not visible).
fn hidden() -> Layer {
    Layer::new(None, false, (0, 0), 1.0, LayerKind::Opacity)
}
