//! Random display lists drawn in bands on several threads (`raster/bands.rs`):
//! the pixels must be those of one pass, bit for bit, also with the layers that
//! the bands share, with a raster cache, and beyond the budgets.

use std::sync::Arc;

use swb_layout::{GroupTransform, Matrix, Rect, rounded_path};
use swb_style::{FillRule, MixBlendMode, Rgba};
use swb_text::FontContext;
use tiny_skia::Pixmap;

use super::random_pairs::{NoImages, PAGE, Rng, finished, full, generate, params};
use crate::display_list::{DisplayItem, DisplayList, ImageRef, path_clip_item};
use crate::image::DecodedImage;
use crate::mask::{MaskLayer, MaskLayerImage};
use crate::raster::{
    ImageSource, RasterCache, RasterParams, RasterReport, TEST_IMAGE_BANDS, TEST_ROWS, rasterize,
    rasterize_frame,
};
use crate::svg::VectorCache;

/// No images, and a raster cache.
struct Cached(RasterCache);

impl ImageSource for Cached {
    fn image(&self, _image: &ImageRef) -> Option<&DecodedImage> {
        None
    }
    fn vector_cache(&self) -> Option<&VectorCache> {
        None
    }
    fn raster_cache(&self) -> Option<&RasterCache> {
        Some(&self.0)
    }
}

/// The pixels and the report of a raster of `list` in bands of `rows` rows.
fn in_bands(
    list: &DisplayList,
    fonts: &mut FontContext,
    images: &dyn ImageSource,
    (size, p): ((u32, u32), RasterParams),
    rows: u32,
) -> (Pixmap, RasterReport) {
    let mut pixmap = Pixmap::new(size.0, size.1).expect("the test target is not empty");
    let before = TEST_ROWS.with(|r| r.replace(Some(rows)));
    let report = rasterize_frame(list, &mut pixmap, p, Rgba::WHITE, fonts, images);
    TEST_ROWS.with(|r| r.set(before));
    (pixmap, report)
}

/// The number of pixels that differ.
fn different(a: &Pixmap, b: &Pixmap) -> usize {
    let pixels = |p: &Pixmap| p.data().as_chunks::<4>().0.to_vec();
    let (a, b) = (pixels(a), pixels(b));
    assert_eq!(a.len(), b.len());
    a.iter().zip(&b).filter(|(a, b)| a != b).count()
}

/// Turns some groups of `items` into kinds whose layers the bands share, and
/// others: composited transforms, rounded clips and masks.
pub(crate) fn enrich(r: &mut Rng, items: &mut [DisplayItem]) {
    let mut ends: Vec<Option<DisplayItem>> = Vec::new();
    for item in items {
        let mut end = None;
        match item {
            DisplayItem::PushTransform { composited, .. } => *composited = r.below(3) > 0,
            DisplayItem::PushClip(rect) if r.below(2) == 0 => {
                let rect = *rect;
                let radius = r.f(1.0, 5.0);
                if let Some(path) = rounded_path(rect, &[(radius, radius); 4]) {
                    let (rule, root) = (FillRule::NonZero, r.below(2) == 0);
                    *item = path_clip_item(path, rule, Matrix::IDENTITY, rect, root);
                    end = Some(DisplayItem::PopSvgClip);
                }
            }
            DisplayItem::PushOpacity {
                blend: MixBlendMode::Normal,
                ..
            } if r.below(2) == 0 => {
                let area = Rect::new(r.f(0.0, 60.0), r.f(0.0, 60.0), 70.0, 50.0);
                *item = DisplayItem::PushMask {
                    bounds: area,
                    layers: Arc::from(vec![MaskLayer {
                        image: MaskLayerImage::Opaque(area),
                        luminance: false,
                        composite: swb_style::CompositeOperator::default(),
                        clip: Some((area, [(9.0, 9.0); 4])),
                    }]),
                };
                end = Some(DisplayItem::PopMask);
            }
            _ => {}
        }
        if super::is_pop(item) {
            if let Some(Some(end)) = ends.pop() {
                *item = end;
            }
        } else if opens(item) {
            ends.push(end);
        }
    }
}

fn opens(item: &DisplayItem) -> bool {
    matches!(
        item,
        DisplayItem::PushClip(_)
            | DisplayItem::PushOpacity { .. }
            | DisplayItem::PushFilter { .. }
            | DisplayItem::PushMask { .. }
            | DisplayItem::PushSvgClip { .. }
            | DisplayItem::PushTransform { .. }
    )
}

#[test]
fn random_lists_in_bands_render_like_one_pass() {
    let mut fonts = FontContext::for_tests();
    let mut failures = Vec::new();
    for (seed, count, max_items, scale, image_bands) in [
        (0x51ab_0c1d_u64, 700, 8, 1.0, false),
        (0x77aa_1133_u64, 400, 30, 1.0, true),
        (0x0bad_cafe_u64, 400, 14, 1.5, true),
    ] {
        TEST_IMAGE_BANDS.with(|on| on.set(image_bands));
        let mut rng = Rng(seed);
        let size = ((PAGE.0 * scale) as u32, (PAGE.1 * scale) as u32);
        // One cache for all lists: layers of other lists must not match.
        let cached = Cached(RasterCache::default());
        for case in 0..count {
            let mut items = Vec::new();
            let n = 2 + rng.below(max_items);
            generate(&mut rng, &mut items, 0, n);
            if case % 2 == 0 {
                enrich(&mut rng, &mut items);
            }
            let list = finished(&items);
            let want = full(&list, &mut fonts, size, params(scale));
            for rows in [7, 40, 64] {
                for images in [&NoImages as &dyn ImageSource, &cached] {
                    let target = (size, params(scale));
                    let (got, _) = in_bands(&list, &mut fonts, images, target, rows);
                    let n = different(&got, &want);
                    if n > 0 {
                        failures.push(format!(
                            "seed {seed:#x} case {case} scale {scale} rows {rows}: {n} px"
                        ));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The same for targets that are large enough for threads.
#[test]
fn random_lists_on_threads_render_like_one_pass() {
    let mut fonts = FontContext::for_tests();
    let mut rng = Rng(0x7ead_5eed);
    let scale = 5.0;
    let size = ((PAGE.0 * scale) as u32, (PAGE.1 * scale) as u32);
    let cached = Cached(RasterCache::default());
    for case in 0..60 {
        let mut items = Vec::new();
        let n = 4 + rng.below(20);
        generate(&mut rng, &mut items, 0, n);
        enrich(&mut rng, &mut items);
        let list = finished(&items);
        let want = full(&list, &mut fonts, size, params(scale));
        for images in [&NoImages as &dyn ImageSource, &cached] {
            let (got, _) = in_bands(&list, &mut fonts, images, (size, params(scale)), 48);
            assert_eq!(different(&got, &want), 0, "case {case}");
        }
    }
}

/// A page beyond a budget: the bands leave out what one pass leaves out, and
/// say so. Each of the 200 layers is 2 Mpx, of 64 Mpx for a raster.
#[test]
fn beyond_a_budget_the_bands_draw_what_one_pass_draws() {
    let mut fonts = FontContext::for_tests();
    let mut items = Vec::new();
    for k in 0..200 {
        items.extend([
            DisplayItem::PushTransform {
                transform: GroupTransform::Matrix(Matrix::new(
                    0.01,
                    0.0,
                    0.0,
                    0.01,
                    0.0,
                    k as f32 * 4.0,
                )),
                bounds: Rect::default(),
                hit_bounds: Rect::default(),
                fixed_bounds: None,
                composited: true,
            },
            DisplayItem::Rect {
                rect: Rect::new(0.0, 0.0, 2000.0, 1000.0),
                radii: [(0.0, 0.0); 4],
                color: Rgba::new(k as u8, 0, 0, 255),
            },
            DisplayItem::PopTransform,
        ]);
    }
    let list = finished(&items);
    let (size, p) = ((400, 800), params(1.0));
    let mut want = Pixmap::new(size.0, size.1).expect("a target");
    let report = rasterize_frame(&list, &mut want, p, Rgba::WHITE, &mut fonts, &NoImages);
    assert!(report.incomplete, "the page is not beyond the budget");
    let cached = Cached(RasterCache::default());
    for images in [&NoImages as &dyn ImageSource, &cached] {
        let (got, report) = in_bands(&list, &mut fonts, images, (size, p), 50);
        assert_eq!(different(&got, &want), 0);
        assert!(report.incomplete);
    }
}

/// 81 Mpx of mask work, of 64 Mpx for one pass, on the whole height of a target:
/// each band stays within the budget, so the bands draw all masks.
#[test]
fn bands_draw_what_one_pass_has_no_budget_for() {
    let mut fonts = FontContext::for_tests();
    let blue = Rgba::new(0, 0, 255, 255);
    let mut items = Vec::new();
    for k in 0..2000u32 {
        let area = Rect::new(0.0, (k % 40) as f32 * 40.0, 1000.0, 40.0);
        items.extend([
            DisplayItem::PushMask {
                bounds: area,
                layers: Arc::from(vec![MaskLayer {
                    image: MaskLayerImage::Opaque(area),
                    luminance: false,
                    composite: swb_style::CompositeOperator::default(),
                    clip: None,
                }]),
            },
            DisplayItem::Rect {
                rect: area,
                radii: [(0.0, 0.0); 4],
                // The last 40 boxes are blue.
                color: if k < 1960 { Rgba::BLACK } else { blue },
            },
            DisplayItem::PopMask,
        ]);
    }
    let list = finished(&items);
    let (size, p) = ((1000, 1600), params(1.0));
    let mut one_pass = Pixmap::new(size.0, size.1).expect("a target");
    let report = rasterize(&list, &mut one_pass, p, &mut fonts, &NoImages);
    assert!(report.incomplete, "one pass is not beyond the budget");
    let (got, report) = in_bands(&list, &mut fonts, &NoImages, (size, p), 100);
    assert!(!report.incomplete);
    let all_blue = |p: &Pixmap| {
        p.data()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [0, 0, 255, 255])
    };
    assert!(all_blue(&got));
}
