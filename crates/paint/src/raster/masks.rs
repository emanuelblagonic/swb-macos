//! Mask groups in the rasterizer (CSS Masking 1 §7): the work and the budget of
//! a mask, and the multiplication of a group's layer by the mask layers. The
//! name differs from `crate::mask`, which has the mask layers themselves.

use swb_layout::{Point, Rect, has_rounded_corner};
use swb_style::CompositeOperator;
use swb_text::Glyphs;
use tiny_skia::IntRect;

use crate::display_list::{DisplayItem, Radii};
use crate::group_bounds::transform_ends;

use super::geometry::{rounded_rect_path, scale_radii};
use super::gradient::GradientRef;
use super::{
    Edges, ImageSource, IntSize, Layer, LayerKind, LayerPixels, Mask, MaskLayer, MaskLayerImage,
    Pixmap, ROW_COST_PIXELS, Rasterizer, Rgba, Transform, mask,
};

impl Rasterizer<'_> {
    /// Multiplies the pixels of a mask group's layer (at `origin` on the
    /// target) by the mask. The bottom layer's operator is ignored (CSS
    /// Masking 1 §7.8). Returns false if the mask is transparent
    /// everywhere or its temporary layer does not fit into the layer
    /// budget: the group then draws nothing. (Its work was charged when
    /// the group started.)
    pub(super) fn apply_mask(
        &mut self,
        pixmap: &mut Pixmap,
        origin: (i32, i32),
        layers: &[MaskLayer],
        images: &dyn ImageSource,
        fonts: &Glyphs<'_>,
    ) -> bool {
        let Some(size) = IntSize::from_wh(pixmap.width(), pixmap.height()) else {
            return false;
        };
        let pixels = u64::from(size.width()) * u64::from(size.height());
        // The temporary layer of each mask layer.
        if self.budget.layer_pixels + pixels > self.budget.max_layer_pixels {
            self.budget.skipped.layers = true;
            return false;
        }
        // In a raster of parts, only the rows of the parts.
        let rect = super::layer_rect(pixmap, origin);
        let Some(shown) = self.limit(rect) else {
            return false;
        };
        let (top, rows) = ((shown.y - rect.y) as u32, shown.height as u32);
        let Some(part) = IntRect::from_xywh(0, top as i32, size.width(), rows) else {
            return false;
        };
        let width = size.width() as usize;
        let range = top as usize * width..(top + rows) as usize * width;
        let mut coverage = vec![0; pixmap.data().len() / 4];
        let Some(values) = coverage.get_mut(range.clone()) else {
            return false;
        };
        for (i, layer) in layers.iter().enumerate().rev() {
            // The bottom layer's operator is ignored.
            let op = if i + 1 == layers.len() {
                CompositeOperator::SourceOver
            } else {
                layer.composite
            };
            let clears = mask::clears_without_source(op);
            match self.mask_layer_pixels(layer, clears, origin, size, images, fonts) {
                // No image: the layer does not take part.
                LayerPixels::Transparent => {}
                LayerPixels::Pixels(p, clip) => {
                    let pixels = p.data().get(range.start * 4..range.end * 4);
                    let source = mask::coverage(pixels.unwrap_or(&[]), layer.luminance);
                    let clip = clip.as_ref().and_then(|c| c.data().get(range.clone()));
                    mask::composite(op, &source, clip, values);
                }
                LayerPixels::OverBudget => return false,
            }
        }
        if values.iter().all(|&a| a == 0) {
            return false;
        }
        super::coverage::multiply(pixmap, &coverage, &[part]);
        true
    }

    /// Renders a mask layer into a layer of `size` at `origin` (target
    /// device px). With `needs_clip`, also gives the coverage of the
    /// layer's painting area.
    fn mask_layer_pixels(
        &mut self,
        layer: &MaskLayer,
        needs_clip: bool,
        origin: (i32, i32),
        size: IntSize,
        images: &dyn ImageSource,
        fonts: &Glyphs<'_>,
    ) -> LayerPixels {
        if matches!(layer.image, MaskLayerImage::Empty) {
            return LayerPixels::Transparent;
        }
        // Drawing goes to the innermost layer: push a temporary one.
        let Some(pixmap) = self.layer_pixmap(size.width(), size.height()) else {
            return LayerPixels::OverBudget;
        };
        self.layers.push(Layer::new(
            Some(pixmap),
            false,
            origin,
            1.0,
            LayerKind::Opacity,
        ));
        self.mask = None;
        match &layer.image {
            MaskLayerImage::Empty => {}
            // White: opaque for alpha and for luminance.
            MaskLayerImage::Opaque(area) => {
                self.fill_rect(*area, &[(0.0, 0.0); 4], Rgba::WHITE);
            }
            MaskLayerImage::Image { image, area, tile } => {
                if let Some(decoded) = images.image(image) {
                    self.decoded_image(
                        decoded,
                        (images.vector_cache(), fonts),
                        (*area, *tile, *area),
                        Edges::Snapped,
                    );
                }
            }
            MaskLayerImage::Gradient {
                gradient,
                current_color,
                area,
                tile,
            } => self.gradient_tiles(GradientRef::Linear(gradient), *current_color, *area, *tile),
            MaskLayerImage::RadialGradient {
                gradient,
                current_color,
                area,
                tile,
            } => self.gradient_tiles(GradientRef::Radial(gradient), *current_color, *area, *tile),
            MaskLayerImage::ConicGradient {
                gradient,
                current_color,
                area,
                tile,
            } => self.gradient_tiles(GradientRef::Conic(gradient), *current_color, *area, *tile),
            MaskLayerImage::Content { items, .. } => {
                let ends = transform_ends(items);
                self.run(items, 0..items.len(), &ends, fonts, images);
            }
        }
        self.mask = None;
        let clip = layer
            .clip
            .filter(|(_, radii)| needs_clip || has_rounded_corner(radii))
            .and_then(|(rect, radii)| self.clip_coverage(rect, radii, origin, size));
        let Some(mut pixmap) = self.layers.pop().and_then(|l| l.pixmap) else {
            return LayerPixels::OverBudget;
        };
        self.release(&pixmap);
        // A square painting area already clips the images.
        if let (Some(coverage), Some((_, radii))) = (&clip, &layer.clip)
            && has_rounded_corner(radii)
        {
            pixmap.apply_mask(coverage);
        }
        LayerPixels::Pixels(pixmap, clip.filter(|_| needs_clip))
    }

    /// The coverage of the rounded rectangle `rect` (list coordinates) in a
    /// layer of `size` at `origin`; `None` if it cannot be made.
    fn clip_coverage(
        &self,
        rect: Rect,
        radii: Radii,
        origin: (i32, i32),
        size: IntSize,
    ) -> Option<Mask> {
        let device = self
            .to_device(rect)
            .translate(Point::new(-origin.0 as f32, -origin.1 as f32));
        let mut coverage = Mask::new(size.width(), size.height())?;
        // An empty area has no path: it covers nothing.
        if let Some(path) = rounded_rect_path(device, &scale_radii(&radii, self.params.scale)) {
            coverage.fill_path(
                &path,
                tiny_skia::FillRule::Winding,
                true,
                Transform::identity(),
            );
        }
        Some(coverage)
    }

    /// Adds `pixels` to the mask work of this strip (see
    /// [`MAX_MASK_PIXELS`]).
    pub(super) fn add_mask_work(&mut self, pixels: u64) {
        self.budget.mask_pixels = self.budget.mask_pixels.saturating_add(pixels);
    }

    /// The work of a mask group whose layer is `area` (device px), for the
    /// mask budget: for each mask layer, the layer's pixels and rows, and
    /// for gradients the tiles that they render or draw (the same plan as
    /// `gradient_tiles`, which then charges nothing).
    pub(super) fn mask_work(&self, area: Rect, layers: &[MaskLayer]) -> u64 {
        let pixels = (area.width as u64).saturating_mul(area.height as u64);
        let rows = (area.height as u64).saturating_mul(ROW_COST_PIXELS);
        layers
            .iter()
            .map(|layer| {
                let tiles = match &layer.image {
                    MaskLayerImage::Gradient {
                        area: layer_area,
                        tile,
                        ..
                    }
                    | MaskLayerImage::RadialGradient {
                        area: layer_area,
                        tile,
                        ..
                    }
                    | MaskLayerImage::ConicGradient {
                        area: layer_area,
                        tile,
                        ..
                    } => area
                        .intersection(&self.to_device(*layer_area))
                        .map_or(0, |visible| {
                            self.tile_plan(*layer_area, *tile, visible).work()
                        }),
                    MaskLayerImage::Content { items, .. } => content_work(items),
                    _ => 0,
                };
                // The coverage of the painting area is one more layer.
                let clip = layer.clip.map_or(0, |(_, radii)| {
                    let used =
                        has_rounded_corner(&radii) || mask::clears_without_source(layer.composite);
                    if used { pixels } else { 0 }
                });
                pixels
                    .saturating_add(rows)
                    .saturating_add(tiles)
                    .saturating_add(clip)
            })
            .fold(0, u64::saturating_add)
    }

    /// True if `work` fits into the rest of the mask budget. A mask group
    /// whose work does not fit draws nothing.
    pub(super) fn mask_work_fits(&mut self, work: u64) -> bool {
        let fits = self.budget.mask_pixels.saturating_add(work) <= self.budget.max_mask_pixels;
        if !fits {
            self.budget.skipped.masks = true;
        }
        fits
    }
}

/// The work of drawing the items of a content mask layer, in pixels for
/// the mask budget: each glyph costs `GLYPH_COST_PIXELS`.
fn content_work(items: &[DisplayItem]) -> u64 {
    items
        .iter()
        .map(|item| match item {
            DisplayItem::Text { glyphs, .. } | DisplayItem::TextStroke { glyphs, .. } => {
                (glyphs.len() as u64).saturating_mul(GLYPH_COST_PIXELS)
            }
            DisplayItem::SvgText(text) => {
                (text.glyphs.len() as u64).saturating_mul(GLYPH_COST_PIXELS)
            }
            _ => ROW_COST_PIXELS,
        })
        .fold(0, u64::saturating_add)
}

/// The work of one glyph of a content mask layer, in pixels for the mask
/// budget: a cached glyph mask is blitted in about 100 ns, 16 pixels at
/// 6.4 ns.
const GLYPH_COST_PIXELS: u64 = 16;
