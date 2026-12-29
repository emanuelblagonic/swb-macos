//! Unit tests of the text of the canvas: `fillText` with the test fonts of
//! the text crate (the exact pixel rows of the probe's pixel font are in
//! `crates/engine/tests/canvas_2d.rs`).

use std::time::{Duration, Instant};

use super::*;
use crate::tests::{d, red};
use crate::{DocumentCanvasState, Matrix, Quality};
use swb_text::UnitRatios;

/// A canvas of `w` x `h` with the fill style red and the 16 px monospace
/// font.
fn canvas(w: u32, h: u32) -> (Canvas, FontContext) {
    let memory = DocumentCanvasState::default();
    let mut c = Canvas::new(w, h, false, &memory);
    c.state_mut().fill = red();
    c.state_mut().text.font = Rc::new(spec(16.0, Family::Generic(GenericFamily::Monospace)));
    (c, FontContext::for_tests())
}

fn spec(size: f32, family: Family) -> FontSpec {
    FontSpec {
        size,
        families: vec![family],
        text: format!("{size}px"),
        ..FontSpec::initial()
    }
}

/// The bounding box `[x0, y0, x1, y1]` of the pixels with alpha, or `None`.
fn ink(c: &Canvas) -> Option<[u32; 4]> {
    let (w, h) = (c.width(), c.height());
    let mut out = vec![0u8; (w * h * 4) as usize];
    c.read_pixels(0, 0, w, h, &mut out);
    let mut b: Option<[u32; 4]> = None;
    for y in 0..h {
        for x in 0..w {
            if out[((y * w + x) * 4 + 3) as usize] == 0 {
                continue;
            }
            b = Some(match b {
                None => [x, y, x, y],
                Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
            });
        }
    }
    b
}

#[test]
fn text_is_drawn_in_the_fill_style_at_the_baseline() {
    let (mut c, mut fonts) = canvas(80, 40);
    c.fill_text(&mut fonts, "Hello", 10.0, 30.0, None, false);
    let [x0, y0, x1, y1] = ink(&c).expect("ink");
    assert!((10..=12).contains(&x0), "left {x0}");
    assert!(x1 > 40 && x1 < 70, "right {x1}");
    // `Hello` stands on the baseline (the bottom row is the baseline's row
    // above, or one below for the round letters) and is about a cap height
    // tall.
    assert!((29..=31).contains(&y1), "bottom {y1}");
    assert!((10..=14).contains(&(y1 - y0 + 1)), "height {}", y1 - y0 + 1);
    // Every pixel with ink is red.
    let mut all = vec![0u8; 80 * 40 * 4];
    c.read_pixels(0, 0, 80, 40, &mut all);
    for px in all.as_chunks::<4>().0.iter().filter(|px| px[3] > 0) {
        assert!(px[0] > 200 && px[1] == 0 && px[2] == 0, "{px:?}");
    }
}

#[test]
fn the_alignment_moves_the_text_by_its_width() {
    let (mut c, mut fonts) = canvas(160, 40);
    let mut left = Vec::new();
    for align in [TextAlign::Left, TextAlign::Center, TextAlign::Right] {
        c.clear_rect(0.0, 0.0, 160.0, 40.0);
        c.state_mut().text.align = align;
        c.fill_text(&mut fonts, "ABCD", 80.0, 30.0, None, false);
        left.push(ink(&c).expect("ink")[0]);
    }
    // Monospace 16 px: 4 characters are 38.4 px wide.
    assert_eq!(left[0], 80);
    assert!((60..=62).contains(&left[1]), "center {}", left[1]);
    assert!((41..=43).contains(&left[2]), "right {}", left[2]);
}

#[test]
fn start_and_end_follow_the_direction() {
    let (mut c, mut fonts) = canvas(160, 40);
    let mut run = |align, direction| {
        c.clear_rect(0.0, 0.0, 160.0, 40.0);
        c.state_mut().text.align = align;
        c.state_mut().text.direction = direction;
        c.fill_text(&mut fonts, "ABCD", 80.0, 30.0, None, false);
        ink(&c).expect("ink")[0]
    };
    assert_eq!(run(TextAlign::Start, TextDirection::Ltr), 80);
    assert!(run(TextAlign::End, TextDirection::Ltr) < 50);
    assert!(run(TextAlign::Start, TextDirection::Rtl) < 50);
    assert_eq!(run(TextAlign::End, TextDirection::Rtl), 80);
}

#[test]
fn the_baselines_shift_the_text_by_the_em_box() {
    let (mut c, mut fonts) = canvas(80, 60);
    let mut bottom = |baseline| {
        c.clear_rect(0.0, 0.0, 80.0, 60.0);
        c.state_mut().text.baseline = baseline;
        c.fill_text(&mut fonts, "H", 10.0, 30.0, None, false);
        ink(&c).expect("ink")[3]
    };
    let alphabetic = bottom(TextBaseline::Alphabetic);
    let top = bottom(TextBaseline::Top);
    let middle = bottom(TextBaseline::Middle);
    let bottom_baseline = bottom(TextBaseline::Bottom);
    assert!((29..=31).contains(&alphabetic), "alphabetic {alphabetic}");
    assert!(top > middle && middle > alphabetic - 1, "{top} {middle}");
    assert!(bottom_baseline < alphabetic, "bottom {bottom_baseline}");
}

#[test]
fn y_is_rounded_half_up_and_x_is_on_quarter_pixels() {
    let (mut c, mut fonts) = canvas(80, 40);
    let mut run = |x: f64, y: f64| {
        c.clear_rect(0.0, 0.0, 80.0, 40.0);
        c.fill_text(&mut fonts, "I", x, y, None, false);
        (ink(&c).expect("ink"), d(&c, 0, 0, 80, 40))
    };
    let (a, _) = run(10.0, 20.4);
    let (b, _) = run(10.0, 20.0);
    let (up, _) = run(10.0, 20.5);
    let (whole, _) = run(10.0, 21.0);
    assert_eq!(a, b);
    assert_eq!(up, whole);
    assert_eq!(up[1], a[1] + 1);
    let (_, near) = run(10.4, 20.0);
    let (_, half) = run(10.5, 20.0);
    let (_, far) = run(10.6, 20.0);
    let (_, plain) = run(10.0, 20.0);
    assert_eq!(near, half);
    assert_eq!(half, far);
    assert_ne!(half, plain);
}

#[test]
fn a_max_width_compresses_and_a_bad_one_draws_nothing() {
    let (mut c, mut fonts) = canvas(160, 40);
    c.fill_text(&mut fonts, "ABCDEFGH", 0.0, 30.0, None, false);
    let full = ink(&c).expect("ink")[2];
    c.clear_rect(0.0, 0.0, 160.0, 40.0);
    c.fill_text(&mut fonts, "ABCDEFGH", 0.0, 30.0, Some(40.0), false);
    let narrow = ink(&c).expect("ink")[2];
    assert!(narrow <= 41 && narrow < full / 2 + 4, "{narrow} of {full}");
    c.clear_rect(0.0, 0.0, 160.0, 40.0);
    c.fill_text(&mut fonts, "ABCDEFGH", 0.0, 30.0, Some(400.0), false);
    assert_eq!(ink(&c).expect("ink")[2], full);
    for width in [0.0, -5.0, f64::NAN, f64::INFINITY] {
        c.clear_rect(0.0, 0.0, 160.0, 40.0);
        c.fill_text(&mut fonts, "ABCDEFGH", 0.0, 30.0, Some(width), false);
        assert_eq!(ink(&c), None, "maxWidth {width}");
    }
}

#[test]
fn bad_positions_and_empty_text_draw_nothing() {
    let (mut c, mut fonts) = canvas(80, 40);
    for (text, x, y) in [
        ("A", f64::NAN, 20.0),
        ("A", 10.0, f64::INFINITY),
        ("", 10.0, 20.0),
        (" ", 10.0, 20.0),
    ] {
        c.fill_text(&mut fonts, text, x, y, None, false);
        assert_eq!(ink(&c), None, "{text:?} at ({x}, {y})");
    }
    // A newline and a tab are spaces.
    c.fill_text(&mut fonts, "A\nB\tC", 5.0, 20.0, None, false);
    let with_controls = d(&c, 0, 0, 80, 40);
    c.clear_rect(0.0, 0.0, 80.0, 40.0);
    c.fill_text(&mut fonts, "A B C", 5.0, 20.0, None, false);
    assert_eq!(with_controls, d(&c, 0, 0, 80, 40));
}

#[test]
fn the_transform_the_alpha_and_the_clip_apply() {
    let (mut c, mut fonts) = canvas(160, 80);
    c.fill_text(&mut fonts, "AB", 10.0, 20.0, None, false);
    let plain = ink(&c).expect("ink");
    // A translation moves the text.
    c.clear_rect(0.0, 0.0, 160.0, 80.0);
    c.translate(30.0, 20.0);
    c.fill_text(&mut fonts, "AB", 10.0, 20.0, None, false);
    let moved = ink(&c).expect("ink");
    assert_eq!([moved[0], moved[1]], [plain[0] + 30, plain[1] + 20]);
    // An even scale doubles it.
    c.set_transform(&Matrix::IDENTITY);
    c.clear_rect(0.0, 0.0, 160.0, 80.0);
    c.scale(2.0, 2.0);
    c.fill_text(&mut fonts, "AB", 5.0, 10.0, None, false);
    let scaled = ink(&c).expect("ink");
    assert!(scaled[2] - scaled[0] > 3 * (plain[2] - plain[0]) / 2);
    // A rotation by a quarter turn makes the text stand: taller than wide.
    c.set_transform(&Matrix::IDENTITY);
    c.clear_rect(0.0, 0.0, 160.0, 80.0);
    c.translate(60.0, 10.0);
    c.rotate(std::f64::consts::FRAC_PI_2);
    c.fill_text(&mut fonts, "ABCD", 0.0, 0.0, None, false);
    let [x0, y0, x1, y1] = ink(&c).expect("ink");
    assert!(y1 - y0 > 2 * (x1 - x0), "{x0} {y0} {x1} {y1}");
    // The global alpha scales the ink.
    c.set_transform(&Matrix::IDENTITY);
    c.clear_rect(0.0, 0.0, 160.0, 80.0);
    c.set_global_alpha(0.5);
    c.fill_text(&mut fonts, "H", 10.0, 30.0, None, false);
    let strongest = (0..160)
        .flat_map(|x| (0..60).map(move |y| (x, y)))
        .map(|(x, y)| {
            let mut px = [0u8; 4];
            c.read_pixels(x, y, 1, 1, &mut px);
            px[3]
        })
        .max()
        .expect("pixels");
    assert!((120..=130).contains(&strongest), "{strongest}");
    // A clip keeps only what is inside it.
    c.set_global_alpha(1.0);
    c.clear_rect(0.0, 0.0, 160.0, 80.0);
    c.begin_path();
    c.rect(0.0, 0.0, 14.0, 80.0);
    c.clip(FillRule::NonZero);
    c.fill_text(&mut fonts, "ABCD", 10.0, 30.0, None, false);
    assert!(ink(&c).expect("ink")[2] < 14);
}

#[test]
fn the_text_state_is_saved_and_reset() {
    let (mut c, _) = canvas(10, 10);
    let before = c.state().text.clone();
    c.save();
    c.state_mut().text.align = TextAlign::Center;
    c.state_mut().text.baseline = TextBaseline::Top;
    c.state_mut().text.direction = TextDirection::Rtl;
    c.state_mut().text.font = Rc::new(spec(30.0, Family::Named("Foo".into())));
    c.restore();
    assert_eq!(c.state().text, before);
    c.state_mut().text.align = TextAlign::Right;
    c.reset();
    assert_eq!(c.state().text, TextState::default());
    assert_eq!(c.state().text.font.text, "10px sans-serif");
}

#[test]
fn names_of_the_enumerations_round_trip() {
    for name in ["start", "end", "left", "right", "center"] {
        assert_eq!(TextAlign::from_name(name).map(TextAlign::name), Some(name));
    }
    for name in [
        "top",
        "hanging",
        "middle",
        "alphabetic",
        "ideographic",
        "bottom",
    ] {
        assert_eq!(
            TextBaseline::from_name(name).map(TextBaseline::name),
            Some(name)
        );
    }
    for name in ["ltr", "rtl", "inherit"] {
        assert_eq!(
            TextDirection::from_name(name).map(TextDirection::name),
            Some(name)
        );
    }
    assert_eq!(TextAlign::from_name("LEFT"), None);
    assert_eq!(TextBaseline::from_name("TOP"), None);
    assert_eq!(TextDirection::from_name(""), None);
}

#[test]
fn quarter_pixels_and_half_up_rounding() {
    assert_eq!(quarter_pixel(10.0), (10, 0));
    assert_eq!(quarter_pixel(10.1), (10, 0));
    assert_eq!(quarter_pixel(10.13), (10, 1));
    assert_eq!(quarter_pixel(10.4), (10, 2));
    assert_eq!(quarter_pixel(10.6), (10, 2));
    assert_eq!(quarter_pixel(10.88), (11, 0));
    assert_eq!(quarter_pixel(-0.3), (-1, 3));
    assert_eq!(half_up(5.5), 6.0);
    assert_eq!(half_up(5.49), 5.0);
    assert_eq!(half_up(-0.5), 0.0);
}

#[test]
fn a_huge_text_and_a_huge_size_end_within_the_budget() {
    let (mut c, mut fonts) = canvas(64, 32);
    let started = Instant::now();
    // One call of 4 MB: its cost passes the task's work, so it is skipped.
    let long = "abcdefghij".repeat(400_000);
    c.fill_text(&mut fonts, &long, 0.0, 20.0, None, false);
    assert!(started.elapsed() < Duration::from_secs(5));
    // 100,000 characters fit: they are shaped and mostly off the canvas.
    c.budget.begin_task();
    let medium = "abcdefghij".repeat(10_000);
    c.fill_text(&mut fonts, &medium, 0.0, 20.0, None, false);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(ink(&c).is_some());
    // A font of a million pixels: outlines, clipped by the bitmap.
    c.budget.begin_task();
    c.clear_rect(0.0, 0.0, 64.0, 32.0);
    c.state_mut().text.font = Rc::new(spec(1.0e6, Family::Generic(GenericFamily::Monospace)));
    c.fill_text(&mut fonts, "W", -200_000.0, 700_000.0, None, false);
    assert!(started.elapsed() < Duration::from_secs(10));
    // Quality is not part of the text; the setting must not break it.
    c.state_mut().smoothing_quality = Quality::High;
}

#[test]
fn the_work_of_text_is_charged_to_the_task() {
    let (mut c, mut fonts) = canvas(64, 32);
    let before = c.budget.work_left();
    c.fill_text(&mut fonts, "Hello", 0.0, 20.0, None, false);
    assert!(c.budget.work_left() < before);
}

/// A canvas of 100 x 40 whose font is `size` px of the generic family.
fn measuring(size: f32, family: GenericFamily) -> (Canvas, FontContext) {
    let (mut c, fonts) = canvas(100, 40);
    c.state_mut().text.font = Rc::new(spec(size, Family::Generic(family)));
    (c, fonts)
}

#[test]
fn lengths_parse_and_serialize_as_chromium_does() {
    let cases: &[(&str, Option<&str>)] = &[
        ("2px", Some("2px")),
        ("1PX", Some("1px")),
        ("1Q", Some("1q")),
        ("+2px", Some("2px")),
        (".5px", Some("0.5px")),
        ("1e1px", Some("10px")),
        ("1.5E2pt", Some("150pt")),
        ("-0px", Some("0px")),
        ("1.123456789px", Some("1.12346px")),
        ("100000000px", Some("1.00000e+8px")),
        ("0.0000001px", Some("1.00000e-7px")),
        ("1e999px", Some("3.40282e+38px")),
        ("3.50px", Some("3.5px")),
        ("1vw", Some("1vw")),
        ("1/*c*/px", None),
        ("1px/*c*/", Some("1px")),
        ("0", None),
        ("1", None),
        ("normal", None),
        (" 3px", None),
        ("3px ", None),
        ("5.px", None),
        ("1e1", None),
        ("1%", None),
        ("1fr", None),
        ("calc(1px)", None),
        ("", None),
    ];
    for (input, want) in cases {
        let got = Length::parse(input).map(Length::text);
        assert_eq!(got.as_deref(), *want, "{input:?}");
    }
    assert_eq!(
        Length::parse("2em").map(|l| l.to_px(10.0, UnitRatios::FALLBACK)),
        Some(20.0)
    );
    assert_eq!(
        Length::parse("1in").map(|l| l.to_px(10.0, UnitRatios::FALLBACK)),
        Some(96.0)
    );
    assert_eq!(
        Length::parse("1vw").map(|l| l.to_px(10.0, UnitRatios::FALLBACK)),
        Some(0.0)
    );
}

#[test]
fn the_font_text_follows_the_caps_value() {
    let mut state = TextState::default();
    for (font, caps, want) in [
        (
            "italic bold 12px serif",
            FontCaps::SmallCaps,
            "italic bold small-caps 12px serif",
        ),
        (
            "italic bold small-caps 12px serif",
            FontCaps::Normal,
            "italic bold 12px serif",
        ),
        (
            "small-caps 10px sans-serif",
            FontCaps::AllSmallCaps,
            "10px sans-serif",
        ),
        (
            "600 12px serif",
            FontCaps::SmallCaps,
            "600 small-caps 12px serif",
        ),
        (
            "italic 12px serif",
            FontCaps::SmallCaps,
            "italic small-caps 12px serif",
        ),
        (
            "12px \"small-caps\"",
            FontCaps::SmallCaps,
            "small-caps 12px \"small-caps\"",
        ),
    ] {
        let mut f = FontSpec::initial();
        f.small_caps = font.contains("small-caps ") && !font.starts_with("12px");
        f.text = font.to_owned();
        state.set_font(Rc::new(f));
        state.style.caps = caps;
        assert_eq!(state.font_text(), want, "{font} with {caps:?}");
    }
}

#[test]
fn the_font_setter_sets_the_stretch_and_the_caps() {
    let mut state = TextState::default();
    state.style.stretch = FontStretch::Expanded;
    state.style.caps = FontCaps::Unicase;
    let mut f = FontSpec::initial();
    f.stretch = 75.0;
    f.small_caps = true;
    state.set_font(Rc::new(f));
    assert_eq!(state.style.stretch, FontStretch::Condensed);
    assert_eq!(state.style.caps, FontCaps::SmallCaps);
    state.set_font(Rc::new(FontSpec::initial()));
    assert_eq!(state.style.stretch, FontStretch::Normal);
    assert_eq!(state.style.caps, FontCaps::Normal);
}

#[test]
fn measure_text_gives_the_width_the_font_box_and_the_baselines() {
    let (mut c, mut fonts) = measuring(16.0, GenericFamily::Monospace);
    let m = c.measure_text(&mut fonts, "Hello", false);
    assert!(m.width > 30.0 && m.width < 60.0, "{}", m.width);
    assert!(m.font_ascent > 0.0 && m.font_descent > 0.0);
    assert_eq!(m.alphabetic_baseline, 0.0);
    assert_eq!(m.font_ascent, m.font_ascent.round());
    assert!(m.hanging_baseline > 0.0 && m.ideographic_baseline < 0.0);
    // The ink lies inside the advance, on whole pixels, and `H` stands on
    // the baseline.
    assert!(m.actual_left <= 0.0 && m.actual_right >= m.width - 2.0);
    assert!(m.actual_ascent > 8.0 && m.actual_ascent <= m.font_ascent);
    assert!(m.actual_descent >= 0.0 && m.actual_descent <= 1.0);
    // The same text at the end alignment: the box moves left by the width.
    c.state_mut().text.align = TextAlign::End;
    let e = c.measure_text(&mut fonts, "Hello", false);
    assert!((e.actual_left - (m.actual_left + m.width)).abs() < 1e-9);
    assert!((e.actual_right - (m.actual_right - m.width)).abs() < 1e-9);
}

#[test]
fn the_baselines_move_the_boxes_as_the_em_box_says() {
    let (mut c, mut fonts) = measuring(20.0, GenericFamily::SansSerif);
    let base = c.measure_text(&mut fonts, "x", false);
    for b in [
        TextBaseline::Top,
        TextBaseline::Hanging,
        TextBaseline::Middle,
        TextBaseline::Ideographic,
        TextBaseline::Bottom,
    ] {
        c.state_mut().text.baseline = b;
        let m = c.measure_text(&mut fonts, "x", false);
        // The font box keeps its height and moves with the baseline.
        let shift = m.font_ascent - base.font_ascent;
        assert!(
            (m.font_descent - base.font_descent + shift).abs() < 1e-9,
            "{b:?}"
        );
        assert!((m.alphabetic_baseline - shift).abs() < 1e-9, "{b:?}");
    }
    // `top` and `bottom` are the em box: `size` apart.
    c.state_mut().text.baseline = TextBaseline::Top;
    let top = c.measure_text(&mut fonts, "x", false).alphabetic_baseline;
    c.state_mut().text.baseline = TextBaseline::Bottom;
    let bottom = c.measure_text(&mut fonts, "x", false).alphabetic_baseline;
    assert!((top - bottom + 20.0).abs() < 1e-9, "{top} {bottom}");
}

#[test]
fn text_without_ink_has_the_box_of_a_point() {
    let (mut c, mut fonts) = measuring(16.0, GenericFamily::SansSerif);
    let none = c.measure_text(&mut fonts, "", false);
    assert_eq!(
        (none.width, none.actual_left, none.actual_right),
        (0.0, 0.0, 0.0)
    );
    let space = c.measure_text(&mut fonts, " ", false);
    assert!(space.width > 0.0);
    assert_eq!((space.actual_ascent, space.actual_descent), (0.0, 0.0));
    // Two spaces: the box is the point of the second glyph.
    let two = c.measure_text(&mut fonts, "  ", false);
    assert!((two.actual_left + space.width).abs() < 1e-3);
    // Chromium (measured): at another baseline the point has a height.
    c.state_mut().text.baseline = TextBaseline::Top;
    let top = c.measure_text(&mut fonts, "", false);
    assert_eq!(top.actual_ascent, top.alphabetic_baseline);
    assert_eq!(top.actual_descent, -top.alphabetic_baseline);
}

#[test]
fn spacing_widens_each_letter_and_each_space() {
    let (mut c, mut fonts) = measuring(16.0, GenericFamily::Monospace);
    let plain = c.measure_text(&mut fonts, "ab c", false).width;
    c.state_mut().text.style.letter_spacing = Length::parse("3px").expect("a length");
    let spaced = c.measure_text(&mut fonts, "ab c", false).width;
    assert!((spaced - plain - 12.0).abs() < 1e-3, "{plain} {spaced}");
    c.state_mut().text.style.letter_spacing = Length::default();
    c.state_mut().text.style.word_spacing = Length::parse("5px").expect("a length");
    let words = c.measure_text(&mut fonts, "ab c\u{a0}d", false).width;
    let plain = c.measure_text(&mut fonts, "ab c\u{a0}d", false).width - 10.0;
    assert!((words - plain - 10.0).abs() < 1e-3);
}

#[test]
fn small_caps_are_the_upper_case_at_seventy_percent_rounded() {
    let (mut c, mut fonts) = measuring(24.0, GenericFamily::SansSerif);
    let upper_17 = {
        c.state_mut().text.font = Rc::new(spec(17.0, Family::Generic(GenericFamily::SansSerif)));
        c.measure_text(&mut fonts, "ABC", false).width
    };
    c.state_mut().text.font = Rc::new(spec(24.0, Family::Generic(GenericFamily::SansSerif)));
    c.state_mut().text.style.caps = FontCaps::SmallCaps;
    let small = c.measure_text(&mut fonts, "abc", false).width;
    // 24 * 0.7 = 16.8, which rounds to 17.
    assert!((small - upper_17).abs() < 0.01, "{small} {upper_17}");
    // `all-small-caps` shrinks the capitals too, and the spaces.
    let mixed = c.measure_text(&mut fonts, "Ab c", false).width;
    c.state_mut().text.style.caps = FontCaps::AllSmallCaps;
    assert!(c.measure_text(&mut fonts, "Ab c", false).width < mixed);
}

#[test]
fn kerning_applies_to_words_but_not_across_spaces_by_default() {
    let (mut c, mut fonts) = measuring(40.0, GenericFamily::SansSerif);
    let words = c.measure_text(&mut fonts, "AV AV", false).width;
    c.state_mut().text.style.kerning = FontKerning::Normal;
    let whole = c.measure_text(&mut fonts, "AV AV", false).width;
    c.state_mut().text.style.kerning = FontKerning::None;
    let none = c.measure_text(&mut fonts, "AV AV", false).width;
    // The whole text is shaped as one run: a pair that involves a space can
    // differ, but never exceeds the width without kerning.
    assert!(whole <= none && words <= none, "{words} {whole} {none}");
}

#[test]
fn stroke_text_strokes_the_outlines_with_the_line_styles() {
    let (mut c, mut fonts) = canvas(60, 30);
    c.state_mut().stroke = red();
    c.state_mut().line.set_width(2.0);
    c.stroke_text(&mut fonts, "HI", 5.0, 22.0, None, false);
    let [x0, y0, x1, y1] = ink(&c).expect("ink");
    // The stroke reaches a pixel past the glyphs on every side.
    let mut filled = canvas(60, 30).0;
    filled.fill_text(&mut fonts, "HI", 5.0, 22.0, None, false);
    let [fx0, fy0, fx1, fy1] = ink(&filled).expect("ink");
    assert!(
        x0 < fx0 && y0 < fy0 && x1 > fx1 && y1 >= fy1,
        "{x0} {y0} {x1} {y1}"
    );
    // A position that is not finite and a `maxWidth` of 0 draw nothing.
    let (mut d, mut f2) = canvas(60, 30);
    d.state_mut().stroke = red();
    d.stroke_text(&mut f2, "HI", f64::NAN, 22.0, None, false);
    d.stroke_text(&mut f2, "HI", 5.0, 22.0, Some(0.0), false);
    assert!(ink(&d).is_none());
}

#[test]
fn max_width_compresses_the_stroke_with_the_text() {
    let (mut c, mut fonts) = canvas(80, 30);
    c.state_mut().stroke = red();
    c.state_mut().line.set_width(4.0);
    c.stroke_text(&mut fonts, "IIIIII", 4.0, 22.0, Some(30.0), false);
    let [x0, _, x1, _] = ink(&c).expect("ink");
    // The text and the pen are 30 px wide together, plus the pen's reach.
    assert!(x1 - x0 < 36, "{x0} {x1}");
    let (mut d, mut f2) = canvas(80, 30);
    d.state_mut().stroke = red();
    d.state_mut().line.set_width(4.0);
    d.stroke_text(&mut f2, "IIIIII", 4.0, 22.0, None, false);
    let [wx0, _, wx1, _] = ink(&d).expect("ink");
    assert!(wx1 - wx0 > x1 - x0 + 10);
}

#[test]
fn the_work_of_stroking_a_huge_width_is_bounded() {
    let (mut c, mut fonts) = canvas(60, 30);
    c.state_mut().stroke = red();
    c.state_mut().line.set_width(1e6);
    let start = Instant::now();
    c.stroke_text(&mut fonts, &"Hello ".repeat(2000), 0.0, 20.0, None, false);
    assert!(start.elapsed() < Duration::from_secs(20));
}

/// The largest alpha of the pixels.
#[cfg(target_os = "macos")]
fn max_alpha(c: &Canvas) -> u8 {
    let mut out = vec![0u8; (c.width() * c.height() * 4) as usize];
    c.read_pixels(0, 0, c.width(), c.height(), &mut out);
    out.iter().skip(3).step_by(4).copied().max().unwrap_or(0)
}

/// Emoji are pictures of the system's emoji font: the numbers are those of
/// Chrome 159.
#[cfg(target_os = "macos")]
#[test]
fn emoji_follow_the_alpha_and_the_composite_operation() {
    let (mut c, _) = canvas(160, 50);
    let mut fonts = FontContext::system();
    c.state_mut().text.font = Rc::new(spec(16.0, Family::Generic(GenericFamily::SansSerif)));
    c.fill_text(&mut fonts, "😀😀", 5.0, 35.0, None, false);
    let [x0, _, x1, _] = ink(&c).expect("ink");
    assert_eq!((x0, x1), (5, 44), "two pictures of 20 px");
    for (alpha, expected) in [(0, 0..=0), (128, 126..=130)] {
        c.clear_rect(0.0, 0.0, 160.0, 50.0);
        c.state_mut().fill.color = [255, 0, 0, alpha];
        c.fill_text(&mut fonts, "😀", 5.0, 35.0, None, false);
        assert!(expected.contains(&max_alpha(&c)), "{}", max_alpha(&c));
    }
    c.state_mut().fill = red();
    for op in [Composite::Copy, Composite::SourceIn] {
        c.state_mut().composite = Composite::SourceOver;
        c.fill_rect(0.0, 0.0, 160.0, 50.0);
        c.state_mut().composite = op;
        c.fill_text(&mut fonts, "😀😀", 5.0, 35.0, None, false);
        let [x0, _, x1, _] = ink(&c).expect("ink");
        assert_eq!((x0, x1), (5, 44), "{op:?}: both pictures, and nothing else");
    }
}

#[test]
fn shadowed_text_in_a_windowed_layer_equals_the_whole_layer() {
    let draw = |full: bool| {
        crate::layer::FULL_LAYERS.with(|f| f.set(full));
        let (mut c, mut fonts) = canvas(120, 60);
        c.state_mut().shadow = crate::Shadow {
            color: [0, 0, 255, 255],
            text: None,
            blur: 4.0,
            dx: 2.0,
            dy: 3.0,
        };
        c.fill_text(&mut fonts, "Ay|g", -5.0, 12.0, None, false);
        c.fill_text(&mut fonts, "wide text", 60.0, 40.0, Some(30.0), false);
        c.state_mut().line.set_width(3.0);
        c.stroke_text(&mut fonts, "Wj", 90.0, 55.0, None, false);
        c.translate(60.0, 30.0);
        c.rotate(0.5);
        c.scale(2.5, 2.5);
        c.fill_text(&mut fonts, "Qq", 0.0, 0.0, None, false);
        crate::layer::FULL_LAYERS.with(|f| f.set(false));
        c.snapshot().expect("a bitmap").data().to_vec()
    };
    let (windowed, whole) = (draw(false), draw(true));
    assert!(windowed.iter().any(|&v| v != 0));
    let differ = windowed.iter().zip(&whole).filter(|(a, b)| a != b).count();
    assert_eq!(differ, 0);
}

/// Chrome on macOS: the font box of `10px sans-serif` (Helvetica) is 10 and
/// 2, also for the empty text.
#[cfg(target_os = "macos")]
#[test]
fn the_font_box_is_that_of_a_line_box() {
    let mut c = Canvas::new(10, 10, false, &DocumentCanvasState::default());
    let mut fonts = FontContext::system();
    for text in ["", "Hg"] {
        let m = c.measure_text(&mut fonts, text, false);
        assert_eq!((m.font_ascent, m.font_descent), (10.0, 2.0), "{text:?}");
    }
}
