//! Tests of the culling of path items in a raster of parts (M17 step 4c,
//! `raster/cull.rs`): what a raster of parts skips, and that its pixels in
//! the parts equal those of a full raster.

use swb_layout::svg::{PathSegment, StrokeStyle, SvgPath};

use super::*;

const WHITE: Rgba = Rgba::WHITE;

/// A circle of four cubic Béziers around (50, 50), radius `r`.
fn circle(r: f32) -> Arc<SvgPath> {
    let k = 0.552_284_8 * r;
    let p = |x: f32, y: f32| Point::new(50.0 + x, 50.0 + y);
    Arc::new(
        SvgPath::from_segments(&[
            PathSegment::MoveTo(p(r, 0.0)),
            PathSegment::CubicTo(p(r, k), p(k, r), p(0.0, r)),
            PathSegment::CubicTo(p(-k, r), p(-r, k), p(-r, 0.0)),
            PathSegment::CubicTo(p(-r, -k), p(-k, -r), p(0.0, -r)),
            PathSegment::CubicTo(p(k, -r), p(r, -k), p(r, 0.0)),
            PathSegment::Close,
        ])
        .expect("a circle"),
    )
}

/// A polygon with `n` corners on the circle of radius `r` around (50, 50).
fn polygon(r: f32, n: usize) -> Arc<SvgPath> {
    let mut segments = Vec::new();
    for i in 0..n {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        let p = Point::new(50.0 + r * a.cos(), 50.0 + r * a.sin());
        segments.push(if i == 0 {
            PathSegment::MoveTo(p)
        } else {
            PathSegment::LineTo(p)
        });
    }
    segments.push(PathSegment::Close);
    Arc::new(SvgPath::from_segments(&segments).expect("a polygon"))
}

fn ring_stroke(width: f32, dashes: Option<&[f32]>) -> Arc<StrokeStyle> {
    Arc::new(StrokeStyle {
        width,
        cap: swb_style::StrokeLinecap::Butt,
        join: swb_style::StrokeLinejoin::Miter,
        miter_limit: 4.0,
        dashes: dashes.map(Arc::from),
        dash_offset: 0.0,
    })
}

fn stroke_item(path: &Arc<SvgPath>, transform: Matrix, style: Arc<StrokeStyle>) -> DisplayItem {
    DisplayItem::StrokePath {
        path: Arc::clone(path),
        transform,
        paint: BLUE.into(),
        stroke: style,
        anti_alias: true,
    }
}

fn fill_item(path: &Arc<SvgPath>, rule: swb_style::FillRule) -> DisplayItem {
    DisplayItem::FillPath {
        path: Arc::clone(path),
        transform: Matrix::IDENTITY,
        paint: BLUE.into(),
        rule,
        anti_alias: true,
    }
}

/// A raster of the parts `(x0, y0, x1, y1)`, a full raster, and the
/// counts of the raster of parts. Asserts that the pixels in the parts are
/// the same.
fn both(items: &[DisplayItem], parts: &[(u32, u32, u32, u32)]) -> CullCounts {
    let list = DisplayList {
        items: items.to_vec(),
    };
    let params = RasterParams {
        scroll: Point::default(),
        viewport_scroll: Point::default(),
        scale: 1.0,
    };
    let mut fonts = FontContext::for_tests();
    let mut full = Pixmap::new(100, 100).unwrap();
    full.fill(tiny_skia::Color::WHITE);
    rasterize(&list, &mut full, params, &mut fonts, &NoImages);
    // The target outside the parts is garbage that must stay.
    let mut part = Pixmap::new(100, 100).unwrap();
    part.fill(tiny_skia::Color::from_rgba8(1, 2, 3, 255));
    let rects: Vec<PixelRect> = parts
        .iter()
        .map(|&(x0, y0, x1, y1)| PixelRect::from_edges(x0, y0, x1, y1))
        .collect();
    let before = cull_counts();
    rasterize_region(
        &list,
        &mut part,
        params,
        &rects,
        Some(WHITE),
        &mut fonts,
        &NoImages,
    );
    let after = cull_counts();
    for r in &rects {
        for y in r.y..r.bottom() {
            for x in r.x..r.x + r.width {
                assert_eq!(
                    part.pixel(x, y),
                    full.pixel(x, y),
                    "pixel ({x}, {y}) of the raster of parts"
                );
            }
        }
    }
    CullCounts {
        drawn: after.drawn - before.drawn,
        culled: after.culled - before.culled,
        layers_skipped: after.layers_skipped - before.layers_skipped,
    }
}

#[test]
fn a_ring_whose_hole_holds_the_region_is_skipped() {
    let ring = circle(40.0);
    let items = [stroke_item(&ring, Matrix::IDENTITY, ring_stroke(4.0, None))];
    let counts = both(&items, &[(40, 40, 60, 60)]);
    assert_eq!((counts.drawn, counts.culled), (0, 1));
}

#[test]
fn a_ring_that_crosses_the_region_draws() {
    let ring = circle(40.0);
    let items = [stroke_item(&ring, Matrix::IDENTITY, ring_stroke(4.0, None))];
    let counts = both(&items, &[(80, 40, 100, 60)]);
    assert_eq!((counts.drawn, counts.culled), (1, 0));
    // A region outside the ring and the hole: far from it.
    let counts = both(&items, &[(0, 0, 8, 8)]);
    assert_eq!((counts.drawn, counts.culled), (0, 1));
}

#[test]
fn a_wide_stroke_whose_band_covers_the_region_draws() {
    let ring = circle(40.0);
    // The band reaches from radius 0 to 80: the whole region is inside.
    let items = [stroke_item(
        &ring,
        Matrix::IDENTITY,
        ring_stroke(80.0, None),
    )];
    let counts = both(&items, &[(45, 45, 55, 55)]);
    assert_eq!((counts.drawn, counts.culled), (1, 0));
    // A band that stops short of the region: skipped.
    // (A miter join makes the reach four half-widths: use a round join.)
    let round = Arc::new(StrokeStyle {
        join: swb_style::StrokeLinejoin::Round,
        ..(*ring_stroke(40.0, None)).clone()
    });
    let items = [stroke_item(&ring, Matrix::IDENTITY, round)];
    let counts = both(&items, &[(48, 48, 52, 52)]);
    assert_eq!((counts.drawn, counts.culled), (0, 1));
}

#[test]
fn a_fill_that_covers_the_region_draws() {
    let disc = circle(40.0);
    let counts = both(
        &[fill_item(&disc, swb_style::FillRule::NonZero)],
        &[(45, 45, 55, 55)],
    );
    assert_eq!((counts.drawn, counts.culled), (1, 0));
    // A region outside the disc.
    let counts = both(
        &[fill_item(&disc, swb_style::FillRule::NonZero)],
        &[(0, 0, 8, 8)],
    );
    assert_eq!((counts.drawn, counts.culled), (0, 1));
}

#[test]
fn the_fill_rule_decides_a_hole() {
    // Two squares with one direction: the inner one is a hole for
    // even-odd, covered for non-zero.
    let square = |x0: f32, x1: f32| {
        [
            PathSegment::MoveTo(Point::new(x0, x0)),
            PathSegment::LineTo(Point::new(x1, x0)),
            PathSegment::LineTo(Point::new(x1, x1)),
            PathSegment::LineTo(Point::new(x0, x1)),
            PathSegment::Close,
        ]
    };
    let mut segments = square(10.0, 90.0).to_vec();
    segments.extend(square(30.0, 70.0));
    let path = Arc::new(SvgPath::from_segments(&segments).expect("two squares"));
    let parts = [(45, 45, 55, 55)];
    let even_odd = both(&[fill_item(&path, swb_style::FillRule::EvenOdd)], &parts);
    assert_eq!((even_odd.drawn, even_odd.culled), (0, 1));
    let non_zero = both(&[fill_item(&path, swb_style::FillRule::NonZero)], &parts);
    assert_eq!((non_zero.drawn, non_zero.culled), (1, 0));
}

#[test]
fn a_transform_with_a_non_uniform_scale_moves_the_outline() {
    // The ring of radius 20 around (50, 50) is stretched to an ellipse of
    // 40 x 20 half-axes around (50, 50) (the matrix keeps (50, 50) fixed).
    let ring = circle(20.0);
    let m = Matrix::new(2.0, 0.0, 0.0, 1.0, -50.0, 0.0);
    let items = [stroke_item(&ring, m, ring_stroke(2.0, None))];
    // Inside the ellipse's hole, but outside the circle's reach in x.
    let hole = both(&items, &[(55, 48, 65, 52)]);
    assert_eq!((hole.drawn, hole.culled), (0, 1));
    // On the ellipse's side (x = 90).
    let side = both(&items, &[(86, 47, 96, 53)]);
    assert_eq!((side.drawn, side.culled), (1, 0));
    // In the corner of the ellipse's bounding box: far from the outline
    // (the ellipse's leftmost point is (10, 50)), inside the bounds.
    let corner = both(&items, &[(4, 27, 9, 31)]);
    assert_eq!((corner.drawn, corner.culled), (0, 1));
    // The top edge (y = 30) draws.
    let top = both(&items, &[(45, 26, 55, 34)]);
    assert_eq!((top.drawn, top.culled), (1, 0));
}

#[test]
fn a_miter_tip_under_a_shear_draws() {
    // A narrow V with a miter join (limit 20): the tip reaches almost 20
    // half-widths past the vertex. The shear (1, 0, 1, 1) stretches the
    // tip's direction by 1.6, more than the larger column norm of the
    // matrix (1.41): the reach of the stroke must use the largest stretch,
    // or the part at the tip is skipped (review of M17 step 4c).
    let (half, limit, length) = (3.0f32, 20.0f32, 60.0f32);
    let spread = (1.0f32 / (limit - 1.0)).asin();
    let direction = (0.5257f32, 0.8507f32);
    let turn = |a: f32| {
        (
            direction.0 * a.cos() - direction.1 * a.sin(),
            direction.0 * a.sin() + direction.1 * a.cos(),
        )
    };
    let vertex = Point::new(0.0, 5.0);
    let (da, db) = (turn(spread), turn(-spread));
    let a = Point::new(vertex.x - length * da.0, vertex.y - length * da.1);
    let b = Point::new(vertex.x - length * db.0, vertex.y - length * db.1);
    let path = Arc::new(
        SvgPath::from_segments(&[
            PathSegment::MoveTo(a),
            PathSegment::LineTo(vertex),
            PathSegment::LineTo(b),
        ])
        .expect("three points make a path"),
    );
    let style = Arc::new(StrokeStyle {
        width: 2.0 * half,
        cap: swb_style::StrokeLinecap::Butt,
        join: swb_style::StrokeLinejoin::Miter,
        miter_limit: limit,
        dashes: None,
        dash_offset: 0.0,
    });
    let shear = Matrix::new(1.0, 0.0, 1.0, 1.0, 0.0, 0.0);
    let items = [stroke_item(&path, shear, style)];
    let tip = both(&items, &[(80, 50, 92, 58)]);
    assert_eq!((tip.drawn, tip.culled), (1, 0));
}

#[test]
fn a_dashed_ring_is_skipped_or_drawn_like_a_solid_one() {
    let ring = circle(40.0);
    let items = [stroke_item(
        &ring,
        Matrix::IDENTITY,
        ring_stroke(4.0, Some(&[10.0, 6.0])),
    )];
    let hole = both(&items, &[(40, 40, 60, 60)]);
    assert_eq!((hole.drawn, hole.culled), (0, 1));
    let crossing = both(&items, &[(80, 40, 100, 60)]);
    assert_eq!((crossing.drawn, crossing.culled), (1, 0));
}

fn push_opacity() -> DisplayItem {
    DisplayItem::PushOpacity {
        opacity: 0.5,
        blend: MixBlendMode::Normal,
        bounds: Rect::new(0.0, 0.0, 100.0, 100.0),
        fixed_bounds: None,
        escapes_clips: false,
    }
}

#[test]
fn an_opacity_layer_whose_shapes_are_skipped_is_skipped() {
    let ring = circle(40.0);
    let items = [
        fill_item(&ring, swb_style::FillRule::NonZero),
        push_opacity(),
        stroke_item(&ring, Matrix::IDENTITY, ring_stroke(4.0, None)),
        stroke_item(&circle(30.0), Matrix::IDENTITY, ring_stroke(4.0, None)),
        DisplayItem::PopOpacity,
    ];
    // The region is inside the disc and in the holes of both rings.
    let hole = both(&items, &[(45, 45, 55, 55)]);
    assert_eq!(hole.layers_skipped, 1);
    assert_eq!((hole.drawn, hole.culled), (1, 2));
    // The region crosses the outer ring: the layer is composited.
    let crossing = both(&items, &[(92, 45, 98, 55)]);
    assert_eq!(crossing.layers_skipped, 0);
    // The disc and the outer ring draw; the inner ring is too far from
    // the region to matter.
    assert_eq!(crossing.drawn, 2);
}

#[test]
fn a_path_past_the_segment_limit_draws() {
    let items = |n| {
        [stroke_item(
            &polygon(40.0, n),
            Matrix::IDENTITY,
            ring_stroke(2.0, None),
        )]
    };
    let hole = [(45, 45, 55, 55)];
    let few = both(&items(200), &hole);
    assert_eq!((few.drawn, few.culled), (0, 1));
    let many = both(&items(cull::MAX_SEGMENTS + 100), &hole);
    assert_eq!((many.drawn, many.culled), (1, 0));
}

/// A large scaled image: a raster of parts gives the pixels of a full raster, without a
/// clip, under a clip of whole pixels and under one that cuts pixels.
#[test]
fn a_large_image_in_parts_equals_the_full_raster() {
    an_image_in_parts_equals_the_full_raster();
}

/// The same with the image bands of `raster/parallel.rs` on (`IMAGE_BANDS` is off on
/// Linux; the switch keeps its code from rotting there, ADR 0068).
#[test]
fn a_large_image_in_parts_equals_the_full_raster_with_bands() {
    TEST_BANDS.with(|b| b.set(true));
    an_image_in_parts_equals_the_full_raster();
    TEST_BANDS.with(|b| b.set(false));
}

fn an_image_in_parts_equals_the_full_raster() {
    let images = OneImage(DecodedImage::from_pixmap(noise(97, 61)), None);
    let rect = Rect::new(7.0, 5.0, 700.0, 450.0);
    let image = DisplayItem::Image {
        image: ImageRef::Url("x".into()),
        rect,
        tile: rect,
        clip: rect,
        pixelated: false,
        snapped: true,
    };
    let clips = [
        None,
        Some(Rect::new(20.0, 30.0, 500.0, 300.0)),
        Some(Rect::new(20.4, 30.6, 500.5, 300.5)),
    ];
    let params = RasterParams {
        scroll: Point::default(),
        viewport_scroll: Point::default(),
        scale: 1.0,
    };
    let mut fonts = FontContext::for_tests();
    for clip in clips {
        let mut items = vec![image.clone()];
        if let Some(clip) = clip {
            items.insert(0, DisplayItem::PushClip(clip));
            items.push(DisplayItem::PopClip);
        }
        let list = DisplayList { items };
        let mut full = Pixmap::new(720, 460).unwrap();
        full.fill(tiny_skia::Color::WHITE);
        rasterize(&list, &mut full, params, &mut fonts, &images);
        let mut part = Pixmap::new(720, 460).unwrap();
        let rects = [
            PixelRect::from_edges(0, 17, 720, 41),
            PixelRect::from_edges(33, 190, 140, 333),
        ];
        rasterize_region(
            &list,
            &mut part,
            params,
            &rects,
            Some(WHITE),
            &mut fonts,
            &images,
        );
        for r in &rects {
            for y in r.y..r.bottom() {
                for x in r.x..r.x + r.width {
                    assert_eq!(part.pixel(x, y), full.pixel(x, y), "({x}, {y}) {clip:?}");
                }
            }
        }
    }
}
