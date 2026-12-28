//! The values of Chromium are of `getImageData` on a 40 x 40 canvas.

use super::FULL_LAYERS;
use crate::{Canvas, Composite, DocumentCanvasState, FillRule, FillStyle, ImageSource, Shadow};

fn canvas() -> Canvas {
    Canvas::new(40, 40, false, &DocumentCanvasState::default())
}

fn pixel(c: &Canvas, x: i64, y: i64) -> [u8; 4] {
    let mut out = vec![0; 4];
    c.read_pixels(x, y, 1, 1, &mut out);
    [out[0], out[1], out[2], out[3]]
}

fn blue() -> FillStyle {
    FillStyle {
        color: [0, 0, 255, 255],
        ..FillStyle::default()
    }
}

#[test]
fn an_offset_shadow_is_below_the_shape() {
    let mut c = canvas();
    c.state_mut().shadow = Shadow {
        color: [255, 0, 0, 255],
        dx: 10.0,
        ..Shadow::default()
    };
    c.state_mut().fill = blue();
    c.fill_rect(5.0, 5.0, 10.0, 10.0);
    assert_eq!(pixel(&c, 7, 7), [0, 0, 255, 255]);
    assert_eq!(pixel(&c, 17, 7), [255, 0, 0, 255]);
    assert_eq!(pixel(&c, 27, 7), [0; 4]);
}

#[test]
fn a_shadow_of_a_shape_outside_the_canvas_is_drawn() {
    let mut c = canvas();
    c.state_mut().shadow = Shadow {
        color: [0, 0, 0, 255],
        dx: 10_000.0,
        ..Shadow::default()
    };
    c.fill_rect(-9_990.0, 5.0, 10.0, 10.0);
    assert_eq!(pixel(&c, 12, 7), [0, 0, 0, 255]);
    assert_eq!(pixel(&c, 25, 7), [0; 4]);
}

/// Chromium 148 (probe `fx-shadow-fill-blur`, key `b4_row`): `shadowBlur =
/// 4` of a 16 x 16 rectangle shadowed 40 px to the right, the alpha of the
/// row through the middle, from x = 42 (the shadow starts at 48).
#[test]
fn the_blur_is_half_of_shadow_blur() {
    let measured = [
        1, 3, 11, 29, 61, 104, 152, 195, 227, 245, 253, 255, 255, 255, 255, 255, 255, 253, 245,
        227, 195, 152, 104, 61, 29, 11, 3, 1,
    ];
    let mut c = Canvas::new(96, 64, false, &DocumentCanvasState::default());
    c.state_mut().shadow = Shadow {
        color: [0, 0, 0, 255],
        blur: 4.0,
        dx: 140.0,
        ..Shadow::default()
    };
    c.fill_rect(-92.0, 24.0, 16.0, 16.0);
    for (i, &want) in measured.iter().enumerate() {
        let got = i32::from(pixel(&c, 42 + i as i64, 32)[3]);
        assert!(
            (got - want).abs() <= 5,
            "x {}: {got} against {want}",
            42 + i
        );
    }
}

#[test]
fn the_kernel_adds_up_and_the_blur_keeps_the_total_alpha() {
    for sigma in [0.25_f32, 0.5, 1.0, 1.5, 3.0, 7.9] {
        let kernel = super::gaussian_kernel(sigma);
        assert_eq!(kernel.iter().sum::<u32>(), 1 << 16, "sigma {sigma}");
        assert_eq!(kernel.len() % 2, 1);
        assert!(
            kernel
                .iter()
                .zip(kernel.iter().rev())
                .all(|(a, b)| a.abs_diff(*b) <= 1)
        );
    }
    // A point blurred (Gaussian below a deviation of 8, boxes from it) keeps
    // its total alpha within the rounding.
    for sigma in [0.5_f32, 2.0, 7.0, 12.0] {
        let (w, h) = (80, 80);
        let mut plane = vec![0u8; w * h];
        for y in 38..42 {
            for x in 38..42 {
                plane[y * w + x] = 255;
            }
        }
        super::blur_alpha(&mut plane, w, h, sigma);
        let total: u32 = plane.iter().map(|&a| u32::from(a)).sum();
        let want = 16 * 255;
        assert!(total.abs_diff(want) < want / 20, "sigma {sigma}: {total}");
    }
}

#[test]
fn a_huge_blur_and_bad_numbers_are_bounded() {
    let mut c = canvas();
    c.state_mut().shadow = Shadow {
        color: [0, 0, 0, 255],
        blur: 1e9,
        dx: 1e300,
        dy: -1e300,
        text: None,
    };
    for _ in 0..1000 {
        c.fill_rect(0.0, 0.0, 40.0, 40.0);
    }
    c.fill_rect(f64::NAN, 0.0, 1.0, 1.0);
    c.budget.begin_task();
    assert_eq!(pixel(&c, 1, 1), [0, 0, 0, 255]);
}

#[test]
fn a_shadow_takes_the_alpha_of_the_source() {
    let mut c = canvas();
    c.state_mut().shadow = Shadow {
        color: [0, 0, 0, 255],
        dx: 10.0,
        ..Shadow::default()
    };
    c.set_global_alpha(0.5);
    c.state_mut().fill = FillStyle {
        color: [0, 0, 255, 128],
        ..FillStyle::default()
    };
    c.fill_rect(5.0, 5.0, 10.0, 10.0);
    // Chromium: 0,0,255,64 and 0,0,0,64.
    assert_eq!(pixel(&c, 7, 7), [0, 0, 255, 64]);
    assert_eq!(pixel(&c, 18, 7), [0, 0, 0, 64]);
}

/// Draws shapes with a shadow or a filter, near edges, under a clip, a
/// transform and an unbounded operation.
fn scene(c: &mut Canvas) {
    let budget = c.budget.clone();
    let tile = Canvas::new(8, 8, false, &budget);
    let mut tile = tile;
    tile.fill_rect(1.0, 1.0, 5.0, 6.0);
    let tile = tile.snapshot().unwrap();
    let shadow = |c: &mut Canvas, blur: f64, dx: f64, dy: f64| {
        c.state_mut().shadow = Shadow {
            color: [200, 0, 40, 220],
            text: None,
            blur,
            dx,
            dy,
        };
    };
    shadow(c, 6.0, 3.5, -2.25);
    c.fill_rect(-4.0, 30.0, 20.0, 9.5);
    c.fill_rect(50.0, 2.0, 30.0, 8.0);
    // A shape outside the canvas that shadows into it.
    shadow(c, 4.0, 100.0, 0.0);
    c.fill_rect(-90.0, 10.0, 10.0, 20.0);
    shadow(c, 3.0, 2.0, 2.0);
    c.begin_path();
    c.move_to(10.0, 50.0);
    c.line_to(30.0, 12.0);
    c.line_to(33.0, 50.0);
    c.state_mut().line.set_width(6.0);
    c.stroke();
    c.stroke_rect(40.0, 30.0, 14.0, 14.0);
    c.save();
    c.translate(32.0, 32.0);
    c.rotate(0.6);
    c.fill(FillRule::NonZero);
    let image = ImageSource {
        width: 8,
        height: 8,
        data: tile.data(),
        origin_clean: true,
    };
    c.draw_image(&image, [0.0, 0.0, 8.0, 8.0], [5.0, -9.0, 13.0, 11.0]);
    c.restore();
    c.begin_path();
    c.rect(8.0, 8.0, 40.0, 40.0);
    c.clip(FillRule::NonZero);
    shadow(c, 9.0, -5.0, 4.0);
    c.fill_rect(30.0, 30.0, 40.0, 40.0);
    c.state_mut().composite = Composite::Copy;
    c.fill_rect(12.0, 12.0, 9.0, 9.0);
}

#[test]
fn windowed_layers_give_the_pixels_of_whole_layers() {
    let draw = |full: bool| {
        FULL_LAYERS.with(|f| f.set(full));
        let mut c = Canvas::new(64, 64, false, &DocumentCanvasState::default());
        scene(&mut c);
        FULL_LAYERS.with(|f| f.set(false));
        c.snapshot().unwrap().data().to_vec()
    };
    let (windowed, whole) = (draw(false), draw(true));
    assert!(windowed.iter().any(|&v| v != 0));
    let differ = windowed.iter().zip(&whole).filter(|(a, b)| a != b).count();
    assert_eq!(differ, 0);
}

#[test]
fn many_small_shadows_leave_work_for_later_draws() {
    let mut c = Canvas::new(800, 600, false, &DocumentCanvasState::default());
    c.state_mut().shadow = Shadow {
        color: [0, 0, 0, 255],
        text: None,
        blur: 4.0,
        dx: 0.0,
        dy: 0.0,
    };
    for i in 0..2000 {
        c.fill_rect(
            f64::from(i % 40) * 20.0,
            f64::from(i / 40) * 11.0,
            12.0,
            8.0,
        );
    }
    c.state_mut().shadow = Shadow::default();
    c.fill_rect(0.0, 590.0, 10.0, 10.0);
    let mut out = [0; 4];
    c.read_pixels(5, 595, 1, 1, &mut out);
    assert_eq!(out, [0, 0, 0, 255]);
}

/// `cargo test --release -p swb-canvas -- --ignored --nocapture frames`
#[test]
#[ignore = "a timing, not a check"]
fn frames_of_small_shadowed_rectangles() {
    let budget = DocumentCanvasState::default();
    let mut c = Canvas::new(1920, 1080, false, &budget);
    c.state_mut().shadow = Shadow {
        color: [0, 0, 0, 128],
        text: None,
        blur: 8.0,
        dx: 3.0,
        dy: 3.0,
    };
    let start = std::time::Instant::now();
    for _ in 0..60 {
        budget.begin_task();
        for i in 0..60 {
            c.fill_rect(
                f64::from(i % 10) * 190.0,
                f64::from(i / 10) * 175.0,
                60.0,
                40.0,
            );
        }
    }
    println!("60 frames of 60 shadowed rectangles: {:?}", start.elapsed());
    assert!(!budget.exhausted());
}
