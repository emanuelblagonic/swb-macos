//! `border-image` (ADR 0175): the pixels are Chrome 159's (headless, 800 x
//! 600 px), read every 3 px across and 4 px down.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use swb_engine::{Page, Size, Url};

mod common;
use common::{OnePage, finish_loading, new_page, on_page_thread, render_viewport, rgb, value};

fn load(html: String) -> Page {
    let fetcher = Arc::new(OnePage::with_data_urls(html));
    let mut page = new_page(fetcher, 2, Size::new(800.0, 600.0));
    page.set_javascript(true);
    page.navigate(Url::parse(common::CASE_PAGE).unwrap());
    finish_loading(&mut page, Duration::from_secs(20));
    page
}

/// The colors of the parts of the image of the cases; other colors (at the
/// edges of scaled pixels) are not compared.
const COLORS: [(char, (u8, u8, u8)); 17] = [
    ('a', (255, 0, 0)),
    ('b', (0, 255, 0)),
    ('B', (0, 120, 0)),
    ('c', (0, 0, 255)),
    ('d', (255, 255, 0)),
    ('D', (120, 120, 0)),
    ('e', (255, 0, 255)),
    ('E', (120, 0, 120)),
    ('f', (0, 255, 255)),
    ('F', (0, 120, 120)),
    ('g', (255, 128, 0)),
    ('h', (128, 128, 255)),
    ('H', (60, 60, 120)),
    ('i', (0, 0, 0)),
    ('#', (128, 128, 128)),
    ('9', (9, 9, 9)),
    ('.', (255, 255, 255)),
];

#[test]
fn border_images_as_in_chrome() {
    on_page_thread(|| {
        let mut page = load(include_str!("data/border_image.html").to_owned());
        let pixels = render_viewport(&mut page);
        let mut failures = Vec::new();
        let cases = include_str!("data/border_image.txt").split("== ").skip(1);
        for (i, case) in cases.enumerate() {
            let (left, top) = (20 + (i as u32 % 6) * 130, 15 + (i as u32 / 6) * 110);
            let mut lines = case.lines();
            let name = lines.next().unwrap();
            let mut differ = 0;
            let mut shown = String::new();
            for y in (-8i32..86).step_by(4) {
                let line: Vec<char> = lines.next().unwrap_or("").chars().collect();
                for (column, x) in (-8i32..106).step_by(3).enumerate() {
                    let want = line.get(column).copied().unwrap_or('.');
                    let pixel = rgb(&pixels, left.strict_add_signed(x), top.strict_add_signed(y));
                    let got = COLORS.iter().find(|c| c.1 == pixel).map_or('?', |c| c.0);
                    shown.push(got);
                    if want != '?' && got != '?' && want != got {
                        differ += 1;
                    }
                }
                shown.push('\n');
            }
            if differ > 0 {
                failures.push(format!("{name}: {differ} differ\n{shown}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

/// Hostile values: slices of 0 and beyond the image, tiny copies, huge
/// areas.
#[test]
fn hostile_border_images() {
    on_page_thread(|| {
        let page = include_str!("data/border_image.html");
        let image = &page[page.find("url(data").unwrap()..];
        let image = &image[..=image.find(')').unwrap()];
        let mut html =
            String::from("<!DOCTYPE html><style>p { border: 9px solid; height: 40px }</style>");
        for value in [
            "0",
            "1e9",
            "1e-30 round",
            "0 fill repeat",
            "1 / 1e9px / 1e9px",
            "1e-9% fill round",
            "10 / 1e-20px round",
            "10 / 0.01px fill space",
            "1e38 / 1e38 / 1e38 repeat",
            "1 fill / 0.001px repeat",
            "calc(1/0)",
            "10 / calc(1e38px * 10) round",
        ] {
            for source in [
                image,
                "linear-gradient(red, blue)",
                "radial-gradient(red, blue)",
            ] {
                write!(html, "<p style='border-image: {source} {value}'>x</p>").unwrap();
            }
        }
        write!(
            html,
            "<div style='height:1e7px;border:20px solid;border-image:{image} 1 round'>"
        )
        .unwrap();
        let mut page = load(html);
        let started = Instant::now();
        render_viewport(&mut page);
        page.scroll_by(0.0, 900.0);
        render_viewport(&mut page);
        assert!(started.elapsed() < Duration::from_secs(20));
    });
}

/// An area with more copies than `f32` has whole numbers, scrolled far
/// down: the copies in the window are drawn, at the right places.
#[test]
fn copies_far_down_a_very_tall_box() {
    let svg = "data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 width=%2230%22 \
               height=%2230%22%3E%3Crect width=%2230%22 height=%2230%22 fill=%22red%22/%3E%3C/svg%3E";
    on_page_thread(move || {
        for repeat in ["repeat", "round", "space", "stretch"] {
            for slice in ["10.5 / 1px", "10 / 10px", "30% fill / 3px"] {
                let mut page = load(format!(
                    "<!DOCTYPE html><style>body {{ margin: 0 }}</style><div style='height: \
                     30000000px; border: solid 4px; border-image: url(\"{svg}\") {slice} {repeat}'>"
                ));
                let started = Instant::now();
                for y in [0.0, 25_000_000.0, 29_999_700.0] {
                    page.scroll_to(swb_engine::Point::new(0.0, y));
                    let pixels = render_viewport(&mut page);
                    assert!(started.elapsed() < Duration::from_secs(10));
                    assert_eq!(rgb(&pixels, 0, 300), (255, 0, 0), "{slice} {repeat} at {y}");
                }
            }
        }
    });
}

/// The declaration, the text of swb and the text of Chrome 159:
///
/// - after `border`, swb writes the reset `border-image` as `initial`, as
///   Chromium 148 did (`cssom_style`, the rows of `chromium_rows.rs`);
/// - an explicit `initial` after `border` is not joined into it;
/// - `-webkit-border-image` is an alias here; Chrome has a shorthand of its
///   own that always fills the middle.
const SHORTHAND_DEPARTURES: [(&str, &str, &str); 10] = [
    ("border:1px solid red", "initial", "none"),
    (
        "border-image:linear-gradient(red, blue) 10;border:1px solid red",
        "initial",
        "none",
    ),
    (
        "border:1px solid red !important;border-image:linear-gradient(red, blue)",
        "initial",
        "none",
    ),
    (
        "border:1px solid red;border-top-color:blue",
        "border-width: 1px; border-style: solid; border-color: blue red red; border-image: initial;",
        "border-width: 1px; border-style: solid; border-color: blue red red; border-image: none;",
    ),
    (
        "border:1px solid red;border-top-color:blue",
        "initial",
        "none",
    ),
    (
        "border:1px solid;border-image:initial",
        "border-width: 1px; border-style: solid; border-color: currentcolor; border-image: initial;",
        "border: 1px solid;",
    ),
    ("border:1px solid;border-image:initial", "", "1px solid"),
    (
        "-webkit-border-image:linear-gradient(red, blue) 10 / 5px round",
        "border-image: linear-gradient(red, blue) 10 / 5px / 0 round;",
        "-webkit-border-image: linear-gradient(red, blue) 10 fill / 5px round;",
    ),
    (
        "-webkit-border-image:linear-gradient(red, blue) 10 / 5px round",
        "linear-gradient(red, blue) 10 / 5px / 0 round",
        "",
    ),
    (
        "-webkit-border-image:linear-gradient(red, blue) 10 / 5px round",
        "linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255)) 10 / 5px / 0 round",
        "linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255)) 10 fill / 5px / 0 round",
    ),
];

/// The declaration blocks and computed values of the shorthands `border`
/// and `border-image`: `cssText`, `style.border`, `style.borderImage` and
/// the computed values of both, from Chrome 159.
///
/// [`SHORTHAND_DEPARTURES`] has the texts where swb differs.
#[test]
fn shorthands_as_in_chrome() {
    on_page_thread(|| {
        let rows: Vec<[String; 6]> =
            serde_json::from_str(include_str!("data/border_shorthands.json")).unwrap();
        let mut page = load(
            "<!DOCTYPE html><p id=p style='color: rgb(1, 2, 3); font-size: 20px'>x</p>".to_owned(),
        );
        let mut failures = String::new();
        for [css, rest @ ..] in rows {
            let js = format!(
                "(() => {{ p.style.cssText = {css:?}; const s = p.style, g = getComputedStyle(p); \
                 return [s.cssText, s.border, s.borderImage, g.border, g.borderImage] }})()"
            );
            let got: Vec<String> = serde_json::from_str(&value(&mut page, &js)).unwrap();
            for (got, want) in got.iter().zip(&rest) {
                let known = SHORTHAND_DEPARTURES
                    .iter()
                    .any(|d| d.0 == css && d.1 == got && d.2 == want);
                if got != want && !known {
                    writeln!(failures, "{css}\n  swb    {got}\n  Chrome {want}").unwrap();
                }
            }
        }
        assert!(failures.is_empty(), "{failures}");
    });
}
