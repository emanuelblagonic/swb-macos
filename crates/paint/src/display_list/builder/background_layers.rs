//! The backgrounds of a box in the display list (ADR 0046; CSS Backgrounds
//! 3 §2, <https://drafts.csswg.org/css-backgrounds-3/#backgrounds>): the
//! color and each image or gradient layer as an item, bottom first, and
//! their [`Piece`](super::Piece)s for the groups of `layers.rs`.

use std::sync::Arc;

use swb_layout::{BoxFragment, Point, Rect, has_rounded_corner};
use swb_style::{BackgroundBox, ComputedStyle, Image, MixBlendMode};

use super::text_clip::TextMask;
use super::{Builder, DisplayItem, ImageRef, Piece, Radii, layer_value, same_rect};
use crate::background::{self, BackgroundAreas, PaintingArea};
use crate::corner_shape;

impl Builder<'_> {
    /// Paints the background of box `b` (its parent's border box starts at
    /// `origin`): with the mask of its text if a layer says
    /// `background-clip: text` and paints (ADR 0046).
    pub(super) fn box_background(
        &mut self,
        b: &BoxFragment,
        origin: Point,
        areas: &BackgroundAreas,
        radii: Radii,
    ) {
        let style = &b.style;
        let paints = !style.background_color.resolve(style.color).is_transparent()
            || style.background_image.iter().any(Option::is_some);
        let text = (paints
            && style.background_clip.contains(&BackgroundBox::Text)
            && matches!(areas.painting, PaintingArea::Own))
        .then(|| self.text_mask(b, origin))
        .flatten();
        self.background(style, areas, radii, text.as_ref());
    }

    /// Paints the background of a box: the color, then the image layers,
    /// each clipped by its `background-clip` with the corner radii of the
    /// clip box (`layers.rs`) and, for `text`, by the mask of the text
    /// (`text`: `None` paints `text` as `border-box`).
    pub(super) fn background(
        &mut self,
        style: &ComputedStyle,
        areas: &BackgroundAreas,
        radii: Radii,
        text: Option<&TextMask>,
    ) {
        let color = style.background_color.resolve(style.color);
        // The color is painted with the clip of the bottom layer.
        let color_clip = style
            .background_clip
            .last()
            .copied()
            .unwrap_or(BackgroundBox::BorderBox);
        let kinds = corner_shape::shapes(style);
        let own = matches!(areas.painting, PaintingArea::Own);
        let rounded = |shape: (Rect, Radii)| Some(shape).filter(|s| has_rounded_corner(&s.1));
        // The buffer is reused: most boxes have one piece.
        let mut pieces = std::mem::take(&mut self.pieces);
        if !color.is_transparent() {
            let (rect, shaped_radii) = match areas.painting {
                PaintingArea::Own => areas.color_area(style, color_clip, radii),
                PaintingArea::Canvas(_) | PaintingArea::Cell(_) => {
                    (areas.painting_area(color_clip), [(0.0, 0.0); 4])
                }
            };
            // A rounded box with image layers clips the color and the
            // layers together, so that the anti-aliased edge does not show
            // the color around the layers (Chromium clips the whole
            // background in one layer). Not where the color keeps out of
            // the borders (`color_area`).
            let shape = areas.clip_shape(color_clip, radii);
            let has_images = style.background_image.iter().any(Option::is_some);
            let together = own && has_images && rect == shape.0 && shaped_radii == shape.1;
            let (round, item) = if together {
                let square = DisplayItem::Rect {
                    rect,
                    radii: [(0.0, 0.0); 4],
                    color,
                };
                (rounded(shape), square)
            } else {
                // The item has the rounded shape itself.
                let shaped = kinds.and_then(|k| corner_shape::fill(rect, shaped_radii, k, color));
                let fill = DisplayItem::Rect {
                    rect,
                    radii: shaped_radii,
                    color,
                };
                (None, shaped.unwrap_or(fill))
            };
            pieces.push(Piece {
                clip: color_clip,
                round,
                blend: MixBlendMode::Normal,
                item,
            });
        }
        // Layers are painted bottom (last) to top (first).
        let blend_modes = &style.rare().background_blend_mode;
        let mut blended = false;
        for (i, image) in style.background_image.iter().enumerate().rev() {
            let (Some(image), Some(&origin), Some(&clip)) = (
                image,
                layer_value(&style.background_origin, i),
                layer_value(&style.background_clip, i),
            ) else {
                continue;
            };
            let item = self.background_layer(style, areas, i, image, (origin, clip));
            if let Some(item) = item {
                let blend = layer_value(blend_modes, i).copied().unwrap_or_default();
                blended |= blend != MixBlendMode::Normal;
                let round = own.then(|| areas.clip_shape(clip, radii)).and_then(rounded);
                pieces.push(Piece {
                    clip,
                    round,
                    blend,
                    item,
                });
            }
        }
        // The layers blend with the background below them, not with what is below the box
        // (Compositing 1 §8.1): the background is one group.
        if blended {
            self.list
                .push(DisplayItem::opacity_group(1.0, MixBlendMode::Normal));
        }
        self.emit_pieces(&mut pieces, text, areas.border, kinds);
        if blended {
            self.list.push(DisplayItem::PopOpacity);
        }
        self.pieces = pieces;
    }

    /// The item of layer `i` of the background images, `image`, with the boxes of its
    /// `background-origin` and `background-clip`; `None` while an image has no size yet or
    /// for an empty tile.
    fn background_layer(
        &self,
        style: &ComputedStyle,
        areas: &BackgroundAreas,
        i: usize,
        image: &Image,
        (origin, clip): (BackgroundBox, BackgroundBox),
    ) -> Option<DisplayItem> {
        let positioning = areas.area(origin);
        let clip_area = areas.painting_area(clip);
        match image {
            Image::Url(url) => self.image_layer(style, i, url, positioning, clip_area),
            Image::LinearGradient(gradient) => {
                let item = |rect: Rect, tile: Rect| DisplayItem::LinearGradient {
                    rect,
                    tile,
                    clip: clip_area,
                    gradient: Arc::clone(gradient),
                    current_color: style.color,
                };
                Self::gradient_layer(style, areas, i, item, positioning, clip_area)
            }
            Image::RadialGradient(gradient) => {
                let item = |rect: Rect, tile: Rect| DisplayItem::RadialGradient {
                    rect,
                    tile,
                    clip: clip_area,
                    gradient: Arc::clone(gradient),
                    current_color: style.color,
                };
                Self::gradient_layer(style, areas, i, item, positioning, clip_area)
            }
            Image::ConicGradient(gradient) => {
                let item = |rect: Rect, tile: Rect| DisplayItem::ConicGradient {
                    rect,
                    tile,
                    clip: clip_area,
                    gradient: Arc::clone(gradient),
                    current_color: style.color,
                };
                Self::gradient_layer(style, areas, i, item, positioning, clip_area)
            }
        }
    }

    /// The item of layer `i` of the background images, an image at `url`
    /// (`None` while its size is unknown).
    fn image_layer(
        &self,
        style: &ComputedStyle,
        i: usize,
        url: &Arc<str>,
        positioning: Rect,
        clip: Rect,
    ) -> Option<DisplayItem> {
        let image = ImageRef::Url(Arc::clone(url));
        let natural = self.images.size(&image)?;
        let layer = background::Layer {
            size: layer_value(&style.background_size, i)?,
            position_x: layer_value(&style.background_position_x, i)?,
            position_y: layer_value(&style.background_position_y, i)?,
            repeat: *layer_value(&style.background_repeat, i)?,
        };
        let (tile, area) = background::tile(&layer, positioning, clip, &natural);
        Some(DisplayItem::Image {
            image,
            rect: area,
            tile,
            clip,
            pixelated: style.image_rendering.nearest(),
            snapped: true,
        })
    }

    /// The item of layer `i` of the background images, a gradient. One
    /// gradient fills the positioning area (the whole canvas for the
    /// canvas) when the layer has the default size, position and repeat;
    /// otherwise the item holds the layer's first tile (`background-size`,
    /// `-position`, `-repeat`) and the rasterizer repeats it. `None` for an
    /// empty tile.
    fn gradient_layer(
        style: &ComputedStyle,
        areas: &BackgroundAreas,
        i: usize,
        item: impl Fn(Rect, Rect) -> DisplayItem,
        positioning: Rect,
        clip: Rect,
    ) -> Option<DisplayItem> {
        let rect = match areas.painting {
            PaintingArea::Own => clip.intersection(&positioning).unwrap_or(clip),
            PaintingArea::Canvas(_) => clip,
            PaintingArea::Cell(_) => positioning,
        };
        let tiling = match (
            areas.painting,
            layer_value(&style.background_size, i),
            layer_value(&style.background_position_x, i),
            layer_value(&style.background_position_y, i),
            layer_value(&style.background_repeat, i),
        ) {
            (
                PaintingArea::Own | PaintingArea::Canvas(_),
                Some(size),
                Some(position_x),
                Some(position_y),
                Some(&repeat),
            ) => {
                let layer = background::Layer {
                    size,
                    position_x,
                    position_y,
                    repeat,
                };
                Some(background::gradient_tiling(&layer, positioning, clip)?)
            }
            _ => None,
        };
        let Some(tiling) = tiling else {
            return Some(item(rect, rect));
        };
        // The default layer: one tile that is the positioning area, painted
        // as one gradient.
        let t = tiling.tile;
        // With `no-repeat` one tile is all there is, also where the canvas
        // is larger than it: the canvas then shows only the tile.
        let covered =
            !matches!(areas.painting, PaintingArea::Canvas(_)) || same_rect(&t.union(&rect), &t);
        let plain = tiling.single && covered && same_rect(&t, &positioning);
        Some(if plain {
            // The gradient's box is the positioning area, also where the
            // clip is smaller (`content-box`).
            let own = matches!(areas.painting, PaintingArea::Own);
            item(rect, if own { t } else { rect })
        } else {
            item(tiling.area, t)
        })
    }
}
