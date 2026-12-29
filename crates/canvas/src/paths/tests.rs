//! Unit tests of the path, `clip`, gradient and `isPointInPath` members. The
//! expected values are Chromium's (the cases `path-*`, `gradient-*` and
//! `composite-clip-and-restrict-to-source-area` of
//! `tools/probes/canvas-2d.json`; the answers in
//! `crates/engine/tests/data/canvas-2d.json`).

use std::f64::consts::PI;

use crate::tests::{d, red};
use crate::{
    Canvas, Composite, DOCUMENT_BYTES, DocumentCanvasState, FillRule, FillStyle, Gradient,
    GradientRef, Matrix,
};

const NZ: FillRule = FillRule::NonZero;

fn canvas(w: u32, h: u32) -> Canvas {
    let mut c = Canvas::new(w, h, false, &DocumentCanvasState::default());
    c.state_mut().fill = red();
    c
}

/// The alpha of the pixel `(x, y)` (premultiplied bytes).
fn alpha(c: &Canvas, x: u32, y: u32) -> u8 {
    let mut out = [0u8; 4];
    c.read_pixels(i64::from(x), i64::from(y), 1, 1, &mut out);
    out[3]
}

fn gradient_style(g: &std::rc::Rc<Gradient>) -> FillStyle {
    FillStyle {
        color: [0, 0, 0, 255],
        text: None,
        gradient: Some(GradientRef(std::rc::Rc::clone(g))),
        pattern: None,
    }
}

#[test]
fn a_rectangle_path_fills_as_in_chromium() {
    let mut c = canvas(10, 10);
    c.begin_path();
    c.rect(1.5, 1.5, 3.0, 3.0);
    c.fill(NZ);
    // `rect_frac`: the half-covered edges are 0x7f, the corners 0x3f.
    assert_eq!(
        d(&c, 0, 0, 6, 6),
        "00000000*7 ff00003f ff00007f*2 ff00003f 00000000*2 ff00007f ff0000ff*2 ff00007f \
         00000000*2 ff00007f ff0000ff*2 ff00007f 00000000*2 ff00003f ff00007f*2 ff00003f \
         00000000*7"
    );
}

#[test]
fn a_sloped_edge_keeps_its_exact_coverage() {
    // The "minus 1" of a rectangle's edge does not apply to a sloped edge
    // (measured: `path-lines-and-close` triangle): the diagonal pixels of a
    // right triangle are half covered, 0x80.
    let mut c = canvas(6, 6);
    c.begin_path();
    c.move_to(0.0, 0.0);
    c.line_to(4.0, 0.0);
    c.line_to(0.0, 4.0);
    c.fill(NZ);
    assert_eq!(alpha(&c, 3, 0), 0x80);
    assert_eq!(alpha(&c, 0, 3), 0x80);
    assert_eq!(alpha(&c, 2, 1), 0x80);
    assert_eq!(alpha(&c, 1, 1), 255);
}

#[test]
fn the_edge_list_is_charged_to_the_memory_budget_and_given_back() {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(20, 20, false, &memory);
    c.state_mut().fill = red();
    let before = memory.used();
    c.begin_path();
    c.move_to(1.0, 1.0);
    c.line_to(15.0, 3.0);
    c.line_to(5.0, 17.0);
    c.fill(NZ);
    assert_eq!(memory.used(), before);
}

#[test]
fn the_fill_rules_and_the_winding_of_subpaths() {
    let mut c = canvas(10, 10);
    c.begin_path();
    c.rect(1.0, 1.0, 8.0, 8.0);
    c.rect(3.0, 3.0, 4.0, 4.0);
    c.fill(NZ);
    assert_eq!(alpha(&c, 5, 5), 255);
    c.clear_rect(0.0, 0.0, 10.0, 10.0);
    c.fill(FillRule::EvenOdd);
    assert_eq!(alpha(&c, 5, 5), 0);
    assert_eq!(alpha(&c, 2, 2), 255);
    // The inner square the other way round is a hole for `nonzero` too.
    c.clear_rect(0.0, 0.0, 10.0, 10.0);
    c.begin_path();
    c.rect(1.0, 1.0, 8.0, 8.0);
    c.move_to(3.0, 3.0);
    c.line_to(3.0, 7.0);
    c.line_to(7.0, 7.0);
    c.line_to(7.0, 3.0);
    c.close_path();
    c.fill(NZ);
    assert_eq!(alpha(&c, 5, 5), 0);
    assert_eq!(alpha(&c, 2, 2), 255);
}

#[test]
fn a_path_is_not_part_of_the_saved_state() {
    let mut c = canvas(12, 12);
    c.begin_path();
    c.rect(1.0, 1.0, 3.0, 3.0);
    c.save();
    c.begin_path();
    c.rect(8.0, 8.0, 3.0, 3.0);
    c.restore();
    c.fill(NZ);
    assert_eq!(alpha(&c, 9, 9), 255);
    assert_eq!(alpha(&c, 2, 2), 0);
}

#[test]
fn bad_path_calls_change_nothing() {
    let mut c = canvas(10, 10);
    c.begin_path();
    c.move_to(f64::NAN, 1.0);
    c.line_to(f64::INFINITY, 2.0);
    c.rect(f64::NAN, 1.0, 2.0, 2.0);
    assert_eq!(c.arc((1.0, 1.0), f64::NAN, (0.0, 1.0), false), Ok(()));
    assert!(c.arc((1.0, 1.0), -1.0, (0.0, 1.0), false).is_err());
    assert!(
        c.ellipse((1.0, 1.0), (1.0, -1.0), 0.0, (0.0, 1.0), false)
            .is_err()
    );
    assert!(c.arc_to((1.0, 1.0), (2.0, 2.0), -1.0).is_err());
    c.fill(NZ);
    assert_eq!(d(&c, 0, 0, 10, 10), "00000000*100");
    // A singular matrix adds nothing and fills nothing.
    c.scale(0.0, 1.0);
    c.rect(1.0, 1.0, 3.0, 3.0);
    c.set_transform(&Matrix::IDENTITY);
    c.fill(NZ);
    assert_eq!(d(&c, 0, 0, 10, 10), "00000000*100");
}

#[test]
fn points_follow_the_transform_of_their_call() {
    let mut c = canvas(10, 10);
    c.begin_path();
    c.translate(4.0, 0.0);
    c.rect(0.0, 0.0, 2.0, 2.0);
    c.set_transform(&Matrix::IDENTITY);
    c.fill(NZ);
    assert_eq!(alpha(&c, 4, 0), 255);
    assert_eq!(alpha(&c, 0, 0), 0);
    // `isPointInPath` takes canvas coordinates, whatever the transform.
    c.scale(2.0, 2.0);
    assert!(c.is_point_in_path(5.0, 1.0, NZ));
    assert!(!c.is_point_in_path(1.0, 1.0, NZ));
    assert!(!c.is_point_in_path(f64::NAN, 1.0, NZ));
}

#[test]
fn arcs_and_ellipses_make_circles() {
    let mut c = canvas(14, 14);
    c.begin_path();
    assert_eq!(c.arc((7.0, 7.0), 5.0, (0.0, 2.0 * PI), false), Ok(()));
    c.fill(NZ);
    assert_eq!(alpha(&c, 7, 7), 255);
    // The row through the center: Chromium 0xe8 at both edges (within 20).
    for x in [2, 11] {
        let a = i32::from(alpha(&c, x, 7));
        assert!((a - 0xe8).abs() <= 20, "{a}");
    }
    assert_eq!(alpha(&c, 0, 0), 0);
    // A whole turn the other way, and a start that equals the end.
    for (end, ccw) in [(2.0 * PI, true), (-5.0 * PI, true), (5.0 * PI, false)] {
        let mut c = canvas(14, 14);
        c.begin_path();
        assert_eq!(c.arc((7.0, 7.0), 5.0, (0.0, end), ccw), Ok(()));
        c.fill(NZ);
        assert_eq!(alpha(&c, 7, 7), 255, "{end} {ccw}");
    }
    let mut c = canvas(14, 14);
    c.begin_path();
    assert_eq!(c.arc((7.0, 7.0), 5.0, (1.0, 1.0), false), Ok(()));
    c.fill(NZ);
    assert_eq!(d(&c, 0, 0, 14, 14), "00000000*196");
    // `arcTo` rounds a corner: the tangent points are 3 from the corner.
    let mut c = canvas(14, 14);
    c.begin_path();
    c.move_to(1.0, 1.0);
    assert_eq!(c.arc_to((10.0, 1.0), (10.0, 10.0), 3.0), Ok(()));
    c.line_to(10.0, 10.0);
    c.line_to(1.0, 10.0);
    c.fill(NZ);
    // The rounded corner leaves most of the corner pixel empty.
    assert!(alpha(&c, 9, 1) < 60, "{}", alpha(&c, 9, 1));
    assert_eq!(alpha(&c, 5, 5), 255);
    assert_eq!(alpha(&c, 8, 3), 255);
}

#[test]
fn curves_fill() {
    let mut c = canvas(12, 12);
    c.begin_path();
    c.move_to(1.0, 10.0);
    c.quadratic_curve_to(6.0, -4.0, 11.0, 10.0);
    c.fill(NZ);
    assert_eq!(alpha(&c, 6, 8), 255);
    assert_eq!(alpha(&c, 6, 1), 0);
    let mut c = canvas(12, 12);
    c.begin_path();
    c.move_to(1.0, 10.0);
    c.bezier_curve_to(1.0, 0.0, 11.0, 0.0, 11.0, 10.0);
    c.fill(NZ);
    assert_eq!(alpha(&c, 6, 8), 255);
    assert_eq!(alpha(&c, 1, 1), 0);
}

#[test]
fn a_clip_bounds_every_draw() {
    let mut c = canvas(24, 24);
    c.begin_path();
    c.rect(2.0, 2.0, 5.0, 5.0);
    c.clip(NZ);
    c.fill_rect(0.0, 0.0, 24.0, 24.0);
    // The rectangle of whole pixels: 2..7.
    assert_eq!(alpha(&c, 2, 2), 255);
    assert_eq!(alpha(&c, 6, 6), 255);
    assert_eq!(alpha(&c, 7, 7), 0);
    assert_eq!(alpha(&c, 1, 4), 0);
    // `clip` does not consume the path: `fill` fills it.
    c.set_transform(&Matrix::IDENTITY);
    c.clear_rect(0.0, 0.0, 24.0, 24.0);
    assert_eq!(alpha(&c, 3, 3), 0);
    c.fill(NZ);
    assert_eq!(alpha(&c, 3, 3), 255);
    // `clearRect` is clipped too, and `putImageData` is not.
    c.clear_rect(0.0, 0.0, 24.0, 24.0);
    c.fill_rect(0.0, 0.0, 24.0, 24.0);
    c.begin_path();
    c.rect(4.0, 4.0, 10.0, 10.0);
    c.clip(NZ);
    c.clear_rect(0.0, 0.0, 24.0, 24.0);
    assert_eq!(alpha(&c, 5, 5), 0);
    assert_eq!(alpha(&c, 3, 3), 255);
    c.write_pixels(&[1, 2, 3, 255], (1, 1), (20, 20), (0, 0, 1, 1));
    assert_eq!(alpha(&c, 20, 20), 255);
}

#[test]
fn clips_nest_by_intersection_and_follow_save_and_restore() {
    let mut c = canvas(16, 16);
    c.begin_path();
    c.rect(2.0, 2.0, 8.0, 8.0);
    c.clip(NZ);
    c.save();
    c.begin_path();
    c.rect(5.0, 5.0, 8.0, 8.0);
    c.clip(NZ);
    c.fill_rect(0.0, 0.0, 16.0, 16.0);
    assert_eq!(alpha(&c, 4, 4), 0);
    assert_eq!(alpha(&c, 5, 5), 255);
    assert_eq!(alpha(&c, 9, 9), 255);
    assert_eq!(alpha(&c, 10, 10), 0);
    c.restore();
    c.clear_rect(0.0, 0.0, 16.0, 16.0);
    c.fill_rect(0.0, 0.0, 16.0, 16.0);
    assert_eq!(alpha(&c, 3, 3), 255);
    assert_eq!(alpha(&c, 11, 11), 0);
    // Disjoint clips and an empty path clip everything.
    c.begin_path();
    c.rect(12.0, 12.0, 3.0, 3.0);
    c.clip(NZ);
    c.clear_rect(0.0, 0.0, 16.0, 16.0);
    c.fill_rect(0.0, 0.0, 16.0, 16.0);
    // Nothing was cleared or filled.
    assert_eq!(alpha(&c, 3, 3), 255);
    assert_eq!(alpha(&c, 13, 13), 0);
    let mut c = canvas(8, 8);
    c.begin_path();
    c.clip(NZ);
    c.fill_rect(0.0, 0.0, 8.0, 8.0);
    assert_eq!(d(&c, 0, 0, 8, 8), "00000000*64");
    // `reset` and a new size drop the clip.
    c.reset();
    c.state_mut().fill = red();
    c.fill_rect(0.0, 0.0, 8.0, 8.0);
    assert_eq!(alpha(&c, 4, 4), 255);
}

#[test]
fn a_clip_is_anti_aliased() {
    let mut c = canvas(12, 12);
    c.begin_path();
    c.rect(1.5, 1.5, 5.0, 5.0);
    c.clip(NZ);
    c.fill_rect(0.0, 0.0, 12.0, 12.0);
    // The edges 0x80, the corners 0x40 (`rect_frac`).
    assert_eq!(alpha(&c, 1, 1), 0x40);
    assert_eq!(alpha(&c, 2, 1), 0x80);
    assert_eq!(alpha(&c, 1, 2), 0x80);
    assert_eq!(alpha(&c, 3, 3), 255);
    // The mask multiplies the global alpha.
    c.clear_rect(0.0, 0.0, 12.0, 12.0);
    c.state_mut().global_alpha = 0.5;
    c.fill_rect(0.0, 0.0, 12.0, 12.0);
    assert_eq!(alpha(&c, 3, 3), 0x80);
    // Two fractional clips: the coverage multiplies (`0x40` at the corner).
    let mut c = canvas(12, 12);
    c.begin_path();
    c.rect(0.5, 0.5, 6.0, 6.0);
    c.clip(NZ);
    c.begin_path();
    c.rect(2.5, 2.5, 6.0, 6.0);
    c.clip(NZ);
    c.fill_rect(0.0, 0.0, 12.0, 12.0);
    assert_eq!(alpha(&c, 2, 2), 0x40);
    assert_eq!(alpha(&c, 3, 2), 0x80);
    assert_eq!(alpha(&c, 4, 4), 255);
    assert_eq!(alpha(&c, 6, 6), 0x40);
    assert_eq!(alpha(&c, 7, 7), 0);
}

#[test]
fn a_clip_bounds_the_unbounded_operations() {
    let mut c = canvas(8, 8);
    c.fill_rect(0.0, 0.0, 8.0, 8.0);
    c.save();
    c.begin_path();
    c.rect(1.0, 1.0, 5.0, 5.0);
    c.clip(NZ);
    c.state_mut().composite = Composite::Copy;
    c.state_mut().fill.color = [0, 0, 255, 255];
    c.fill_rect(2.0, 2.0, 2.0, 2.0);
    c.restore();
    // `copy` cleared the clip's pixels outside the rectangle and left the
    // rest of the canvas alone.
    assert_eq!(alpha(&c, 2, 2), 255);
    assert_eq!(alpha(&c, 1, 1), 0);
    assert_eq!(alpha(&c, 5, 5), 0);
    assert_eq!(alpha(&c, 0, 0), 255);
    assert_eq!(alpha(&c, 7, 7), 255);
    // A clip with fractional edges mixes the clearing in.
    let mut c = canvas(8, 8);
    c.fill_rect(0.0, 0.0, 8.0, 8.0);
    c.begin_path();
    c.rect(1.5, 1.5, 5.0, 5.0);
    c.clip(NZ);
    c.state_mut().composite = Composite::DestinationIn;
    c.state_mut().fill.color = [0, 0, 255, 0];
    c.fill_rect(2.0, 2.0, 1.0, 1.0);
    assert_eq!(alpha(&c, 3, 3), 0);
    assert_eq!(alpha(&c, 2, 1), 0x7f);
    assert_eq!(alpha(&c, 0, 0), 255);
}

#[test]
fn a_clip_of_a_huge_path_is_bounded_by_the_bitmap() {
    let mut c = canvas(16, 16);
    c.begin_path();
    c.move_to(-1e9, -1e9);
    c.line_to(1e9, -1e9);
    c.line_to(0.0, 1e9);
    c.clip(NZ);
    c.fill_rect(0.0, 0.0, 16.0, 16.0);
    assert_eq!(alpha(&c, 8, 8), 255);
}

#[test]
fn a_linear_gradient_fills_as_chromium_does_within_the_dither() {
    let mut c = canvas(32, 2);
    let g = Gradient::linear(0.0, 0.0, 32.0, 0.0);
    g.add_color_stop(0.0, [0, 0, 0, 255]);
    g.add_color_stop(1.0, [255, 255, 255, 255]);
    c.state_mut().fill = gradient_style(&g);
    c.fill_rect(0.0, 0.0, 32.0, 2.0);
    // Chromium's first and last pixels of the row: 03 0c 14 ... f3 fc.
    let mut out = [0u8; 4];
    for (x, want) in [(0, 3), (1, 12), (2, 20), (30, 243), (31, 252)] {
        c.read_pixels(x, 0, 1, 1, &mut out);
        assert!((i32::from(out[0]) - want).abs() <= 2, "{x}: {out:?}");
    }
    // The coordinates are in the transform at the fill: translate by 4 moves
    // the gradient with the rectangle.
    let mut c = canvas(32, 2);
    let g = Gradient::linear(0.0, 0.0, 8.0, 0.0);
    g.add_color_stop(0.0, [0, 0, 0, 255]);
    g.add_color_stop(1.0, [255, 255, 255, 255]);
    c.state_mut().fill = gradient_style(&g);
    c.translate(4.0, 0.0);
    c.fill_rect(0.0, 0.0, 16.0, 2.0);
    c.read_pixels(4, 0, 1, 1, &mut out);
    assert!(out[0] <= 20, "{out:?}");
    c.read_pixels(12, 0, 1, 1, &mut out);
    assert!(out[0] >= 240, "{out:?}");
    // `globalAlpha` scales the alpha.
    c.set_transform(&Matrix::IDENTITY);
    c.clear_rect(0.0, 0.0, 32.0, 2.0);
    c.state_mut().global_alpha = 0.5;
    c.fill_rect(0.0, 0.0, 32.0, 2.0);
    assert!((i32::from(alpha(&c, 20, 0)) - 128).abs() <= 1);
}

#[test]
fn gradients_that_paint_nothing_and_unbounded_operations() {
    for g in [
        // No stops.
        Gradient::linear(0.0, 0.0, 8.0, 0.0),
        // A point.
        {
            let g = Gradient::linear(2.0, 2.0, 2.0, 2.0);
            g.add_color_stop(0.0, [255, 0, 0, 255]);
            g
        },
    ] {
        let mut c = canvas(8, 8);
        c.state_mut().fill = gradient_style(&g);
        c.fill_rect(0.0, 0.0, 8.0, 8.0);
        assert_eq!(d(&c, 0, 0, 8, 8), "00000000*64");
    }
    // One stop paints its color everywhere.
    let g = Gradient::linear(0.0, 0.0, 8.0, 0.0);
    g.add_color_stop(0.5, [0, 255, 0, 255]);
    let mut c = canvas(8, 8);
    c.state_mut().fill = gradient_style(&g);
    c.fill_rect(0.0, 0.0, 8.0, 8.0);
    assert_eq!(d(&c, 0, 0, 8, 8), "00ff00ff*64");
}

#[test]
fn a_gradient_fills_paths_and_clipped_areas() {
    let mut c = canvas(16, 16);
    let g = Gradient::radial(8.0, 8.0, 0.0, 8.0, 8.0, 8.0);
    g.add_color_stop(0.0, [255, 255, 255, 255]);
    g.add_color_stop(1.0, [0, 0, 0, 255]);
    c.state_mut().fill = gradient_style(&g);
    c.begin_path();
    assert_eq!(c.arc((8.0, 8.0), 6.0, (0.0, 2.0 * PI), false), Ok(()));
    c.fill(NZ);
    let mut out = [0u8; 4];
    c.read_pixels(8, 8, 1, 1, &mut out);
    assert!(out[0] > 225, "{out:?}");
    c.read_pixels(12, 8, 1, 1, &mut out);
    assert!(out[0] < 130 && out[3] == 255, "{out:?}");
    assert_eq!(alpha(&c, 0, 0), 0);
}

#[test]
fn the_work_of_paths_and_clips_is_bounded() {
    // A path whose edges cost more than the budget is not drawn, and a clip
    // that is not made clips everything.
    let memory = DocumentCanvasState::with_limits(DOCUMENT_BYTES, 20_000);
    let mut c = Canvas::new(64, 64, false, &memory);
    c.state_mut().fill = red();
    c.begin_path();
    for i in 0..2000 {
        c.move_to(f64::from(i % 60), 0.0);
        c.line_to(f64::from(i % 60), 64.0);
        c.line_to(f64::from(i % 60) + 1.0, 64.0);
    }
    c.fill(NZ);
    assert_eq!(alpha(&c, 10, 10), 0);
    memory.begin_task();
    c.begin_path();
    c.rect(0.0, 0.0, 10.0, 10.0);
    c.fill(NZ);
    assert_eq!(alpha(&c, 5, 5), 255);
    // The points of a path are work too: a loop of fills of a long path ends.
    let memory = DocumentCanvasState::with_limits(DOCUMENT_BYTES, 1 << 16);
    let mut c = Canvas::new(8, 8, false, &memory);
    c.state_mut().fill = red();
    c.begin_path();
    for i in 0..10_000 {
        c.line_to(f64::from(i % 8), f64::from(i % 5));
    }
    for _ in 0..100 {
        c.fill(NZ);
        c.is_point_in_path(1.0, 1.0, NZ);
    }
    assert!(!c.is_point_in_path(1.0, 1.0, NZ));
}

#[test]
fn clips_are_charged_to_the_memory_budget_and_given_back() {
    // A clip that is not a rectangle of whole pixels holds a mask.
    let memory = DocumentCanvasState::with_limits(1 << 20, 1 << 40);
    let mut c = Canvas::new(100, 100, false, &memory);
    let base = memory.used();
    c.save();
    c.begin_path();
    c.arc((50.0, 50.0), 40.0, (0.0, 2.0 * PI), false).ok();
    c.clip(NZ);
    assert!(memory.used() > base);
    c.restore();
    assert_eq!(memory.used(), base);
    // Past the budget the clip clips everything.
    let memory = DocumentCanvasState::with_limits(100 * 100 * 4 + 1000, 1 << 40);
    let mut c = Canvas::new(100, 100, false, &memory);
    c.state_mut().fill = red();
    c.begin_path();
    c.arc((50.0, 50.0), 40.0, (0.0, 2.0 * PI), false).ok();
    c.clip(NZ);
    c.fill_rect(0.0, 0.0, 100.0, 100.0);
    assert_eq!(alpha(&c, 50, 50), 0);
}

#[test]
fn nested_clips_ten_thousand_deep_end() {
    let mut c = canvas(64, 64);
    for i in 0..10_000 {
        c.save();
        c.begin_path();
        c.rect(0.5 + f64::from(i % 3) * 0.01, 0.5, 60.0, 60.0);
        c.clip(NZ);
    }
    c.fill_rect(0.0, 0.0, 64.0, 64.0);
    for _ in 0..10_000 {
        c.restore();
    }
    assert_eq!(c.save_depth(), 0);
}

#[test]
fn a_path_without_area_contains_only_its_vertices() {
    let mut c = canvas(20, 20);
    c.move_to(2.0, 2.0);
    c.line_to(18.0, 18.0);
    // Chromium (measured): the end of a line is inside, the middle is not.
    assert!(c.is_point_in_path(2.0, 2.0, FillRule::NonZero));
    assert!(c.is_point_in_path(18.0, 18.0, FillRule::NonZero));
    assert!(!c.is_point_in_path(10.0, 10.0, FillRule::NonZero));
    c.close_path();
    assert!(!c.is_point_in_path(10.0, 10.0, FillRule::EvenOdd));
    // A point of one place is not inside, a rectangle without width is a
    // line.
    c.begin_path();
    c.move_to(2.0, 2.0);
    c.line_to(2.0, 2.0);
    assert!(!c.is_point_in_path(2.0, 2.0, FillRule::NonZero));
    c.begin_path();
    c.rect(2.0, 2.0, 0.0, 10.0);
    assert!(c.is_point_in_path(2.0, 2.0, FillRule::NonZero));
    assert!(!c.is_point_in_path(2.0, 5.0, FillRule::NonZero));
    // A path with area keeps its boundary.
    c.begin_path();
    c.rect(2.0, 2.0, 10.0, 10.0);
    assert!(c.is_point_in_path(2.0, 5.0, FillRule::NonZero));
    assert!(c.is_point_in_path(12.0, 12.0, FillRule::NonZero));
}
