//! Tests on the Metal device of the machine, without a window. Without a device
//! they pass with a message.

use std::time::Instant;

use super::*;

/// The number of levels that `a` and `b` differ at most.
fn difference(a: &[u8], b: &[u8]) -> u8 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0)
}

/// A compositor, or `None` on a machine without Metal.
fn compositor() -> Option<Compositor> {
    match Compositor::offscreen() {
        Err(CompositorError::NoDevice) => {
            eprintln!("skipped: no Metal device");
            None
        }
        made => Some(made.expect("a compositor")),
    }
}

/// Pixels that `px` gives for each place.
fn image(size: (u32, u32), px: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    (0..size.1)
        .flat_map(|y| (0..size.0).map(move |x| (x, y)))
        .flat_map(|(x, y)| px(x, y))
        .collect()
}

/// Opaque colors without a pattern.
fn noise(x: u32, y: u32) -> [u8; 4] {
    let v = (x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77)).wrapping_mul(0xC2B2_AE3D);
    let v = (v ^ (v >> 15)).to_le_bytes();
    [v[0], v[1], v[2], 255]
}

/// Premultiplied colors without a pattern.
fn thin_noise(x: u32, y: u32) -> [u8; 4] {
    let alpha = noise(y + 1000, x)[0];
    let mut color = noise(x, y).map(|v| (u32::from(v) * u32::from(alpha) / 255) as u8);
    color[3] = alpha;
    color
}

fn add(c: &mut Compositor, id: TextureId, size: (u32, u32), px: impl Fn(u32, u32) -> [u8; 4]) {
    c.create(id, size.0, size.1).expect("a texture");
    let area = PixelArea {
        x: 0,
        y: 0,
        width: size.0,
        height: size.1,
    };
    c.write(id, area, &image(size, px), size.0 as usize * 4);
}

fn all() -> Clip {
    rect(-10_000, -10_000, 20_000, 20_000)
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Clip {
    Clip {
        rect: [left, top, right, bottom],
        rounded: Vec::new(),
    }
}

fn moved(x: f32, y: f32) -> [f32; 9] {
    [1.0, 0.0, x, 0.0, 1.0, y, 0.0, 0.0, 1.0]
}

/// The matrix that applies `b`, then `a`.
fn times(a: [f32; 9], b: [f32; 9]) -> [f32; 9] {
    std::array::from_fn(|k| (0..3).map(|i| a[k / 3 * 3 + i] * b[i * 3 + k % 3]).sum())
}

/// All of the texture `id` of `size` px.
fn quad(id: TextureId, size: (u32, u32), matrix: [f32; 9]) -> Quad {
    Quad {
        texture: id,
        source: [0.0, 0.0, size.0 as f32, size.1 as f32],
        matrix,
        opacity: 1.0,
        clip: all(),
        nearest: false,
    }
}

fn backdrop(rect: [i32; 4], steps: Vec<FilterStep>, below: u32) -> Step {
    Step::Backdrop(Backdrop {
        rect,
        steps,
        opacity: 1.0,
        clip: all(),
        below,
    })
}

fn push(x: i32, y: i32, width: u32, height: u32) -> Step {
    let bounds = TargetArea {
        x,
        y,
        width,
        height,
    };
    Step::Push { bounds }
}

fn pop(opacity: f32) -> Step {
    let clip = all();
    Step::Pop { opacity, clip }
}

fn picture(size: (u32, u32), background: [f32; 3], steps: Vec<Step>) -> Picture {
    Picture {
        size,
        background,
        steps,
    }
}

fn draw(c: &mut Compositor, size: (u32, u32), steps: Vec<Step>) -> Vec<u8> {
    c.pixels(&picture(size, [0.0; 3], steps)).expect("pixels")
}

fn at(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let k = (y * width + x) as usize * 4;
    [pixels[k], pixels[k + 1], pixels[k + 2], pixels[k + 3]]
}

#[test]
fn the_background_is_opaque() {
    let Some(mut c) = compositor() else { return };
    let frame = picture((3, 2), [1.0, 0.2, f32::NAN], Vec::new());
    let pixels = c.pixels(&frame).expect("pixels");
    assert_eq!(pixels, [255, 51, 0, 255].repeat(6));
    assert!(c.gpu_time().is_some());
}

#[test]
fn whole_px_translations_are_exact() {
    let Some(mut c) = compositor() else { return };
    let size = (300, 200);
    add(&mut c, 1, size, noise);
    for (x, y) in [(0, 0), (17, 9), (-31, -5), (250, 190)] {
        for grouped in [false, true] {
            // Off by less than 1/512 px.
            let q = quad(1, size, moved(x as f32 + 0.001, y as f32 - 0.001));
            let steps = if grouped {
                vec![push(3, 2, 280, 220), Step::Quad(q), pop(1.0)]
            } else {
                vec![Step::Quad(q)]
            };
            let pixels = draw(&mut c, (320, 240), steps);
            let expected = image((320, 240), |px, py| {
                let inside = !grouped || ((3..283).contains(&px) && (2..222).contains(&py));
                let (sx, sy) = (px as i32 - x, py as i32 - y);
                if inside && (0..300).contains(&sx) && (0..200).contains(&sy) {
                    noise(sx as u32, sy as u32)
                } else {
                    [0, 0, 0, 255]
                }
            });
            assert!(pixels == expected, "moved by {x}, {y}, group: {grouped}");
        }
    }
}

#[test]
fn a_part_of_a_texture_is_drawn_without_its_border() {
    let Some(mut c) = compositor() else { return };
    add(&mut c, 1, (20, 20), noise);
    let mut q = quad(1, (20, 20), moved(5.0, 5.0));
    q.source = [2.0, 3.0, 10.0, 8.0];
    let pixels = draw(&mut c, (30, 30), vec![Step::Quad(q)]);
    let expected = image((30, 30), |x, y| {
        if (7..17).contains(&x) && (8..16).contains(&y) {
            noise(x - 5, y - 5)
        } else {
            [0, 0, 0, 255]
        }
    });
    assert_eq!(pixels, expected);
}

#[test]
fn opacity_and_alpha_blend_over() {
    let Some(mut c) = compositor() else { return };
    let size = (64, 64);
    add(&mut c, 1, size, thin_noise);
    let background = [51.0, 102.0, 204.0];
    for opacity in [0.0, 0.3, 0.77, 1.0, 5.0] {
        let mut q = quad(1, size, moved(0.0, 0.0));
        q.opacity = opacity;
        let frame = picture(size, background.map(|v| v / 255.0), vec![Step::Quad(q)]);
        let pixels = c.pixels(&frame).expect("pixels");
        let share = opacity.min(1.0);
        let expected = image(size, |x, y| {
            let px = thin_noise(x, y).map(|v| f32::from(v) * share);
            let rest = 1.0 - px[3] / 255.0;
            let over = |k: usize| (px[k] + background[k] * rest).round() as u8;
            [over(0), over(1), over(2), 255]
        });
        assert!(difference(&pixels, &expected) <= 1, "opacity {opacity}");
    }
}

#[test]
fn a_clip_has_hard_edges() {
    let Some(mut c) = compositor() else { return };
    add(&mut c, 1, (40, 40), |_, _| [255; 4]);
    let mut q = quad(1, (40, 40), moved(-3.4, -3.4));
    q.clip = rect(4, 5, 11, 9);
    let pixels = draw(&mut c, (40, 40), vec![Step::Quad(q)]);
    let expected = image((40, 40), |x, y| {
        let inside = (4..11).contains(&x) && (5..9).contains(&y);
        if inside { [255; 4] } else { [0, 0, 0, 255] }
    });
    assert_eq!(pixels, expected);
}

/// The coverage of a rounded box in 255ths, from 32 x 32 points for each px.
fn supersampled(rounded: &RoundedBox, x: u32, y: u32) -> u8 {
    const N: u32 = 32;
    let [left, top, right, bottom] = rounded.rect;
    let inside = |px: f32, py: f32| {
        if px < left || px >= right || py < top || py >= bottom {
            return false;
        }
        let distances = [
            (px - left, py - top),
            (right - px, py - top),
            (right - px, bottom - py),
            (px - left, bottom - py),
        ];
        distances
            .iter()
            .zip(&rounded.radii)
            .all(|(&(dx, dy), &(rx, ry))| {
                let (u, v) = (1.0 - dx / rx, 1.0 - dy / ry);
                !(dx < rx && dy < ry) || u * u + v * v <= 1.0
            })
    };
    let place = |start: u32, k: u32| start as f32 + (k as f32 + 0.5) / N as f32;
    let count = (0..N * N)
        .filter(|k| inside(place(x, k % N), place(y, k / N)))
        .count();
    (count as f32 * 255.0 / (N * N) as f32).round() as u8
}

#[test]
fn rounded_clips_have_the_coverage_of_the_box() {
    let Some(mut c) = compositor() else { return };
    let size = (64, 64);
    add(&mut c, 1, size, |_, _| [255; 4]);
    let even = |r: f32| [(r, r); 4];
    let cases = [
        ([4.0, 4.0, 60.0, 60.0], even(8.0)),
        ([4.0, 4.0, 60.0, 60.0], even(28.0)),
        ([4.3, 5.7, 59.1, 44.4], even(12.5)),
        ([10.25, 10.5, 50.75, 30.125], even(1.0)),
        ([10.25, 10.5, 50.75, 30.125], even(0.4)),
        ([2.0, 2.0, 62.0, 40.0], [(30.0, 19.0); 4]),
        ([2.0, 2.0, 62.0, 40.0], [(25.0, 4.0); 4]),
        ([2.5, 2.5, 30.5, 62.0], [(3.0, 25.0); 4]),
        (
            [1.2, 1.4, 61.0, 61.9],
            [(5.0, 9.0), (0.0, 0.0), (20.0, 2.0), (30.0, 31.0)],
        ),
        // Smaller than a few px.
        ([20.3, 20.6, 23.5, 23.8], even(1.6)),
        ([20.3, 20.6, 21.1, 40.0], even(0.4)),
        ([20.2, 20.2, 20.9, 20.9], even(0.35)),
    ];
    let mut most = 0;
    for (rect, radii) in cases {
        let rounded = RoundedBox { rect, radii };
        let mut q = quad(1, size, moved(0.0, 0.0));
        q.clip.rounded = vec![rounded];
        let direct = draw(&mut c, size, vec![Step::Quad(q.clone())]);
        // The same clip on a group with another origin.
        q.clip.rounded.clear();
        let clip = Clip {
            rounded: vec![rounded],
            ..all()
        };
        let end = Step::Pop { opacity: 1.0, clip };
        let steps = vec![push(1, 1, 63, 63), Step::Quad(q), end];
        let grouped = draw(&mut c, size, steps);
        let expected = image(size, |x, y| {
            let v = supersampled(&rounded, x, y);
            [v, v, v, 255]
        });
        let off = difference(&direct, &expected).max(difference(&grouped, &expected));
        assert!(off <= 6, "{rounded:?}: {off} levels");
        most = most.max(off);
    }
    eprintln!("rounded clips: at most {most} levels");
}

#[test]
fn several_rounded_boxes_cut_each_other() {
    let Some(mut c) = compositor() else { return };
    add(&mut c, 1, (64, 64), |_, _| [255; 4]);
    let circle = |x: f32| RoundedBox {
        rect: [x, 10.0, x + 40.0, 50.0],
        radii: [(20.0, 20.0); 4],
    };
    let mut q = quad(1, (64, 64), moved(0.0, 0.0));
    q.clip.rounded = vec![circle(0.0), circle(20.0)];
    let pixels = draw(&mut c, (64, 64), vec![Step::Quad(q.clone())]);
    assert_eq!(at(&pixels, 64, 30, 30), [255; 4]);
    for x in [10, 50] {
        assert_eq!(at(&pixels, 64, x, 30), [0, 0, 0, 255]);
    }
    // More than the shader takes: nothing.
    q.clip.rounded = vec![circle(0.0); MAX_ROUNDED + 1];
    let pixels = draw(&mut c, (64, 64), vec![Step::Quad(q)]);
    assert_eq!(pixels, [0, 0, 0, 255].repeat(64 * 64));
}

/// 8 x 8 tiles of 32 x 24 px with a border of 1 px, all of one color. They are
/// at `start`, `start` in their layer, which `m` maps back to 0, 0 first.
fn tiles(compositor: &mut Compositor, color: [u8; 4], start: f32, m: [f32; 9]) -> Vec<Step> {
    let m = times(m, moved(-start, -start));
    let mut steps = Vec::new();
    for k in 0..64_u8 {
        let id = u64::from(k);
        add(compositor, id, (34, 26), |_, _| color);
        let x = start + f32::from(k % 8) * 32.0;
        let y = start + f32::from(k / 8) * 24.0;
        let mut q = quad(id, (34, 26), times(m, moved(x - 1.0, y - 1.0)));
        q.source = [1.0, 1.0, 32.0, 24.0];
        steps.push(Step::Quad(q));
    }
    steps
}

/// Checks that the px inside the image of `width` x `height` px under `m` have
/// one color, and returns how many there are.
fn assert_no_seam(pixels: &[u8], size: (u32, u32), extent: (f32, f32), m: [f32; 9]) -> usize {
    let m = m.map(f64::from);
    let place = |x: f64, y: f64| {
        let w = m[6] * x + m[7] * y + m[8];
        let px = (m[0] * x + m[1] * y + m[2]) / w;
        let py = (m[3] * x + m[4] * y + m[5]) / w;
        (px, py)
    };
    let (w, h) = (f64::from(extent.0), f64::from(extent.1));
    let outline = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| place(x, y));
    let mut color = None;
    let mut count = 0;
    for y in 0..size.1 {
        for x in 0..size.0 {
            let (px, py) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let inside = (0..4).all(|k| {
                let ((ax, ay), (bx, by)) = (outline[k], outline[(k + 1) % 4]);
                let cross = (bx - ax) * (py - ay) - (by - ay) * (px - ax);
                cross > 1.5 * (bx - ax).hypot(by - ay)
            });
            if inside {
                let found = at(pixels, size.0, x, y);
                assert_eq!(*color.get_or_insert(found), found, "px {x}, {y}");
                count += 1;
            }
        }
    }
    count
}

#[test]
fn tiles_join_without_a_seam() {
    let Some(mut c) = compositor() else { return };
    let size = (500, 500);
    let turned = |degrees: f32, scale: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (s, t) = (sin * scale, cos * scale);
        times(
            moved(251.3, 248.9),
            times([t, -s, 0.0, s, t, 0.0, 0.0, 0.0, 1.0], moved(-128.0, -96.0)),
        )
    };
    let mut matrices: Vec<[f32; 9]> = Vec::new();
    for degrees in [0.0, 0.01, 1.0, 7.3, 30.0, 45.0, 90.0, 133.7, 271.0] {
        for scale in [0.37, 1.0, 1.1, 1.5] {
            matrices.push(turned(degrees, scale));
        }
    }
    // Far down a long page: the tiles' own matrices round more.
    for degrees in 1..40 {
        matrices.push(turned(degrees as f32 * 2.3, 1.3));
    }
    // With a perspective.
    for depth in [0.0005, 0.002] {
        let mut m = turned(12.0, 1.2);
        (m[6], m[7]) = (depth, -depth / 3.0);
        matrices.push(m);
    }
    let far = matrices.len() - 41..matrices.len() - 2;
    for (k, m) in matrices.into_iter().enumerate() {
        let start = if far.contains(&k) { 9000.0 } else { 0.0 };
        // Opaque: a gap shows. Translucent: a double edge shows too.
        for color in [[255; 4], [100, 50, 20, 128]] {
            let steps = tiles(&mut c, color, start, m);
            let pixels = draw(&mut c, size, steps);
            let count = assert_no_seam(&pixels, size, (256.0, 192.0), m);
            assert!(count > 4000, "{count} px inside, {m:?}");
        }
    }
}

/// A bilinear sample of a texture with transparent px around it.
fn sample(size: (u32, u32), px: impl Fn(u32, u32) -> [u8; 4], x: f64, y: f64) -> [f64; 4] {
    let (left, top) = ((x - 0.5).floor(), (y - 0.5).floor());
    let (fx, fy) = (x - 0.5 - left, y - 0.5 - top);
    let mut sum = [0.0; 4];
    for (dx, dy, weight) in [
        (0.0, 0.0, (1.0 - fx) * (1.0 - fy)),
        (1.0, 0.0, fx * (1.0 - fy)),
        (0.0, 1.0, (1.0 - fx) * fy),
        (1.0, 1.0, fx * fy),
    ] {
        let (sx, sy) = (left + dx, top + dy);
        if sx >= 0.0 && sy >= 0.0 && sx < f64::from(size.0) && sy < f64::from(size.1) {
            let color = px(sx as u32, sy as u32);
            for k in 0..4 {
                sum[k] += weight * f64::from(color[k]);
            }
        }
    }
    sum
}

/// The inverse of a matrix, up to a factor.
fn inverse(m: [f64; 9]) -> [f64; 9] {
    let minor = |a: usize, b: usize, c: usize, d: usize| m[a] * m[d] - m[b] * m[c];
    [
        minor(4, 5, 7, 8),
        -minor(1, 2, 7, 8),
        minor(1, 2, 4, 5),
        -minor(3, 5, 6, 8),
        minor(0, 2, 6, 8),
        -minor(0, 2, 3, 5),
        minor(3, 4, 6, 7),
        -minor(0, 1, 6, 7),
        minor(0, 1, 3, 4),
    ]
}

#[test]
fn a_perspective_maps_each_px() {
    let Some(mut c) = compositor() else { return };
    let (size, target) = ((128, 128), (200, 200));
    let smooth = |x: u32, y: u32| [(x * 2) as u8, (y * 2) as u8, ((x + y) % 32 * 4) as u8, 255];
    add(&mut c, 1, size, smooth);
    // The second one has corners behind the viewer.
    for m in [
        [1.2, 0.1, 20.0, -0.1, 1.1, 30.0, 0.001, 0.002, 1.0_f32],
        [1.0, 0.0, 10.0, 0.0, 1.0, 40.0, -0.01, 0.0, 0.9],
    ] {
        let pixels = draw(&mut c, target, vec![Step::Quad(quad(1, size, m))]);
        let back = inverse(m.map(f64::from));
        let mut drawn = 0;
        for y in 0..target.1 {
            for x in 0..target.0 {
                let (px, py) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                let v: [f64; 3] = std::array::from_fn(|k| {
                    back[3 * k] * px + back[3 * k + 1] * py + back[3 * k + 2]
                });
                let (u, v) = (v[0] / v[2], v[1] / v[2]);
                let w = f64::from(m[6]) * u + f64::from(m[7]) * v + f64::from(m[8]);
                let edge = u.min(v).min(128.0 - u).min(128.0 - v);
                let found = at(&pixels, target.0, x, y);
                if w <= 0.0 || edge < -0.1 {
                    assert_eq!(found, [0, 0, 0, 255], "px {x}, {y} is outside");
                } else if edge > 0.6 && w > 0.01 {
                    let expected = sample(size, smooth, u, v);
                    for k in 0..3 {
                        let off = (f64::from(found[k]) - expected[k]).abs();
                        assert!(off <= 1.6, "px {x}, {y}: {found:?}, not {expected:?}");
                    }
                    drawn += 1;
                }
            }
        }
        assert!(drawn > 5000, "{drawn} px");
    }
}

#[test]
fn a_fraction_of_a_px_is_bilinear_or_nearest() {
    let Some(mut c) = compositor() else { return };
    let size = (32, 32);
    add(&mut c, 1, size, noise);
    let mut q = quad(1, size, moved(0.25, 0.5));
    let pixels = draw(&mut c, size, vec![Step::Quad(q.clone())]);
    for (x, y) in [(1, 1), (9, 20), (31, 31)] {
        let expected = sample(size, noise, f64::from(x) + 0.25, f64::from(y));
        for (found, expected) in at(&pixels, 32, x, y).iter().zip(expected).take(3) {
            assert!((f64::from(*found) - expected).abs() <= 1.6);
        }
    }
    q.matrix = [3.0, 0.0, 0.0, 0.0, 3.0, 0.0, 0.0, 0.0, 1.0];
    q.nearest = true;
    let pixels = draw(&mut c, (96, 96), vec![Step::Quad(q)]);
    assert_eq!(pixels, image((96, 96), |x, y| noise(x / 3, y / 3)));
}

#[test]
fn groups_nest() {
    let Some(mut c) = compositor() else { return };
    add(&mut c, 1, (100, 100), |_, _| [255; 4]);
    let white = || Step::Quad(quad(1, (100, 100), moved(0.0, 0.0)));
    // Each group is 2 px smaller on each side and has the opacity 0.9.
    let mut steps = Vec::new();
    for k in 0..12 {
        steps.push(push(2 * k, 2 * k, 100 - 4 * k as u32, 100 - 4 * k as u32));
    }
    steps.push(white());
    steps.extend((0..12).map(|_| pop(0.9)));
    let pixels = draw(&mut c, (100, 100), steps);
    let expected = (255.0 * 0.9_f32.powi(12)).round() as u8;
    let found = at(&pixels, 100, 50, 50);
    assert!(
        found[0].abs_diff(expected) <= 6,
        "{found:?}, not {expected}"
    );
    assert_eq!(at(&pixels, 100, 21, 50), [0, 0, 0, 255]);
    assert_eq!(at(&pixels, 100, 22, 50), found);

    // Two draws in a group do not show through each other.
    let steps = vec![push(0, 0, 100, 100), white(), white(), pop(0.5)];
    let pixels = draw(&mut c, (100, 100), steps);
    assert!(at(&pixels, 100, 50, 50)[0].abs_diff(128) <= 1);
}

#[test]
fn groups_in_a_row_share_surfaces() {
    let Some(mut c) = compositor() else { return };
    let size = (256, 256);
    // More surfaces than a pass may hold.
    let mut steps = Vec::new();
    for k in 0..20_u32 {
        let id = u64::from(k);
        add(&mut c, id, (10, 256), |_, _| [(k * 10) as u8, 50, 90, 255]);
        steps.push(push(0, 0, 256, 256));
        steps.push(Step::Quad(quad(id, (10, 256), moved(k as f32 * 10.0, 0.0))));
        steps.push(pop(1.0));
    }
    let pixels = draw(&mut c, size, steps.clone());
    let expected = image(size, |x, _| match x / 10 {
        k @ 0..20 => [(k * 10) as u8, 50, 90, 255],
        _ => [0, 0, 0, 255],
    });
    assert_eq!(pixels, expected);
    let kept = c.pool.len();
    assert!(kept <= 5, "{kept} surfaces");
    draw(&mut c, size, steps);
    assert_eq!(c.pool.len(), kept);
    // Frames that need none free them, but not the target itself.
    for _ in 0..8 {
        draw(&mut c, size, Vec::new());
    }
    assert_eq!(c.pool.len(), 1);
}

const INVERT: ColorStep = ColorStep::Linear {
    slope: -1.0,
    intercept: 1.0,
};

#[test]
fn a_backdrop_reads_the_surface_that_it_names() {
    let Some(mut c) = compositor() else { return };
    let size = (60, 60);
    add(&mut c, 1, size, noise);
    add(&mut c, 2, (10, 60), |_, _| [200, 100, 0, 255]);
    let inverted = |[r, g, b, a]: [u8; 4]| [255 - r, 255 - g, 255 - b, a];
    let invert = || vec![FilterStep::Colors(vec![INVERT])];
    let below = || Step::Quad(quad(1, size, moved(0.0, 0.0)));
    let bar = || Step::Quad(quad(2, (10, 60), moved(20.0, 0.0)));
    let area = [10, 5, 50, 40];
    let inside = |x: u32, y: u32| (10..50).contains(&x) && (5..40).contains(&y);

    // On the target; then a draw over it.
    let steps = vec![below(), backdrop(area, invert(), 0), bar()];
    let pixels = draw(&mut c, size, steps);
    let expected = image(size, |x, y| match (x, y) {
        (20..30, _) => [200, 100, 0, 255],
        _ if inside(x, y) => inverted(noise(x, y)),
        _ => noise(x, y),
    });
    assert_eq!(pixels, expected);

    // In a group it sees only the group: the bar.
    let group = |below: u32| {
        vec![
            push(5, 5, 50, 50),
            bar(),
            backdrop(area, invert(), below),
            pop(1.0),
        ]
    };
    let mut steps = vec![below()];
    steps.extend(group(0));
    let pixels = draw(&mut c, size, steps);
    let expected = image(size, |x, y| match (x, y) {
        (20..30, 5..40) => [55, 155, 255, 255],
        (20..30, 40..55) => [200, 100, 0, 255],
        _ => noise(x, y),
    });
    assert_eq!(pixels, expected);

    // Through the group: the target, over the bar.
    let mut steps = vec![below()];
    steps.extend(group(1));
    let pixels = draw(&mut c, size, steps);
    let expected = image(size, |x, y| match (x, y) {
        _ if inside(x, y) => inverted(noise(x, y)),
        (20..30, 40..55) => [200, 100, 0, 255],
        _ => noise(x, y),
    });
    assert_eq!(pixels, expected);
}

/// A direct Gaussian blur of `size` px with mirrored edges.
fn gaussian(pixels: &[u8], size: (u32, u32), sigma: f64) -> Vec<u8> {
    let (width, height) = (size.0 as usize, size.1 as usize);
    let mut values: Vec<f64> = pixels.iter().map(|v| f64::from(*v)).collect();
    let radius = (5.0 * sigma).ceil() as i64;
    let mirror = |at: i64, len: usize| {
        let at = at.rem_euclid(2 * len as i64) as usize;
        if at < len { at } else { 2 * len - 1 - at }
    };
    let weights: Vec<f64> = (-radius..=radius)
        .map(|d| (-((d * d) as f64) / (2.0 * sigma * sigma)).exp())
        .collect();
    let total: f64 = weights.iter().sum();
    for (len, step, lines, line_step) in
        [(width, 4, height, width * 4), (height, width * 4, width, 4)]
    {
        let before = values.clone();
        for line in 0..lines {
            for channel in 0..4 {
                let start = line * line_step + channel;
                for x in 0..len {
                    let sum: f64 = (-radius..=radius)
                        .zip(&weights)
                        .map(|(d, w)| w * before[start + mirror(x as i64 + d, len) * step])
                        .sum();
                    values[start + x * step] = sum / total;
                }
            }
        }
    }
    values.iter().map(|v| v.round() as u8).collect()
}

/// Large opaque shapes: a blur changes them much more than noise.
fn shapes(x: u32, y: u32) -> [u8; 4] {
    match (x, y) {
        (30..50, _) => [255, 255, 255, 255],
        (_, 0..4) => [255, 0, 0, 255],
        (100..102, 20..60) => [0, 255, 40, 255],
        _ if (x / 16 + y / 16).is_multiple_of(2) => [0, 0, 160, 255],
        _ => [20, 90, 0, 255],
    }
}

#[test]
fn a_blur_is_a_gaussian_with_mirrored_edges() {
    let Some(mut c) = compositor() else { return };
    let size = (150, 90);
    add(&mut c, 1, size, shapes);
    add(&mut c, 2, size, noise);
    // An odd size, so that the places of the wide blurs do not fit.
    let area = [7, 3, 138, 82];
    let extent = (131, 79);
    let shape: fn(u32, u32) -> [u8; 4] = shapes;
    for (id, px) in [(1, shape), (2, noise)] {
        for sigma in [0.5, 1.0, 2.5, 6.0, 8.0, 13.0, 21.0, 46.0, 90.0, 200.0] {
            let below = Step::Quad(quad(id, size, moved(0.0, 0.0)));
            let blur = backdrop(area, vec![FilterStep::Blur(sigma)], 0);
            let pixels = draw(&mut c, size, vec![below, blur]);
            let found = image(extent, |x, y| at(&pixels, size.0, x + 7, y + 3));
            let source = image(extent, |x, y| px(x + 7, y + 3));
            let off = difference(&found, &gaussian(&source, extent, f64::from(sigma)));
            eprintln!("texture {id}, sigma {sigma}: at most {off} levels");
            assert!(off <= 4, "sigma {sigma}: {off} levels");
            // Nothing outside the box.
            for (x, y) in [(6, 40), (138, 40), (70, 2), (70, 82)] {
                assert_eq!(at(&pixels, size.0, x, y), px(x, y));
            }
        }
    }
}

#[test]
fn a_blur_in_a_transparent_group_is_premultiplied() {
    let Some(mut c) = compositor() else { return };
    let size = (80, 60);
    let half = |x: u32, _: u32| if x < 40 { [255, 0, 0, 255] } else { [0; 4] };
    add(&mut c, 1, size, half);
    // Alone in the group, through a copy: the result replaces nothing.
    let steps = vec![
        push(0, 0, 80, 60),
        Step::Quad(quad(1, size, moved(0.0, 0.0))),
        push(0, 0, 80, 60),
        backdrop([0, 0, 80, 60], vec![FilterStep::Blur(5.0)], 1),
        pop(1.0),
        backdrop(
            [0, 0, 80, 60],
            vec![FilterStep::Colors(vec![ColorStep::Opacity(0.0)])],
            0,
        ),
        pop(1.0),
    ];
    let pixels = draw(&mut c, size, steps);
    let blurred = gaussian(&image(size, half), size, 5.0);
    for x in 0..80 {
        let k = (30 * 80 + x) as usize * 4;
        let [red, alpha] = [blurred[k], blurred[k + 3]].map(f32::from);
        // Over the unblurred half.
        let expected = if x < 40 { 255.0 } else { red };
        assert_eq!(red, alpha);
        let found = f32::from(at(&pixels, 80, x, 30)[0]);
        assert!(
            (found - expected).abs() <= 2.0,
            "px {x}: {found}, not {expected}"
        );
    }
}

/// The formulas of the color steps, as in `swb-paint` (`filter.rs`).
fn stepped(px: [u8; 4], steps: &[ColorStep]) -> [f32; 4] {
    if px[3] == 0 {
        return [0.0; 4];
    }
    let mut alpha = f32::from(px[3]) / 255.0;
    let mut rgb = [px[0], px[1], px[2]].map(|v| f32::from(v) / f32::from(px[3]));
    for step in steps {
        match *step {
            ColorStep::Linear { slope, intercept } => {
                rgb = rgb.map(|v| (v * slope + intercept).clamp(0.0, 1.0));
            }
            ColorStep::Matrix(m) => {
                let row = |k: usize| m[k] * rgb[0] + m[k + 1] * rgb[1] + m[k + 2] * rgb[2];
                rgb = [row(0), row(3), row(6)].map(|v| v.clamp(0.0, 1.0));
            }
            ColorStep::Opacity(factor) => alpha = (alpha * factor).clamp(0.0, 1.0),
        }
    }
    [rgb[0] * alpha, rgb[1] * alpha, rgb[2] * alpha, alpha].map(|v| v * 255.0)
}

#[test]
fn color_steps_follow_the_formulas() {
    let Some(mut c) = compositor() else { return };
    let size = (64, 64);
    add(&mut c, 1, size, thin_noise);
    let saturate = ColorStep::Matrix([
        1.63, -0.572, -0.058, -0.17, 1.228, -0.058, -0.17, -0.572, 1.742,
    ]);
    let bright = ColorStep::Linear {
        slope: 1.7,
        intercept: -0.2,
    };
    for steps in [
        vec![INVERT],
        vec![saturate],
        vec![bright, saturate, INVERT],
        vec![ColorStep::Opacity(0.4), bright, ColorStep::Opacity(1.5)],
        Vec::new(),
    ] {
        // The result in a group of its own: what is below does not show.
        let pixels = draw(
            &mut c,
            size,
            vec![
                push(0, 0, 64, 64),
                Step::Quad(quad(1, size, moved(0.0, 0.0))),
                push(0, 0, 64, 64),
                backdrop([0, 0, 64, 64], vec![FilterStep::Colors(steps.clone())], 1),
                pop(1.0),
                pop(1.0),
            ],
        );
        let expected = image(size, |x, y| {
            let px = thin_noise(x, y);
            let new = stepped(px, &steps);
            // The result over the group, on black.
            let rest = 1.0 - new[3] / 255.0;
            let over = |k: usize| (new[k] + f32::from(px[k]) * rest).round() as u8;
            [over(0), over(1), over(2), 255]
        });
        let off = difference(&pixels, &expected);
        assert!(off <= 2, "{steps:?}: {off} levels");
    }
}

#[test]
fn colors_run_before_and_after_a_blur() {
    let Some(mut c) = compositor() else { return };
    let size = (90, 70);
    add(&mut c, 1, size, shapes);
    let all_px = [0, 0, 90, 70];
    let strong = ColorStep::Linear {
        slope: 3.0,
        intercept: -1.0,
    };
    let colored = |pixels: &[u8]| -> Vec<u8> {
        let px = pixels.as_chunks::<4>().0.iter();
        px.flat_map(|px| stepped(*px, &[strong]).map(|v| v.round() as u8))
            .collect()
    };
    let source = image(size, shapes);
    let colors = || FilterStep::Colors(vec![strong]);
    for sigma in [3.0, 20.0] {
        let blur = || FilterStep::Blur(sigma);
        let blurred = |pixels: &[u8]| gaussian(pixels, size, f64::from(sigma));
        // The slope makes the difference of the blur three times larger.
        for (steps, expected, most) in [
            (vec![colors(), blur()], blurred(&colored(&source)), 3),
            (vec![blur(), colors()], colored(&blurred(&source)), 7),
            (
                vec![blur(), colors(), blur()],
                blurred(&colored(&blurred(&source))),
                4,
            ),
        ] {
            let below = Step::Quad(quad(1, size, moved(0.0, 0.0)));
            let pixels = draw(
                &mut c,
                size,
                vec![below, backdrop(all_px, steps.clone(), 0)],
            );
            let off = difference(&pixels, &expected);
            assert!(off <= most, "{steps:?}: {off} levels");
        }
    }
}

#[test]
fn backdrops_have_opacity_and_a_clip() {
    let Some(mut c) = compositor() else { return };
    let size = (40, 40);
    add(&mut c, 1, size, |_, _| [200, 200, 200, 255]);
    let step = Step::Backdrop(Backdrop {
        rect: [-50, 0, 30, 90],
        steps: vec![FilterStep::Blur(9.0), FilterStep::Colors(vec![INVERT])],
        opacity: 0.5,
        clip: Clip {
            rect: [0, 0, 40, 40],
            rounded: vec![RoundedBox {
                rect: [0.0, 0.0, 40.0, 40.0],
                radii: [(20.0, 20.0); 4],
            }],
        },
        below: 0,
    });
    let below = Step::Quad(quad(1, size, moved(0.0, 0.0)));
    let pixels = draw(&mut c, size, vec![below, step]);
    let grey = |x: u32, y: u32| at(&pixels, 40, x, y)[0];
    // Half of 200 and half of 55.
    assert!(grey(15, 20).abs_diff(128) <= 1);
    assert_eq!((grey(0, 0), grey(35, 20)), (200, 200));
}

#[test]
fn bad_input_draws_nothing() {
    let Some(mut c) = compositor() else { return };
    let size = (32, 32);
    add(&mut c, 1, size, |_, _| [255; 4]);
    c.create(2, 8, 8).expect("a texture that nobody writes");
    let good = || quad(1, size, moved(0.0, 0.0));
    let (nan, inf) = (f32::NAN, f32::INFINITY);
    let mut steps = vec![
        pop(1.0),
        Step::Quad(quad(99, size, moved(0.0, 0.0))),
        Step::Quad(quad(2, (8, 8), moved(0.0, 0.0))),
        push(0, 0, 0, 10),
        Step::Quad(good()),
        push(0, 0, 32, 32),
        Step::Quad(good()),
        pop(1.0),
        pop(1.0),
        push(i32::MAX, i32::MIN, u32::MAX, u32::MAX),
        Step::Quad(good()),
        pop(1.0),
        backdrop([0, 0, 0, 0], vec![FilterStep::Blur(3.0)], 0),
        backdrop([20, 20, 10, 10], Vec::new(), 0),
        backdrop([0, 0, 32, 32], vec![FilterStep::Blur(3.0)], 7),
        backdrop(
            [i32::MIN, i32::MIN, i32::MAX, i32::MAX],
            vec![
                FilterStep::Blur(nan),
                FilterStep::Blur(inf),
                FilterStep::Blur(-inf),
                FilterStep::Colors(vec![ColorStep::Matrix([nan; 9]), ColorStep::Opacity(inf)]),
            ],
            0,
        ),
    ];
    for v in [nan, -1.0, 0.0] {
        steps.extend([push(0, 0, 32, 32), Step::Quad(good()), pop(v)]);
        steps.push(Step::Quad(Quad {
            opacity: v,
            ..good()
        }));
    }
    for source in [[nan; 4], [0.0, 0.0, inf, 1.0], [50.0, 0.0, 9.0, 9.0]] {
        steps.push(Step::Quad(Quad { source, ..good() }));
    }
    for matrix in [
        [nan; 9],
        [0.0; 9],
        [inf; 9],
        [f32::MAX; 9],
        moved(1e20, 0.0),
    ] {
        steps.push(Step::Quad(Quad { matrix, ..good() }));
    }
    for rect in [[nan; 4], [5.0, 5.0, 5.0, 9.0], [9.0, 9.0, 5.0, 5.0]] {
        let mut q = good();
        let radii = [(nan, inf); 4];
        q.clip.rounded = vec![RoundedBox { rect, radii }];
        steps.push(Step::Quad(q));
    }
    let mut q = good();
    q.clip.rect = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
    steps.push(Step::Quad(q));
    let black = [0, 0, 0, 255].repeat(32 * 32);
    assert_eq!(draw(&mut c, size, steps), black);

    // Numbers without an end are still a box.
    let mut q = good();
    let radii = [(inf, nan); 4];
    let rect = [-inf, -inf, inf, inf];
    q.clip.rounded = vec![RoundedBox { rect, radii }];
    assert_eq!(
        at(&draw(&mut c, size, vec![Step::Quad(q)]), 32, 9, 9),
        [255; 4]
    );

    // A group without an end is still drawn.
    let open = vec![push(0, 0, 32, 32), push(0, 0, 32, 32), Step::Quad(good())];
    assert_eq!(draw(&mut c, size, open), [255; 4].repeat(32 * 32));

    // Too many groups: the inner ones draw nothing, the ends still match.
    let mut deep: Vec<Step> = (0..100).map(|_| push(0, 0, 32, 32)).collect();
    deep.push(Step::Quad(good()));
    deep.extend((0..100).map(|_| pop(1.0)));
    assert_eq!(draw(&mut c, size, deep), black);
}

#[test]
fn bad_sizes_are_errors() {
    let Some(mut c) = compositor() else { return };
    let side = c.max_side();
    for (width, height) in [(0, 5), (5, 0), (side + 1, 1), (u32::MAX, u32::MAX)] {
        let bad = |e| matches!(e, CompositorError::BadSize(w, h) if (w, h) == (width, height));
        assert!(c.create(1, width, height).is_err_and(bad));
        let frame = picture((width, height), [0.0; 3], Vec::new());
        assert!(c.pixels(&frame).is_err_and(bad));
        assert!(c.present(&frame).is_err_and(bad));
    }
    c.create(1, side, 1).expect("the largest side");
    let frame = picture((4, 4), [0.0; 3], Vec::new());
    let result = c.present(&frame);
    assert!(matches!(result, Err(CompositorError::NoWindow)));
}

#[test]
fn a_part_of_a_texture_can_be_written() {
    let Some(mut c) = compositor() else { return };
    let size = (40, 30);
    let part = PixelArea {
        x: 5,
        y: 7,
        width: 10,
        height: 6,
    };
    let inside = |x: u32, y: u32| (5..15).contains(&x) && (7..13).contains(&y);
    let show = |c: &mut Compositor| {
        let q = quad(1, size, moved(0.0, 0.0));
        draw(c, size, vec![Step::Quad(q)])
    };
    // The rest is transparent. The rows are 13 px apart, the last is shorter.
    c.create(1, size.0, size.1).expect("a texture");
    let mut rows = image((13, 6), |x, y| if x < 10 { noise(x, y) } else { [1; 4] });
    rows.truncate(rows.len() - 3 * 4);
    c.write(1, part, &rows, 13 * 4);
    let expected = image(size, |x, y| {
        if inside(x, y) {
            noise(x - 5, y - 7)
        } else {
            [0, 0, 0, 255]
        }
    });
    assert_eq!(show(&mut c), expected);

    // Two writes before one frame: the second is on top.
    add(&mut c, 1, size, |_, _| [9, 9, 9, 255]);
    c.write(1, part, &rows, 13 * 4);
    let expected = image(size, |x, y| {
        if inside(x, y) {
            noise(x - 5, y - 7)
        } else {
            [9, 9, 9, 255]
        }
    });
    assert_eq!(show(&mut c), expected);

    // Bad ones change nothing.
    let areas = [
        (40, 0, 1, 1),
        (35, 0, 6, 1),
        (0, 0, 0, 5),
        (u32::MAX, 0, 2, 1),
        (0, 0, u32::MAX, u32::MAX),
        (0, 0, 10, 7),
    ];
    for (x, y, width, height) in areas {
        let area = PixelArea {
            x,
            y,
            width,
            height,
        };
        c.write(1, area, &rows, 13 * 4);
    }
    c.write(1, part, &rows, 9 * 4);
    c.write(1, part, &rows, usize::MAX);
    c.write(1, part, &[], 13 * 4);
    c.write(77, part, &rows, 13 * 4);
    assert_eq!(show(&mut c), expected);
}

#[test]
fn many_textures_come_and_go() {
    let Some(mut c) = compositor() else { return };
    // 3 GB in all, some of them drawn.
    for round in 0..3000_u64 {
        let color = [(round % 251) as u8, 7, 7, 255];
        c.create(round, 512, 512).expect("a texture");
        let area = PixelArea {
            x: 0,
            y: 0,
            width: 512,
            height: 512,
        };
        c.write(round, area, &color.repeat(512 * 512), 512 * 4);
        if round % 100 == 99 {
            let q = quad(round, (512, 512), moved(0.0, 0.0));
            let pixels = draw(&mut c, (8, 8), vec![Step::Quad(q)]);
            assert_eq!(pixels, color.repeat(64));
        }
        c.remove(round.wrapping_sub(2));
    }
    assert_eq!(c.tiles.len(), 2);
    assert!(c.running.len() <= MAX_WRITERS + 1);
    c.remove(2998);
    c.remove(2998);
    c.remove(2999);
    assert_eq!(c.tiles.len(), 0);
}

/// The measurement of ADR 0187: 6016 x 3384 px, three layers of tiles of
/// 1024 x 256 px over all of it, and a backdrop of 6016 x 250 px.
#[test]
#[ignore = "a measurement; run it alone with --release"]
fn measure() {
    let Some(mut c) = compositor() else { return };
    let size = (6016, 3384);
    let tile = (1024, 256);
    let mut layers = Vec::new();
    let mut id = 0;
    for layer in 0..3_u32 {
        for k in 0..6 * 14 {
            let color = if layer == 0 { noise } else { thin_noise };
            add(&mut c, id, tile, color);
            let (x, y) = ((k % 6) * 1024, (k / 6) * 256);
            layers.push(quad(id, tile, moved(x as f32, y as f32 - 100.0)));
            id += 1;
        }
    }
    let steps = |turn: f32, sigma: Option<f32>| {
        let (sin, cos) = turn.sin_cos();
        let m = [cos, -sin, 0.0, sin, cos, 0.0, 0.0, 0.0, 1.0];
        let mut steps: Vec<Step> = Vec::new();
        for q in &layers {
            let matrix = times(m, q.matrix);
            steps.push(Step::Quad(Quad {
                matrix,
                ..q.clone()
            }));
        }
        let blur = sigma.map(|sigma| vec![FilterStep::Blur(sigma)]);
        steps.extend(blur.map(|blur| backdrop([0, 0, 6016, 250], blur, 0)));
        steps
    };
    let mut nested = steps(0.0, Some(46.0));
    nested.insert(84, push(0, 0, 6016, 3384));
    nested.insert(169, pop(0.5));
    let mut rounded = steps(0.0, None);
    for step in &mut rounded {
        if let Step::Quad(q) = step {
            q.clip.rounded = vec![RoundedBox {
                rect: [0.0, 0.0, 6016.0, 3384.0],
                radii: [(40.0, 40.0); 4],
            }];
        }
    }
    let six = |sigma: f32| {
        let mut steps = steps(0.0, None);
        steps.extend((0..6).map(|k| {
            backdrop(
                [0, 500 * k, 6016, 500 * k + 250],
                vec![FilterStep::Blur(sigma)],
                0,
            )
        }));
        steps
    };
    let all_px = [0, 0, 6016, 3384];
    let mut whole = steps(0.0, None);
    whole.push(backdrop(all_px, vec![FilterStep::Blur(46.0)], 0));
    for (name, steps) in [
        ("tiles", steps(0.0, None)),
        ("tiles, backdrop (the goal)", steps(0.0, Some(46.0))),
        ("tiles turned, backdrop", steps(0.05, Some(46.0))),
        ("tiles, backdrop sigma 7.9", steps(0.0, Some(7.9))),
        ("a layer in a group, backdrop", nested),
        ("tiles in a rounded clip", rounded),
        ("tiles, 6 backdrops", six(46.0)),
        ("tiles, backdrop of all px", whole),
    ] {
        let frame = picture(size, [1.0; 3], steps);
        let mut cpu = Vec::new();
        let mut gpu = Vec::new();
        for _ in 0..60 {
            let (cpu_time, gpu_time) = timed(&mut c, &frame);
            cpu.push(cpu_time);
            gpu.push(gpu_time);
        }
        cpu.sort();
        gpu.sort();
        eprintln!(
            "{name}: {} steps, CPU {:.2?} (most {:.2?}), GPU {:.2?} (most {:.2?})",
            frame.steps.len(),
            cpu[30],
            cpu[59],
            gpu[30],
            gpu[59],
        );
    }
}

/// The time of the CPU to plan, encode and commit a frame, and of the graphics
/// card to draw it. The same work as `present`, without a drawable.
fn timed(c: &mut Compositor, frame: &Picture) -> (Duration, Duration) {
    let size = frame.size;
    let side = c.max_side();
    let target = c
        .pool
        .take(&c.gpu.device, TARGET_FORMAT, size, side)
        .expect("a target");
    let start = Instant::now();
    let commands = autoreleasepool(|_| {
        c.collect().expect("no failure");
        let commands = c.gpu.commands().expect("commands");
        c.encode(&commands, frame, &target.texture, target.size)
            .expect("encoded");
        commands.commit();
        c.committed(commands.clone(), true);
        commands
    });
    let cpu = start.elapsed();
    commands.waitUntilCompleted();
    c.pool.give_back(target);
    (cpu, c.gpu_time().expect("a finished frame"))
}
