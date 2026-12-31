//! Scrolled frames of random display lists: the raster of the old list
//! with its pixels moved and the damage of the scroll drawn into it must
//! equal a full raster of the new list at the new offset, byte for byte.
//! The lists are those of `random_pairs.rs`, with text, borders, gradients
//! and paths, and with fixed and sticky groups added; every third pair also
//! changes items. The offsets are whole device px at the scales 1, 1.1,
//! 1.25, 1.5 and 2, as the engine keeps them.

use std::sync::Arc;

use swb_layout::svg::SvgPath;
use swb_layout::{GroupTransform, PositionedGlyph, Size, StickyConstraints};
use swb_style::{
    BorderStyle, Color, FillRule, GradientItem, LengthPercentage, LinearGradient, RadialGradient,
    Rgba,
};
use swb_text::{FamilyName, FontContext, FontQuery, GenericFamily, ShapeOptions};

use super::super::random_pairs::{NoImages, PAGE, Rng, finished, full, generate, group, mutate};
use super::super::{backdrop_boxes, media_keys};
use super::*;
use crate::raster::rasterize_region;

fn at(scroll: Point, scale: f32) -> RasterParams {
    RasterParams {
        scroll,
        viewport_scroll: scroll,
        scale,
    }
}

/// A fixed or sticky group around `items`.
fn stuck(r: &mut Rng, items: Vec<DisplayItem>) -> Vec<DisplayItem> {
    let fixed = r.below(2) == 0;
    let transform = if fixed {
        GroupTransform::Fixed
    } else {
        GroupTransform::Sticky(Arc::new(StickyConstraints {
            rect: Rect::new(0.0, r.f(0.0, 60.0), 60.0, 20.0),
            limit: Rect::new(0.0, 0.0, 160.0, 140.0),
            insets: [Some(0.0), None, None, None],
            scrollport: None,
            viewport: Size::new(PAGE.0, PAGE.1),
            shift_box: None,
            shift_containing_block: None,
        }))
    };
    let mut out = Vec::new();
    if fixed {
        out.push(DisplayItem::PushViewportClip);
    }
    out.push(DisplayItem::PushTransform {
        transform,
        bounds: Rect::default(),
        hit_bounds: Rect::default(),
        fixed_bounds: None,
        composited: false,
    });
    out.extend(items);
    out.push(DisplayItem::PopTransform);
    if fixed {
        out.push(DisplayItem::PopClip);
    }
    out
}

fn color(r: &mut Rng) -> Rgba {
    let a = if r.below(3) == 0 { 140 } else { 255 };
    Rgba::new(
        r.below(256) as u8,
        r.below(256) as u8,
        r.below(256) as u8,
        a,
    )
}

fn rect(r: &mut Rng) -> Rect {
    Rect::new(
        r.f(-10.0, 140.0),
        r.f(-10.0, 100.0),
        r.f(4.0, 60.0),
        r.f(4.0, 50.0),
    )
}

/// A random drawing of the kinds that `random_pairs.rs` lacks: text,
/// borders, linear and radial gradients (some tiled), filled paths.
fn rich(r: &mut Rng, fonts: &mut FontContext) -> DisplayItem {
    match r.below(5) {
        0 => text_item(r, fonts),
        1 => border_item(r),
        2 => linear_item(r),
        3 => radial_item(r),
        _ => path_item(r),
    }
}

/// A random run of text.
fn text_item(r: &mut Rng, fonts: &mut FontContext) -> DisplayItem {
    let families = [FamilyName::Generic(GenericFamily::SansSerif)];
    let font = fonts.select(&FontQuery::new(&families));
    let size = r.f(8.0, 30.0);
    let run = fonts.shape(font, size, "Scroll 0123 xg", &ShapeOptions::default());
    let mut pen = 0.0;
    let glyphs: Vec<PositionedGlyph> = run
        .glyphs
        .iter()
        .map(|g| {
            let at = PositionedGlyph {
                id: g.glyph,
                x: pen + g.x_offset,
                y: g.y_offset,
            };
            pen += g.x_advance;
            at
        })
        .collect();
    DisplayItem::Text {
        origin: Point::new(r.f(-20.0, 140.0), r.f(-10.0, 120.0)),
        font,
        size,
        glyphs: Arc::from(glyphs),
        color: color(r),
        smoothing: swb_text::Smoothing::default(),
    }
}

/// A random border, as a layout makes it.
fn border_item(r: &mut Rng) -> DisplayItem {
    let styles = [
        BorderStyle::Solid,
        BorderStyle::Dashed,
        BorderStyle::Dotted,
        BorderStyle::Double,
        BorderStyle::Groove,
    ];
    let style = styles[r.below(styles.len())];
    let mixed = r.below(3) == 0;
    let area = rect(r);
    // As in a layout: the widths fit into the box, and the builder
    // clamps the radii to half the box.
    let (most_x, most_y) = (area.width / 2.0, area.height / 2.0);
    let radius = if r.below(2) == 0 { r.f(0.0, 12.0) } else { 0.0 };
    let radius = radius.min(most_x).min(most_y);
    let mut width = |most: f32| r.f(0.5, 6.0).min(most);
    let widths = [width(most_y), width(most_x), width(most_y), width(most_x)];
    DisplayItem::Border {
        rect: area,
        widths,
        colors: if mixed {
            [color(r), color(r), color(r), color(r)]
        } else {
            [color(r); 4]
        },
        styles: if mixed {
            [style, BorderStyle::Solid, style, BorderStyle::Solid]
        } else {
            [style; 4]
        },
        radii: [(radius, radius); 4],
    }
}

/// A random linear gradient, tiled or not.
fn linear_item(r: &mut Rng) -> DisplayItem {
    let area = rect(r);
    let tile = if r.below(3) == 0 {
        Rect::new(area.x, area.y, r.f(3.0, 15.0), r.f(3.0, 15.0))
    } else {
        area
    };
    let hard = r.below(3) == 0;
    let at = |v: f32| Some(LengthPercentage::Percent(v));
    let stops = vec![
        (Color::Rgba(color(r)), at(0.0)),
        (Color::Rgba(color(r)), at(0.5)),
        (Color::Rgba(color(r)), if hard { at(0.5) } else { at(1.0) }),
    ];
    DisplayItem::LinearGradient {
        rect: area,
        tile,
        clip: area,
        gradient: Arc::new(LinearGradient {
            direction: swb_style::GradientDirection::Angle(
                [180.0, 90.0, r.f(0.0, 360.0)][r.below(3)],
            ),
            prefixed: false,
            interpolation: None,
            stops,
            hints: Vec::new(),
            repeating: r.below(5) == 0,
        }),
        current_color: Rgba::BLACK,
    }
}

/// A random radial gradient, tiled or not.
fn radial_item(r: &mut Rng) -> DisplayItem {
    let area = rect(r);
    let tile = if r.below(3) == 0 {
        Rect::new(area.x, area.y, r.f(3.0, 15.0), r.f(3.0, 15.0))
    } else {
        area
    };
    let at = |v: f32| Some(LengthPercentage::Percent(v));
    DisplayItem::RadialGradient {
        rect: area,
        tile,
        clip: area,
        gradient: Arc::new(RadialGradient {
            shape: None,
            size: None,
            interpolation: None,
            position: None,
            items: vec![
                GradientItem::Stop(Color::Rgba(color(r)), at(0.3)),
                GradientItem::Stop(Color::Rgba(color(r)), at(0.8)),
            ],
            repeating: false,
        }),
        current_color: Rgba::BLACK,
    }
}

/// A random filled path with a scale and a translation.
fn path_item(r: &mut Rng) -> DisplayItem {
    let mut p = |lo: f32, hi: f32| Point::new(r.f(lo, hi), r.f(lo, hi));
    let segments = [
        PathSegment::MoveTo(p(0.0, 30.0)),
        PathSegment::CubicTo(p(0.0, 30.0), p(0.0, 30.0), p(0.0, 30.0)),
        PathSegment::QuadTo(p(0.0, 30.0), p(0.0, 30.0)),
        PathSegment::Close,
    ];
    let Some(path) = SvgPath::from_segments(&segments) else {
        return DisplayItem::Rect {
            rect: rect(r),
            radii: [(0.0, 0.0); 4],
            color: color(r),
        };
    };
    let scale = r.f(0.5, 2.5);
    let transform = Matrix::new(scale, 0.0, 0.0, scale, r.f(-10.0, 130.0), r.f(-10.0, 100.0));
    DisplayItem::FillPath {
        path: Arc::new(path),
        transform,
        paint: color(r).into(),
        rule: FillRule::NonZero,
        anti_alias: true,
    }
}

/// For a failure: the groups of `list` and the items whose bounds (at the
/// offset `to` and `scale`, without the groups' transforms) are near the
/// device pixel `at`, one per line.
fn near_items(list: &DisplayList, (to, scale): (Point, f32), at: Option<(usize, usize)>) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let Some((x, y)) = at else {
        return out;
    };
    let pixel = Point::new(x as f32, y as f32);
    for item in &list.items {
        let near = item.bounds().is_some_and(|b| {
            let device = Rect::new(
                (b.x - to.x) * scale,
                (b.y - to.y) * scale,
                b.width * scale,
                b.height * scale,
            );
            device.outset(3.0).contains(pixel)
        });
        if near || super::super::opens(item) || super::super::is_pop(item) {
            let _ = write!(out, "\n    {item:?}");
        }
    }
    out
}

/// What the scrolled frame differs in from a full raster.
#[derive(Default, Debug)]
struct Difference {
    /// The pixels that differ, those by more than two levels, and the largest
    /// difference of a channel.
    pixels: usize,
    beyond: usize,
    largest: u8,
    /// The first pixel that differs.
    first: Option<(usize, usize)>,
    /// True if the full raster has a pixel that is not white: the scroll
    /// showed content.
    inked: bool,
}

/// Draws `old` at `from`, scrolls to `to` with `new`, and compares with a
/// full raster. Returns the difference and the share of the pixels that
/// were drawn.
fn scrolled(
    old: &DisplayList,
    new: &DisplayList,
    (from, to): (Point, Point),
    scale: f32,
    fonts: &mut FontContext,
) -> Option<(Difference, f64)> {
    let size = ((PAGE.0 * scale) as u32, (PAGE.1 * scale) as u32);
    let (from, to) = (at(from, scale), at(to, scale));
    let shift = Shift::between(from, to)?;
    let mut kept = full(old, fonts, size, from);
    let (old_keys, new_keys) = (media_keys(old, &NoImages), media_keys(new, &NoImages));
    let (old, side) = (
        Side {
            list: old,
            keys: &old_keys,
        },
        Side {
            list: new,
            keys: &new_keys,
        },
    );
    // The whole walk, to test the predicates also where the damage covers
    // most of the target; the walk that stops early must then give a full
    // raster.
    let found = walk_scrolled(old, side, (from, to), (shift, size), (&NoImages, false));
    assert!(!found.full, "the groups nest");
    let boxes = backdrop_boxes(new, &new_keys, to);
    let stopped = scroll_damage(old, side, (from, to), (shift, size), &NoImages);
    if stopped.full {
        let merged = merge_scroll_damage(&found.rects, &boxes, shift, size);
        assert_eq!(merged, Damage::Full, "the walk stopped early");
    } else {
        assert_eq!(stopped.rects, found.rects, "a walk to the end");
    }
    let parts = scroll_parts(&found.rects, &boxes, shift, size)?;
    shift.apply(&mut kept);
    let white = Some(Rgba::WHITE);
    rasterize_region(new, &mut kept, to, &parts, white, fonts, &NoImages);
    let want = full(new, fonts, size, to);
    let mut difference = Difference::default();
    for (i, (a, b)) in kept.data().chunks(4).zip(want.data().chunks(4)).enumerate() {
        let largest = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max();
        let largest = largest.unwrap_or(0);
        if largest > 0 && difference.first.is_none() {
            difference.first = Some((i % size.0 as usize, i / size.0 as usize));
        }
        difference.inked |= b != [255; 4];
        difference.pixels += usize::from(largest > 0);
        difference.beyond += usize::from(largest > 2);
        difference.largest = difference.largest.max(largest);
    }
    let drawn: u64 = parts.iter().map(PixelRect::area).sum();
    let share = drawn as f64 / (f64::from(size.0) * f64::from(size.1));
    Some((difference, share))
}

/// The scales of the random scrolls: the scale 1.1 has offsets whose
/// products with it are not exact in `f32`.
const SCALES: [f32; 5] = [1.0, 1.1, 1.25, 1.5, 2.0];

/// The base offsets of the random scrolls, device px: the first value and
/// the number of values. Near the top, across 256 (a power of two and the
/// band of linear gradients, `SHADER_BAND`) and across 4096 (where the
/// step of `f32` grows).
const BASES: [(usize, usize); 3] = [(0, 1), (240, 50), (4070, 50)];

/// `items` moved by `by` (CSS px), as a layout of a page that starts
/// lower makes them; the content of fixed groups stays where it is.
fn translated(items: &[DisplayItem], by: Point) -> Vec<DisplayItem> {
    let point = |p: Point| Point::new(p.x + by.x, p.y + by.y);
    let matrix = |m: Matrix| Matrix::new(m.a, m.b, m.c, m.d, m.e + by.x, m.f + by.y);
    // One entry per open transform group: true for a fixed one.
    let mut groups: Vec<bool> = Vec::new();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let fixed = groups.iter().any(|f| *f);
        let mut item = item.clone();
        match &mut item {
            DisplayItem::PushTransform { transform, .. } => {
                groups.push(matches!(transform, GroupTransform::Fixed));
                match transform {
                    GroupTransform::Matrix(m) if !fixed => *m = matrix(*m),
                    GroupTransform::Sticky(c) if !fixed => {
                        let c = Arc::make_mut(c);
                        c.rect = c.rect.translate(by);
                        c.limit = c.limit.translate(by);
                    }
                    _ => {}
                }
            }
            DisplayItem::PopTransform => {
                groups.pop();
            }
            _ if fixed => {}
            DisplayItem::Rect { rect, .. }
            | DisplayItem::Border { rect, .. }
            | DisplayItem::HitRegion { rect, .. }
            | DisplayItem::BackdropFilter { rect, .. }
            | DisplayItem::PushClip(rect) => *rect = rect.translate(by),
            DisplayItem::LinearGradient {
                rect, tile, clip, ..
            }
            | DisplayItem::RadialGradient {
                rect, tile, clip, ..
            } => {
                for r in [rect, tile, clip] {
                    *r = r.translate(by);
                }
            }
            DisplayItem::Text { origin, .. } => *origin = point(*origin),
            DisplayItem::Polyline { points, .. } => {
                *points = points.iter().map(|p| point(*p)).collect();
            }
            DisplayItem::FillPath { transform, .. } => *transform = matrix(*transform),
            _ => {}
        }
        out.push(item);
    }
    out
}

/// A scroll offset of `device` whole device px at `scale`, as the engine
/// snaps it (`snap_scroll_offset_scaled`).
fn device_offset(device: usize, scale: f32) -> f32 {
    device as f32 / scale
}

#[test]
fn random_scrolls_render_like_a_full_raster() {
    let mut fonts = FontContext::for_tests();
    // `SCROLL_CASES=N` and `SCROLL_SEED=S` run other cases.
    let number = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let cases = number("SCROLL_CASES").unwrap_or(2500) as usize;
    let mut rng = Rng(number("SCROLL_SEED").unwrap_or(0x5ca1_ab1e_0000_0001));
    let mut failures = Vec::new();
    let (mut kept, mut shares, mut runs) = (0, 0.0, 0);
    // The scrolls of each base offset, and those that showed content.
    let mut bases = [(0, 0); BASES.len()];
    for case in 0..cases {
        let scale = SCALES[case % SCALES.len()];
        let mut items = Vec::new();
        for _ in 0..=rng.below(3) {
            let mut part = Vec::new();
            let n = 1 + rng.below(3);
            generate(&mut rng, &mut part, 0, n);
            for _ in 0..rng.below(4) {
                let at = rng.below(part.len() + 1);
                part.insert(at, rich(&mut rng, &mut fonts));
            }
            if rng.below(3) == 0 {
                part = stuck(&mut rng, part);
                if rng.below(3) == 0 {
                    let (start, end) = group(&mut rng);
                    part.insert(0, start);
                    part.push(end);
                }
            }
            items.extend(part);
        }
        let mut changed = items.clone();
        if rng.below(3) == 0 {
            mutate(&mut rng, &mut changed);
        }
        // The page starts at a base offset (whole device px): near the top,
        // across the band of 256 rows of linear gradients and the power of
        // two 256, or across 4096. The items move with it.
        let base = BASES[(case / SCALES.len()) % BASES.len()];
        let mut base = || base.0 + rng.below(base.1);
        let base = (base(), base());
        let by = Point::new(device_offset(base.0, scale), device_offset(base.1, scale));
        let (old, new) = (
            finished(&translated(&items, by)),
            finished(&translated(&changed, by)),
        );
        // Offsets on the device grid of the scale, as the engine keeps them.
        let mut offset = |from: usize, range: usize| device_offset(from + rng.below(range), scale);
        let from = Point::new(offset(base.0, 16), offset(base.1, 60));
        let to = match case % 5 {
            0 => Point::new(offset(base.0, 16), from.y),
            1 => Point::new(offset(base.0, 16), offset(base.1, 60)),
            _ => Point::new(from.x, offset(base.1, 60)),
        };
        if number("SCROLL_ONLY").is_some_and(|only| only as usize != case) {
            continue;
        }
        if number("SCROLL_ONLY").is_some() {
            for (i, it) in new.items.iter().enumerate() {
                eprintln!("NEW {i} {it:?}");
            }
        }
        let Some((d, share)) = scrolled(&old, &new, (from, to), scale, &mut fonts) else {
            continue;
        };
        runs += 1;
        let tally = &mut bases[(case / SCALES.len()) % BASES.len()];
        *tally = (tally.0 + 1, tally.1 + usize::from(d.inked));
        shares += share;
        kept += usize::from(share < 0.6);
        if d.pixels > 0 {
            let near = near_items(&new, (to, scale), d.first);
            failures.push(format!(
                "case {case} scale {scale} {from:?} to {to:?}: {d:?}{near}"
            ));
        }
    }
    let summary = format!(
        "{runs} scrolls, {kept} with less than 60 % drawn (mean {:.0} %), {} not exact",
        100.0 * shares / runs as f64,
        failures.len()
    );
    failures.truncate(40);
    assert!(failures.is_empty(), "{summary}\n{}", failures.join("\n"));
    assert!(runs * 100 > cases * 96 && kept > runs / 2, "{summary}");
    for (base, (scrolls, inked)) in BASES.iter().zip(bases) {
        assert!(
            inked * 10 > scrolls * 9,
            "base {base:?}: {inked} of {scrolls} show content"
        );
    }
}

#[test]
fn a_shift_moves_the_pixels() {
    let size = (7, 5);
    let value = |x: u32, y: u32| (x + 10 * y + 1) as u8;
    for (dx, dy) in [
        (0, 2),
        (0, -2),
        (3, 0),
        (-3, 0),
        (2, 1),
        (-2, 4),
        (1, -3),
        (-6, -4),
    ] {
        let mut target = Pixmap::new(size.0, size.1).expect("a target");
        for (i, pixel) in target.data_mut().chunks_mut(4).enumerate() {
            let i = i as u32;
            pixel.fill(value(i % size.0, i / size.0));
        }
        let shift = Shift { dx, dy };
        shift.apply(&mut target);
        let exposed = shift.exposed(size);
        for (i, pixel) in target.data().chunks(4).enumerate() {
            let (x, y) = (i as u32 % size.0, i as u32 / size.0);
            let from = (x.checked_add_signed(dx), y.checked_add_signed(dy));
            let inside = |v: Option<u32>, end: u32| v.filter(|v| *v < end);
            let from = (inside(from.0, size.0), inside(from.1, size.1));
            let strip = exposed
                .iter()
                .any(|r| (r.x..r.right()).contains(&x) && (r.y..r.bottom()).contains(&y));
            if let (Some(sx), Some(sy)) = from {
                assert_eq!(pixel, [value(sx, sy); 4], "({x}, {y}) by {shift:?}");
                assert!(!strip, "({x}, {y}) by {shift:?}");
            } else {
                assert!(strip, "({x}, {y}) by {shift:?}");
            }
        }
    }
}

#[test]
fn a_shift_is_a_whole_number_of_device_px() {
    let shift = |from: f32, to: f32, scale: f32| {
        Shift::between(
            at(Point::new(0.0, from), scale),
            at(Point::new(0.0, to), scale),
        )
        .map(|s| s.dy)
    };
    assert_eq!(shift(100.0, 153.0, 2.0), Some(106));
    assert_eq!(shift(100.0, 53.0, 1.0), Some(-47));
    assert_eq!(shift(100.0, 104.0, 1.25), Some(5));
    assert_eq!(shift(100.0, 101.0, 1.25), None);
    assert_eq!(shift(100_000.0, 100_010.0, 1.1), Some(11));
    assert_eq!(shift(0.0, f32::INFINITY, 1.0), None);
    assert_eq!(shift(f32::NAN, 1.0, 1.0), None);
    let scaled = Shift::between(at(Point::default(), 1.0), at(Point::default(), 2.0));
    assert_eq!(scaled, None);
}

/// The cells that [`Covered`] counts lie inside the damage that
/// [`merge_scroll_damage`] sees, so a walk that stops early gives the full
/// raster that the whole walk would give.
#[test]
fn the_covered_cells_are_inside_the_damage() {
    let mut rng = Rng(0x0c0f_fee0_4321);
    let mut stopped = 0;
    for case in 0..400 {
        let size = (1 + rng.below(500) as u32, 1 + rng.below(400) as u32);
        let shift = match case % 3 {
            0 => Shift { dx: 0, dy: 0 },
            1 => Shift {
                dx: 0,
                dy: rng.below(61) as i32 - 30,
            },
            _ => Shift {
                dx: rng.below(41) as i32 - 20,
                dy: rng.below(41) as i32 - 20,
            },
        };
        let (w, h) = (size.0 as f32, size.1 as f32);
        let rects: Vec<Rect> = (0..rng.below(10))
            .map(|_| {
                Rect::new(
                    rng.f(-0.3 * w, w),
                    rng.f(-0.3 * h, h),
                    rng.f(0.0, 1.2 * w),
                    rng.f(0.0, 1.2 * h),
                )
            })
            .collect();
        let strips = shift_strips(shift, size);
        let mut covered = Covered::new(size, &strips);
        for r in &rects {
            covered.add(r);
        }
        // The pixels of the damage: the rectangles as whole pixels, and the
        // exposed strips.
        let mut pixels = vec![false; size.0 as usize * size.1 as usize];
        let wholes = rects.iter().filter_map(|r| pixel_rect(*r, 1.0, size));
        for p in wholes.chain(strips.iter().copied()) {
            for y in p.y..p.bottom() {
                for x in p.x..p.right() {
                    pixels[(y * size.0 + x) as usize] = true;
                }
            }
        }
        // Every pixel that a covered cell touches is damage.
        let cell = (w / COVER_GRID as f32, h / COVER_GRID as f32);
        for (i, _) in covered.cells.iter().enumerate().filter(|(_, c)| **c) {
            let (column, row) = ((i % COVER_GRID) as f32, (i / COVER_GRID) as f32);
            let (x0, y0) = ((column * cell.0) as u32, (row * cell.1) as u32);
            let (x1, y1) = (
                ((column + 1.0) * cell.0).ceil(),
                ((row + 1.0) * cell.1).ceil(),
            );
            for y in y0..y1 as u32 {
                for x in x0..x1 as u32 {
                    let inside = pixels.get((y * size.0 + x) as usize) == Some(&true);
                    assert!(
                        inside,
                        "case {case}: cell {i}, pixel ({x}, {y}) of {size:?}"
                    );
                }
            }
        }
        if covered.enough() {
            stopped += 1;
            let merged = merge_scroll_damage(&rects, &[], shift, size);
            assert_eq!(merged, Damage::Full, "case {case}");
        }
    }
    assert!((40..360).contains(&stopped), "{stopped} of 400 enough");
    // Exactly three quarters is not more than three quarters.
    let mut covered = Covered::new((640, 480), &[]);
    covered.add(&Rect::new(0.0, 0.0, 640.0, 360.0));
    assert!(!covered.enough());
    covered.add(&Rect::new(0.0, 359.0, 20.0, 17.0));
    assert!(covered.enough());
}

#[test]
fn the_parts_do_not_overlap() {
    let mut rng = Rng(0xfeed_f00d_1234);
    for _ in 0..500 {
        let rects: Vec<PixelRect> = (0..=rng.below(12))
            .map(|_| {
                let (x, y) = (rng.below(30) as u32, rng.below(30) as u32);
                let (w, h) = (1 + rng.below(12) as u32, 1 + rng.below(12) as u32);
                PixelRect::from_edges(x, y, x + w, y + h)
            })
            .collect();
        let parts = disjoint(&rects);
        let holds = |rects: &[PixelRect], x: u32, y: u32| {
            rects
                .iter()
                .filter(|r| (r.x..r.right()).contains(&x) && (r.y..r.bottom()).contains(&y))
                .count()
        };
        for y in 0..45 {
            for x in 0..45 {
                let want = usize::from(holds(&rects, x, y) > 0);
                assert_eq!(holds(&parts, x, y), want, "({x}, {y}) of {rects:?}");
            }
        }
    }
}

/// A header over the page and a sidebar beside it: the damage is the header
/// at both places, the sidebar and the strip, not their bounding box.
#[test]
fn a_sidebar_and_the_strip_stay_apart() {
    let rects = [
        Rect::new(0.0, 0.0, 1000.0, 50.0),
        Rect::new(0.0, -100.0, 1000.0, 50.0),
        Rect::new(0.0, 50.0, 100.0, 750.0),
    ];
    let damage = merge_scroll_damage(&rects, &[], Shift { dx: 0, dy: 100 }, (1000, 800));
    let Damage::Rects(parts) = damage else {
        panic!("{damage:?}");
    };
    let area: u64 = parts.iter().map(PixelRect::area).sum();
    assert_eq!(area, 1000 * 51 + 101 * 649 + 1000 * 100, "{parts:?}");
}

#[test]
fn a_scroll_by_more_than_the_viewport_is_a_full_raster() {
    let all = merge_scroll_damage(&[], &[], Shift { dx: 0, dy: 800 }, (1000, 800));
    assert_eq!(all, Damage::Full);
    let most = merge_scroll_damage(&[], &[], Shift { dx: 0, dy: -700 }, (1000, 800));
    assert_eq!(most, Damage::Full);
    let nan = [Rect::new(f32::NAN, 0.0, 1.0, 1.0)];
    let broken = merge_scroll_damage(&nan, &[], Shift { dx: 0, dy: 10 }, (1000, 800));
    assert_eq!(broken, Damage::Full);
}

/// More parts than [`MAX_SCROLL_RECTS`] become bounding boxes, and one of them can
/// reach a backdrop filter's box that no part touched: it must hold all of it.
#[test]
fn bounding_boxes_hold_the_backdrop_boxes_that_they_reach() {
    let size = (400, 400);
    let mut rng = Rng(0x5ca1_ab1e_0000_0002);
    for case in 0..100 {
        let card = Rect::new(rng.f(40.0, 300.0), rng.f(40.0, 300.0), 60.0, 60.0);
        let around = Rect::new(card.x - 6.0, card.y - 6.0, 72.0, 72.0);
        let dots: Vec<Rect> = (0..55)
            .map(|_| Rect::new(rng.f(0.0, 390.0), rng.f(0.0, 390.0), 4.0, 4.0))
            .filter(|dot| !around.contains(Point::new(dot.x, dot.y)))
            .collect();
        let Some(parts) = scroll_parts(&dots, &[card], Shift { dx: 0, dy: 4 }, size) else {
            continue;
        };
        assert!(parts.len() <= MAX_SCROLL_RECTS);
        let card = pixel_rect(card, 1.0, size).expect("inside");
        for part in parts.iter().filter(|part| overlaps(**part, card)) {
            assert!(contains(*part, card), "case {case}: {part:?} cuts {card:?}");
        }
    }
}

/// The pixels of `a` in `rows` equal those of `b` `n` rows higher.
fn moved_alike(a: &Pixmap, b: &Pixmap, rows: (u32, u32), n: u32) -> bool {
    (rows.0..rows.1.min(a.height()))
        .all(|y| (0..a.width()).all(|x| a.pixel(x, y) == b.pixel(x, y - n)))
}

/// What the module documentation says of tiny-skia, measured as a black
/// box (ADR 0075), so that an update that changes it fails here: a path in
/// its own coordinates, filled or stroked with a scale and a translation
/// whose translations at two offsets differ by exactly n device px, gives
/// the same pixels moved by n when all its coordinates stay in one binade.
#[test]
fn tiny_skia_moves_paths_in_one_binade_exactly() {
    let mut rng = Rng(0x7e57_0001);
    let (width, height) = (110, 1100);
    let mut checked = 0;
    for case in 0..600 {
        let s = [1.25, 1.1, 1.5, 2.0, 1.0][case % 5];
        let mut point = || (rng.f(5.0, 80.0), rng.f(0.0, 40.0));
        let points = [point(), point(), point(), point()];
        let mut pb = tiny_skia::PathBuilder::new();
        pb.move_to(points[0].0, points[0].1);
        pb.cubic_to(
            points[1].0,
            points[1].1,
            points[2].0,
            points[2].1,
            points[3].0,
            points[3].1,
        );
        let stroked = case % 2 == 1;
        if !stroked {
            pb.close();
        }
        let path = pb.finish().expect("a path");
        // The page position of the path's origin, and the offsets.
        let fixed = rng.f(0.0, 30000.0) * s;
        let first = (fixed - rng.f(100.0, 1000.0)).floor();
        let n = 1.0 + rng.below(200) as f32;
        let render = |offset: f32| {
            let t = tiny_skia::Transform::from_row(s, 0.0, 0.0, s, 3.0, fixed - offset);
            let mut pixmap = Pixmap::new(width, height).expect("a pixmap");
            let mut paint = tiny_skia::Paint::default();
            paint.set_color_rgba8(20, 40, 200, 255);
            if stroked {
                let stroke = tiny_skia::Stroke {
                    width: 2.5,
                    ..tiny_skia::Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, t, None);
            } else {
                pixmap.fill_path(&path, &paint, tiny_skia::FillRule::Winding, t, None);
            }
            pixmap
        };
        let (low, high) = (fixed - first - 8.0, fixed - first + 40.0 * s + 8.0);
        let one_binade = low - n >= 1.0 && (low - n).log2().floor() == high.log2().floor();
        if !one_binade || high >= height as f32 {
            continue;
        }
        checked += 1;
        let (a, b) = (render(first), render(first + n));
        assert!(
            moved_alike(&a, &b, (low as u32, high as u32), n as u32),
            "case {case}"
        );
    }
    assert!(checked > 100, "{checked} cases");
}

/// As above for images: a pattern drawn with bilinear filtering at a scale
/// of a power of two, at translations exactly n px apart, gives the same
/// pixels moved by n.
#[test]
fn tiny_skia_moves_images_scaled_by_powers_of_two_exactly() {
    let mut image = Pixmap::new(37, 23).expect("an image");
    for (i, p) in image.data_mut().chunks_mut(4).enumerate() {
        let v = (i * 37 % 251) as u8;
        p.copy_from_slice(&[v, v / 2, 255 - v, 255]);
    }
    let mut rng = Rng(0x7e57_0002);
    for case in 0..300 {
        let scale = [1.0, 2.0, 4.0][case % 3];
        let y = rng.f(100.0, 900.0).floor() + [0.0, 0.25, 0.5][case % 3];
        let n = 1.0 + rng.below(90) as f32;
        let render = |y: f32| {
            let mut pixmap = Pixmap::new(170, 1100).expect("a pixmap");
            let paint = tiny_skia::Paint {
                shader: tiny_skia::Pattern::new(
                    image.as_ref(),
                    tiny_skia::SpreadMode::Pad,
                    tiny_skia::FilterQuality::Bilinear,
                    1.0,
                    tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, 4.0, y),
                ),
                ..tiny_skia::Paint::default()
            };
            let area = tiny_skia::Rect::from_xywh(4.0, y.floor(), 37.0 * scale, 23.0 * scale)
                .expect("an area");
            pixmap.fill_rect(area, &paint, tiny_skia::Transform::identity(), None);
            pixmap
        };
        let rows = (y as u32, (y + 23.0 * scale + 2.0) as u32);
        assert!(
            moved_alike(&render(y), &render(y - n), rows, n as u32),
            "case {case}"
        );
    }
}
