//! Scrolled frames of random display lists: the raster of the old list
//! with its pixels moved and the damage of the scroll drawn into it must
//! equal a full raster of the new list at the new offset, up to the
//! rounding of `f32` positions (see the module documentation). The lists are
//! those of `random_pairs.rs`, with fixed and sticky groups added; every
//! third pair also changes items.

use std::sync::Arc;

use swb_layout::{GroupTransform, Size, StickyConstraints};
use swb_style::Rgba;
use swb_text::FontContext;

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

/// What the scrolled frame differs in from a full raster.
#[derive(Default, Debug)]
struct Difference {
    /// The pixels that differ, those by more than two levels, and the largest
    /// difference of a channel.
    pixels: usize,
    beyond: usize,
    largest: u8,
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
    let found = scroll_damage(old, side, (from, to), shift, size);
    assert!(!found.full, "the groups nest");
    let boxes = backdrop_boxes(new, &new_keys, to);
    let parts = scroll_parts(&found.rects, &boxes, shift, size)?;
    shift.apply(&mut kept);
    let white = Some(Rgba::WHITE);
    rasterize_region(new, &mut kept, to, &parts, white, fonts, &NoImages);
    let want = full(new, fonts, size, to);
    let mut difference = Difference::default();
    for (a, b) in kept.data().chunks(4).zip(want.data().chunks(4)) {
        let largest = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max();
        let largest = largest.unwrap_or(0);
        difference.pixels += usize::from(largest > 0);
        difference.beyond += usize::from(largest > 2);
        difference.largest = difference.largest.max(largest);
    }
    let drawn: u64 = parts.iter().map(PixelRect::area).sum();
    let share = drawn as f64 / (f64::from(size.0) * f64::from(size.1));
    Some((difference, share))
}

#[test]
fn random_scrolls_render_like_a_full_raster() {
    let mut fonts = FontContext::for_tests();
    let mut rng = Rng(0x5ca1_ab1e_0000_0001);
    let mut failures = Vec::new();
    let (mut kept, mut inexact, mut shares, mut runs) = (0, 0, 0.0, 0);
    for case in 0..2000 {
        let scale = [1.0, 1.25, 1.5, 2.0][case % 4];
        let mut items = Vec::new();
        for _ in 0..=rng.below(3) {
            let mut part = Vec::new();
            let n = 1 + rng.below(3);
            generate(&mut rng, &mut part, 0, n);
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
        let old = finished(&items);
        if rng.below(3) == 0 {
            mutate(&mut rng, &mut items);
        }
        let new = finished(&items);
        // Offsets on the device grid of every scale: multiples of 4.
        let mut offset = |range: usize| 4.0 * rng.below(range) as f32;
        let from = Point::new(offset(4), offset(12));
        let to = match case % 5 {
            0 => Point::new(offset(4), from.y),
            1 => Point::new(offset(4), offset(12)),
            _ => Point::new(from.x, offset(12)),
        };
        let Some((d, share)) = scrolled(&old, &new, (from, to), scale, &mut fonts) else {
            continue;
        };
        runs += 1;
        shares += share;
        kept += usize::from(share < 0.6);
        inexact += usize::from(d.pixels > 0);
        // Rounding: any pixel by two levels, a few pixels of an edge by more.
        if d.largest > 32 || d.beyond > 16 {
            failures.push(format!(
                "case {case} scale {scale} {from:?} to {to:?}: {d:?}"
            ));
        }
    }
    let summary = format!(
        "{runs} scrolls, {kept} with less than 60 % drawn (mean {:.0} %), {inexact} not exact",
        100.0 * shares / runs as f64
    );
    assert!(failures.is_empty(), "{summary}\n{}", failures.join("\n"));
    assert!(runs > 1900 && kept > runs / 2, "{summary}");
    assert!(inexact < 20, "{summary}");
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
