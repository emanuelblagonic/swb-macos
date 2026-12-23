//! What the 2D canvas uses of this crate: the pixel work of CSS `filter` for
//! `ctx.filter` and the JPEG and WebP encoders for `toDataURL()` and
//! `toBlob()`.

use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageEncoder};
use swb_style::{FilterFunction, Rgba};

use crate::filter;

/// The steps of a filter list at one CSS pixel per pixel of the canvas.
#[derive(Debug)]
pub struct CanvasFilter(Vec<filter::Op>);

impl CanvasFilter {
    /// The filter of `list` with `current_color` for `drop-shadow`, `None`
    /// if it changes nothing.
    pub fn new(list: &[FilterFunction], current_color: Rgba) -> Option<CanvasFilter> {
        let ops = filter::device_ops(list, current_color, 1.0);
        (!ops.is_empty()).then_some(CanvasFilter(ops))
    }

    /// The pixels beyond its content that the filter reads or writes.
    pub fn reach(&self) -> u32 {
        let m = filter::peak_extent(&self.0);
        m.left.max(m.top).max(m.right).max(m.bottom)
    }

    /// The work of the filter on `pixels` pixels.
    pub fn work(&self, pixels: u64) -> u64 {
        filter::work(&self.0, pixels)
    }

    /// Applies the filter to `width` by `height` premultiplied RGBA pixels;
    /// `scratch` is as long as `data`.
    pub fn apply(&self, data: &mut [u8], scratch: &mut [u8], width: usize, height: usize) {
        filter::apply(data, scratch, width, height, &self.0);
    }
}

/// Premultiplied RGBA pixels as a JPEG; transparent pixels are black.
/// `quality` from 0 to 1 (0.92 by default).
pub fn encode_jpeg(data: &[u8], width: u32, height: u32, quality: Option<f64>) -> Option<Vec<u8>> {
    let rgb: Vec<u8> = data
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| p.iter().take(3).copied())
        .collect();
    // The encoder takes 1 to 100.
    let quality = (quality.unwrap_or(0.92) * 100.0).round().clamp(1.0, 100.0) as u8;
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
        .ok()?;
    Some(out)
}

/// Premultiplied RGBA pixels as a lossless WebP.
pub fn encode_webp(data: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut straight = data.to_vec();
    for p in straight.as_chunks_mut::<4>().0 {
        let [r, g, b, a] = p;
        if *a != 0 && *a != 255 {
            for c in [r, g, b] {
                *c = ((u32::from(*c) * 255 + u32::from(*a) / 2) / u32::from(*a)).min(255) as u8;
            }
        }
    }
    let mut out = Vec::new();
    WebPEncoder::new_lossless(&mut out)
        .write_image(&straight, width, height, ExtendedColorType::Rgba8)
        .ok()?;
    Some(out)
}
