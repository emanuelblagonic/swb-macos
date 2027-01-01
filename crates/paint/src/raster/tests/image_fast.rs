//! The fast paths of single images (`raster/image_fast.rs`, M23 step 8c)
//! against the general path, through the rasterizer: every combination of
//! a source channel, a source alpha and a backdrop channel at 1:1, and
//! random draws (sizes, places, scales, clips, layers, scroll offsets,
//! rasters of parts).

use super::*;
use crate::raster::image_fast::{FAST_DRAWS, GENERAL_ONLY};

/// The rasters of `run` with the fast paths and with the general path only.
fn both<T>(mut run: impl FnMut() -> T) -> (T, T) {
    let fast = run();
    GENERAL_ONLY.with(|g| g.set(true));
    let general = run();
    GENERAL_ONLY.with(|g| g.set(false));
    (fast, general)
}

fn image_item(rect: Rect, clip: Rect, pixelated: bool) -> DisplayItem {
    DisplayItem::Image {
        image: ImageRef::Url("x".into()),
        rect,
        tile: rect,
        clip,
        pixelated,
        snapped: true,
    }
}

/// Rasterizes `items` into a copy of `backdrop` at `params`.
fn raster_over(
    backdrop: &Pixmap,
    items: &[DisplayItem],
    params: RasterParams,
    image: &dyn ImageSource,
) -> Pixmap {
    let mut target = backdrop.clone();
    let mut fonts = FontContext::for_tests();
    let list = DisplayList {
        items: items.to_vec(),
    };
    rasterize(&list, &mut target, params, &mut fonts, image);
    target
}

fn params(scale: f32, scroll: Point) -> RasterParams {
    RasterParams {
        scroll,
        viewport_scroll: scroll,
        scale,
    }
}

/// At 1:1 (both filters), every source channel (also above its alpha) at
/// every source alpha over every backdrop channel, with an opaque backdrop
/// and one whose alpha is its channel: row `r` has the backdrop channel `r`,
/// column `c` the source channel `c`.
#[test]
fn one_to_one_images_blend_as_the_general_path() {
    for pixelated in [false, true] {
        for opaque_backdrop in [true, false] {
            for alpha in 0..=255u8 {
                let mut src = Pixmap::new(256, 256).unwrap();
                let mut backdrop = Pixmap::new(256, 256).unwrap();
                let (s_rows, _) = src.data_mut().as_chunks_mut::<{ 256 * 4 }>();
                let (d_rows, _) = backdrop.data_mut().as_chunks_mut::<{ 256 * 4 }>();
                for (r, (s_row, d_row)) in s_rows.iter_mut().zip(d_rows.iter_mut()).enumerate() {
                    let r = r as u8;
                    let (s_row, _) = s_row.as_chunks_mut::<4>();
                    let (d_row, _) = d_row.as_chunks_mut::<4>();
                    for (c, (s, d)) in s_row.iter_mut().zip(d_row.iter_mut()).enumerate() {
                        let c = c as u8;
                        *s = [c, c.wrapping_mul(3), 255 - c, alpha];
                        let da = if opaque_backdrop { 255 } else { r };
                        *d = [r, r.wrapping_add(c), c, da];
                    }
                }
                let image = OneImage(DecodedImage::from_pixmap(src), None);
                let rect = Rect::new(0.0, 0.0, 256.0, 256.0);
                let items = [image_item(rect, rect, pixelated)];
                let at = params(1.0, Point::default());
                let (fast, general) = both(|| raster_over(&backdrop, &items, at, &image));
                assert!(
                    fast.data() == general.data(),
                    "pixelated {pixelated}, opaque backdrop {opaque_backdrop}, alpha {alpha}"
                );
            }
        }
    }
}

/// A deterministic random source for [`random_images_equal_the_general_path`].
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) % u64::from(n.max(1))) as u32
    }

    fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent
    }

    /// A number in `0..n` with a fractional part of quarters, sometimes.
    fn coordinate(&mut self, n: u32) -> f32 {
        let whole = self.below(n) as f32;
        if self.chance(30) {
            whole + self.below(4) as f32 * 0.25
        } else {
            whole
        }
    }
}

/// A pixmap of random pixels: opaque, transparent (sometimes with a color),
/// translucent, or colors above their alpha, as `opaque` allows.
fn random_pixmap(dice: &mut Dice, (width, height): (u32, u32), opaque: bool) -> Pixmap {
    let mut pixmap = Pixmap::new(width, height).unwrap();
    for px in pixmap.data_mut().as_chunks_mut::<4>().0.iter_mut() {
        let alpha = match dice.below(if opaque { 1 } else { 5 }) {
            0 => 255,
            1 => 0,
            _ => dice.below(256),
        };
        let above = dice.below(40) == 0;
        for c in &mut px[..3] {
            let v = dice.below(256);
            *c = if above { v } else { v * alpha / 255 } as u8;
        }
        if alpha == 0 && !above && dice.chance(50) {
            *px = [0; 4];
        }
        px[3] = alpha as u8;
    }
    pixmap
}

/// The items of one random draw: an image (1:1 at whole pixels, scaled, or
/// at any place), inside a clip, an opacity layer, a translation or none.
fn random_items(dice: &mut Dice, src: (u32, u32), scale: f32) -> Vec<DisplayItem> {
    let (w, h) = (src.0 as f32, src.1 as f32);
    let rect = match dice.below(4) {
        // 1:1 in device px.
        0 | 1 => Rect::new(
            dice.below(60) as f32 / scale,
            dice.below(60) as f32 / scale,
            w / scale,
            h / scale,
        ),
        // A scale of a few factors on each axis (1 on one of them).
        2 => {
            let factors = [0.5, 0.75, 1.0, 1.25, 1.6, 2.0, 3.0];
            let kx = factors[dice.below(7) as usize];
            let ky = factors[dice.below(7) as usize];
            Rect::new(
                dice.coordinate(50),
                dice.coordinate(50),
                w * kx / scale,
                h * ky / scale,
            )
        }
        _ => Rect::new(
            dice.coordinate(80) - 10.0,
            dice.coordinate(80) - 10.0,
            1.0 + dice.coordinate(140),
            1.0 + dice.coordinate(120),
        ),
    };
    let clip = if dice.chance(30) {
        Rect::new(
            rect.x + dice.coordinate(20),
            rect.y + dice.coordinate(20),
            dice.coordinate(150),
            dice.coordinate(150),
        )
    } else {
        rect
    };
    let image = image_item(rect, clip, dice.chance(40));
    let around = Rect::new(
        dice.coordinate(60) - 5.0,
        dice.coordinate(60) - 5.0,
        1.0 + dice.coordinate(150),
        1.0 + dice.coordinate(150),
    );
    match dice.below(5) {
        0 => vec![DisplayItem::PushClip(around), image, DisplayItem::PopClip],
        1 => vec![
            DisplayItem::PushOpacity {
                opacity: if dice.chance(50) { 1.0 } else { 0.6 },
                blend: MixBlendMode::Normal,
                bounds: around,
                fixed_bounds: None,
                escapes_clips: false,
            },
            image,
            DisplayItem::PopOpacity,
        ],
        2 => vec![
            DisplayItem::PushClip(around),
            DisplayItem::PushOpacity {
                opacity: 1.0,
                blend: MixBlendMode::Normal,
                bounds: rect,
                fixed_bounds: None,
                escapes_clips: false,
            },
            image,
            DisplayItem::PopOpacity,
            DisplayItem::PopClip,
        ],
        _ => vec![image],
    }
}

/// Random draws of images equal the general path's, in a raster of the
/// whole target and of parts. The seed is fixed, so a failure repeats.
#[test]
fn random_images_equal_the_general_path() {
    let mut dice = Dice(0x5eed_8c8c_1357_2468);
    FAST_DRAWS.with(|n| n.set((0, 0)));
    for case in 0..900 {
        let large = dice.chance(5);
        let src = if large {
            (100 + dice.below(400), 50 + dice.below(300))
        } else {
            (1 + dice.below(40), 1 + dice.below(40))
        };
        let opaque = dice.chance(40);
        let pixels = random_pixmap(&mut dice, src, opaque);
        let image = OneImage(DecodedImage::from_pixmap(pixels), None);
        let scale = [1.0, 1.0, 2.0, 1.25, 1.5, 0.75][dice.below(6) as usize];
        let items = random_items(&mut dice, src, scale);
        let size = (20 + dice.below(200), 20 + dice.below(160));
        let opaque = dice.chance(70);
        let backdrop = random_pixmap(&mut dice, size, opaque);
        let scroll = if dice.chance(20) {
            Point::new(dice.coordinate(20), dice.coordinate(20))
        } else {
            Point::default()
        };
        let at = params(scale, scroll);
        let (fast, general) = both(|| raster_over(&backdrop, &items, at, &image));
        assert!(
            fast.data() == general.data(),
            "case {case}: {items:?} at {at:?} on {size:?}"
        );
        let parts = [PixelRect {
            x: dice.below(size.0),
            y: dice.below(size.1),
            width: 1 + dice.below(60),
            height: 1 + dice.below(60),
        }];
        let (fast, general) = both(|| {
            let mut target = backdrop.clone();
            let mut fonts = FontContext::for_tests();
            let list = DisplayList {
                items: items.clone(),
            };
            rasterize_region(&list, &mut target, at, &parts, None, &mut fonts, &image);
            target
        });
        assert!(
            fast.data() == general.data(),
            "case {case} in parts {parts:?}: {items:?} at {at:?} on {size:?}"
        );
    }
    // Both fast paths drew in many cases.
    let (one, scaled) = FAST_DRAWS.with(std::cell::Cell::get);
    eprintln!("fast draws: {one} at 1:1, {scaled} scaled");
    assert!(one > 150 && scaled > 150, "{one} {scaled}");
}

/// Images far from the origin of large targets (positions up to 12,000 px,
/// where `f32` keeps fewer fractional bits), drawn in parts of them. On a
/// target higher than 8192 px the general path draws in parts with their
/// own origin: the bilinear fast path does not draw there, the 1:1 one
/// does.
#[test]
fn images_on_large_targets_equal_the_general_path() {
    let mut dice = Dice(0x1a26_e7a2);
    for size in [(4000, 1200), (300, 12_000)] {
        let backdrop = random_pixmap(&mut dice, size, true);
        for case in 0..48 {
            let src = if size.0 > 1000 {
                (50 + dice.below(1600), 20 + dice.below(900))
            } else {
                (1 + dice.below(60), 1 + dice.below(60))
            };
            let pixels = random_pixmap(&mut dice, src, case % 2 == 0);
            let image = OneImage(DecodedImage::from_pixmap(pixels), None);
            let k = [1.0, 1.6, 2.0, 0.8, 2.5, 1.083_333_4][dice.below(6) as usize];
            let rect = Rect::new(
                dice.below(size.0 - size.0.min(src.0 * 3)) as f32,
                dice.below(size.1 - size.1.min(src.1 * 3)) as f32,
                (src.0 as f32 * k).round(),
                (src.1 as f32 * k).round(),
            );
            let items = [image_item(rect, rect, dice.chance(30))];
            let mut parts: Vec<PixelRect> = (0..3)
                .map(|_| PixelRect {
                    x: dice.below(size.0),
                    y: dice.below(size.1),
                    width: 1 + dice.below(90),
                    height: 1 + dice.below(40),
                })
                .collect();
            parts.push(PixelRect {
                x: rect.x as u32,
                y: rect.y as u32,
                width: rect.width as u32,
                height: rect.height as u32,
            });
            let at = params(1.0, Point::default());
            let (fast, general) = both(|| {
                let mut target = backdrop.clone();
                let mut fonts = FontContext::for_tests();
                let list = DisplayList {
                    items: items.to_vec(),
                };
                rasterize_region(&list, &mut target, at, &parts, None, &mut fonts, &image);
                target
            });
            assert!(
                fast.data() == general.data(),
                "{size:?} case {case}: {items:?} in {parts:?}"
            );
        }
    }
}

/// The voxel game's frame (M23 step 8c): an opaque canvas scaled 1.6 times
/// with bilinear filtering over the whole target and a transparent one 1:1
/// over it, at the sizes of scale 2 reduced by 8.
#[test]
fn the_voxel_frame_equals_the_general_path() {
    let mut dice = Dice(0x000b_0ce1);
    let world = random_pixmap(&mut dice, (200, 113), true);
    let fx = random_pixmap(&mut dice, (320, 180), false);
    let view = Rect::new(0.0, 0.0, 160.0, 90.0);
    let world = OneImage(DecodedImage::from_pixmap(world), None);
    let fx = OneImage(DecodedImage::from_pixmap(fx), None);
    let mut backdrop = Pixmap::new(320, 180).unwrap();
    backdrop.fill(tiny_skia::Color::from_rgba8(0x85, 0xce, 0xff, 255));
    let at = params(2.0, Point::default());
    let (fast, general) = both(|| {
        let below = raster_over(&backdrop, &[image_item(view, view, false)], at, &world);
        raster_over(&below, &[image_item(view, view, true)], at, &fx)
    });
    assert!(fast.data() == general.data(), "the frames differ");
}

/// An image whose area snaps to a pixel row below its tile (a clip that
/// cuts it to a third of a pixel): the general path repeats the image's
/// last row there, so the 1:1 fast path does not draw it.
#[test]
fn a_pixel_outside_the_tile_repeats_the_edge() {
    let mut dice = Dice(4865);
    let src = random_pixmap(&mut dice, (32, 14), false);
    let image = OneImage(DecodedImage::from_pixmap(src), None);
    let rect = Rect::new(25.333_334, 36.666_668, 21.333_334, 9.333_333);
    let clip = Rect::new(41.333_336, 45.666_668, 47.0, 18.25);
    let backdrop = random_pixmap(&mut dice, (200, 162), true);
    let items = [image_item(rect, clip, true)];
    let at = params(1.5, Point::default());
    let (fast, general) = both(|| raster_over(&backdrop, &items, at, &image));
    assert!(fast.data() == general.data(), "the draws differ");
    assert!(
        fast.data() != backdrop.data(),
        "the row below the tile is drawn"
    );
}

/// Extreme bilinear draws: 1-pixel sources and rows or columns of one
/// pixel, and strong downscales (down to about 1 / 50), at offsets and in
/// small clips.
#[test]
fn extreme_scales_equal_the_general_path() {
    let mut dice = Dice(0xe8_7e3e);
    FAST_DRAWS.with(|n| n.set((0, 0)));
    let backdrop = random_pixmap(&mut dice, (300, 200), true);
    for src in [(1, 1), (1, 37), (37, 1), (400, 300), (900, 40)] {
        let pixels = random_pixmap(&mut dice, src, src.0 % 2 == 1);
        let image = OneImage(DecodedImage::from_pixmap(pixels), None);
        for size in [(1, 1), (3, 2), (17, 9), (64, 64), (250, 7)] {
            let (w, h) = (size.0 as f32, size.1 as f32);
            let rect = Rect::new(dice.below(40) as f32, dice.below(40) as f32, w, h);
            let clip = if dice.chance(50) {
                Rect::new(rect.x + 1.0, rect.y, (w - 2.0).max(1.0), h)
            } else {
                rect
            };
            let items = [image_item(rect, clip, false)];
            let at = params(1.0, Point::default());
            let (fast, general) = both(|| raster_over(&backdrop, &items, at, &image));
            assert!(
                fast.data() == general.data(),
                "{src:?} to {size:?}: {items:?}"
            );
        }
    }
    let (_, scaled) = FAST_DRAWS.with(std::cell::Cell::get);
    assert!(scaled > 15, "{scaled}");
}

/// The frames of a video (`rounds_size`) replace the pixels under them: at
/// 1:1 and scaled, inside clips and layers, also in a size that several
/// threads draw.
#[test]
fn video_frames_equal_the_general_path() {
    let mut dice = Dice(0x71de_0f8a);
    FAST_DRAWS.with(|n| n.set((0, 0)));
    for case in 0..200 {
        let large = case % 40 == 0;
        let src = if large {
            (640, 360)
        } else {
            (1 + dice.below(60), 1 + dice.below(60))
        };
        let pixels = random_pixmap(&mut dice, src, true);
        let image = VideoFrame(DecodedImage::from_pixmap(pixels));
        let scale = [1.0, 2.0, 1.5][dice.below(3) as usize];
        let items = if large {
            let rect = Rect::new(4.0, 6.0, 840.0 / scale, 472.5 / scale);
            vec![image_item(rect, rect, false)]
        } else {
            random_items(&mut dice, src, scale)
        };
        let size = if large { (900, 520) } else { (180, 150) };
        let backdrop = random_pixmap(&mut dice, size, true);
        let at = params(scale, Point::default());
        let (fast, general) = both(|| raster_over(&backdrop, &items, at, &image));
        assert!(
            fast.data() == general.data(),
            "case {case}: {items:?} at {at:?}"
        );
    }
    let (one, scaled) = FAST_DRAWS.with(std::cell::Cell::get);
    assert!(one > 30 && scaled > 30, "{one} {scaled}");
}

/// The time of a canvas of 1024 x 1024 pixels that fills a window of 2560 x
/// 1636 device pixels:
/// `cargo test --release -p swb-paint --lib image_fast::time -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn time_of_a_scaled_canvas() {
    let mut dice = Dice(0x7173);
    let image = OneImage(
        DecodedImage::from_pixmap(random_pixmap(&mut dice, (1024, 1024), true)),
        None,
    );
    let rect = Rect::new(0.0, 0.0, 1280.0, 818.0);
    let list = DisplayList {
        items: vec![image_item(rect, rect, false)],
    };
    let mut target = Pixmap::new(2560, 1636).unwrap();
    let mut fonts = FontContext::for_tests();
    let mut run = || {
        let start = std::time::Instant::now();
        rasterize(
            &list,
            &mut target,
            params(2.0, Point::default()),
            &mut fonts,
            &image,
        );
        start.elapsed()
    };
    for _ in 0..5 {
        println!("fast path, general path: {:?}", both(&mut run));
    }
}
