//! What the 2D canvas uses of this crate: the pixel work of CSS `filter` for
//! `ctx.filter` and the JPEG and WebP encoders for `toDataURL()` and
//! `toBlob()`.

use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageEncoder};
use swb_layout::Point;
use swb_style::{FilterFunction, Rgba};

use crate::filter;

/// The steps of a filter list at one CSS pixel per pixel of the canvas.
#[derive(Debug)]
pub struct CanvasFilter(Vec<filter::Op>);

impl CanvasFilter {
    /// The filter of `list` with `current_color` for `drop-shadow`, `None`
    /// if it changes nothing.
    pub fn new(list: &[FilterFunction], current_color: Rgba) -> Option<CanvasFilter> {
        let ops = filter::device_ops(list, current_color, 1.0, Point::default());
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 4 x 2 premultiplied pixels: opaque orange, half-transparent green,
    /// transparent, opaque blue.
    fn pixels() -> Vec<u8> {
        [
            [255, 136, 0, 255],
            [0, 64, 0, 128],
            [0, 0, 0, 0],
            [0, 136, 255, 255],
        ]
        .repeat(2)
        .concat()
    }

    fn decoded(bytes: &[u8]) -> image::RgbaImage {
        image::load_from_memory(bytes).expect("a file").to_rgba8()
    }

    #[test]
    fn a_jpeg_is_black_where_the_pixels_are_transparent() {
        let jpeg = encode_jpeg(&pixels(), 4, 2, Some(1.0)).expect("a jpeg");
        assert_eq!(jpeg.get(..3), Some(&[0xff, 0xd8, 0xff][..]));
        let image = decoded(&jpeg);
        let p = image.get_pixel(2, 0).0;
        assert!(p[..3].iter().all(|&c| c < 6) && p[3] == 255, "{p:?}");
        // The half-transparent green over black: its premultiplied value.
        let g = image.get_pixel(1, 0).0;
        assert!(g[1].abs_diff(64) < 12 && g[3] == 255, "{g:?}");
    }

    #[test]
    fn the_quality_of_a_jpeg_changes_its_size_and_defaults_to_92() {
        let mut noise = Vec::new();
        let mut s = 7u32;
        for _ in 0..64 * 64 {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            noise.extend_from_slice(&[(s >> 16) as u8, (s >> 8) as u8, s as u8, 255]);
        }
        let size = |q| encode_jpeg(&noise, 64, 64, q).expect("a jpeg").len();
        assert!(size(Some(0.1)) < size(Some(0.95)));
        assert_eq!(size(None), size(Some(0.92)));
        // The ends of the range are valid.
        assert!(size(Some(0.0)) > 0 && size(Some(1.0)) > 0);
    }

    #[test]
    fn a_webp_keeps_the_straight_pixels_and_the_alpha() {
        let webp = encode_webp(&pixels(), 4, 2).expect("a webp");
        assert_eq!(webp.get(..4), Some(&b"RIFF"[..]));
        assert_eq!(webp.get(8..12), Some(&b"WEBP"[..]));
        let image = decoded(&webp);
        assert_eq!(image.get_pixel(0, 0).0, [255, 136, 0, 255]);
        assert_eq!(image.get_pixel(1, 0).0, [0, 128, 0, 128]);
        assert_eq!(image.get_pixel(2, 0).0[3], 0);
        assert_eq!(image.get_pixel(3, 1).0, [0, 136, 255, 255]);
    }

    #[test]
    fn a_filter_that_changes_nothing_is_none_and_a_blur_reaches() {
        assert!(CanvasFilter::new(&[], Rgba::BLACK).is_none());
        assert!(CanvasFilter::new(&[FilterFunction::Brightness(1.0)], Rgba::BLACK).is_none());
        let blur = CanvasFilter::new(&[FilterFunction::Blur(4.0)], Rgba::BLACK).expect("a blur");
        assert!(blur.reach() >= 8);
        assert!(blur.work(100) > 100);
    }
}
