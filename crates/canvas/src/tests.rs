//! Unit tests of the canvas: fills, clears, the pixel transfers, the state,
//! the limits. The pixel lists are in the form of the probe's `D()`: hex
//! RGBA per pixel, runs as `value*count`.

use super::*;

pub(crate) fn red() -> FillStyle {
    FillStyle {
        color: [255, 0, 0, 255],
        text: None,
        gradient: None,
        pattern: None,
    }
}

/// The probe's `D(ctx, x, y, w, h)`.
pub(crate) fn d(canvas: &Canvas, x: i64, y: i64, w: u32, h: u32) -> String {
    let mut out = vec![0u8; (w * h * 4) as usize];
    canvas.read_pixels(x, y, w, h, &mut out);
    let mut parts: Vec<String> = Vec::new();
    let mut last: Option<String> = None;
    let mut n = 0;
    for p in out.as_chunks::<4>().0 {
        let [r, g, b, a] = *p;
        let s = format!("{r:02x}{g:02x}{b:02x}{a:02x}");
        if Some(&s) == last.as_ref() {
            n += 1;
        } else {
            if let Some(l) = last.take() {
                parts.push(if n > 1 { format!("{l}*{n}") } else { l });
            }
            last = Some(s);
            n = 1;
        }
    }
    if let Some(l) = last {
        parts.push(if n > 1 { format!("{l}*{n}") } else { l });
    }
    parts.join(" ")
}

#[test]
fn fractional_fill_rects_have_chromiums_coverage() {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(16, 16, false, &memory);
    let cases: [([f64; 4], &str); 6] = [
        (
            [0.5, 0.5, 1.0, 1.0],
            "ff000040*2 00000000*6 ff000040*2 00000000*54",
        ),
        ([0.1, 0.1, 0.8, 0.8], "ff0000a1 00000000*63"),
        ([0.2, 0.2, 0.2, 0.2], "ff000009 00000000*63"),
        ([2.5, 2.5, 0.5, 0.5], "00000000*18 ff00003f 00000000*45"),
        (
            [3.3, 3.7, 1.4, 1.6],
            "00000000*27 ff000035*2 00000000*6 ff0000b3*2 00000000*6 ff000035*2 00000000*19",
        ),
        (
            [0.0, 0.0, 0.5, 16.0],
            "ff00007f 00000000*7 ff00007f 00000000*7 ff00007f 00000000*7 ff00007f 00000000*7 ff00007f 00000000*7 ff00007f 00000000*7 ff00007f 00000000*7 ff00007f 00000000*7",
        ),
    ];
    for ([x, y, w, h], want) in cases {
        c.clear_rect(0.0, 0.0, 16.0, 16.0);
        c.state_mut().fill = red();
        c.fill_rect(x, y, w, h);
        assert_eq!(d(&c, 0, 0, 8, 8), want, "fillRect({x}, {y}, {w}, {h})");
    }
}

#[test]
fn black_on_white_blends_as_chromium() {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(16, 16, false, &memory);
    c.state_mut().fill.color = [255, 255, 255, 255];
    c.fill_rect(0.0, 0.0, 16.0, 16.0);
    c.state_mut().fill.color = [0, 0, 0, 255];
    c.fill_rect(1.25, 1.75, 2.5, 2.5);
    assert_eq!(
        d(&c, 0, 0, 8, 8),
        "ffffffff*9 cfcfcfff bfbfbfff cfcfcfff ffffffff*5 3f3f3fff 000000ff 3f3f3fff ffffffff*5 3f3f3fff 000000ff 3f3f3fff ffffffff*5 cfcfcfff bfbfbfff cfcfcfff ffffffff*28"
    );
}

#[test]
fn bad_rects_draw_nothing_and_negative_sizes_flip() {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(16, 16, false, &memory);
    c.state_mut().fill.color = [0, 0, 255, 255];
    for r in [
        [f64::NAN, 2.0, 3.0, 3.0],
        [2.0, 2.0, f64::INFINITY, 3.0],
        [
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::INFINITY,
        ],
        [2.0, 2.0, 0.0, 5.0],
        [1e9, 0.0, 3.0, 3.0],
    ] {
        c.fill_rect(r[0], r[1], r[2], r[3]);
    }
    assert_eq!(d(&c, 0, 0, 16, 16), "00000000*256");
    c.fill_rect(5.0, 5.0, -3.0, -3.0);
    assert_eq!(
        d(&c, 0, 0, 8, 8),
        "00000000*18 0000ffff*3 00000000*5 0000ffff*3 00000000*5 0000ffff*3 00000000*27"
    );
    c.fill_rect(-1e9, -1e9, 2e9, 2e9);
    assert_eq!(d(&c, 0, 0, 8, 8), "0000ffff*64");
}

#[test]
fn clear_rect_rounds_and_ignores_alpha_and_operation() {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(16, 16, false, &memory);
    c.state_mut().fill = red();
    c.fill_rect(0.0, 0.0, 16.0, 16.0);
    c.set_global_alpha(0.5);
    c.state_mut().composite = Composite::Multiply;
    c.clear_rect(1.5, 1.5, 3.0, 3.0);
    assert_eq!(
        d(&c, 0, 0, 8, 8),
        "ff0000ff*18 00000000*3 ff0000ff*5 00000000*3 ff0000ff*5 00000000*3 ff0000ff*27"
    );
}

#[test]
fn unbounded_operations_clear_outside_the_shape() {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(8, 8, false, &memory);
    c.state_mut().fill = red();
    c.fill_rect(0.0, 0.0, 8.0, 8.0);
    c.state_mut().composite = Composite::SourceIn;
    c.state_mut().fill.color = [0, 0, 255, 255];
    c.fill_rect(2.0, 2.0, 3.0, 3.0);
    assert_eq!(
        d(&c, 0, 0, 8, 8),
        "00000000*18 0000ffff*3 00000000*5 0000ffff*3 00000000*5 0000ffff*3 00000000*27"
    );
}

#[test]
fn transforms_place_fills() {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(24, 24, false, &memory);
    c.state_mut().fill = red();
    c.translate(2.5, 2.5);
    c.fill_rect(0.0, 0.0, 4.0, 4.0);
    assert_eq!(
        d(&c, 0, 0, 16, 16),
        "00000000*34 ff000040 ff000080*3 ff000040 00000000*11 ff000080 ff0000ff*3 ff000080 00000000*11 ff000080 ff0000ff*3 ff000080 00000000*11 ff000080 ff0000ff*3 ff000080 00000000*11 ff000040 ff000080*3 ff000040 00000000*153"
    );
    c.clear_rect(-10.0, -10.0, 100.0, 100.0);
    c.set_transform(&Matrix::IDENTITY);
    c.translate(8.0, 2.0);
    c.rotate(std::f64::consts::FRAC_PI_2);
    c.fill_rect(0.0, 0.0, 6.0, 3.0);
    assert_eq!(
        d(&c, 0, 0, 16, 16),
        "00000000*37 ff0000ff*3 00000000*13 ff0000ff*3 00000000*13 ff0000ff*3 00000000*13 ff0000ff*3 00000000*13 ff0000ff*3 00000000*13 ff0000ff*3 00000000*136"
    );
    // A singular matrix draws nothing; non-finite numbers are ignored.
    c.clear_rect(0.0, 0.0, 24.0, 24.0);
    c.set_transform(&Matrix::new(1.0, 1.0, 1.0, 1.0, 0.0, 0.0));
    c.fill_rect(0.0, 0.0, 6.0, 6.0);
    c.set_transform(&Matrix::IDENTITY);
    c.translate(f64::NAN, 2.0);
    c.scale(f64::INFINITY, 1.0);
    c.rotate(f64::NAN);
    assert_eq!(c.state().transform, Matrix::IDENTITY);
    assert_eq!(d(&c, 0, 0, 24, 24), "00000000*576");
}

#[test]
fn put_and_get_follow_the_dirty_rect_rules() {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(16, 16, false, &memory);
    let mut img = vec![0u8; 4 * 4 * 4];
    for (i, p) in img.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let i = i as u8;
        p.copy_from_slice(&[i * 16, 255 - i * 16, i * 8, 255]);
    }
    c.write_pixels(&img, (4, 4), (0, 0), (1, 1, 2, 2));
    assert_eq!(
        d(&c, 0, 0, 6, 6),
        "00000000*7 50af28ff 609f30ff 00000000*4 906f48ff a05f50ff 00000000*21"
    );
    c.clear_rect(0.0, 0.0, 16.0, 16.0);
    c.write_pixels(&img, (4, 4), (0, 0), (2, 2, -2, -2));
    assert_eq!(
        d(&c, 0, 0, 6, 6),
        "00ff00ff 10ef08ff 00000000*4 40bf20ff 50af28ff 00000000*28"
    );
    c.clear_rect(0.0, 0.0, 16.0, 16.0);
    c.write_pixels(&img, (4, 4), (-1, 0), (1, 0, 3, 4));
    assert_eq!(
        d(&c, 0, 0, 6, 6),
        "10ef08ff 20df10ff 30cf18ff 00000000*3 50af28ff 609f30ff 708f38ff 00000000*3 906f48ff a05f50ff b04f58ff 00000000*3 d02f68ff e01f70ff f00f78ff 00000000*15"
    );
    // Outside the bitmap reads transparent black.
    assert_eq!(d(&c, 100, 100, 2, 2), "00000000*4");
}

#[test]
fn save_restore_and_the_size_reset() {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(4, 4, false, &memory);
    c.save();
    c.set_global_alpha(0.5);
    c.set_global_alpha(2.0);
    assert_eq!(c.state().global_alpha, 0.5);
    c.restore();
    c.restore();
    assert_eq!(c.state().global_alpha, 1.0);
    for _ in 0..MAX_SAVE_DEPTH + 10 {
        c.save();
    }
    assert_eq!(c.save_depth(), MAX_SAVE_DEPTH);
    for _ in 0..10 {
        c.restore();
    }
    assert_eq!(c.save_depth(), MAX_SAVE_DEPTH);
    c.restore();
    assert_eq!(c.save_depth(), MAX_SAVE_DEPTH - 1);
    c.state_mut().fill = red();
    c.fill_rect(0.0, 0.0, 4.0, 4.0);
    c.translate(1.0, 1.0);
    c.set_size(4, 4);
    assert_eq!(c.save_depth(), 0);
    assert_eq!(*c.state(), DrawState::default());
    assert_eq!(d(&c, 0, 0, 4, 4), "00000000*16");
}

#[test]
fn opaque_canvases_start_and_clear_black() {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(2, 2, true, &memory);
    assert_eq!(d(&c, 0, 0, 2, 2), "000000ff*4");
    c.state_mut().fill = red();
    c.fill_rect(0.0, 0.0, 2.0, 2.0);
    c.clear_rect(0.0, 0.0, 1.0, 1.0);
    assert_eq!(d(&c, 0, 0, 2, 1), "000000ff ff0000ff");
}

#[test]
fn limits_leave_canvases_without_a_bitmap() {
    let memory = DocumentCanvasState::new(64 * 4);
    let a = Canvas::new(8, 8, false, &memory);
    assert!(a.has_bitmap());
    let mut b = Canvas::new(1, 1, false, &memory);
    assert!(!b.has_bitmap());
    b.fill_rect(0.0, 0.0, 1.0, 1.0);
    drop(a);
    assert_eq!(memory.used(), 0);
    b.set_size(2, 2);
    assert!(b.has_bitmap());
    let huge = Canvas::new(MAX_SIDE + 1, 1, false, &DocumentCanvasState::default());
    assert!(!huge.has_bitmap());
    let big = Canvas::new(10_000, 10_000, false, &DocumentCanvasState::default());
    assert!(!big.has_bitmap());
}

/// The pixels of a canvas as premultiplied bytes.
fn bytes(canvas: &Canvas) -> Vec<u8> {
    canvas
        .snapshot()
        .map(|p| p.data().to_vec())
        .unwrap_or_default()
}

/// The premultiplied pixel `(x, y)` as hex, read without `read_pixels` (which
/// the work budget bounds too).
pub(crate) fn px(canvas: &Canvas, x: u32, y: u32) -> String {
    let data = bytes(canvas);
    let i = (y as usize * canvas.width() as usize + x as usize) * 4;
    data.get(i..i + 4).map_or_else(String::new, |p| {
        format!("{:02x}{:02x}{:02x}{:02x}", p[0], p[1], p[2], p[3])
    })
}

fn filled_8x8(memory: &DocumentCanvasState) -> Canvas {
    let mut c = Canvas::new(8, 8, false, memory);
    c.state_mut().fill = red();
    c.fill_rect(0.0, 0.0, 8.0, 8.0);
    c
}

#[test]
fn a_transform_product_that_overflows_draws_nothing() {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(8, 8, false, &memory);
    c.state_mut().fill = red();
    // The review's case: a finite argument each time, an infinite product.
    c.translate(1e308, 1e308);
    c.translate(1e308, 1e308);
    c.scale(-1e150, -1e150);
    assert!(c.state().transform.is_singular());
    c.fill_rect(1e160, 1e160, 1.0, 1.0);
    assert_eq!(d(&c, 0, 0, 8, 8), "00000000*64");
    c.clear_rect(1e160, 1e160, 1.0, 1.0);
    // Variants: a scale product, a rotation after it, a fill of the whole
    // canvas, an operation that is not bounded by the source.
    for build in 0..4 {
        c.set_transform(&Matrix::IDENTITY);
        match build {
            0 => {
                c.scale(1e200, 1e200);
                c.scale(1e200, 1e200);
            }
            1 => {
                c.translate(1e308, 0.0);
                c.translate(1e308, 0.0);
                c.rotate(0.5);
            }
            2 => {
                c.scale(1e308, 1e308);
                c.scale(1e308, 1e308);
                c.translate(-1e300, -1e300);
            }
            _ => {
                c.translate(f64::MAX, f64::MAX);
                c.translate(f64::MAX, f64::MAX);
                c.state_mut().composite = Composite::Copy;
            }
        }
        for (x, y, w, h) in [
            (0.0, 0.0, 8.0, 8.0),
            (1e160, 1e160, 1.0, 1.0),
            (-1e300, -1e300, 2e300, 2e300),
            (0.0, 0.0, f64::MAX, f64::MAX),
        ] {
            c.fill_rect(x, y, w, h);
            c.clear_rect(x, y, w, h);
            assert_eq!(
                d(&c, 0, 0, 8, 8),
                "00000000*64",
                "build {build}, rect {x} {y} {w} {h}"
            );
        }
        c.state_mut().composite = Composite::SourceOver;
    }
    // `setTransform` recovers.
    c.set_transform(&Matrix::IDENTITY);
    c.fill_rect(0.0, 0.0, 1.0, 1.0);
    assert_eq!(d(&c, 0, 0, 2, 1), "ff0000ff 00000000");
}

#[test]
fn a_rectangle_with_a_nan_edge_covers_nothing() {
    // A finite matrix and finite arguments whose sum overflows: `x + w` is
    // infinite, the corner `0 * inf` is NaN.
    let memory = DocumentCanvasState::default();
    let mut c = filled_8x8(&memory);
    c.set_transform(&Matrix::new(0.0, 1.0, 1.0, 0.0, 0.0, 0.0));
    c.clear_rect(f64::MAX, 0.0, f64::MAX, 8.0);
    c.state_mut().fill = FillStyle {
        color: [0, 0, 255, 255],
        text: None,
        gradient: None,
        pattern: None,
    };
    c.fill_rect(f64::MAX, 0.0, f64::MAX, 8.0);
    c.set_transform(&Matrix::IDENTITY);
    assert_eq!(d(&c, 0, 0, 8, 8), "ff0000ff*64");
    for (lo, hi) in [(f64::NAN, 4.0), (0.0, f64::NAN), (f64::NAN, f64::NAN)] {
        assert!(coverage::Axis::new(lo, hi, 8).is_none());
        assert!(coverage::Axis::rounded(lo, hi, 8).is_none());
    }
}

#[test]
fn huge_rotated_fills_stay_in_bounds() {
    let memory = DocumentCanvasState::default();
    let mut c = filled_8x8(&memory);
    c.rotate(0.5);
    for (x, y, w, h) in [
        (-1e300, -1e300, 2e300, 2e300),
        (1e150, 1e150, 1e150, 1e150),
        (-1e17, -1e17, 2e17, 2e17),
    ] {
        c.fill_rect(x, y, w, h);
        c.clear_rect(x, y, w, h);
    }
    // No panic; the bitmap keeps its size.
    assert_eq!(bytes(&c).len(), 8 * 8 * 4);
}

#[test]
fn unbounded_operations_clear_outside() {
    let ops = [
        Composite::SourceIn,
        Composite::SourceOut,
        Composite::DestinationIn,
        Composite::DestinationAtop,
        Composite::Copy,
    ];
    for op in ops {
        assert!(op.unbounded());
        for a in [0u8, 1, 77, 128, 254, 255] {
            for v in [0u8, 1, 100, 255] {
                let dst = [v.min(a), v.min(a), v.min(a), a];
                assert_eq!(
                    composite::blend(op, &Source::TRANSPARENT, dst, 255),
                    [0; 4],
                    "{} over {dst:?}",
                    op.name()
                );
            }
        }
    }
}

/// What a per-pixel pass over the whole bitmap gives (the semantics of an
/// unbounded operation, without the fast path).
fn reference_draw(canvas: &Canvas, rect: (f64, f64, f64, f64), op: Composite) -> Vec<u8> {
    let (w, h) = (canvas.width(), canvas.height());
    let m = canvas.state().transform;
    let st = canvas.state();
    let src = Source::new(st.fill.color, st.global_alpha);
    let shape = coverage::rect_shape(rect, &m, (w, h), true);
    let mut out = bytes(canvas);
    for y in 0..h {
        for x in 0..w {
            let i = (y as usize * w as usize + x as usize) * 4;
            let dst = [out[i], out[i + 1], out[i + 2], out[i + 3]];
            let c = shape.at(x, y);
            let px = if c < 255 {
                let outside = composite::blend(op, &Source::TRANSPARENT, dst, 255);
                if c == 0 {
                    outside
                } else {
                    mix(outside, composite::blend(op, &src, dst, 255), c)
                }
            } else {
                composite::blend(op, &src, dst, c)
            };
            out[i..i + 4].copy_from_slice(&px);
        }
    }
    out
}

#[test]
fn unbounded_fills_equal_the_per_pixel_pass() {
    let memory = DocumentCanvasState::default();
    let ops = [
        Composite::SourceIn,
        Composite::SourceOut,
        Composite::DestinationIn,
        Composite::DestinationAtop,
        Composite::Copy,
    ];
    let rects = [
        (2.0, 3.0, 3.0, 2.0),
        (0.5, 0.5, 2.25, 3.75),
        (-3.0, -3.0, 5.0, 5.0),
        (5.0, 5.0, 9.0, 9.0),
        (20.0, 20.0, 1.0, 1.0),
        (0.0, 0.0, 12.0, 12.0),
    ];
    for op in ops {
        for rotation in [0.0, 0.4] {
            for rect in rects {
                let mut c = Canvas::new(12, 10, false, &memory);
                c.state_mut().fill = FillStyle {
                    color: [10, 200, 90, 255],
                    text: None,
                    gradient: None,
                    pattern: None,
                };
                c.fill_rect(0.0, 0.0, 12.0, 10.0);
                c.state_mut().fill = FillStyle {
                    color: [200, 40, 40, 200],
                    text: None,
                    gradient: None,
                    pattern: None,
                };
                c.state_mut().composite = op;
                c.rotate(rotation);
                let want = reference_draw(&c, rect, op);
                c.fill_rect(rect.0, rect.1, rect.2, rect.3);
                assert_eq!(
                    bytes(&c),
                    want,
                    "{} {rect:?} rotation {rotation}",
                    op.name()
                );
            }
        }
    }
}

#[test]
fn the_work_of_a_task_is_bounded() {
    let memory = DocumentCanvasState::with_limits(DOCUMENT_BYTES, 1000);
    let mut c = Canvas::new(64, 64, false, &memory);
    c.state_mut().fill = red();
    // 10 x 10 = 100 pixels per fill: ten fills use the budget.
    for i in 0..10 {
        c.fill_rect(f64::from(i), 0.0, 1.0, 1.0);
    }
    for _ in 0..10 {
        c.fill_rect(0.0, 10.0, 10.0, 10.0);
    }
    c.fill_rect(30.0, 30.0, 10.0, 10.0);
    assert_eq!(px(&c, 30, 30), "00000000");
    // A rotated fill, a clear and the transfers do nothing either, and a
    // read gives transparent black.
    c.rotate(0.5);
    c.fill_rect(30.0, 0.0, 10.0, 10.0);
    c.clear_rect(0.0, 10.0, 10.0, 10.0);
    assert_eq!(px(&c, 0, 12), "ff0000ff");
    c.write_pixels(&[1, 2, 3, 255], (1, 1), (50, 50), (0, 0, 1, 1));
    assert_eq!(px(&c, 50, 50), "00000000");
    assert_eq!(d(&c, 0, 12, 1, 1), "00000000");
    memory.begin_task();
    c.set_transform(&Matrix::IDENTITY);
    c.fill_rect(30.0, 30.0, 10.0, 10.0);
    assert_eq!(px(&c, 30, 30), "ff0000ff");
    assert_eq!(d(&c, 0, 12, 1, 1), "ff0000ff");
}

#[test]
fn a_loop_of_unbounded_fills_ends() {
    // A `copy` fill of a 512 x 512 canvas costs 262,144 pixels (the whole
    // bitmap): four of them use a budget of 2^20, the fifth does nothing.
    let memory = DocumentCanvasState::with_limits(DOCUMENT_BYTES, 1 << 20);
    let mut c = Canvas::new(512, 512, false, &memory);
    c.state_mut().fill = red();
    c.state_mut().composite = Composite::Copy;
    for _ in 0..4 {
        c.fill_rect(0.0, 0.0, 1.0, 1.0);
    }
    assert_eq!(px(&c, 0, 0), "ff0000ff");
    c.state_mut().fill = FillStyle {
        color: [0, 255, 0, 255],
        text: None,
        gradient: None,
        pattern: None,
    };
    c.fill_rect(0.0, 0.0, 1.0, 1.0);
    assert_eq!(px(&c, 0, 0), "ff0000ff");
}

#[test]
fn snapshots_are_copied_on_the_next_draw() {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(2, 1, false, &memory);
    assert!(c.take_changed());
    assert!(memory.take_changed());
    let before = c.snapshot().unwrap();
    c.state_mut().fill = red();
    c.fill_rect(0.0, 0.0, 1.0, 1.0);
    assert!(c.take_changed());
    assert!(memory.changed());
    assert_eq!(before.data(), &[0u8; 8]);
    assert_eq!(&c.snapshot().unwrap().data()[..4], &[255, 0, 0, 255]);
}

/// M23 step 6: a clear of the whole canvas while a frame holds a snapshot makes a new bitmap:
/// the snapshot keeps the old pixels, the canvas reads transparent black, later draws work; the
/// same without a snapshot, for a rectangle past the canvas, and for an opaque canvas.
#[test]
fn a_whole_clear_leaves_a_held_snapshot_unchanged() {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(8, 8, false, &memory);
    c.state_mut().fill = red();
    c.fill_rect(0.0, 0.0, 8.0, 8.0);
    let held = c.snapshot().expect("a bitmap");
    c.clear_rect(0.0, 0.0, 8.0, 8.0);
    assert_eq!(d(&c, 0, 0, 8, 8), "00000000*64");
    assert!(held.data().chunks(4).all(|p| p == [255, 0, 0, 255]));
    c.fill_rect(1.0, 1.0, 1.0, 1.0);
    assert_eq!(d(&c, 0, 0, 3, 2), "00000000*4 ff0000ff 00000000");
    c.clear_rect(-5.0, -5.0, 100.0, 100.0);
    assert_eq!(d(&c, 0, 0, 8, 8), "00000000*64");
    let mut opaque = Canvas::new(4, 4, true, &memory);
    opaque.state_mut().fill = red();
    opaque.fill_rect(0.0, 0.0, 4.0, 4.0);
    let _held = opaque.snapshot();
    opaque.clear_rect(0.0, 0.0, 4.0, 4.0);
    assert_eq!(d(&opaque, 0, 0, 4, 4), "000000ff*16");
}

/// The cases of [`a_whole_clear_equals_the_general_clear`]: what the canvas has before the
/// clear and how the clear is set up.
const CLEAR_CASES: [&str; 8] = [
    "no snapshot",
    "held snapshot",
    "clip smaller than the canvas",
    "rotated clearRect that covers the canvas",
    "opaque canvas, held snapshot",
    "non-finite argument",
    "past the work budget, held snapshot",
    "past the work budget, no snapshot",
];

/// Runs the clear case `case` of [`CLEAR_CASES`] and returns the pixels of the canvas, the
/// held snapshot and the memory's changed flag, as text.
fn clear_case(case: usize, general: bool) -> String {
    image::FORCE_GENERAL_PATH.with(|g| g.set(general));
    // 256 pixels of work per whole fill or clear: the budget lasts for three of them.
    let limit = if case >= 6 { 600 } else { 1_000_000 };
    let memory = DocumentCanvasState::with_limits(1 << 20, limit);
    let mut c = Canvas::new(16, 16, case == 4, &memory);
    c.state_mut().fill = red();
    c.fill_rect(0.0, 0.0, 16.0, 16.0);
    let held = (matches!(case, 1 | 4 | 6)).then(|| c.snapshot());
    memory.take_changed();
    if case == 2 {
        c.begin_path();
        c.rect(3.0, 3.0, 8.0, 8.0);
        c.clip(FillRule::NonZero);
    }
    if case == 3 {
        c.rotate(0.5);
        c.clear_rect(-30.0, -30.0, 80.0, 80.0);
    } else if case == 5 {
        c.clear_rect(0.0, 0.0, f64::NAN, 16.0);
        c.clear_rect(0.0, 0.0, 16.0, f64::INFINITY);
    } else if case >= 6 {
        // fill 256, clear 512, fill 768 (past 600), then the clear does nothing.
        c.clear_rect(0.0, 0.0, 16.0, 16.0);
        c.fill_rect(0.0, 0.0, 16.0, 16.0);
        c.clear_rect(0.0, 0.0, 16.0, 16.0);
    } else {
        c.clear_rect(0.0, 0.0, 16.0, 16.0);
    }
    let held = held.flatten().map(|b| b.data().to_vec());
    image::FORCE_GENERAL_PATH.with(|g| g.set(false));
    format!(
        "{} held={:?} changed={}",
        d(&c, 0, 0, 16, 16),
        held.map(|h| h.iter().map(|&b| u32::from(b)).sum::<u32>()),
        memory.changed()
    )
}

/// M23 step 6: a `clearRect` of the whole canvas (`clear_all`) leaves the canvas, a held snapshot
/// and the changed flag as the general clear does: with and without a held snapshot, under a
/// clip, rotated, on an opaque canvas, with a non-finite argument, and past the work budget.
#[test]
fn a_whole_clear_equals_the_general_clear() {
    for (case, name) in CLEAR_CASES.iter().enumerate() {
        assert_eq!(
            clear_case(case, false),
            clear_case(case, true),
            "clear case {case}: {name}"
        );
    }
}

/// M23 step 6: the fast path of a gradient fill with `source-over` equals the general path byte
/// for byte: linear, radial (two circles and one in the other) and conic gradients; whole,
/// fractional and rotated rectangles, a path, a hairline stroke (a mask below 255); small fills
/// (no table) and large ones; global alpha; no clip, a clip of whole pixels and one of
/// fractional edges; a translucent backdrop; other operations take the general path in both.
#[test]
fn the_gradient_fast_path_equals_the_general_path() {
    let gradients = || {
        let make = |g: Rc<Gradient>| {
            g.add_color_stop(0.0, [255, 17, 17, 0]);
            g.add_color_stop(0.4, [20, 200, 90, 255]);
            g.add_color_stop(1.0, [231, 33, 51, 128]);
            GradientRef(g)
        };
        [
            make(Gradient::linear(3.0, 5.0, 90.0, 60.0)),
            make(Gradient::radial(48.0, 36.0, 10.0, 48.0, 36.0, 60.0)),
            make(Gradient::radial(20.0, 30.0, 4.0, 60.0, 40.0, 30.0)),
            make(Gradient::conic(0.7, 40.0, 30.0)),
        ]
    };
    let render = |general: bool| {
        image::FORCE_GENERAL_PATH.with(|g| g.set(general));
        let memory = DocumentCanvasState::default();
        let mut out = Vec::new();
        for gradient in gradients() {
            for clip in [
                None,
                Some([4.0, 3.0, 70.0, 50.0]),
                Some([4.5, 3.25, 70.0, 50.0]),
            ] {
                for (alpha, op) in [
                    (1.0, Composite::SourceOver),
                    (0.4, Composite::SourceOver),
                    (1.0, Composite::Multiply),
                ] {
                    let mut c = Canvas::new(96, 72, false, &memory);
                    c.state_mut().fill.color = [10, 120, 250, 140];
                    c.fill_rect(0.0, 0.0, 50.0, 72.0);
                    if let Some([x, y, w, h]) = clip {
                        c.begin_path();
                        c.rect(x, y, w, h);
                        c.clip(FillRule::NonZero);
                    }
                    c.state_mut().global_alpha = alpha;
                    c.state_mut().composite = op;
                    c.state_mut().fill.gradient = Some(gradient.clone());
                    c.state_mut().stroke.gradient = Some(gradient.clone());
                    c.fill_rect(0.0, 0.0, 96.0, 72.0);
                    c.fill_rect(10.5, 7.25, 20.0, 9.5);
                    c.save();
                    c.translate(60.0, 40.0);
                    c.rotate(0.6);
                    c.fill_rect(-15.0, -10.0, 30.0, 20.0);
                    c.restore();
                    c.begin_path();
                    c.arc((30.0, 50.0), 14.0, (0.0, 5.0), false)
                        .expect("a positive radius");
                    c.fill(FillRule::NonZero);
                    c.begin_path();
                    c.move_to(2.0, 70.0);
                    c.line_to(94.0, 3.5);
                    c.state_mut().line.set_width(0.5);
                    c.stroke();
                    out.push(d(&c, 0, 0, 96, 72));
                }
            }
        }
        image::FORCE_GENERAL_PATH.with(|g| g.set(false));
        out
    };
    assert_eq!(render(false), render(true));
}

/// Whether a canvas counts as drawn for `texSubImage2D` (Chrome 159).
#[test]
fn a_canvas_is_drawn_until_it_gets_another_size() {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(4, 4, false, &memory);
    assert!(!c.drawn());
    c.fill_rect(0.0, 0.0, 1.0, 1.0);
    assert!(c.drawn());
    c.reset();
    assert!(c.drawn());
    c.set_size(4, 4);
    assert!(c.drawn());
    c.set_size(4, 5);
    assert!(!c.drawn());
}

#[test]
fn take_bitmap_gives_the_pixels_and_leaves_a_transparent_bitmap() {
    let budget = DocumentCanvasState::default();
    let mut canvas = Canvas::new(2, 1, false, &budget);
    canvas.state_mut().fill = red();
    canvas.fill_rect(0.0, 0.0, 1.0, 1.0);
    let taken = canvas.take_bitmap().expect("a bitmap");
    assert_eq!(taken.data(), [255, 0, 0, 255, 0, 0, 0, 0]);
    assert_eq!(d(&canvas, 0, 0, 2, 1), "00000000*2");
    // The state stays; the bytes of the canvas stay charged once.
    assert_eq!(canvas.state().fill.color, [255, 0, 0, 255]);
    assert_eq!(budget.used(), 8);
    // An opaque canvas gets opaque black.
    let mut opaque = Canvas::new(1, 1, true, &budget);
    opaque.take_bitmap().expect("a bitmap");
    assert_eq!(d(&opaque, 0, 0, 1, 1), "000000ff");
}

#[test]
fn a_canvas_past_the_limits_has_no_bitmap_to_take() {
    let budget = DocumentCanvasState::default();
    let mut canvas = Canvas::new(40_000, 1, false, &budget);
    assert!(canvas.take_bitmap().is_none());
    assert!(
        !canvas.lacks_bitmap(),
        "a size past the limits is no missing bitmap"
    );
    let mut empty = Canvas::new(0, 5, false, &budget);
    assert!(empty.take_bitmap().is_none());
    assert!(bitmap_size_allowed(32_767, 2_048));
    assert!(!bitmap_size_allowed(32_768, 1));
    assert!(!bitmap_size_allowed(32_767, 32_767));
    assert!(!bitmap_size_allowed(0, 1));
    let small = DocumentCanvasState::new(4);
    assert!(Canvas::new(2, 2, false, &small).lacks_bitmap());
}
