//! `conic-gradient()` and `repeating-conic-gradient()`, and radial and conic
//! gradients as masks (M25 step 4), against Chromium 148 (800 x 600, device
//! scale 1):
//!
//! - the pages of `tools/probes/css-conic-gradient.json` (4 cases: the
//!   angles, positions and stop lists, repeating gradients, tiles, rounded
//!   boxes, and masks of conic, radial and linear gradients with the
//!   composite operators) with the colors of a point every 7 px of each box
//!   (`tests/data/css-conic-gradient.json`, three equal runs). A channel may
//!   differ by [`TOLERANCE`] levels (Chromium dithers gradients, swb does not),
//!   as in the radial test;
//! - the computed `background-image` of the forms of
//!   `tools/probes/css-conic-gradient-style.json`
//!   (`tests/data/css-conic-gradient-style.json`), except [`STYLE_DEPARTURES`];
//! - the specified value of each form parses again.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Size, Url};

use common::probe_rows::{case_screenshot, load_cases, pixels_row_count};
use common::{OnePage, new_page, on_page_threads};

/// The largest difference of a channel that counts as equal.
const TOLERANCE: i32 = 3;

/// Boxes where swb differs from Chromium at a few points: (case, label, the
/// most points that may differ, why).
const DEPARTURES: &[(&str, &str, usize, &str)] = &[
    (
        "cg-basic",
        "#b[1]",
        9,
        "pixel centers exactly on the start angle (45 degrees): Chromium gives them the last \
         color, swb the first",
    ),
    (
        "cg-stops",
        "#f[1]",
        17,
        "pixel centers exactly on a hard stop at the start angle: Chromium gives them the \
         color before it, swb the color after it",
    ),
    (
        "cg-boxes",
        "#f[1]",
        31,
        "tiles of a fractional size (33.3 px; backlog: tiled gradients at fractional sizes)",
    ),
    (
        "cg-boxes",
        "#g[1]",
        7,
        "anti-aliasing at the curve of `border-radius: 50%`",
    ),
    ("cg-boxes", "#h[1]", 2, "anti-aliasing at a rounded corner"),
    (
        "cg-use",
        "#k[1]",
        4,
        "anti-aliasing at the inner curve of a rounded gradient border",
    ),
    (
        "cg-use",
        "#l[1]",
        5,
        "anti-aliasing at the inner curve of a rounded gradient border",
    ),
    (
        "cg-use",
        "#p[1]",
        8,
        "anti-aliasing at the curves of a rounded background with a transparent border",
    ),
];

/// The forms of the computed-style case where swb's `background-image`
/// differs from Chromium's: (the input, why).
const STYLE_DEPARTURES: &[(&str, &str)] = &[
    (
        "conic-gradient(in oklab, red, blue)",
        "the color interpolation method is not supported: swb drops the declaration, as it does \
         for the other gradients",
    ),
    (
        "conic-gradient(currentcolor, transparent)",
        "swb keeps `currentcolor` in a gradient's computed value (also for the other \
         gradients), Chromium resolves it",
    ),
];

fn run_case(case: &'static Value, answers: &'static Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let html = case["html"].as_str().unwrap();
    let shot = case_screenshot(OnePage::new(html), answers);
    let mut failures = Vec::new();
    for (row, result) in answers["results"].as_array().unwrap().iter().enumerate() {
        let label = result["label"].as_str().unwrap();
        let listed = DEPARTURES.iter().find(|d| d.0 == name && d.1 == label);
        let allowed = listed.map_or(0, |d| d.2);
        if let Some((count, failure)) =
            pixels_row_count(name, row, &shot, result, |_, _| Some(TOLERANCE))
        {
            if count > allowed {
                failures.push(format!("{label} {failure}"));
            }
        } else if let Some((_, _, _, why)) = listed {
            failures.push(format!(
                "{name} {label} matches Chromium now: remove it from DEPARTURES ({why})"
            ));
        }
    }
    failures
}

#[test]
fn conic_gradient_and_mask_pages_match_chromium() {
    let cases = load_cases(
        "tools/probes/css-conic-gradient.json",
        include_str!("data/css-conic-gradient.json"),
    );
    assert_eq!(cases.len(), 4);
    let failures: Vec<String> = on_page_threads(
        cases
            .into_iter()
            .map(|(case, answers)| move || run_case(case, answers)),
    )
    .into_iter()
    .flatten()
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn computed_conic_gradients_match_chromium() {
    common::on_page_thread(|| {
        let cases = load_cases(
            "tools/probes/css-conic-gradient-style.json",
            include_str!("data/css-conic-gradient-style.json"),
        );
        let (case, answers) = cases[0];
        let mut page: Page = new_page(
            Arc::new(OnePage::new(case["html"].as_str().unwrap())),
            2,
            Size::new(100.0, 100.0),
        );
        page.set_javascript(true);
        page.navigate(Url::parse(common::CASE_PAGE).unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        common::settle(&mut page);
        let result = &answers["results"][0];
        let got = common::answer(&mut page, result["label"].as_str().unwrap());
        let (got, want) = (got.as_array().unwrap(), result["value"].as_array().unwrap());
        assert_eq!(got.len(), want.len());
        let mut failures = Vec::new();
        for (got, want) in got.iter().zip(want) {
            let (got, want) = (got.as_str().unwrap(), want.as_str().unwrap());
            let input = want.split(" => ").next().unwrap_or_default();
            let listed = STYLE_DEPARTURES.iter().any(|(form, _)| *form == input);
            match (got == want, listed) {
                (false, false) => failures.push(format!("swb `{got}`, Chromium `{want}`")),
                (true, true) => failures.push(format!(
                    "`{input}` matches Chromium now: remove it from STYLE_DEPARTURES"
                )),
                _ => {}
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

/// The specified serialization of every accepted form parses again to the
/// same value: a change of another property of a `style` attribute writes
/// the whole attribute again. Zeros of a position are lengths, zeros of
/// angles keep a unit.
#[test]
fn specified_gradients_parse_again() {
    common::on_page_thread(|| {
        const FORMS: [&str; 10] = [
            "conic-gradient(at 0 0, red, blue)",
            "conic-gradient(at 0 50%, red, blue)",
            "conic-gradient(at left 10px top 0, red, blue)",
            "conic-gradient(at center, red, blue)",
            "conic-gradient(from 0 at 0 0, red 0, blue)",
            "conic-gradient(from 0, red 0 0, blue 0)",
            "conic-gradient(from 10deg at top left, red, 0, blue)",
            "repeating-conic-gradient(red 0 10deg, 0.5turn, blue calc(0deg + 20deg))",
            "conic-gradient(red 0%, 20%, blue 400grad)",
            "radial-gradient(at 0 0, red, blue)",
        ];
        let mut page: Page = new_page(
            Arc::new(OnePage::new(
                "<!DOCTYPE html><div id=a></div><div id=b></div>",
            )),
            2,
            Size::new(100.0, 100.0),
        );
        page.set_javascript(true);
        page.navigate(Url::parse(common::CASE_PAGE).unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        common::settle(&mut page);
        let forms = serde_json::to_string(&FORMS).unwrap();
        let script = format!(
            "(() => {{
            const failures = [];
            const properties = [
                ['background-image', ''], ['background', ' no-repeat'], ['mask-image', ''],
                ['mask', ' no-repeat'],
            ];
            for (const form of {forms}) {{
                for (const [property, tail] of properties) {{
                    a.setAttribute('style', property + ':' + form + tail);
                    const computed = getComputedStyle(a)[property];
                    const text = a.style.getPropertyValue(property);
                    a.style.color = 'red';
                    b.setAttribute('style', a.getAttribute('style'));
                    if (!text || text.includes('none') && !computed.includes('none')
                        || b.style.getPropertyValue(property) !== text
                        || getComputedStyle(b)[property] !== computed
                        || getComputedStyle(a)[property] !== computed) {{
                        failures.push(property + ': ' + form + ' -> ' + text);
                    }}
                }}
            }}
            return failures;
        }})()"
        );
        let failures = common::answer(&mut page, &script);
        assert_eq!(failures, Value::Array(Vec::new()));
    });
}

/// Transition hints of a linear gradient: Chrome 159 draws the same curve
/// as for the other gradients. The colors at x = 30, 90, 150, 300, 450 and
/// 570 of a 600 px line.
#[test]
fn linear_gradients_have_transition_hints() {
    type Row = (&'static str, [(u8, u8, u8); 6]);
    const ROWS: [Row; 4] = [
        (
            "red,20%,blue",
            [
                (194, 0, 60),
                (142, 0, 112),
                (114, 0, 140),
                (65, 0, 189),
                (31, 0, 223),
                (6, 0, 248),
            ],
        ),
        (
            "red,80%,blue",
            [
                (253, 0, 2),
                (248, 0, 6),
                (244, 0, 11),
                (225, 0, 30),
                (150, 0, 105),
                (36, 0, 218),
            ],
        ),
        (
            "red 10%,30%,blue 90%",
            [
                (255, 0, 0),
                (199, 0, 56),
                (144, 0, 110),
                (74, 0, 180),
                (27, 0, 228),
                (0, 0, 255),
            ],
        ),
        (
            "rgba(255,0,0,.2),70%,rgba(0,0,255,.9)",
            [
                (250, 200, 205),
                (241, 193, 207),
                (232, 186, 209),
                (195, 157, 217),
                (122, 101, 233),
                (46, 41, 250),
            ],
        ),
    ];
    let mut boxes = String::new();
    for (stops, _) in &ROWS {
        boxes.push_str("<div style='width:600px;height:20px;");
        boxes.push_str("background:linear-gradient(90deg,");
        boxes.push_str(stops);
        boxes.push_str(")'></div>");
    }
    let html = format!("<!DOCTYPE html><style>body{{margin:0}}</style>{boxes}");
    let mut page: Page = new_page(Arc::new(OnePage::new(&html)), 2, Size::new(800.0, 100.0));
    page.navigate(Url::parse(common::CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    common::settle(&mut page);
    let shot = page.screenshot(false).unwrap();
    for (row, (stops, colors)) in ROWS.iter().enumerate() {
        for (x, expected) in [30, 90, 150, 300, 450, 570].into_iter().zip(colors) {
            let actual = common::rgb(&shot, x, row as u32 * 20 + 10);
            let close = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs() <= TOLERANCE;
            assert!(
                close(actual.0, expected.0)
                    && close(actual.1, expected.1)
                    && close(actual.2, expected.2),
                "{stops} at {x}: {actual:?}, Chrome {expected:?}"
            );
        }
    }
}

/// `content-box` of the canvas (the root element's content box) and of a
/// table is inside its padding, as Chrome.
#[test]
fn the_canvas_and_tables_have_a_content_box() {
    let html = "<!DOCTYPE html><style>html{padding:20px;\
        background:linear-gradient(green,green) content-box content-box no-repeat}\
        body{margin:0}table{border-spacing:0;padding:20px;border:5px solid black;\
        background:linear-gradient(red,red) content-box content-box no-repeat}\
        td{width:40px;height:30px;padding:0}</style><table><tr><td></table>";
    let mut page: Page = new_page(Arc::new(OnePage::new(html)), 2, Size::new(200.0, 200.0));
    page.navigate(Url::parse(common::CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    common::settle(&mut page);
    let shot = page.screenshot(false).unwrap();
    let at = |x, y| common::rgb(&shot, x, y);
    // The canvas: green inside the padding of the root element.
    assert_eq!(at(10, 150), (255, 255, 255));
    assert_eq!(at(150, 150), (255, 255, 255));
    // The table's border box starts at 20; its content box at 45.
    assert_eq!(at(22, 22), (0, 0, 0));
    assert_eq!(at(35, 35), (0, 128, 0));
    assert_eq!(at(50, 50), (255, 0, 0));
}
