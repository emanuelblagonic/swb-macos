//! `conic-gradient()` and `repeating-conic-gradient()`, and radial and conic
//! gradients as masks, against Chrome 159 (headless, macOS, 800 x 600, device
//! scale 1): the pages of `tools/probes/css-conic-gradient.json` with the
//! colors of a point every 7 px of each box in
//! `tests/data/css-conic-gradient.json`. A channel may differ by
//! [`TOLERANCE`] levels (Chrome dithers gradients, swb does not), as in the
//! radial test.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Size, Url};

use common::probe_rows::{load_cases, pixels_row, viewport_of};
use common::{OnePage, new_page, on_page_threads};

/// The largest difference of a channel that counts as equal.
const TOLERANCE: i32 = 3;

/// Boxes where swb differs from Chrome at a few points: (case, label, the most points that may differ, why).
const DEPARTURES: &[(&str, &str, usize, &str)] = &[
    (
        "cg-basic",
        "#b[1]",
        9,
        "pixel centers exactly on the start angle (45 degrees): Chrome gives them the last color, swb the first",
    ),
    (
        "cg-boxes",
        "#f[1]",
        30,
        "tiles of a fractional size (backlog: tiled gradients at fractional sizes)",
    ),
    (
        "cg-boxes",
        "#g[1]",
        6,
        "anti-aliasing at the curve of `border-radius: 50%`",
    ),
    ("cg-boxes", "#h[1]", 2, "anti-aliasing at a rounded corner"),
    (
        "cg-use",
        "#k[1]",
        2,
        "anti-aliasing at the inner curve of a rounded gradient border",
    ),
    (
        "cg-use",
        "#l[1]",
        2,
        "anti-aliasing at the inner curve of a rounded gradient border",
    ),
    (
        "cg-use",
        "#p[1]",
        6,
        "anti-aliasing at the curves of a rounded background with a transparent border",
    ),
];

fn run_case(case: &'static Value, answers: &'static Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let html = case["html"].as_str().unwrap();
    let mut page: Page = new_page(Arc::new(OnePage::new(html)), 2, viewport_of(answers));
    page.navigate(Url::parse(common::CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    common::settle(&mut page);
    let shot = page.screenshot(true).unwrap();
    let mut failures = Vec::new();
    for (row, result) in answers["results"].as_array().unwrap().iter().enumerate() {
        let label = result["label"].as_str().unwrap();
        let allowed = DEPARTURES
            .iter()
            .find(|d| d.0 == name && d.1 == label)
            .map_or(0, |d| d.2);
        if let Some(failure) = pixels_row(name, row, &shot, result, |_, _| Some(TOLERANCE)) {
            let count: usize = failure
                .split("pixels: ")
                .nth(1)
                .and_then(|s| s.split(' ').next())
                .and_then(|s| s.parse().ok())
                .unwrap_or(usize::MAX);
            if count > allowed {
                failures.push(format!("{label} {failure}"));
            }
        }
    }
    failures
}

#[test]
fn conic_gradient_and_mask_pages_match_chrome() {
    let cases = load_cases(
        "tools/probes/css-conic-gradient.json",
        include_str!("data/css-conic-gradient.json"),
    );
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

/// Forms of `background-image` and Chrome's computed value of each (empty
/// for a form that Chrome rejects).
const COMPUTED: &[(&str, &str)] = &[
    (
        "conic-gradient(from 0deg, red, blue)",
        "conic-gradient(rgb(255, 0, 0), rgb(0, 0, 255))",
    ),
    (
        "conic-gradient(from 45deg at 10% 20%, red 0, blue 180deg)",
        "conic-gradient(from 45deg at 10% 20%, rgb(255, 0, 0) 0deg, rgb(0, 0, 255) 180deg)",
    ),
    (
        "conic-gradient(at top left, red, blue)",
        "conic-gradient(at 0% 0%, rgb(255, 0, 0), rgb(0, 0, 255))",
    ),
    (
        "conic-gradient(from 1turn, red 10%, 30%, blue 50% 75%)",
        "conic-gradient(from 360deg, rgb(255, 0, 0) 10%, 30%, rgb(0, 0, 255) 50%, rgb(0, 0, 255) 75%)",
    ),
    (
        "repeating-conic-gradient(red 0 10deg, blue 10deg 20deg)",
        "repeating-conic-gradient(rgb(255, 0, 0) 0deg, rgb(255, 0, 0) 10deg, rgb(0, 0, 255) 10deg, rgb(0, 0, 255) 20deg)",
    ),
    (
        "conic-gradient(red calc(10% + 5%), blue calc(90deg * 2))",
        "conic-gradient(rgb(255, 0, 0) 15%, rgb(0, 0, 255) 180deg)",
    ),
    (
        "conic-gradient(red calc(10% + 5deg), blue)",
        "conic-gradient(rgb(255, 0, 0) 41deg, rgb(0, 0, 255))",
    ),
    (
        "conic-gradient(red -90deg, blue 0.5turn, green 7rad, black 400grad)",
        "conic-gradient(rgb(255, 0, 0) -90deg, rgb(0, 0, 255) 180deg, rgb(0, 128, 0) 401.07deg, rgb(0, 0, 0) 360deg)",
    ),
    ("conic-gradient(red 10px, blue)", "none"),
    (
        "conic-gradient(red calc(0deg/0), blue)",
        "conic-gradient(rgb(255, 0, 0) 0deg, rgb(0, 0, 255))",
    ),
    (
        "conic-gradient(red, calc(0deg/0), blue)",
        "conic-gradient(rgb(255, 0, 0), 0deg, rgb(0, 0, 255))",
    ),
    ("conic-gradient(circle, red, blue)", "none"),
];

#[test]
fn computed_conic_gradients_match_chrome() {
    common::on_page_thread(|| {
        let html = "<!DOCTYPE html><div id=d></div>";
        let mut page: Page = new_page(Arc::new(OnePage::new(html)), 2, Size::new(100.0, 100.0));
        page.set_javascript(true);
        page.navigate(Url::parse(common::CASE_PAGE).unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        common::settle(&mut page);
        for (form, want) in COMPUTED {
            let script = format!(
                "(() => {{ d.style.backgroundImage = ''; d.style.backgroundImage = {form:?}; return getComputedStyle(d).backgroundImage; }})()"
            );
            assert_eq!(common::answer(&mut page, &script), *want, "{form}");
        }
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

/// The specified serialization of every accepted form parses again to the
/// same value: a change of another property of a `style` attribute writes
/// the whole attribute again. Zeros of a position are lengths, zeros of
/// angles keep a unit.
#[test]
fn specified_gradients_parse_again() {
    common::on_page_thread(|| {
        const FORMS: [&str; 21] = [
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
            "radial-gradient(0, red, blue)",
            "radial-gradient(circle 0 at 0 0, red 0, blue)",
            "radial-gradient(0 0 at left 0 top 0, red, 0, blue)",
            "repeating-radial-gradient(red 0, blue 10px)",
            "linear-gradient(0, red, blue)",
            "linear-gradient(0deg, red 0, 0, blue)",
            "linear-gradient(to right, red, 20%, blue)",
            "repeating-linear-gradient(red 0, 10px, blue 100px)",
            "linear-gradient(red 0 10px, blue)",
            "-webkit-linear-gradient(0, red, blue)",
            "-webkit-radial-gradient(0 0, red, blue)",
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
                ['mask', ' no-repeat'], ['border-image-source', ''], ['border-image', ' 1'],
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
        let failures = common::evaluate_json(&mut page, &script);
        assert_eq!(failures, Value::Array(Vec::new()));
    });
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
