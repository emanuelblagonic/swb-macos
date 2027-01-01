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
use crate::glyphs::StrokeJoin;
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

/// How a mask differs from the outline in the font.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Look {
    /// The offset in quarter pixels ([`crate::subpixel_offset`]).
    pub(crate) subpixel: u8,
    pub(crate) synthesis: Synthesis,
    /// With a positive width, the mask is the stroke of the outline of that width instead
    /// of the fill (`-webkit-text-stroke`).
    pub(crate) stroke: (f32, StrokeJoin),
    /// The matrix that turns or stretches the glyph.
    pub(crate) turn: Option<[f32; 4]>,
    /// Thickens the fill and makes the stroke lighter ([`crate::smoothing`]).
    pub(crate) smoothing: Smoothing,
}

/// Rasterizes a glyph. `Ok(None)` means the glyph has nothing to draw.
pub(crate) fn rasterize(
    face: &LoadedFace,
    coords: &[NormalizedCoord],
    glyph: GlyphId,
    size: f32,
    look: &Look,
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
    Ok(mask_of_path(path, size, look))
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

/// Applies the synthesis, the matrix and the subpixel offset to the path of a glyph of the
/// size `size`, and makes its mask.
fn mask_of_path(path: Path, size: f32, look: &Look) -> Option<GlyphMask> {
    let Look {
        synthesis,
        stroke: (outline_width, join),
        smoothing,
        ..
    } = *look;
    let stroked = outline_width > 0.0;
    let path = if stroked {
        path.stroke(&pen(outline_width, join), 1.0)?
    } else {
        path
    };
    let bold = if synthesis.bold && !stroked {
        path.stroke(&pen(size * fake_bold_scale(size), StrokeJoin::Miter), 1.0)
    } else {
        None
    };
    // The system does not thicken a stroke, nor a glyph with a synthetic bold.
    let lighter = stroked || bold.is_some();
    let grown = smoothing.curve().filter(|_| !lighter).map(|_| growth(size));
    let skew = if synthesis.oblique { -0.25 } else { 0.0 };
    let [a, b, c, d] = look.turn.unwrap_or([1.0, 0.0, 0.0, 1.0]);
    let quarters = |steps: u8| f32::from(steps) / 4.0;
    let transform = Transform::from_row(
        a,
        b,
        c + skew * a,
        d + skew * b,
        quarters(look.subpixel & 3),
        quarters(look.subpixel >> 2) - grown.unwrap_or(0.0),
    );
    let mut shapes = vec![path.transform(transform)?];
    shapes.extend(bold.and_then(|s| s.transform(transform)));
    // The outlines of the text and of its synthetic bold, grown.
    let growths: Vec<Path> = grown.map_or_else(Vec::new, |grown| {
        let pen = pen(2.0 * grown, StrokeJoin::Miter);
        shapes.iter().filter_map(|p| p.stroke(&pen, 1.0)).collect()
    });
    let mut bounds = shapes.first()?.bounds();
    for more in shapes.iter().chain(&growths) {
        bounds = bounds.join(&more.bounds())?;
    }
    // Thin horizontal or vertical shapes have zero-size bounds in one
    // direction; tiny-skia cannot fill them.
    if bounds.width() <= f32::EPSILON || bounds.height() <= f32::EPSILON {
        return None;
    }
    // A stroke reaches the next pixel on both sides ([`smoothing::spread`]).
    let margin = if lighter && smoothing.curve().is_some() {
        1.0
    } else {
        0.0
    };
    let left = bounds.left().floor() - margin;
    let top = bounds.top().floor();
    let width = (bounds.right().ceil() + margin - left) as u32;
    let height = (bounds.bottom().ceil() - top) as u32;
    if width == 0 || height == 0 || width > MAX_MASK_SIDE || height > MAX_MASK_SIDE {
        return None;
    }
    let area = Area {
        left,
        top,
        width,
        height,
    };
    let detail = detail(&area, look);
    let data = match smoothing.curve() {
        Some(curve) if lighter => stroke_coverage(&shapes, &area, detail, curve)?,
        curve => {
            let mut data = fill_coverage(&shapes, &growths, &area, detail)?;
            if let Some(curve) = curve {
                smoothing::apply(curve, &mut data);
            }
            data
        }
    };
    Some(GlyphMask {
        left: left as i32,
        top: top as i32,
        width,
        height,
        data,
    })
}

/// A stroke of the width `width` around an outline.
fn pen(width: f32, join: StrokeJoin) -> Stroke {
    Stroke {
        width,
        line_join: match join {
            StrokeJoin::Miter => LineJoin::Miter,
            StrokeJoin::Round => LineJoin::Round,
            StrokeJoin::Bevel => LineJoin::Bevel,
        },
        ..Stroke::default()
    }
}

/// The pixels of a mask.
struct Area {
    left: f32,
    top: f32,
    width: u32,
    height: u32,
}

impl Area {
    /// A mask with `columns` x `rows` values for each pixel, and the transform into it.
    fn mask(&self, columns: u32, rows: u32) -> Option<(Mask, Transform)> {
        let mask = Mask::new(
            self.width.checked_mul(columns)?,
            self.height.checked_mul(rows)?,
        )?;
        let place = Transform::from_translate(-self.left, -self.top);
        Some((mask, place.post_scale(columns as f32, rows as f32)))
    }
}

/// How much larger than its mask a glyph is filled: up to [`SUPERSAMPLE`]. Large glyphs do not
/// need the precision, and their masks are not cached: the direct fill bounds their cost.
/// Glyphs that are turned are often drawn once, at the angle of one frame or of one label,
/// and a stroke has many edges: those of some size have less precision.
fn detail(area: &Area, look: &Look) -> u32 {
    let pixels = (area.width as usize) * (area.height as usize);
    let (is_turned, is_stroked) = (look.turn.is_some(), look.stroke.0 > 0.0);
    match pixels {
        _ if pixels > MAX_CACHED_MASK_PIXELS => 1,
        8193.. if is_turned => 1,
        1025.. if is_turned => SUPERSAMPLE / 2,
        8193.. if is_stroked => SUPERSAMPLE / 2,
        _ => SUPERSAMPLE,
    }
}

/// The coverage of `shapes` and their `growths`, filled `ss` times larger in each direction.
fn fill_coverage(shapes: &[Path], growths: &[Path], area: &Area, ss: u32) -> Option<Vec<u8>> {
    let (mut mask, to_mask) = area.mask(ss, ss)?;
    for shape in shapes {
        mask.fill_path(shape, FillRule::Winding, true, to_mask);
    }
    for growth in growths {
        // The larger value, not the sum: the growth covers the edges of the
        // outline, so both have a part of the same pixels.
        let (mut more, to_mask) = area.mask(ss, ss)?;
        more.fill_path(growth, FillRule::Winding, true, to_mask);
        for (a, b) in mask.data_mut().iter_mut().zip(more.data()) {
            *a = (*a).max(*b);
        }
    }
    Some(downsample(mask.data(), area.width, area.height, ss))
}

/// The coverage of the stroke `shapes` of a glyph as Chrome on macOS draws it: four rows of
/// samples in a pixel, and thirds of a pixel in the row, which take a part of their
/// neighbours.
fn stroke_coverage(shapes: &[Path], area: &Area, detail: u32, curve: u8) -> Option<Vec<u8>> {
    const ROWS: u32 = 4;
    /// tiny-skia computes with 16 bits before the point.
    const MAX_COLUMNS: u32 = 16_384;
    // A few samples in each third.
    let sample_columns = 3 * detail;
    let is_small = (area.width as usize) * (area.height as usize) <= MAX_CACHED_MASK_PIXELS;
    let mut data = if is_small && area.width * sample_columns <= MAX_COLUMNS {
        let (mut mask, to_mask) = area.mask(sample_columns, ROWS)?;
        for shape in shapes {
            mask.fill_path(shape, FillRule::Winding, false, to_mask);
        }
        let columns = (area.width * sample_columns) as usize;
        let samples = (detail * ROWS) as u16;
        let mut data = Vec::with_capacity((area.width * area.height) as usize);
        // Two thirds more on each side, which are empty.
        let mut thirds = vec![0; (area.width * 3) as usize + 4];
        for rows in mask.data().chunks(columns * ROWS as usize) {
            let (Some(sums), true) = (thirds.get_mut(2..), rows.iter().any(|&v| v != 0)) else {
                data.resize(data.len() + area.width as usize, 0);
                continue;
            };
            sums.fill(0);
            for row in rows.chunks(columns) {
                match detail {
                    4 => add_samples::<4>(sums, row),
                    2 => add_samples::<2>(sums, row),
                    _ => add_samples::<1>(sums, row),
                }
            }
            for sum in sums {
                *sum = (*sum + samples / 2) / samples;
            }
            smoothing::spread(&thirds, &mut data);
        }
        data
    } else {
        fill_coverage(shapes, &[], area, 1)?
    };
    smoothing::apply_to_stroke(curve, &mut data);
    Some(data)
}

/// Adds the sum of each `N` samples of `row` to the next one of `sums`.
fn add_samples<const N: usize>(sums: &mut [u16], row: &[u8]) {
    for (sum, samples) in sums.iter_mut().zip(row.as_chunks::<N>().0) {
        *sum += samples.iter().map(|&v| u16::from(v)).sum::<u16>();
    }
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
pub(crate) fn fake_bold_scale(size: f32) -> f32 {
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
        let mask = mask_of_path(path, 10.0, &Look::default()).unwrap();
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
        let mask = mask_of_path(path, 10.0, &Look::default()).unwrap();
        assert_eq!((mask.width, mask.height), (2, 4));
        let (left, right) = (i32::from(mask.data[0]), i32::from(mask.data[1]));
        // Exact coverage: 0.7 and 0.3 of 255.
        assert!((left - 179).abs() <= 8, "left {left}");
        assert!((right - 77).abs() <= 8, "right {right}");
    }

    /// The synthetic bold fills the same mask as the glyph: where the edges of both are in a
    /// pixel, their parts add up.
    #[test]
    fn synthetic_bold_joins_the_glyph() {
        let mut pb = PathBuilder::new();
        pb.move_to(4.5, -12.0);
        pb.line_to(8.5, -12.0);
        pb.line_to(8.5, -4.0);
        pb.line_to(4.5, -4.0);
        pb.close();
        let look = Look {
            synthesis: Synthesis {
                bold: true,
                ..Synthesis::default()
            },
            ..Look::default()
        };
        // The stroke has a width of 24 / 24 = 1 px, half of it outside.
        let mask = mask_of_path(pb.finish().unwrap(), 9.0, &look).unwrap();
        let row = 4 * mask.width as usize;
        let edge = mask.data.get(row..row + 2).unwrap();
        assert!(edge[0] > 30, "{edge:?}");
        assert_eq!(edge[1], 255);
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
            let look = Look {
                smoothing,
                ..Look::default()
            };
            mask_of_path(path, 64.0, &look).unwrap()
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

    /// Measured in Chrome 159 on macOS: a stroke has soft edges to the sides, and its
    /// lower edge is at one of four places.
    #[test]
    fn a_stroke_is_lighter_than_its_area() {
        let mut pb = PathBuilder::new();
        pb.move_to(4.0, -10.0);
        pb.line_to(20.0, -10.0);
        pb.line_to(20.0, 0.0);
        pb.line_to(4.0, 0.0);
        pb.close();
        let look = Look {
            stroke: (4.5, StrokeJoin::Miter),
            smoothing: Smoothing::with_curve(0),
            ..Look::default()
        };
        let mask = mask_of_path(pb.finish().unwrap(), 60.0, &look).unwrap();
        let at = |x: i32, y: i32| {
            let i = (y - mask.top) * mask.width as i32 + (x - mask.left);
            mask.data[i as usize]
        };
        // The stroke is from 1.75 to 6.25 and from -2.25 to 2.25.
        let row: Vec<u8> = (0..9).map(|x| at(x, -5)).collect();
        // Chrome, with an edge 0.01 px further: 0, 42, 202, 255.
        assert_eq!(row, [0, 41, 205, 255, 255, 205, 41, 0, 0]);
        assert_eq!((at(10, 1), at(10, 2)), (255, 33));
    }

    /// Measured in Chrome 159 on macOS: a glyph with a synthetic bold has the soft edges of a
    /// stroke, and the system does not thicken it a second time.
    #[test]
    fn a_synthetic_bold_has_the_edges_of_a_stroke() {
        let rect = |left: f32, top: f32, right: f32, bottom: f32| {
            let mut pb = PathBuilder::new();
            pb.move_to(left, top);
            pb.line_to(right, top);
            pb.line_to(right, bottom);
            pb.line_to(left, bottom);
            pb.close();
            pb.finish().unwrap()
        };
        let size = 36.0;
        let bold = Look {
            synthesis: Synthesis {
                bold: true,
                ..Synthesis::default()
            },
            smoothing: Smoothing::with_curve(0),
            ..Look::default()
        };
        let stroke = Look {
            stroke: (8.0 + size * fake_bold_scale(size), StrokeJoin::Miter),
            smoothing: Smoothing::with_curve(0),
            ..Look::default()
        };
        let bold = mask_of_path(rect(4.0, -10.0, 20.0, 0.0), size, &bold).unwrap();
        // A stroke that covers the same area.
        let stroke = mask_of_path(rect(8.0, -6.0, 16.0, -4.0), size, &stroke).unwrap();
        assert_eq!(
            (bold.left, bold.top, bold.width, bold.height),
            (stroke.left, stroke.top, stroke.width, stroke.height)
        );
        assert_eq!(bold.data, stroke.data);
    }

    /// A turned glyph grows in the space of the device: up, and not in its own direction.
    #[test]
    fn a_turned_glyph_grows_upwards() {
        let mut pb = PathBuilder::new();
        pb.move_to(0.0, -10.0);
        pb.line_to(10.0, -10.0);
        pb.line_to(10.0, 0.0);
        pb.line_to(0.0, 0.0);
        pb.close();
        let look = Look {
            turn: Some([-1.0, 0.0, 0.0, -1.0]),
            smoothing: Smoothing::with_curve(0),
            ..Look::default()
        };
        let mask = mask_of_path(pb.finish().unwrap(), 64.0, &look).unwrap();
        assert_eq!((mask.left, mask.top), (-11, -1));
        let middle = mask.data[mask.width as usize / 2];
        assert!((i32::from(middle) - 143).abs() <= 8, "{middle}");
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
        let mask = mask_of_path(path, 400.0, &Look::default()).unwrap();
        assert_eq!((mask.width, mask.height), (301, 300));
        // Without supersampling, 0.7 coverage comes out as 0.75.
        let left = i32::from(mask.data[0]);
        assert!((left - 191).abs() <= 2, "left {left}");
    }
}
