//! Glyph rasterization into anti-aliased coverage masks.
//!
//! Outlines are unhinted. Synthetic styles follow Skia, which Chromium uses:
//!
//! - Synthetic bold strokes the outline and fills both (`useStrokeForFakeBold`
//!   in `SkScalerContext.cpp`). The stroke width is the font size times
//!   1/24 at 9 px and below, 1/32 at 36 px and above, linear in between.
//! - Synthetic oblique shears the outline by -0.25 in Skia's y-down space
//!   (a horizontal skew of a quarter of the height, as Chromium draws
//!   synthetic oblique text).
//!
//! Masks of up to [`MAX_CACHED_MASK_PIXELS`] pixels are filled at
//! `SUPERSAMPLE` times the resolution and averaged down, for edge precision.

use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{MetadataProvider, color::ColorGlyphFormat};
use tiny_skia::{FillRule, LineJoin, Mask, Path, PathBuilder, Stroke, Transform};

use crate::GlyphId;
use crate::context::Synthesis;
use crate::face::LoadedFace;
use crate::mask_cache::MAX_CACHED_MASK_PIXELS;
use crate::smoothing::{self, Smoothing, growth};

/// Largest mask width or height in pixels. Larger glyphs are not
/// rasterized.
const MAX_MASK_SIDE: u32 = 4096;

/// An 8-bit coverage mask of one glyph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlyphMask {
    /// Horizontal offset from the pen position to the left edge of the mask.
    pub left: i32,
    /// Vertical offset from the baseline to the top edge of the mask (y
    /// down, so usually negative).
    pub top: i32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Coverage values, row by row, `width * height` bytes.
    pub data: Vec<u8>,
}

/// One segment of a glyph outline, in pixels with y pointing down and the
/// origin at the pen position on the baseline.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum OutlineSegment {
    /// Start a contour.
    MoveTo(f32, f32),
    /// A line to the point.
    LineTo(f32, f32),
    /// A quadratic curve: control point, end point.
    QuadTo(f32, f32, f32, f32),
    /// A cubic curve: two control points, end point.
    CubicTo(f32, f32, f32, f32, f32, f32),
    /// Close the contour.
    Close,
}

/// The glyph is a color glyph, which is not supported yet.
#[derive(Debug)]
pub(crate) struct ColorGlyph;

/// Rasterizes a glyph. `Ok(None)` means the glyph has nothing to draw.
pub(crate) fn rasterize(
    face: &LoadedFace,
    coords: &[NormalizedCoord],
    glyph: GlyphId,
    size: f32,
    subpixel: u8,
    synthesis: Synthesis,
    (stroke_width, smoothing): (f32, Smoothing),
) -> Result<Option<GlyphMask>, ColorGlyph> {
    let Some(font) = face.font() else {
        return Ok(None);
    };
    let glyph_id = skrifa::GlyphId::new(glyph.0);
    if face.has_color
        && font
            .color_glyphs()
            .get_with_format(glyph_id, ColorGlyphFormat::ColrV1)
            .or_else(|| {
                font.color_glyphs()
                    .get_with_format(glyph_id, ColorGlyphFormat::ColrV0)
            })
            .is_some()
    {
        return Err(ColorGlyph);
    }
    let Some(outline) = font.outline_glyphs().get(glyph_id) else {
        // Bitmap-only fonts (CBDT, sbix) have no outlines.
        return if face.has_color {
            Err(ColorGlyph)
        } else {
            Ok(None)
        };
    };
    if size <= 0.0 {
        return Ok(None);
    }
    let mut pen = PathPen(PathBuilder::new());
    let settings = DrawSettings::unhinted(Size::new(size), LocationRef::new(coords));
    if outline.draw(settings, &mut pen).is_err() {
        return Ok(None);
    }
    let Some(path) = pen.0.finish() else {
        return Ok(None);
    };
    Ok(mask_of_path(
        path,
        size,
        subpixel,
        synthesis,
        (stroke_width, smoothing),
    ))
}

/// The unhinted outline of a glyph at `size` px, with the synthetic
/// oblique of the font applied. Synthetic bold is not applied. `None` for
/// a glyph without an outline (a space, a color glyph, a bitmap glyph) and
/// for an invalid size.
pub(crate) fn outline(
    face: &LoadedFace,
    coords: &[NormalizedCoord],
    glyph: GlyphId,
    size: f32,
    synthesis: Synthesis,
) -> Option<Vec<OutlineSegment>> {
    let font = face.font()?;
    if size <= 0.0 {
        return None;
    }
    let outline = font.outline_glyphs().get(skrifa::GlyphId::new(glyph.0))?;
    let skew = if synthesis.oblique { 0.25 } else { 0.0 };
    let mut pen = SegmentPen {
        segments: Vec::new(),
        skew,
    };
    let settings = DrawSettings::unhinted(Size::new(size), LocationRef::new(coords));
    outline.draw(settings, &mut pen).ok()?;
    (!pen.segments.is_empty()).then_some(pen.segments)
}

/// Collects the segments of an outline with y pointing down; `skew` shifts
/// each point right by that fraction of its height above the baseline.
struct SegmentPen {
    segments: Vec<OutlineSegment>,
    skew: f32,
}

impl SegmentPen {
    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        (x + self.skew * y, -y)
    }
}

impl OutlinePen for SegmentPen {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.point(x, y);
        self.segments.push(OutlineSegment::MoveTo(x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.point(x, y);
        self.segments.push(OutlineSegment::LineTo(x, y));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let (cx0, cy0) = self.point(cx0, cy0);
        let (x, y) = self.point(x, y);
        self.segments.push(OutlineSegment::QuadTo(cx0, cy0, x, y));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let (cx0, cy0) = self.point(cx0, cy0);
        let (cx1, cy1) = self.point(cx1, cy1);
        let (x, y) = self.point(x, y);
        self.segments
            .push(OutlineSegment::CubicTo(cx0, cy0, cx1, cy1, x, y));
    }

    fn close(&mut self) {
        self.segments.push(OutlineSegment::Close);
    }
}

/// Applies synthesis and the subpixel offset and makes the mask of the
/// path. With a positive `outline_width`, the mask is the stroke of the
/// outline of that width (miter joins) instead of the fill
/// (`-webkit-text-stroke`).
/// `smoothing` thickens the result ([`crate::smoothing`]).
fn mask_of_path(
    path: Path,
    size: f32,
    subpixel: u8,
    synthesis: Synthesis,
    (outline_width, smoothing): (f32, Smoothing),
) -> Option<GlyphMask> {
    let (path, synthesis) = if outline_width > 0.0 {
        let outline_stroke = Stroke {
            width: outline_width,
            line_join: LineJoin::Miter,
            ..Stroke::default()
        };
        (
            path.stroke(&outline_stroke, 1.0)?,
            Synthesis {
                bold: false,
                ..synthesis
            },
        )
    } else {
        (path, synthesis)
    };
    let stroke = if synthesis.bold {
        let stroke = Stroke {
            width: size * fake_bold_scale(size),
            line_join: LineJoin::Miter,
            ..Stroke::default()
        };
        path.stroke(&stroke, 1.0)
    } else {
        None
    };
    let grown = smoothing.curve().map(|_| growth(size));
    let skew = if synthesis.oblique { -0.25 } else { 0.0 };
    let transform = Transform::from_row(
        1.0,
        0.0,
        skew,
        1.0,
        f32::from(subpixel) / 4.0,
        -grown.unwrap_or(0.0),
    );
    let path = path.transform(transform)?;
    let stroke = stroke.and_then(|s| s.transform(transform));
    // The outlines of the text and of its synthetic bold, grown.
    let growths: Vec<Path> = grown.map_or_else(Vec::new, |grown| {
        let pen = Stroke {
            width: 2.0 * grown,
            line_join: LineJoin::Miter,
            ..Stroke::default()
        };
        std::iter::once(&path)
            .chain(&stroke)
            .filter_map(|p| p.stroke(&pen, 1.0))
            .collect()
    });

    let mut bounds = path.bounds();
    for more in stroke.iter().chain(&growths) {
        bounds = bounds.join(&more.bounds())?;
    }
    let left = bounds.left().floor();
    let top = bounds.top().floor();
    let width = (bounds.right().ceil() - left) as u32;
    let height = (bounds.bottom().ceil() - top) as u32;
    if width == 0 || height == 0 || width > MAX_MASK_SIDE || height > MAX_MASK_SIDE {
        return None;
    }
    // Thin horizontal or vertical shapes have zero-size bounds in one
    // direction; tiny-skia cannot fill them.
    if bounds.width() <= f32::EPSILON || bounds.height() <= f32::EPSILON {
        return None;
    }
    // Large glyphs do not need the precision, and their masks are not
    // cached: the direct fill bounds their cost.
    let ss = if (width as usize) * (height as usize) <= MAX_CACHED_MASK_PIXELS {
        SUPERSAMPLE
    } else {
        1
    };
    let mut mask = Mask::new(width.checked_mul(ss)?, height.checked_mul(ss)?)?;
    let to_mask = Transform::from_translate(-left, -top).post_scale(ss as f32, ss as f32);
    mask.fill_path(&path, FillRule::Winding, true, to_mask);
    if let Some(stroke) = &stroke {
        mask.fill_path(stroke, FillRule::Winding, true, to_mask);
    }
    for growth in &growths {
        // The larger value, not the sum: the growth covers the edges of the
        // outline, so both have a part of the same pixels.
        let mut more = Mask::new(mask.width(), mask.height())?;
        more.fill_path(growth, FillRule::Winding, true, to_mask);
        for (a, b) in mask.data_mut().iter_mut().zip(more.data()) {
            *a = (*a).max(*b);
        }
    }
    let mut data = downsample(mask.data(), width, height, ss);
    if let Some(curve) = smoothing.curve() {
        smoothing::apply(curve, &mut data);
    }
    Some(GlyphMask {
        left: left as i32,
        top: top as i32,
        width,
        height,
        data,
    })
}

/// The edge precision factor: the outline is filled in a mask `SUPERSAMPLE`
/// times larger in each direction and averaged down. tiny-skia's
/// anti-aliasing resolves edges to 1/4 px only, so a direct fill puts the
/// stems of glyphs up to 1/8 px away from where `FreeType` (Chromium) puts
/// them (measured with the same glyph at the same sub-pixel position;
/// with 4, edges are exact to 1/16 px). Only masks that the cache can keep
/// (at most `MAX_CACHED_MASK_PIXELS` pixels) are filled this way, so the
/// larger mask is at most 1 MiB.
const SUPERSAMPLE: u32 = 4;

/// Averages `ss` x `ss` blocks of a mask `ss` times larger than
/// `width` x `height`.
fn downsample(big: &[u8], width: u32, height: u32, ss: u32) -> Vec<u8> {
    let (w, h, ss) = (width as usize, height as usize, ss as usize);
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0usize;
            for dy in 0..ss {
                let row = (y * ss + dy) * w * ss + x * ss;
                sum += big
                    .get(row..row + ss)
                    .unwrap_or_default()
                    .iter()
                    .map(|&v| usize::from(v))
                    .sum::<usize>();
            }
            out.push(((sum + ss * ss / 2) / (ss * ss)) as u8);
        }
    }
    out
}

/// Skia's fake bold stroke width as a fraction of the font size.
///
/// The constants are derived from Skia's `SkTextFormatParams.h`
/// (Copyright Google Inc., BSD-3-Clause); see `THIRD_PARTY_NOTICES.md`.
fn fake_bold_scale(size: f32) -> f32 {
    const SMALL: (f32, f32) = (9.0, 1.0 / 24.0);
    const LARGE: (f32, f32) = (36.0, 1.0 / 32.0);
    if size <= SMALL.0 {
        SMALL.1
    } else if size >= LARGE.0 {
        LARGE.1
    } else {
        let t = (size - SMALL.0) / (LARGE.0 - SMALL.0);
        SMALL.1 + t * (LARGE.1 - SMALL.1)
    }
}

/// Builds a tiny-skia path with y pointing down.
struct PathPen(PathBuilder);

impl OutlinePen for PathPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, -y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, -y);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to(cx0, -cy0, x, -y);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.cubic_to(cx0, -cy0, cx1, -cy1, x, -y);
    }

    fn close(&mut self) {
        self.0.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_bold_scale_interpolates() {
        assert_eq!(fake_bold_scale(8.0), 1.0 / 24.0);
        assert_eq!(fake_bold_scale(40.0), 1.0 / 32.0);
        let mid = fake_bold_scale(22.5);
        assert!(mid < 1.0 / 24.0 && mid > 1.0 / 32.0);
    }

    #[test]
    fn square_fills_mask() {
        let mut builder = PathBuilder::new();
        builder.move_to(0.0, -4.0);
        builder.line_to(4.0, -4.0);
        builder.line_to(4.0, 0.0);
        builder.line_to(0.0, 0.0);
        builder.close();
        let path = builder.finish().unwrap();
        let mask =
            mask_of_path(path, 10.0, 0, Synthesis::default(), (0.0, Smoothing::NONE)).unwrap();
        assert_eq!(
            (mask.left, mask.top, mask.width, mask.height),
            (0, -4, 4, 4)
        );
        assert!(mask.data.iter().all(|&a| a == 255));
    }

    #[test]
    fn edges_have_sixteenth_pixel_coverage() {
        // A bar from x = 0.3 to x = 1.3, 4 px high.
        let mut builder = PathBuilder::new();
        builder.move_to(0.3, -4.0);
        builder.line_to(1.3, -4.0);
        builder.line_to(1.3, 0.0);
        builder.line_to(0.3, 0.0);
        builder.close();
        let path = builder.finish().unwrap();
        let mask =
            mask_of_path(path, 10.0, 0, Synthesis::default(), (0.0, Smoothing::NONE)).unwrap();
        assert_eq!((mask.width, mask.height), (2, 4));
        let (left, right) = (i32::from(mask.data[0]), i32::from(mask.data[1]));
        // Exact coverage: 0.7 and 0.3 of 255.
        assert!((left - 179).abs() <= 8, "left {left}");
        assert!((right - 77).abs() <= 8, "right {right}");
    }

    /// Measured in Chrome 159 on macOS: at 64 px, black text grows by 0.3 px to
    /// the sides and by twice that at the top, and not at the bottom.
    #[test]
    fn smoothing_grows_all_sides_but_the_lower_one() {
        let square = |smoothing| {
            let mut pb = PathBuilder::new();
            pb.move_to(4.5, -10.0);
            pb.line_to(11.5, -10.0);
            pb.line_to(11.5, -2.0);
            pb.line_to(4.5, -2.0);
            pb.close();
            let path = pb.finish().unwrap();
            mask_of_path(path, 64.0, 0, Synthesis::default(), (0.0, smoothing)).unwrap()
        };
        let plain = square(Smoothing::NONE);
        assert_eq!((plain.left, plain.top, plain.height), (4, -10, 8));
        let black = square(Smoothing::with_curve(0));
        assert_eq!((black.left, black.top), (4, -11));
        let at = |x: i32, y: i32| {
            let i = (y - black.top) * black.width as i32 + (x - black.left);
            i32::from(black.data[i as usize])
        };
        // Chrome: 0.78 at the sides, 0.561 above, 1 inside.
        assert!((at(4, -5) - 199).abs() <= 5, "{}", at(4, -5));
        assert!((at(11, -5) - 199).abs() <= 5, "{}", at(11, -5));
        assert!((at(8, -11) - 143).abs() <= 8, "{}", at(8, -11));
        assert_eq!(at(8, -3), 255);
        if black.height > 9 {
            assert!(at(8, -2) <= 2, "{}", at(8, -2));
        }
    }

    #[test]
    fn large_glyphs_are_filled_directly() {
        // 300 x 300 px, more than the cache keeps: quarter-pixel edges.
        let mut builder = PathBuilder::new();
        builder.move_to(0.3, -300.0);
        builder.line_to(300.3, -300.0);
        builder.line_to(300.3, 0.0);
        builder.line_to(0.3, 0.0);
        builder.close();
        let path = builder.finish().unwrap();
        let mask =
            mask_of_path(path, 400.0, 0, Synthesis::default(), (0.0, Smoothing::NONE)).unwrap();
        assert_eq!((mask.width, mask.height), (301, 300));
        // Without supersampling, 0.7 coverage comes out as 0.75.
        let left = i32::from(mask.data[0]);
        assert!((left - 191).abs() <= 2, "left {left}");
    }
}
