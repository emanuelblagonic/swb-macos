//! Large images that are drawn with a scale: a video, or a canvas with
//! fewer pixels than its place on the screen (each WebGL page that does not
//! ask for `devicePixelRatio`, on a screen with 2 device pixels per CSS
//! pixel).
//!
//! The filter is the bilinear one of the general path with the same sample
//! positions: the center of each device pixel, and the edge pixels beyond
//! the edges. The general path loads four source pixels for each device
//! pixel; here two source rows are mixed once for a device row and its
//! pixels take two neighbours each. A channel can differ from the general
//! path by one level (the rounding).

use tiny_skia::{PixmapMut, PixmapRef, Rect, Transform};

use super::copy::{composite_row, whole};
use super::parallel;

/// Where an image lies: its upper left corner and the size of one of its
/// pixels.
#[derive(Clone, Copy, Debug)]
pub(super) struct Placement {
    pub(super) origin: (f32, f32),
    pub(super) scale: (f32, f32),
}

/// The two neighbours of the center of the device pixel `at` along an axis
/// of `len` source pixels, and the part of the second.
fn neighbours(at: i64, origin: f64, scale: f64, len: usize) -> (usize, usize, f32) {
    let position = (at as f64 + 0.5 - origin) / scale - 0.5;
    let first = position.floor();
    let last = len.saturating_sub(1);
    // A cast of a float saturates.
    let index = |v: f64| (v.max(0.0) as usize).min(last);
    (index(first), index(first + 1.0), (position - first) as f32)
}

/// Draws `image` at `place` into `rect`, both in the coordinates that
/// `transform` moves into `target`. With `over` the image is composited
/// (`SourceOver`), else its pixels replace the target's (`Source`). Returns
/// false, and draws nothing, if `rect` is not on whole pixels: then the
/// caller samples.
pub(super) fn scale_image(
    target: &mut PixmapMut<'_>,
    rect: Rect,
    image: PixmapRef<'_>,
    place: Placement,
    transform: Transform,
    over: bool,
) -> bool {
    if !transform.is_identity() && !transform.is_translate() {
        return false;
    }
    let edges = [
        whole(rect.left() + transform.tx),
        whole(rect.top() + transform.ty),
        whole(rect.right() + transform.tx),
        whole(rect.bottom() + transform.ty),
    ];
    let [Some(left), Some(top), Some(right), Some(bottom)] = edges else {
        return false;
    };
    let (sx, sy) = (f64::from(place.scale.0), f64::from(place.scale.1));
    let origin = (
        f64::from(place.origin.0) + f64::from(transform.tx),
        f64::from(place.origin.1) + f64::from(transform.ty),
    );
    let usable = |scale: f64, origin: f64| scale.is_finite() && scale > 0.0 && origin.is_finite();
    if !usable(sx, origin.0) || !usable(sy, origin.1) {
        return false;
    }
    let width = i64::from(target.width());
    let (left, right) = (left.max(0), right.min(width));
    let (top, bottom) = (top.max(0), bottom.min(i64::from(target.height())));
    if left >= right || top >= bottom {
        return true;
    }
    let (source, _) = image.data().as_chunks::<4>();
    let (image_width, image_height) = (image.width() as usize, image.height() as usize);
    // The source columns of the device columns, from the first one in use.
    let mut columns: Vec<_> = (left..right)
        .map(|x| neighbours(x, origin.0, sx, image_width))
        .collect();
    let (Some(&(low, ..)), Some(&(_, high, _))) = (columns.first(), columns.last()) else {
        return true;
    };
    for (a, b, _) in &mut columns {
        *a -= low;
        *b -= low;
    }
    let source_row = |y: usize| source.get(y * image_width + low..=y * image_width + high);

    // All values are between 0 and the size of a pixmap now.
    let rows = (bottom - top) as usize;
    let stride = width as usize * 4;
    let first = top as usize * stride;
    let Some(lines) = target.data_mut().get_mut(first..first + rows * stride) else {
        return false;
    };
    parallel::for_rows(lines, stride, columns.len() * rows, |row, line| {
        let (a, b, part) = neighbours(top + row as i64, origin.1, sy, image_height);
        let start = left as usize * 4;
        let (Some(out), Some(upper), Some(lower)) = (
            line.get_mut(start..start + columns.len() * 4),
            source_row(a),
            source_row(b),
        ) else {
            return;
        };
        let mixed: Vec<[f32; 4]> = upper
            .iter()
            .zip(lower)
            .map(|(u, l)| {
                std::array::from_fn(|c| {
                    let (u, l) = (f32::from(u[c]), f32::from(l[c]));
                    u + (l - u) * part
                })
            })
            .collect();
        if over {
            let mut pixels = vec![0; out.len()];
            spread_row(&mut pixels, &mixed, &columns);
            composite_row(out, &pixels);
        } else {
            spread_row(out, &mixed, &columns);
        }
    });
    true
}

/// The pixels of a device row from the mixed source row.
fn spread_row(out: &mut [u8], mixed: &[[f32; 4]], columns: &[(usize, usize, f32)]) {
    let (out, _) = out.as_chunks_mut::<4>();
    for (out, &(a, b, part)) in out.iter_mut().zip(columns) {
        let (Some(a), Some(b)) = (mixed.get(a), mixed.get(b)) else {
            return;
        };
        for ((out, a), b) in out.iter_mut().zip(a).zip(b) {
            // The nearest level; the cast cuts the fraction off.
            *out = (a + (b - a) * part + 0.5) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::{BlendMode, FilterQuality, Paint, Pattern, Pixmap, SpreadMode};

    fn pixmap(width: u32, height: u32, color: impl Fn(u32, u32) -> [u8; 4]) -> Pixmap {
        let mut pixmap = Pixmap::new(width, height).unwrap();
        for (k, p) in pixmap
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            *p = color(k as u32 % width, k as u32 / width);
        }
        pixmap
    }

    /// The general path of the raster.
    fn sampled(
        target: &mut Pixmap,
        rect: Rect,
        image: &Pixmap,
        place: Placement,
        transform: Transform,
        over: bool,
    ) {
        let paint = Paint {
            shader: Pattern::new(
                image.as_ref(),
                SpreadMode::Pad,
                FilterQuality::Bilinear,
                1.0,
                Transform::from_row(
                    place.scale.0,
                    0.0,
                    0.0,
                    place.scale.1,
                    place.origin.0,
                    place.origin.1,
                ),
            ),
            blend_mode: if over {
                BlendMode::SourceOver
            } else {
                BlendMode::Source
            },
            anti_alias: false,
            ..Paint::default()
        };
        target.fill_rect(rect, &paint, transform, None);
    }

    /// Enlarged, reduced, stretched, moved and cut images differ from the
    /// general path by at most one level.
    #[test]
    fn scaled_images_equal_the_sampled_ones() {
        let clear = pixmap(97, 61, |x, y| {
            let a = if x % 40 < 25 {
                255
            } else {
                (y * 4 % 256) as u8
            };
            let part = |v: u32| (v % 256 * u32::from(a) / 255) as u8;
            [part(x * 91), part(y * 57), part(x * y), a]
        });
        let opaque = pixmap(97, 61, |x, y| [(x * 91) as u8, (y * 57) as u8, 7, 255]);
        let back = pixmap(250, 180, |x, y| [x as u8, y as u8, 9, 255]);
        for (scale, origin, rect, shift) in [
            ((2.0, 2.0), (0.0, 0.0), (0.0, 0.0, 194.0, 122.0), (0.0, 0.0)),
            (
                (2.5, 1.75),
                (3.0, 5.0),
                (10.0, 9.0, 200.0, 90.0),
                (0.0, 0.0),
            ),
            (
                (0.625, 0.75),
                (7.0, 1.0),
                (7.0, 1.0, 60.0, 45.0),
                (0.0, 0.0),
            ),
            (
                (3.0, 3.0),
                (-40.0, -30.0),
                (-40.0, -30.0, 291.0, 183.0),
                (0.0, 0.0),
            ),
            (
                (2.0, 2.0),
                (20.0, 60.0),
                (20.0, 60.0, 194.0, 122.0),
                (0.0, -32.0),
            ),
            (
                (1.7, 2.3),
                (4.5, 2.25),
                (0.0, 0.0, 180.0, 150.0),
                (3.0, 5.0),
            ),
        ] {
            let rect = Rect::from_xywh(rect.0, rect.1, rect.2, rect.3).unwrap();
            let at = Transform::from_translate(shift.0, shift.1);
            let place = Placement { origin, scale };
            for image in [&clear, &opaque] {
                for over in [true, false] {
                    let (mut one, mut two) = (back.clone(), back.clone());
                    sampled(&mut one, rect, image, place, at, over);
                    let done =
                        scale_image(&mut two.as_mut(), rect, image.as_ref(), place, at, over);
                    assert!(done);
                    let most = one
                        .data()
                        .iter()
                        .zip(two.data())
                        .map(|(a, b)| a.abs_diff(*b))
                        .max();
                    assert!(most <= Some(1), "{place:?} over {over}: {most:?}");
                    assert!(!two.data().eq(back.data()), "nothing was drawn");
                }
            }
        }
    }

    #[test]
    fn other_positions_are_left_to_the_sampler() {
        let image = pixmap(20, 20, |_, _| [255; 4]);
        let mut target = Pixmap::new(40, 40).unwrap();
        let mut refused = |rect: (f32, f32, f32, f32), scale, at| {
            let rect = Rect::from_xywh(rect.0, rect.1, rect.2, rect.3).unwrap();
            let place = Placement {
                origin: (0.0, 0.0),
                scale,
            };
            !scale_image(&mut target.as_mut(), rect, image.as_ref(), place, at, true)
        };
        let still = Transform::identity();
        assert!(refused((0.5, 0.0, 10.0, 10.0), (2.0, 2.0), still));
        assert!(refused((0.0, 0.0, 10.0, 10.0), (0.0, 2.0), still));
        assert!(refused((0.0, 0.0, 10.0, 10.0), (f32::NAN, 2.0), still));
        assert!(refused((0.0, 0.0, 10.0, 10.0), (2.0, f32::INFINITY), still));
        assert!(refused(
            (0.0, 0.0, 10.0, 10.0),
            (2.0, 2.0),
            Transform::from_scale(2.0, 2.0)
        ));
        assert!(target.data().iter().all(|v| *v == 0));
    }

    /// `cargo test --release -p swb-paint --lib scale::tests::time -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement"]
    fn time() {
        let image = pixmap(1024, 1024, |x, y| [x as u8, y as u8, 9, 255]);
        let mut target = Pixmap::new(2560, 1636).unwrap();
        let rect = Rect::from_xywh(0.0, 0.0, 2560.0, 1636.0).unwrap();
        let place = Placement {
            origin: (0.0, 0.0),
            scale: (2.5, 1636.0 / 1024.0),
        };
        for general in [true, false, true, false] {
            let start = std::time::Instant::now();
            for _ in 0..20 {
                if general {
                    sampled(
                        &mut target,
                        rect,
                        &image,
                        place,
                        Transform::identity(),
                        true,
                    );
                } else {
                    let still = Transform::identity();
                    let done = scale_image(
                        &mut target.as_mut(),
                        rect,
                        image.as_ref(),
                        place,
                        still,
                        true,
                    );
                    assert!(done);
                }
            }
            println!("general path {general}: {:?}", start.elapsed() / 20);
        }
    }
}
