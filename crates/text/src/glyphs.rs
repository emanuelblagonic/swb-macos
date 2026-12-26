//! The masks and pictures of glyphs for several threads: the rasterizer draws
//! the bands of a frame at the same time (ADR 0186), and all of them take their
//! glyphs from the caches of one [`FontContext`](crate::FontContext).

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::color_bitmap::{ColorGlyph, PictureCache};
use crate::context::{Face, Instance, sanitize_size};
use crate::mask_cache::{MaskCache, MaskKey};
use crate::raster::{self, GlyphMask};
use crate::smoothing::Smoothing;
use crate::{FontId, GlyphId};

/// What the masks of the glyphs of a run of text have in common.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaskStyle {
    /// The font.
    pub font: FontId,
    /// The font size in device pixels.
    pub size: f32,
    /// The width of the stroke around the outline in device pixels
    /// (`-webkit-text-stroke`); `None` for the filled glyph.
    pub stroke: Option<f32>,
    /// The font smoothing of macOS.
    pub smoothing: Smoothing,
}

/// The caches that the threads share.
pub(crate) struct Caches<'a> {
    pub(crate) masks: &'a mut MaskCache,
    pub(crate) pictures: &'a mut PictureCache,
    /// See `FontContext`.
    pub(crate) color_warned: &'a mut HashSet<usize>,
}

/// The glyphs of the fonts of a [`FontContext`](crate::FontContext). Shared
/// through `&self`: the caches are behind a mutex, which is free while a mask
/// is made.
pub struct Glyphs<'a> {
    instances: &'a [Instance],
    faces: &'a [Face],
    /// See `FontContext::mac_rules`.
    mac_rules: bool,
    caches: Mutex<Caches<'a>>,
}

impl<'a> Glyphs<'a> {
    pub(crate) fn new(
        (instances, faces): (&'a [Instance], &'a [Face]),
        mac_rules: bool,
        caches: Caches<'a>,
    ) -> Self {
        Glyphs {
            instances,
            faces,
            mac_rules,
            caches: Mutex::new(caches),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Caches<'a>> {
        self.caches.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn instance(&self, font: FontId) -> Option<&'a Instance> {
        self.instances.get(font.0 as usize)
    }

    /// The mask of `glyph`, as [`FontContext::glyph_mask`] describes it.
    ///
    /// [`FontContext::glyph_mask`]: crate::FontContext::glyph_mask
    pub fn mask(&self, style: &MaskStyle, glyph: GlyphId, subpixel: u8) -> Option<Arc<GlyphMask>> {
        let mut found = None;
        self.masks(style, std::iter::once((glyph, subpixel)), |mask| {
            found = mask;
        });
        found
    }

    /// Calls `each` with the mask of each of `glyphs` (the glyph and its
    /// offset in quarter pixels), in order: `None` for a glyph without one, as
    /// [`Glyphs::mask`]. The caches are locked once for all masks that they
    /// have. `each` must not use these glyphs.
    pub fn masks(
        &self,
        style: &MaskStyle,
        glyphs: impl Iterator<Item = (GlyphId, u8)>,
        mut each: impl FnMut(Option<Arc<GlyphMask>>),
    ) {
        let stroke = match style.stroke {
            // Not positive or not a number: there is no stroke to draw.
            Some(width) if !(width > 0.0 && width.is_finite()) => {
                return glyphs.for_each(|_| each(None));
            }
            Some(width) => width.min(1024.0).to_bits(),
            None => 0,
        };
        let adjust = self.instance(style.font).map_or(1.0, Instance::size_adjust);
        // The system thickens text only with the rules of macOS.
        let smoothing = if self.mac_rules {
            style.smoothing
        } else {
            Smoothing::NONE
        };
        let size = sanitize_size(style.size * adjust).to_bits();
        let mut caches = self.lock();
        for (glyph, subpixel) in glyphs {
            let key = MaskKey {
                font: style.font,
                glyph,
                size,
                subpixel: subpixel.min(3),
                stroke,
                smoothing,
            };
            if let Some(mask) = caches.masks.get(&key) {
                each(mask.clone());
                continue;
            }
            // Another thread can make the same mask meanwhile: both are equal.
            drop(caches);
            let mask = self.rasterize(key).map(Arc::new);
            caches = self.lock();
            caches.masks.insert(key, mask.clone());
            each(mask);
        }
    }

    fn rasterize(&self, key: MaskKey) -> Option<GlyphMask> {
        let instance = self.instance(key.font)?;
        let face = instance.face.as_ref()?;
        let result = raster::rasterize(
            face,
            &instance.coords,
            key.glyph,
            f32::from_bits(key.size),
            key.subpixel,
            instance.synthesis(),
            (f32::from_bits(key.stroke), key.smoothing),
        );
        if let Ok(mask) = result {
            return mask;
        }
        let number = instance.face_number()?;
        if self.lock().color_warned.insert(number) {
            log::warn!(
                "color glyphs are not supported yet: {}",
                self.faces.get(number)?.desc.path.display()
            );
        }
        None
    }

    /// True if the glyphs of `font` are pictures ([`Glyphs::color_glyph`]),
    /// which have no masks and no outlines.
    pub fn has_pictures(&self, font: FontId) -> bool {
        self.instance(font).is_some_and(Instance::has_pictures)
    }

    /// The picture of a glyph at a font size of `size` device pixels, for the
    /// emoji font of macOS. `None` for other fonts and for glyphs without a
    /// picture (a space).
    pub fn color_glyph(&self, font: FontId, glyph: GlyphId, size: f32) -> Option<ColorGlyph> {
        let instance = self.instance(font)?;
        let bitmaps = instance.face.as_ref()?.bitmaps.as_ref()?;
        let number = instance.face_number()?;
        self.lock()
            .pictures
            .glyph(bitmaps, number, glyph, sanitize_size(size))
    }
}
