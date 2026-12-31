//! Tests of the gradient stops: interpolation in premultiplied space
//! (CSS Images 3 §3.5.3), with the values of Chromium 148 from
//! `tools/probes/gradients.json` (three equal runs).

use swb_style::{Color, LengthPercentage, LinearGradient};

use super::*;
use crate::raster::gradient::{
    GradientRef, MAX_GRADIENT_STOPS, gradient_tile, is_shaded, premultiplied_stops, stop_positions,
};

fn stop(r: u8, g: u8, b: u8, a: u8) -> (Color, Option<LengthPercentage>) {
    (Color::Rgba(Rgba::new(r, g, b, a)), None)
}

/// The gradient across a 100 by 100 box at 90 degrees, shown over `back`:
/// the pixels at x = 0, 16, ..., 96 in the middle row.
fn row(stops: Vec<(Color, Option<LengthPercentage>)>, back: [u8; 3]) -> Vec<[u8; 3]> {
    let gradient = LinearGradient {
        direction: swb_style::GradientDirection::Angle(90.0),
        prefixed: false,
        interpolation: None,
        stops,
        hints: Vec::new(),
        repeating: false,
    };
    let pixmap = gradient_tile(
        &gradient,
        Rgba::BLACK,
        Rect::new(0.0, 0.0, 100.0, 100.0),
        IntSize::from_wh(100, 100).expect("a size"),
    )
    .expect("a pixmap");
    (0..7)
        .map(|k| {
            let px = pixmap.pixel(k * 16, 50).expect("a pixel");
            let behind = 255 - u16::from(px.alpha());
            let over =
                |c: u8, b: u8| (u16::from(c) + (u16::from(b) * behind + 127) / 255).min(255) as u8;
            [
                over(px.red(), back[0]),
                over(px.green(), back[1]),
                over(px.blue(), back[2]),
            ]
        })
        .collect()
}

fn assert_close(got: &[[u8; 3]], expected: &[[u8; 3]], what: &str) {
    for (g, e) in got.iter().zip(expected) {
        for c in 0..3 {
            assert!(
                (i32::from(g[c]) - i32::from(e[c])).abs() <= 3,
                "{what}: got {got:?}, Chromium {expected:?}"
            );
        }
    }
}

#[test]
fn transparent_white_to_a_color_has_no_gray_band() {
    // `linear-gradient(90deg, rgba(255,255,255,0), rgb(16,20,24))`: the
    // dark theme of Wikipedia fades the sticky containers like this.
    let stops = || vec![stop(255, 255, 255, 0), stop(16, 20, 24, 255)];
    assert_close(
        &row(stops(), [255, 255, 255]),
        &[
            [254, 254, 254],
            [215, 216, 217],
            [177, 178, 180],
            [139, 141, 143],
            [101, 103, 106],
            [62, 66, 69],
            [24, 28, 32],
        ],
        "over white",
    );
    assert_close(
        &row(stops(), [16, 32, 48]),
        &[
            [16, 32, 48],
            [16, 30, 44],
            [16, 28, 40],
            [16, 26, 36],
            [16, 24, 32],
            [16, 22, 28],
            [16, 20, 25],
        ],
        "over the dark page",
    );
}

#[test]
fn transparent_to_red_is_red_all_along() {
    assert_close(
        &row(
            vec![stop(0, 0, 0, 0), stop(255, 0, 0, 255)],
            [255, 255, 255],
        ),
        &[
            [255, 254, 254],
            [255, 213, 213],
            [255, 172, 172],
            [255, 131, 131],
            [255, 91, 91],
            [255, 50, 50],
            [255, 9, 9],
        ],
        "transparent to red",
    );
}

#[test]
fn two_semi_transparent_colors() {
    assert_close(
        &row(
            vec![stop(255, 0, 0, 77), stop(0, 0, 255, 204)],
            [255, 255, 255],
        ),
        &[
            [254, 177, 178],
            [221, 157, 190],
            [188, 137, 203],
            [156, 116, 215],
            [123, 96, 227],
            [91, 76, 240],
            [58, 55, 252],
        ],
        "semi-transparent pair",
    );
}

#[test]
fn a_transparent_stop_in_the_middle_has_the_color_of_each_side() {
    // `linear-gradient(90deg, red, transparent, blue)` over the dark page.
    assert_close(
        &row(
            vec![stop(255, 0, 0, 255), stop(0, 0, 0, 0), stop(0, 0, 255, 255)],
            [16, 32, 48],
        ),
        &[
            [252, 0, 0],
            [176, 11, 16],
            [99, 21, 31],
            [23, 31, 47],
            [11, 23, 108],
            [6, 12, 174],
            [1, 2, 240],
        ],
        "red, transparent, blue",
    );
}

#[test]
fn stops_of_one_alpha_are_not_changed() {
    let red = tiny_skia::Color::from_rgba8(255, 0, 0, 255);
    let blue = tiny_skia::Color::from_rgba8(0, 0, 255, 255);
    let stops = vec![(0.0, red), (1.0, blue)];
    assert_eq!(premultiplied_stops(stops.clone()), stops);
    let clear = tiny_skia::Color::from_rgba8(255, 0, 0, 0);
    assert_eq!(
        premultiplied_stops(vec![(0.0, clear), (1.0, clear)]),
        vec![(0.0, clear), (1.0, clear)]
    );
}

#[test]
fn many_stops_stay_within_the_budget() {
    let stops: Vec<(f32, tiny_skia::Color)> = (0..5000)
        .map(|i| {
            let alpha = if i % 2 == 0 { 0 } else { 255 };
            (
                i as f32 / 5000.0,
                tiny_skia::Color::from_rgba8(i as u8, 0, 0, alpha),
            )
        })
        .collect();
    let out = premultiplied_stops(stops);
    // Two stops for each pair, and at most MAX_GRADIENT_STOPS more.
    assert!(
        out.len() <= 2 * (5000 - 1) + MAX_GRADIENT_STOPS,
        "{}",
        out.len()
    );
    assert!(out.windows(2).all(|w| w[0].0 <= w[1].0));
}

/// A stop position in px.
#[allow(clippy::unnecessary_wraps)] // The type of the position of a stop.
fn px(v: f32) -> Option<LengthPercentage> {
    Some(LengthPercentage::Px(v))
}

/// The same as `row`, with a repeating flag.
fn positioned_row(
    stops: Vec<(Color, Option<LengthPercentage>)>,
    repeating: bool,
    back: [u8; 3],
) -> Vec<[u8; 3]> {
    let gradient = LinearGradient {
        direction: swb_style::GradientDirection::Angle(90.0),
        prefixed: false,
        interpolation: None,
        stops,
        hints: Vec::new(),
        repeating,
    };
    let pixmap = gradient_tile(
        &gradient,
        Rgba::BLACK,
        Rect::new(0.0, 0.0, 100.0, 100.0),
        IntSize::from_wh(100, 100).expect("a size"),
    )
    .expect("a pixmap");
    (0..7)
        .map(|k| {
            let p = pixmap.pixel(k * 16, 50).expect("a pixel");
            let behind = 255 - u16::from(p.alpha());
            let over =
                |c: u8, b: u8| (u16::from(c) + (u16::from(b) * behind + 127) / 255).min(255) as u8;
            [
                over(p.red(), back[0]),
                over(p.green(), back[1]),
                over(p.blue(), back[2]),
            ]
        })
        .collect()
}

#[test]
fn a_repeating_gradient_repeats_the_part_between_its_first_and_last_stop() {
    // `repeating-linear-gradient(90deg, rgba(255,255,255,0) 0px, rgb(0,0,0)
    // 20px)` over white, x = 0, 16, ..., 96.
    let stops = vec![
        (Color::Rgba(Rgba::new(255, 255, 255, 0)), px(0.0)),
        (Color::Rgba(Rgba::BLACK), px(20.0)),
    ];
    assert_close(
        &positioned_row(stops, true, [255, 255, 255]),
        &[
            [249, 249, 249],
            [45, 45, 45],
            [96, 96, 96],
            [147, 147, 147],
            [198, 198, 198],
            [249, 249, 249],
            [45, 45, 45],
        ],
        "repeating, white",
    );
}

#[test]
fn a_repeating_gradient_of_semi_transparent_colors() {
    // `repeating-linear-gradient(90deg, rgba(255,0,0,.5) 0px, rgba(0,0,255,.9)
    // 25px, rgba(0,255,0,0) 50px)` over white.
    let stops = vec![
        (Color::Rgba(Rgba::new(255, 0, 0, 128)), px(0.0)),
        (Color::Rgba(Rgba::new(0, 0, 255, 230)), px(25.0)),
        (Color::Rgba(Rgba::new(0, 255, 0, 0)), px(50.0)),
    ];
    assert_close(
        &positioned_row(stops, true, [255, 255, 255]),
        &[
            [250, 125, 129],
            [103, 60, 211],
            [94, 94, 255],
            [241, 241, 255],
            [121, 68, 201],
            [76, 76, 255],
            [223, 223, 255],
        ],
        "repeating, semi-transparent",
    );
}

#[test]
fn a_transparent_stop_before_a_color_and_a_hard_start() {
    // `linear-gradient(90deg, rgba(255,0,0,0) 30%, rgba(255,0,0,0) 30%,
    // rgb(0,128,0) 70%)` over white: the red at the start is not seen.
    let stops = vec![
        (Color::Rgba(Rgba::new(255, 0, 0, 0)), px(30.0)),
        (Color::Rgba(Rgba::new(255, 0, 0, 0)), px(30.0)),
        (Color::Rgba(Rgba::rgb(0, 128, 0)), px(70.0)),
    ];
    assert_close(
        &positioned_row(stops, false, [255, 255, 255]),
        &[
            [255, 255, 255],
            [255, 255, 255],
            [239, 247, 239],
            [137, 196, 137],
            [35, 145, 35],
            [0, 128, 0],
            [0, 128, 0],
        ],
        "transparent red, then green",
    );
}

#[test]
fn stop_positions_follow_the_fixup_of_css_images() {
    let gradient = |stops| LinearGradient {
        direction: swb_style::GradientDirection::Angle(90.0),
        prefixed: false,
        interpolation: None,
        stops,
        hints: Vec::new(),
        repeating: false,
    };
    let c = Color::Rgba(Rgba::BLACK);
    // No positions: spread over the line.
    assert_eq!(
        stop_positions(&gradient(vec![(c, None), (c, None), (c, None)]), 100.0).0,
        vec![0.0, 0.5, 1.0]
    );
    // A run between two positions is spread between them.
    let p = stop_positions(
        &gradient(vec![
            (c, None),
            (c, None),
            (c, px(50.0)),
            (c, None),
            (c, None),
        ]),
        100.0,
    )
    .0;
    assert_eq!(p, vec![0.0, 0.25, 0.5, 0.75, 1.0]);
    // A position before an earlier one moves up to it.
    let p = stop_positions(
        &gradient(vec![(c, px(60.0)), (c, px(20.0)), (c, None)]),
        100.0,
    )
    .0;
    assert_eq!(p, vec![0.6, 0.6, 1.0]);
    // Positions outside the line stay.
    let p = stop_positions(&gradient(vec![(c, px(-50.0)), (c, px(150.0))]), 100.0).0;
    assert_eq!(p, vec![-0.5, 1.5]);
}

#[test]
fn a_gradient_of_one_stop_paints_its_color() {
    // `repeating-linear-gradient(90deg, red)` and `linear-gradient(red)`
    // (M19 step 3a: Chromium 148 paints the color; the parser used to drop
    // them).
    for repeating in [false, true] {
        let area = Rect::new(10.0, 10.0, 40.0, 40.0);
        let p = render(vec![DisplayItem::LinearGradient {
            rect: area,
            tile: area,
            clip: area,
            gradient: Arc::new(LinearGradient {
                direction: swb_style::GradientDirection::Angle(90.0),
                prefixed: false,
                interpolation: None,
                stops: vec![(Color::Rgba(Rgba::rgb(255, 0, 0)), None)],
                hints: Vec::new(),
                repeating,
            }),
            current_color: Rgba::BLACK,
        }]);
        assert_eq!(rgb(&p, 30, 30), (255, 0, 0), "repeating: {repeating}");
        assert_eq!(rgb(&p, 5, 30), (255, 255, 255));
    }
}

/// A gradient item of `tile` over `rect`, black to white to the right.
fn tiled_item(rect: Rect, tile: Rect) -> DisplayItem {
    DisplayItem::LinearGradient {
        rect,
        tile,
        clip: rect,
        gradient: Arc::new(LinearGradient {
            direction: swb_style::GradientDirection::Angle(90.0),
            prefixed: false,
            interpolation: None,
            stops: vec![
                (Color::Rgba(Rgba::BLACK), None),
                (Color::Rgba(Rgba::WHITE), None),
            ],
            hints: Vec::new(),
            repeating: false,
        }),
        current_color: Rgba::BLACK,
    }
}

#[test]
fn a_tiled_gradient_item_repeats_its_tile_at_any_count() {
    let area = Rect::new(10.0, 10.0, 80.0, 80.0);
    // Two 40 px tiles in a row (copies drawn one by one) and sixteen 5 px
    // tiles (one tile rendered and repeated) start dark and end light.
    for (size, count) in [(40_u32, 2_u32), (5, 16)] {
        let tile = Rect::new(10.0, 10.0, size as f32, size as f32);
        let p = render(vec![tiled_item(area, tile)]);
        for column in 0..count {
            let x = 10 + column * size;
            assert!(rgb(&p, x, 20).0 < 60, "start of {column} at {size}");
            assert!(rgb(&p, x + size - 1, 20).0 > 200, "end of {column}");
        }
    }
    // A tile of 1 px over a large area is one pixel of mid gray.
    let big = Rect::new(0.0, 0.0, 100.0, 100.0);
    let p = render(vec![tiled_item(big, Rect::new(0.0, 0.0, 1.0, 1.0))]);
    let (gray, ..) = rgb(&p, 37, 61);
    assert!((100..156).contains(&gray), "gray {gray}");
    // One tile that is the area: the gradient spans the area once.
    let p = render(vec![tiled_item(area, area)]);
    assert_eq!(rgb(&p, 5, 50), (255, 255, 255));
    assert!(rgb(&p, 11, 50).0 < 20);
    assert!(rgb(&p, 88, 50).0 > 235);
}

#[test]
fn transition_hints_follow_the_stops_of_their_pair() {
    let c = Color::Rgba(Rgba::BLACK);
    let percent = |p| Some(LengthPercentage::Percent(p));
    let gradient = LinearGradient {
        direction: swb_style::GradientDirection::Angle(90.0),
        prefixed: false,
        interpolation: None,
        stops: vec![(c, percent(0.4)), (c, None), (c, None)],
        // Before the stop before it: moved up to it.
        hints: vec![(0, LengthPercentage::Percent(0.1))],
        repeating: false,
    };
    let (stops, hints) = stop_positions(&gradient, 100.0);
    assert_eq!(stops, vec![0.4, 0.7, 1.0]);
    assert_eq!(hints, vec![(0, 0.4)]);
}

/// More stops than tiny-skia's shader gets go through `linear.rs`: 100,000 stops on the straight way
/// from red to blue paint what the two ends paint.
#[test]
fn a_gradient_with_many_stops_paints_as_one_with_two() {
    let gradient = |count: u32, angle: f32| LinearGradient {
        direction: swb_style::GradientDirection::Angle(angle),
        prefixed: false,
        interpolation: None,
        stops: (0..count)
            .map(|i| {
                let blue = (i * 255 / (count - 1)) as u8;
                stop(255 - blue, 0, blue, 255)
            })
            .collect(),
        hints: Vec::new(),
        repeating: false,
    };
    let size = IntSize::from_wh(300, 200).expect("a size");
    for angle in [0.0, 37.0, 90.0, 180.0, 270.0] {
        let paint = |count| {
            let g = gradient(count, angle);
            let tile = Rect::new(0.0, 0.0, 300.0, 200.0);
            let pixmap = GradientRef::Linear(&g).tile(Rgba::BLACK, tile, size);
            (is_shaded(&g), pixmap.expect("a pixmap"))
        };
        let (few, many) = (paint(2), paint(100_000));
        assert_eq!((few.0, many.0), (false, true));
        let far = few.1.data().iter().zip(many.1.data());
        let far = far.map(|(a, b)| a.abs_diff(*b)).max();
        assert!(far <= Some(2), "at {angle} degrees: {far:?}");
    }
}
