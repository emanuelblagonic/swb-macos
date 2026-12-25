//! Unit tests of `drawImage`: the values are Chromium's (the cases
//! `drawimage-*` of `tools/probes/canvas-2d.json`, the answers in
//! `crates/engine/tests/data/canvas-2d.json`), for the 4 x 4 image of the
//! probe. The pixel lists are in the form of the probe's `D()`.

use std::f64::consts::FRAC_PI_2;

use crate::tests::d;
use crate::{Canvas, Composite, DocumentCanvasState, ImageSource, Matrix, Quality};

/// The probe's source image: straight RGBA.
const PIXELS: [[u8; 4]; 16] = [
    [255, 0, 0, 255],
    [0, 255, 0, 255],
    [0, 0, 255, 255],
    [255, 255, 255, 255],
    [255, 255, 0, 128],
    [0, 255, 255, 128],
    [255, 0, 255, 64],
    [0, 0, 0, 0],
    [10, 20, 30, 255],
    [100, 110, 120, 255],
    [200, 210, 220, 255],
    [250, 100, 50, 200],
    [0, 0, 0, 255],
    [128, 128, 128, 255],
    [255, 128, 0, 255],
    [17, 34, 51, 255],
];

/// A 4 x 4 canvas with the image of the probe.
fn source(memory: &DocumentCanvasState) -> Canvas {
    let mut c = Canvas::new(4, 4, false, memory);
    let data: Vec<u8> = PIXELS.iter().flatten().copied().collect();
    c.write_pixels(&data, (4, 4), (0, 0), (0, 0, 4, 4));
    c
}

/// Draws `rects` (3, 5 or 9 numbers of the call) of the source into `dest`.
fn draw(dest: &mut Canvas, src: &Canvas, args: &[f64]) {
    let bitmap = src.snapshot().expect("the source has a bitmap");
    let image = ImageSource {
        width: src.width(),
        height: src.height(),
        data: bitmap.data(),
        origin_clean: src.origin_clean(),
    };
    let (w, h) = (f64::from(src.width()), f64::from(src.height()));
    let (s, t) = match args.len() {
        2 => ([0.0, 0.0, w, h], [args[0], args[1], w, h]),
        4 => ([0.0, 0.0, w, h], [args[0], args[1], args[2], args[3]]),
        _ => (
            [args[0], args[1], args[2], args[3]],
            [args[4], args[5], args[6], args[7]],
        ),
    };
    dest.draw_image(&image, s, t);
}

fn canvas(size: u32, memory: &DocumentCanvasState) -> Canvas {
    Canvas::new(size, size, false, memory)
}

#[test]
fn nearest_scaling_takes_the_pixel_under_the_center_with_the_edge_nudge() {
    let memory = DocumentCanvasState::default();
    let src = source(&memory);
    let mut c = canvas(32, &memory);
    c.state_mut().smoothing = false;
    draw(&mut c, &src, &[0.0, 0.0, 6.0, 6.0]);
    // Scale 1.5: the 2, 1, 2, 1 pattern.
    assert_eq!(
        d(&c, 0, 0, 7, 1),
        "ff0000ff*2 00ff00ff 0000ffff*2 ffffffff 00000000"
    );
    c.clear_rect(0.0, 0.0, 32.0, 32.0);
    draw(&mut c, &src, &[0.0, 0.0, 2.0, 2.0]);
    // Scale 0.5: the sample on the edge between two pixels takes the
    // earlier one (columns 0 and 2).
    assert_eq!(d(&c, 0, 0, 3, 1), "ff0000ff 0000ffff 00000000");
    c.clear_rect(0.0, 0.0, 32.0, 32.0);
    draw(&mut c, &src, &[0.0, 0.0, 1.0, 1.0]);
    assert_eq!(d(&c, 0, 0, 2, 1), "00ffff80 00000000");
}

#[test]
fn bilinear_weights_are_truncated_to_sixteenths() {
    let memory = DocumentCanvasState::default();
    let src = source(&memory);
    let mut c = canvas(32, &memory);
    draw(&mut c, &src, &[0.0, 0.0, 8.0, 8.0]);
    assert_eq!(
        d(&c, 0, 0, 9, 1),
        "ff0000ff bf3f00ff 3fbf00ff 00bf3fff 003fbfff 3f3fffff bfbfffff ffffffff 00000000"
    );
    // Scale 0.5 averages 2 x 2, the edge pixels clamped.
    c.clear_rect(0.0, 0.0, 32.0, 32.0);
    draw(&mut c, &src, &[0.0, 0.0, 2.0, 2.0]);
    assert_eq!(d(&c, 0, 0, 2, 1), "7faa2bbf 8d70ff8f");
}

#[test]
fn medium_and_high_filter_when_scaling_up_and_equal_low_when_scaling_down() {
    let memory = DocumentCanvasState::default();
    let src = source(&memory);
    let mut c = canvas(32, &memory);
    c.state_mut().smoothing_quality = Quality::Medium;
    draw(&mut c, &src, &[0.0, 0.0, 8.0, 8.0]);
    assert_eq!(
        d(&c, 0, 0, 8, 1),
        "ff0000ff bf4000ff 40bf00ff 00bf40ff 0040bfff 4040ffff bfbfffff ffffffff"
    );
    c.clear_rect(0.0, 0.0, 32.0, 32.0);
    c.state_mut().smoothing_quality = Quality::High;
    draw(&mut c, &src, &[0.0, 0.0, 8.0, 8.0]);
    assert_eq!(
        d(&c, 0, 0, 8, 1),
        "ff0000ff c44000ff 3ec900ff 00c63cff 003cc4ff 3e39ffff c6c2ffff ffffffff"
    );
    c.clear_rect(0.0, 0.0, 32.0, 32.0);
    draw(&mut c, &src, &[0.0, 0.0, 2.0, 2.0]);
    assert_eq!(d(&c, 0, 0, 2, 1), "7faa2bbf 8d70ff8f");
}

#[test]
fn a_fractional_destination_rounds_half_up_without_smoothing_and_blends_with_it() {
    let memory = DocumentCanvasState::default();
    let src = source(&memory);
    let mut c = canvas(16, &memory);
    c.state_mut().smoothing = false;
    for (x, y, at) in [
        (0.5, 0.5, (1, 1)),
        (0.25, 0.25, (0, 0)),
        (2.4, 2.6, (2, 3)),
        (-0.5, -0.5, (0, 0)),
        (3.5, 3.5, (4, 4)),
    ] {
        c.clear_rect(0.0, 0.0, 16.0, 16.0);
        draw(&mut c, &src, &[x, y]);
        assert_eq!(d(&c, at.0, at.1, 1, 1), "ff0000ff", "at {x}, {y}");
        assert_eq!(d(&c, at.0 - 1, at.1, 1, 1), "00000000", "left of {x}, {y}");
    }
    c.state_mut().smoothing = true;
    c.clear_rect(0.0, 0.0, 16.0, 16.0);
    draw(&mut c, &src, &[0.5, 0.5]);
    assert_eq!(d(&c, 0, 1, 3, 1), "00000000 7faa2bbf 178aa2af");
    // An offset within 0.001 of a whole number is a copy.
    c.clear_rect(0.0, 0.0, 16.0, 16.0);
    draw(&mut c, &src, &[1.001, 1.001]);
    assert_eq!(d(&c, 1, 1, 4, 1), "ff0000ff 00ff00ff 0000ffff ffffffff");
}

#[test]
fn rectangles_are_normalized_clipped_and_checked() {
    let memory = DocumentCanvasState::default();
    let src = source(&memory);
    let mut c = canvas(16, &memory);
    // A negative size does not mirror.
    draw(&mut c, &src, &[5.0, 1.0, -4.0, 4.0]);
    assert_eq!(
        d(&c, 0, 1, 6, 1),
        "00000000 ff0000ff 00ff00ff 0000ffff ffffffff 00000000"
    );
    c.clear_rect(0.0, 0.0, 16.0, 16.0);
    // A source rectangle that leaves the image is clipped, the destination
    // follows in proportion: (2, 2, 4, 4) into (0, 0, 8, 8) draws 4 x 4.
    draw(&mut c, &src, &[2.0, 2.0, 4.0, 4.0, 0.0, 0.0, 8.0, 8.0]);
    assert_eq!(
        d(&c, 0, 0, 5, 1),
        "adb0c9d3 d6afbec0 eb8168a4 fa633196 00000000"
    );
    // Nothing: empty, outside, not finite.
    c.clear_rect(0.0, 0.0, 16.0, 16.0);
    for args in [
        [1.0, 1.0, 0.0, 2.0, 0.0, 0.0, 4.0, 4.0],
        [10.0, 10.0, 4.0, 4.0, 0.0, 0.0, 4.0, 4.0],
        [0.0, 0.0, 4.0, 4.0, 0.0, 0.0, 0.0, 4.0],
        [f64::NAN, 0.0, 4.0, 4.0, 0.0, 0.0, 4.0, 4.0],
        [0.0, 0.0, f64::INFINITY, 4.0, 0.0, 0.0, 4.0, 4.0],
        [0.0, 0.0, 4.0, 4.0, 0.0, 0.0, f64::NEG_INFINITY, 4.0],
        [-1.7e308, 0.0, 1.7e308, 4.0, 0.0, 0.0, 4.0, 4.0],
        [0.0, 0.0, 1e-320, 4.0, 0.0, 0.0, 4.0, 4.0],
    ] {
        draw(&mut c, &src, &args);
    }
    assert_eq!(d(&c, 0, 0, 16, 16), "00000000*256");
}

#[test]
fn a_destination_smaller_than_a_pixel_is_anti_aliased() {
    let memory = DocumentCanvasState::default();
    let src = source(&memory);
    let mut c = canvas(16, &memory);
    c.state_mut().smoothing = false;
    draw(&mut c, &src, &[1.0, 1.0, 0.5, 0.5]);
    assert_eq!(d(&c, 1, 1, 2, 1), "1020313f 00000000");
}

#[test]
fn right_angles_are_exact_and_other_angles_blend_the_edges() {
    let memory = DocumentCanvasState::default();
    let src = source(&memory);
    let mut c = canvas(16, &memory);
    c.state_mut().smoothing = false;
    c.translate(8.0, 0.0);
    c.rotate(FRAC_PI_2);
    draw(&mut c, &src, &[0.0, 0.0]);
    assert_eq!(d(&c, 4, 0, 4, 1), "000000ff 0a141eff ffff0080 ff0000ff");
    c.set_transform(&Matrix::IDENTITY);
    c.clear_rect(0.0, 0.0, 16.0, 16.0);
    c.translate(8.0, 8.0);
    c.scale(-1.0, 1.0);
    draw(&mut c, &src, &[0.0, 0.0]);
    assert_eq!(d(&c, 4, 8, 4, 1), "ffffffff 0000ffff 00ff00ff ff0000ff");
    c.set_transform(&Matrix::IDENTITY);
    c.clear_rect(0.0, 0.0, 16.0, 16.0);
    c.translate(8.0, 2.0);
    c.rotate(std::f64::consts::FRAC_PI_4);
    draw(&mut c, &src, &[0.0, 0.0]);
    // The corner pixels have partial coverage.
    let corner = d(&c, 7, 2, 2, 1);
    assert_ne!(corner, "00000000*2");
    assert!(corner.contains("ff0000"), "{corner}");
}

#[test]
fn the_destination_canvas_as_source_is_copied_first() {
    let memory = DocumentCanvasState::default();
    let src = source(&memory);
    let mut c = canvas(16, &memory);
    draw(&mut c, &src, &[0.0, 0.0]);
    let before = memory.used();
    let own = c.snapshot().expect("a bitmap");
    let image = ImageSource {
        width: 16,
        height: 16,
        data: own.data(),
        origin_clean: true,
    };
    c.draw_image(&image, [0.0, 0.0, 16.0, 16.0], [1.0, 1.0, 16.0, 16.0]);
    assert_eq!(
        d(&c, 0, 1, 6, 1),
        "ffff0080 ff0000ff 00ff00ff 0000ffff ffffffff 00000000"
    );
    assert_eq!(memory.used(), before);
}

#[test]
fn unbounded_operations_clear_outside_the_drawn_rectangle() {
    let memory = DocumentCanvasState::default();
    let src = source(&memory);
    let mut c = canvas(8, &memory);
    c.state_mut().fill = crate::tests::red();
    c.fill_rect(0.0, 0.0, 8.0, 8.0);
    c.state_mut().composite = Composite::SourceIn;
    draw(&mut c, &src, &[2.0, 2.0]);
    assert_eq!(d(&c, 0, 0, 8, 1), "00000000*8");
    assert_eq!(
        d(&c, 1, 2, 6, 1),
        "00000000 ff0000ff 00ff00ff 0000ffff ffffffff 00000000"
    );
    assert_eq!(d(&c, 2, 3, 4, 1), "ffff0080 00ffff80 ff00ff40 00000000");
    // A source-over of the same image is the image over red.
    c.clear_rect(0.0, 0.0, 8.0, 8.0);
    c.state_mut().composite = Composite::SourceOver;
    c.fill_rect(0.0, 0.0, 8.0, 8.0);
    draw(&mut c, &src, &[0.0, 0.0]);
    assert_eq!(
        d(&c, 0, 0, 5, 1),
        "ff0000ff 00ff00ff 0000ffff ffffffff ff0000ff"
    );
}

#[test]
fn global_alpha_scales_the_image() {
    let memory = DocumentCanvasState::default();
    let src = source(&memory);
    let mut c = canvas(8, &memory);
    c.state_mut().composite = Composite::Lighter;
    c.set_global_alpha(0.5);
    draw(&mut c, &src, &[0.0, 0.0]);
    // Opaque red at half alpha: 128 premultiplied, alpha 128.
    assert_eq!(d(&c, 0, 0, 2, 1), "ff000080 00ff0080");
    c.set_global_alpha(0.0);
    c.clear_rect(0.0, 0.0, 8.0, 8.0);
    draw(&mut c, &src, &[0.0, 0.0]);
    assert_eq!(d(&c, 0, 0, 2, 1), "00000000*2");
}

#[test]
fn the_unscaled_copy_equals_the_sampled_draw() {
    // The path of the sprites (whole offset, no scale) and the general
    // path (the same offset plus a negligible rotation-free scale of 1)
    // draw the same pixels: compare a whole-offset draw with a draw that
    // the general path takes (a fractional source origin that is still a
    // whole copy).
    let memory = DocumentCanvasState::default();
    let src = source(&memory);
    for smoothing in [false, true] {
        let mut a = canvas(16, &memory);
        let mut b = canvas(16, &memory);
        for c in [&mut a, &mut b] {
            c.state_mut().smoothing = smoothing;
            c.state_mut().fill = crate::tests::red();
            c.fill_rect(0.0, 0.0, 16.0, 16.0);
        }
        draw(&mut a, &src, &[3.0, 2.0]);
        // 0.0004 is within the snap.
        draw(&mut b, &src, &[3.0004, 2.0004]);
        assert_eq!(
            d(&a, 0, 0, 16, 16),
            d(&b, 0, 0, 16, 16),
            "smoothing {smoothing}"
        );
    }
}

/// The transforms of `the_fast_path_equals_the_general_path`.
fn transforms() -> [Matrix; 12] {
    [
        Matrix::default(),
        Matrix {
            a: 2.0,
            d: 2.0,
            ..Matrix::default()
        },
        Matrix {
            a: -1.0,
            d: 1.0,
            e: 40.0,
            ..Matrix::default()
        },
        Matrix {
            a: 0.5,
            d: 0.5,
            e: 3.25,
            f: -1.5,
            ..Matrix::default()
        },
        Matrix {
            a: 1.0,
            d: -1.0,
            f: 40.0,
            ..Matrix::default()
        },
        // M23 step 6: rotations and shears (the coverage map's path).
        Matrix::new(0.955, 0.296, -0.296, 0.955, 24.0, 4.0),
        Matrix::new(2.9, 1.7, -1.9, 3.1, 20.25, -5.5),
        Matrix::new(-1.6, 1.2, -1.2, -1.6, 40.0, 44.5),
        Matrix::new(1.0, 0.0, 0.7, 1.0, -3.0, 2.0),
        Matrix::new(0.0, 1.0, -1.0, 0.0, 40.0, 0.0),
        Matrix::new(3.0, 2.0, 3.0, 2.000_000_1, 10.0, 10.0),
        Matrix::new(-0.3, -2.1, 1.9, -0.4, 30.0, 47.0),
    ]
}

/// M19 step 4b: the fast paths of `source-over` with the nearest and `low` filters equal the
/// general path byte for byte: scales up and down, flips, fractional and negative positions,
/// partial edges, global alpha, whole-pixel clips, a translucent backdrop; since M23 step 6 also
/// rotations, shears and a nearly singular matrix (the coverage map's path, `sample_map`).
#[test]
fn the_fast_path_equals_the_general_path() {
    let memory = DocumentCanvasState::default();
    let src = source(&memory);
    let transforms = transforms();
    let draws: [&[f64]; 9] = [
        &[0.0, 0.0],
        &[3.3, 2.7],
        &[-2.5, 5.0, 11.0, 7.0],
        &[5.0, 5.0, 23.7, 9.1],
        &[1.0, 1.0, 40.0, 40.0],
        &[0.0, 0.0, 0.4, 0.4],
        &[1.0, 1.0, 2.0, 2.0, 4.5, 4.5, 20.0, 13.0],
        &[0.5, 0.5, 3.0, 3.0, 2.0, 2.0, 7.0, 7.0],
        &[-3.0, -3.0, 9.0, 9.0, 30.0, 30.0, 17.0, 17.0],
    ];
    // The target: (a clip rectangle or none, the quality, an `{alpha: false}` canvas). A clip of
    // whole pixels takes the fast path; one of fractional edges does not; `medium` and `high`
    // on a downscale pick the general path, whatever the table says.
    let variants: [(Option<[f64; 4]>, Quality, bool, Composite); 8] = [
        (None, Quality::Low, false, Composite::SourceOver),
        (
            Some([5.0, 6.0, 30.0, 25.0]),
            Quality::Low,
            false,
            Composite::SourceOver,
        ),
        (
            Some([5.5, 6.25, 30.0, 25.0]),
            Quality::Low,
            false,
            Composite::SourceOver,
        ),
        (None, Quality::Medium, false, Composite::SourceOver),
        (None, Quality::High, false, Composite::SourceOver),
        (None, Quality::Low, true, Composite::SourceOver),
        // Other operations take the general path in both runs.
        (None, Quality::Low, false, Composite::Multiply),
        (
            Some([5.0, 6.0, 30.0, 25.0]),
            Quality::Low,
            false,
            Composite::Copy,
        ),
    ];
    let render = |general: bool| {
        super::FORCE_GENERAL_PATH.with(|g| g.set(general));
        let mut out = Vec::new();
        for (v, &(clip, quality, opaque, op)) in variants.iter().enumerate() {
            for (t, m) in transforms.iter().enumerate() {
                for (k, args) in draws.iter().enumerate() {
                    for smoothing in [false, true] {
                        for alpha in [1.0, 0.4] {
                            let mut c = Canvas::new(48, 48, opaque, &memory);
                            c.state_mut().fill = crate::tests::red();
                            c.fill_rect(0.0, 0.0, 24.0, 48.0);
                            if let Some([x, y, w, h]) = clip {
                                c.begin_path();
                                c.rect(x, y, w, h);
                                c.clip(crate::FillRule::NonZero);
                            }
                            c.state_mut().smoothing = smoothing;
                            c.state_mut().smoothing_quality = quality;
                            c.state_mut().global_alpha = alpha;
                            c.state_mut().transform = *m;
                            c.state_mut().composite = op;
                            draw(&mut c, &src, args);
                            out.push((v, t, k, smoothing, alpha, d(&c, 0, 0, 48, 48)));
                        }
                    }
                }
            }
        }
        super::FORCE_GENERAL_PATH.with(|g| g.set(false));
        out
    };
    assert_eq!(render(false), render(true));
}

#[test]
fn an_image_that_is_not_origin_clean_taints_a_draw_with_a_rectangle() {
    let memory = DocumentCanvasState::default();
    let src = source(&memory);
    let bitmap = src.snapshot().expect("a bitmap");
    let foreign = ImageSource {
        width: 4,
        height: 4,
        data: bitmap.data(),
        origin_clean: false,
    };
    let mut c = canvas(8, &memory);
    // An empty source rectangle and one outside do not taint.
    c.draw_image(&foreign, [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 4.0, 4.0]);
    c.draw_image(&foreign, [100.0, 100.0, 2.0, 2.0], [0.0, 0.0, 4.0, 4.0]);
    assert!(c.origin_clean());
    c.draw_image(&foreign, [0.0, 0.0, 4.0, 4.0], [0.0, 0.0, 4.0, 4.0]);
    assert!(!c.origin_clean());
    // A tainted canvas taints the canvas that it is drawn into.
    let mut other = canvas(8, &memory);
    draw(&mut other, &c, &[0.0, 0.0]);
    assert!(!other.origin_clean());
    // `reset()` keeps the flag, a new size sets it.
    c.reset();
    assert!(!c.origin_clean());
    c.set_size(8, 8);
    assert!(c.origin_clean());
}

#[test]
fn draws_count_their_work_and_stop_at_the_budget() {
    // A 16 x 16 bilinear draw costs 3 units a pixel: 768. The third draw
    // finds 464 left, which not even nearest (512) fits: it is skipped,
    // as is the fourth.
    let memory = DocumentCanvasState::with_limits(1 << 30, 2_000);
    let src = source(&memory);
    let mut c = canvas(64, &memory);
    for i in 0..4 {
        draw(&mut c, &src, &[f64::from(i * 16), 0.0, 16.0, 16.0]);
    }
    memory.begin_task();
    for i in 0..2 {
        assert_ne!(d(&c, i * 16, 0, 1, 1), "00000000", "draw {i}");
    }
    assert_eq!(d(&c, 32, 0, 1, 1), "00000000");
    assert_eq!(d(&c, 48, 0, 1, 1), "00000000");
}

#[test]
fn a_draw_that_costs_more_than_the_budget_left_takes_a_cheaper_filter() {
    // A 16 x 16 `high` draw costs 12 units a pixel: 3,072. With 1,000 left
    // it falls to `low` (768), the same pixels as a `low` draw.
    let memory = DocumentCanvasState::with_limits(1 << 30, 1_000);
    let src = source(&memory);
    let mut high = canvas(16, &memory);
    high.state_mut().smoothing_quality = Quality::High;
    draw(&mut high, &src, &[0.0, 0.0, 16.0, 16.0]);
    let free = DocumentCanvasState::default();
    let src = source(&free);
    let mut low = canvas(16, &free);
    draw(&mut low, &src, &[0.0, 0.0, 16.0, 16.0]);
    assert_eq!(d(&high, 0, 0, 16, 16), d(&low, 0, 0, 16, 16));
    // With 600 left (nearest costs 512) it is nearest.
    let tight = DocumentCanvasState::with_limits(1 << 30, 600);
    let src = source(&tight);
    let mut near = canvas(16, &tight);
    near.state_mut().smoothing_quality = Quality::High;
    draw(&mut near, &src, &[0.0, 0.0, 16.0, 16.0]);
    let mut reference = canvas(16, &free);
    reference.state_mut().smoothing = false;
    let src = source(&free);
    draw(&mut reference, &src, &[0.0, 0.0, 16.0, 16.0]);
    assert_eq!(d(&near, 0, 0, 16, 16), d(&reference, 0, 0, 16, 16));
}

#[test]
fn a_one_pixel_source_scaled_to_a_huge_destination_is_bounded_by_the_bitmap() {
    let memory = DocumentCanvasState::default();
    let mut one = Canvas::new(1, 1, false, &memory);
    one.write_pixels(&[10, 20, 30, 255], (1, 1), (0, 0), (0, 0, 1, 1));
    let mut c = canvas(64, &memory);
    draw(&mut c, &one, &[-1e12, -1e12, 2e12, 2e12]);
    assert_eq!(d(&c, 0, 0, 2, 1), "0a141eff*2");
    assert_eq!(d(&c, 63, 63, 1, 1), "0a141eff");
    draw(&mut c, &one, &[0.0, 0.0, 1e300, 1e300]);
    draw(&mut c, &one, &[f64::MAX, f64::MAX, f64::MAX, f64::MAX]);
}

/// The pick of the voxel game (`fixtures/js/sunvale`, `pickArt`): 20 x 28,
/// spaces transparent.
const PICK: [&str; 28] = [
    "        kkkk        ",
    "       kgddbk       ",
    "     kkkhaagkkk     ",
    "   kkwskoogokswkk   ",
    "  kwswtkhgdbktsswk  ",
    " kwsttukkddkkuutssk ",
    " kwtuvvkiiiikvvuutk ",
    "kstuvkkkgddakkkuuutk",
    "ksuvk  kogdok  kvuuk",
    "ktvk   kbdcak   kvuk",
    "kvk    ocbbao    kvk",
    "kk     odcbbo     kk",
    "       obdcao       ",
    "       ocbbao       ",
    "       odcbbo       ",
    "       obdcao       ",
    "       ocbbao       ",
    "       kgddbk       ",
    "       koookk       ",
    "       kbiakk       ",
    "       kaiibk       ",
    "       kiibak       ",
    "       kibakk       ",
    "       kbiikk       ",
    "       kiibak       ",
    "       kgddbk       ",
    "       kohbok       ",
    "        kkkk        ",
];

/// A canvas with the pick's art: each letter an opaque color of its own
/// (`dim` darkens them, the page's `side` canvas).
fn pick(memory: &DocumentCanvasState, dim: bool) -> Canvas {
    let mut c = Canvas::new(20, 28, false, memory);
    let mut data = Vec::new();
    for row in PICK {
        for ch in row.bytes() {
            if ch == b' ' {
                data.extend([0, 0, 0, 0]);
            } else {
                let v = ch.wrapping_mul(37);
                let k = if dim { 142 } else { 255 };
                let s = |x: u8| (u32::from(x) * k / 255) as u8;
                data.extend([s(v), s(v.wrapping_mul(5)), s(255 - v), 255]);
            }
        }
    }
    c.write_pixels(&data, (20, 28), (0, 0), (0, 0, 20, 28));
    c
}

/// The calls of the voxel game's `drawHand` with the pick held, on a 1280 x
/// 720 canvas: a clear of the whole canvas and 25 draws under a rotation and
/// a shear (`swing` is the page's attack swing, 0 at rest). The page turns
/// smoothing off; `smoothing` true draws with the `low` filter instead.
fn draw_hand(c: &mut Canvas, side: &Canvas, img: &Canvas, swing: f64, smoothing: bool) {
    let (w, h) = (1280.0, 720.0);
    c.set_transform(&Matrix::IDENTITY);
    c.state_mut().smoothing = smoothing;
    c.clear_rect(0.0, 0.0, w, h);
    let unit = 720.0_f64;
    c.save();
    c.translate(
        w - unit * 0.294 - unit * 0.144 * swing,
        h - unit * 0.166 + unit * 0.088 * swing + 0.37,
    );
    c.rotate(-0.97 * swing + 0.011);
    let u = unit * 0.56 / 29.0;
    c.save();
    c.scale(u, u);
    c.rotate(0.52);
    c.transform(&Matrix::new(0.90, 0.0, -0.055, 1.0, 0.0, 0.0));
    c.translate(-10.0, -14.0);
    for i in (1..=24).rev() {
        draw(c, side, &[f64::from(i) * 0.047, -f64::from(i) * 0.06]);
    }
    draw(c, img, &[0.0, 0.0]);
    c.restore();
    c.restore();
}

/// A `w` by `h` source whose pixels differ along both axes (some translucent).
fn patterned_source(w: u32, h: u32, memory: &DocumentCanvasState) -> Canvas {
    let mut c = Canvas::new(w, h, false, memory);
    let mut data = Vec::new();
    for i in 0..w * h {
        let (x, y) = (i % w, i / w);
        let a = if (x + 2 * y) % 7 == 3 { 128 } else { 255 };
        data.extend([
            (x * 37 % 256) as u8,
            (y * 91 % 256) as u8,
            (i * 13 % 256) as u8,
            a,
        ]);
    }
    c.write_pixels(&data, (w, h), (0, 0), (0, 0, i64::from(w), i64::from(h)));
    c
}

/// Draws `src` with `cases` matrices of a fixed pseudo-random sequence (scales between `scales`,
/// any angle, shears, fractional offsets) on the fast and the general path and compares the
/// canvases.
fn check_nearest_runs(src: &Canvas, memory: &DocumentCanvasState, scales: (f64, f64), cases: u32) {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let scale = |r: f64| scales.0 + r * (scales.1 - scales.0);
    for i in 0..cases {
        let angle = next() * std::f64::consts::TAU;
        let (sx, sy) = (scale(next()), scale(next()));
        let shear = next() * 2.0 - 1.0;
        let (sin, cos) = angle.sin_cos();
        let m = Matrix::new(
            cos,
            sin,
            -sin,
            cos,
            10.0 + next() * 30.0,
            10.0 + next() * 30.0,
        )
        .then_before(&Matrix::new(sx, 0.0, shear * sx, sy, 0.0, 0.0));
        let args = [next() * 4.0 - 2.0, next() * 4.0 - 2.0];
        let render = |general: bool| {
            super::FORCE_GENERAL_PATH.with(|g| g.set(general));
            let mut c = canvas(48, memory);
            c.state_mut().smoothing = false;
            c.state_mut().transform = m;
            draw(&mut c, src, &args);
            super::FORCE_GENERAL_PATH.with(|g| g.set(false));
            d(&c, 0, 0, 48, 48)
        };
        assert_eq!(
            render(false),
            render(true),
            "source {}x{}, matrix {i}: {m:?}",
            src.width(),
            src.height()
        );
    }
}

/// M23 step 6: the runs of the nearest filter under a rotation or a shear (`nearest_line`) give
/// each pixel the source pixel of its own sample, for 300 matrices of a fixed pseudo-random
/// sequence (scales from about 0.2 to 20) with the 4 x 4 source, and for sources that give long
/// runs: 64 x 48 and 1 x 200 (thin, so that one source pixel spans many device pixels).
#[test]
fn nearest_runs_equal_the_general_path_for_many_matrices() {
    let memory = DocumentCanvasState::default();
    check_nearest_runs(&source(&memory), &memory, (0.2, 20.2), 300);
    check_nearest_runs(
        &patterned_source(64, 48, &memory),
        &memory,
        (0.05, 3.0),
        150,
    );
    check_nearest_runs(
        &patterned_source(1, 200, &memory),
        &memory,
        (0.05, 25.0),
        150,
    );
    check_nearest_runs(
        &patterned_source(200, 1, &memory),
        &memory,
        (0.05, 25.0),
        150,
    );
}

/// M23 step 6: the voxel game's hand (25 nearest draws under a rotation and a shear, partly
/// outside the canvas) has the general path's bytes, with a held snapshot of the canvas, and
/// with a source that changes between the draws.
#[test]
fn the_hand_of_the_voxel_game_equals_the_general_path() {
    let render = |general: bool| {
        super::FORCE_GENERAL_PATH.with(|g| g.set(general));
        let memory = DocumentCanvasState::default();
        let (mut side, img) = (pick(&memory, true), pick(&memory, false));
        let mut c = Canvas::new(1280, 720, false, &memory);
        let mut out = Vec::new();
        let mut held = None;
        for swing in [0.0, 0.37, 1.0] {
            draw_hand(&mut c, &side, &img, swing, false);
            out.push(c.snapshot().map(|b| b.data().to_vec()));
            // A frame holds the pixels while the next one draws.
            held = c.snapshot();
            // The source changes: a pixel of the art becomes translucent.
            side.state_mut().fill.color = [200, 40, 90, 128];
            side.fill_rect(9.0, 3.0, 2.0, 20.0);
        }
        // Global alpha and the `low` filter.
        c.state_mut().global_alpha = 0.6;
        draw_hand(&mut c, &side, &img, 0.5, true);
        out.push(c.snapshot().map(|b| b.data().to_vec()));
        drop(held);
        super::FORCE_GENERAL_PATH.with(|g| g.set(false));
        out
    };
    let (fast, general) = (render(false), render(true));
    assert_eq!(fast.len(), general.len());
    for (i, (a, b)) in fast.iter().zip(&general).enumerate() {
        assert!(a == b, "frame {i} differs");
    }
}

/// The time of the game's hand, the reduced case of M23 step 6: `cargo test --release -p
/// swb-canvas --lib hand_timing -- --ignored --nocapture`.
#[test]
#[ignore = "a timing, not a test"]
fn hand_timing() {
    let memory = DocumentCanvasState::default();
    let (side, img) = (pick(&memory, true), pick(&memory, false));
    let mut c = Canvas::new(1280, 720, false, &memory);
    let mut held = None;
    let frames = 60;
    let start = std::time::Instant::now();
    for i in 0..frames {
        memory.begin_task();
        draw_hand(&mut c, &side, &img, f64::from(i % 10) * 0.1, false);
        // A frame holds a snapshot of the canvas until the next one.
        held = c.snapshot();
    }
    let total = start.elapsed().as_secs_f64() * 1000.0;
    drop(held);
    println!("hand: {:.2} ms a frame", total / f64::from(frames));
}

/// The time of the voxel game's hit flash (in `drawHand`): a radial gradient over the whole
/// canvas. `cargo test --release -p swb-canvas --lib hit_flash_timing -- --ignored --nocapture`.
#[test]
#[ignore = "a timing, not a test"]
fn hit_flash_timing() {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(1280, 720, false, &memory);
    let g = crate::Gradient::radial(640.0, 360.0, 144.0, 640.0, 360.0, 793.6);
    g.add_color_stop(0.0, [255, 17, 17, 0]);
    g.add_color_stop(1.0, [231, 33, 51, 128]);
    c.state_mut().fill.gradient = Some(crate::GradientRef(g));
    let frames: u32 = 20;
    let start = std::time::Instant::now();
    for _ in 0..frames {
        memory.begin_task();
        c.fill_rect(0.0, 0.0, 1280.0, 720.0);
    }
    println!(
        "hit flash: {:.2} ms",
        start.elapsed().as_secs_f64() * 1000.0 / f64::from(frames)
    );
}

/// M23 step 6: `floor_i64` is `floor() as i64` for small and large numbers, integers and the
/// numbers next to them, the ends of the range of `i64`, and the special values; `split` keeps
/// its whole part and fraction.
#[test]
fn floor_i64_equals_the_floor() {
    let mut values = vec![
        0.0,
        -0.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MAX,
        f64::MIN,
        f64::MIN_POSITIVE,
        -f64::MIN_POSITIVE,
        9.223_372_036_854_776e18,
        -9.223_372_036_854_776e18,
        1e300,
        -1e300,
    ];
    for e in 0..64 {
        let base = 2f64.powi(e);
        for v in [base, base + 0.5, base - 0.5, base * 1.75] {
            for s in [v, -v] {
                values.extend([s, s.next_up(), s.next_down()]);
            }
        }
    }
    for k in -2000..2000 {
        let v = f64::from(k) / 7.0;
        values.extend([v, v.next_up(), v.next_down()]);
    }
    for v in values {
        assert_eq!(super::floor_i64(v), v.floor() as i64, "{v:e}");
        let whole = v.floor();
        let fraction = v - whole;
        let reference = if fraction > 1.0 - super::WHOLE {
            (whole as i64 + 1, 0.0)
        } else {
            (whole as i64, fraction)
        };
        let (i, f) = super::split(v);
        assert!(
            i == reference.0 && (f == reference.1 || (f.is_nan() && reference.1.is_nan())),
            "split({v:e})"
        );
    }
}

/// The random numbers of one case of [`random_draws_equal_the_general_path`]: a fixed list that
/// each render reads from the start, so that the fast and the general render make the same
/// choices.
struct Dice {
    values: Vec<f64>,
    at: usize,
}

impl Dice {
    /// The next number in `[0, 1)`.
    fn next(&mut self) -> f64 {
        self.at += 1;
        self.values[self.at - 1]
    }

    /// The next number as an index below `n`.
    fn below(&mut self, n: usize) -> usize {
        ((self.next() * n as f64) as usize).min(n - 1)
    }

    /// The next number as a byte.
    fn byte(&mut self) -> u8 {
        (self.next() * 255.0) as u8
    }

    /// True with the probability `p`.
    fn chance(&mut self, p: f64) -> bool {
        self.next() < p
    }
}

/// A source canvas of random size with pixels of any alpha (some fully transparent, some with
/// a nonzero color under a zero alpha).
fn random_source(dice: &mut Dice, memory: &DocumentCanvasState) -> Canvas {
    let (w, h) = (1 + dice.below(17) as u32, 1 + dice.below(13) as u32);
    let mut data = Vec::new();
    for _ in 0..w * h {
        let a = match dice.below(4) {
            0 => 0,
            1 => 255,
            _ => dice.byte(),
        };
        let mut px = [dice.byte(), dice.byte(), dice.byte(), a];
        if a == 0 && dice.chance(0.5) {
            px = [0; 4];
        }
        data.extend(px);
    }
    let mut src = Canvas::new(w, h, false, memory);
    src.write_pixels(&data, (w, h), (0, 0), (0, 0, i64::from(w), i64::from(h)));
    src
}

/// Sets a random clip (none, a rectangle, one of whole pixels or a rotated one).
fn random_clip(c: &mut Canvas, dice: &mut Dice) {
    let kind = dice.below(4);
    if kind == 0 {
        return;
    }
    if kind == 3 {
        c.rotate(dice.next() * 3.0);
    }
    c.begin_path();
    let mut rect = [
        dice.next() * 10.0,
        dice.next() * 8.0,
        5.0 + dice.next() * 30.0,
        4.0 + dice.next() * 20.0,
    ];
    if kind == 2 {
        rect = rect.map(f64::floor);
    }
    if kind == 3 {
        rect = [2.0, 2.0, 25.0, 25.0];
    }
    c.rect(rect[0], rect[1], rect[2], rect[3]);
    c.clip(crate::FillRule::NonZero);
    c.set_transform(&Matrix::IDENTITY);
}

/// A scale factor that is sometimes extreme.
fn extreme(dice: &mut Dice) -> f64 {
    match dice.below(10) {
        0 => 1e6,
        1 => 1e-6,
        2 => 2_147_483_648.0,
        3 => 9_007_199_254_740_992.0,
        4 => 1e15,
        5 => 1e-9,
        _ => 1.0,
    }
}

/// A random matrix: rotation with scales, shear, nearly singular, large offsets.
fn random_matrix(dice: &mut Dice) -> Matrix {
    let kind = dice.below(5);
    let (sin, cos) = (dice.next() * 6.3).sin_cos();
    let scale = (0.05 + dice.next() * 12.0) * extreme(dice);
    let scale2 = (0.05 + dice.next() * 12.0) * extreme(dice);
    let shear = dice.next() * 4.0 - 2.0;
    let (e, f) = (dice.next() * 40.0 - 5.0, dice.next() * 30.0 - 5.0);
    match kind {
        0 => Matrix::new(cos * scale, sin * scale, -sin * scale2, cos * scale2, e, f),
        1 => Matrix::new(scale, 0.0, shear * scale, scale2, e, f),
        2 => Matrix::new(
            cos,
            sin,
            cos * 1.000_000_1,
            sin * 1.000_000_1 + 1e-9,
            10.0,
            10.0,
        ),
        3 => {
            let (x, y) = (extreme(dice) * dice.next(), extreme(dice) * dice.next());
            Matrix::new(cos * scale, sin * scale, -sin * scale2, cos * scale2, x, y)
        }
        _ => Matrix::new(cos * 3.0, sin * 3.0, -sin * 2.0, cos * 2.0, 20.0, 15.0),
    }
}

/// The arguments of a `drawImage` call: 2 or 8 numbers, some negative or large.
fn random_args(dice: &mut Dice) -> Vec<f64> {
    let r = |dice: &mut Dice, k: f64| {
        let sign = if dice.chance(0.1) { -1.0 } else { 1.0 };
        (dice.next() * 24.0 - 6.0) * sign * k
    };
    if dice.chance(0.5) {
        return vec![r(dice, 1.0), r(dice, 1.0)];
    }
    [1.0 / 3.0, 1.0 / 3.0, 0.5, 0.5, 1.0, 1.0, 2.0, 2.0]
        .iter()
        .map(|&k| r(dice, k))
        .collect()
}

/// A random gradient with one to four stops.
fn random_gradient(dice: &mut Dice) -> crate::GradientRef {
    let g = match dice.below(3) {
        0 => crate::Gradient::linear(
            dice.next() * 30.0,
            dice.next() * 30.0,
            dice.next() * 30.0,
            dice.next() * 30.0,
        ),
        1 => {
            let same = dice.chance(0.3);
            let (x0, y0, r0) = (dice.next() * 30.0, dice.next() * 30.0, dice.next() * 15.0);
            let (x1, y1) = (dice.next() * 30.0, dice.next() * 30.0);
            let r1 = dice.next() * 25.0;
            crate::Gradient::radial(
                x0,
                y0,
                r0,
                if same { x0 } else { x1 },
                if same { y0 } else { y1 },
                r1,
            )
        }
        _ => crate::Gradient::conic(dice.next() * 6.0, dice.next() * 30.0, dice.next() * 30.0),
    };
    for _ in 0..=dice.below(4) {
        let offset = if dice.chance(0.3) { 0.5 } else { dice.next() };
        g.add_color_stop(offset, [dice.byte(), dice.byte(), dice.byte(), dice.byte()]);
    }
    crate::GradientRef(g)
}

/// Fills and strokes with a random gradient.
fn random_gradient_draw(c: &mut Canvas, dice: &mut Dice) {
    let g = random_gradient(dice);
    c.state_mut().fill.gradient = Some(g.clone());
    c.state_mut().stroke.gradient = Some(g);
    c.fill_rect(
        dice.next() * 10.0 - 3.0,
        dice.next() * 10.0 - 3.0,
        dice.next() * 40.0,
        dice.next() * 30.0,
    );
    c.begin_path();
    // An arc with a positive radius cannot fail.
    c.arc((15.0, 12.0), 5.0 + dice.next() * 10.0, (0.0, 5.0), false)
        .ok();
    c.fill(crate::FillRule::NonZero);
    c.state_mut().line.set_width(dice.next() * 3.0);
    c.stroke();
}

/// Draws `src` into `c` with random arguments, or the canvas's own earlier pixels (a held
/// snapshot as the source).
fn random_image_draw(
    c: &mut Canvas,
    src: &Canvas,
    held: Option<std::sync::Arc<tiny_skia::Pixmap>>,
    dice: &mut Dice,
) {
    let args = random_args(dice);
    let own = args.len() == 2 && dice.chance(0.15);
    match held.filter(|_| own) {
        Some(b) => {
            let (w, h) = (f64::from(c.width()), f64::from(c.height()));
            let img = ImageSource {
                width: c.width(),
                height: c.height(),
                data: b.data(),
                origin_clean: true,
            };
            c.draw_image(&img, [0.0, 0.0, w, h], [args[0], args[1], w / 2.0, h / 2.0]);
        }
        None => draw(c, src, &args),
    }
}

/// One random case, drawn on the fast path or, with `general`, on the general one; returns the
/// bytes of the destination canvas.
fn render_random_case(values: &[f64], general: bool) -> Vec<u8> {
    super::FORCE_GENERAL_PATH.with(|g| g.set(general));
    let mut dice = Dice {
        values: values.to_vec(),
        at: 0,
    };
    let memory = DocumentCanvasState::default();
    let src = random_source(&mut dice, &memory);
    let (dw, dh) = (1 + dice.below(40) as u32, 1 + dice.below(30) as u32);
    let mut c = Canvas::new(dw, dh, dice.chance(0.2), &memory);
    c.state_mut().fill.color = [10, 120, 250, 140];
    c.fill_rect(0.0, 0.0, f64::from(dw) / 2.0, f64::from(dh));
    random_clip(&mut c, &mut dice);
    c.state_mut().smoothing = dice.chance(0.4);
    c.state_mut().smoothing_quality = [Quality::Low, Quality::Medium, Quality::High][dice.below(3)];
    if dice.chance(0.4) {
        c.state_mut().global_alpha = dice.next();
    }
    let m = random_matrix(&mut dice);
    let held = c.snapshot();
    c.state_mut().transform = m;
    if dice.below(3) == 0 {
        random_gradient_draw(&mut c, &mut dice);
    } else {
        random_image_draw(&mut c, &src, held, &mut dice);
    }
    super::FORCE_GENERAL_PATH.with(|g| g.set(false));
    c.snapshot().map(|b| b.data().to_vec()).unwrap_or_default()
}

/// M23 step 6: random draws (a `drawImage` of any filter and quality, a gradient fill and stroke;
/// random sources, clips, matrices, alpha, opaque canvases, a held snapshot as the source) have
/// the general path's bytes. The seed is fixed, so a failure repeats; the message names the case.
#[test]
fn random_draws_equal_the_general_path() {
    let mut seed = 0x0f0f_1357_2468_ace1_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    for case in 0..RANDOM_CASES {
        let values: Vec<f64> = (0..3000).map(|_| next()).collect();
        assert!(
            render_random_case(&values, false) == render_random_case(&values, true),
            "random case {case} (seed 0x0f0f_1357_2468_ace1) differs between the fast and the general path"
        );
    }
}

/// The number of cases of [`random_draws_equal_the_general_path`], chosen so that the test runs
/// in a few seconds.
const RANDOM_CASES: u32 = 1400;
