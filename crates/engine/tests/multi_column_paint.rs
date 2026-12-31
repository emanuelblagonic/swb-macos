//! Paint and the readers of the layout for boxes in several columns (M29
//! step 2, ADR 0079): the cases of the Chromium probe
//! `tools/probes/multi-column-paint.json`, with the answers that Chromium 148
//! gave (`tests/data/multi-column-paint.json`: `just probe --json
//! tools/probes/multi-column-paint.json`, three equal runs).
//!
//! - `pixels` rows: the rules between the columns, and the backgrounds,
//!   radii, shadows, borders, outlines, clips, transforms and groups of boxes
//!   in three columns.
//! - `js` rows: the geometry that scripts read, hit tests, ranges, observers,
//!   scrolling into view, snapping and sticky boxes; and with input steps the
//!   selection, the caret keys, links and hover.
//!
//! The cases where swb differs from Chromium on purpose or has a known gap
//! are in [`DEPARTURES`].

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Key, Modifiers, MouseButton, Page, Size, Url};

use common::probe_rows::number;
use common::{CASE_PAGE, OnePage, answer, differences, new_page, on_page_threads, repo_root};

/// The largest difference of a channel that counts as equal. A rounded corner
/// or a gradient can differ a little more than in the probe tool.
const TOLERANCE: i32 = 5;

/// The dark side of the 3D border styles (`groove`, `ridge`, `inset`,
/// `outset`): swb takes two thirds of the color, Chromium 148 a darker one
/// (also without columns). A point with such a pair passes, so that the
/// cases still check where the sides are.
const DARK_SHADES: &[([u8; 3], [u8; 3])] = &[
    ([136, 34, 34], [120, 30, 30]),
    ([102, 68, 34], [69, 46, 23]),
];

/// The cases where swb differs from Chromium 148: (case, why). swb's answers
/// for them are in `tests/data/multi-column-paint-swb.json`: a case that
/// answers as Chromium does now fails, and so does one with another answer.
const DEPARTURES: &[(&str, &str)] = &[
    (
        "rules-dotted",
        "a `dotted` rule has swb's square dots, as a `dotted` border has (also without columns)",
    ),
    (
        "border-dashed",
        "a `dashed` border has swb's dash pattern (also without columns), so a `dashed` rule has it too",
    ),
    ("border-dotted", "as rules-dotted"),
    (
        "mask",
        "Chromium 148 paints no mask on a box in several columns; swb masks each piece (CSS Masking applies the mask to the box)",
    ),
    (
        "opacity",
        "Chromium 148 applies the opacity of a box in several columns to its background and to its child each for itself; swb to the group, as CSS Color 4 says and as both do without columns",
    ),
    ("opacity-positioned", "as opacity"),
    (
        "fieldset",
        "swb draws the legend inside the border (also without columns)",
    ),
    (
        "overflow-clip-margin",
        "swb does not support `overflow-clip-margin`",
    ),
    (
        "js-sticky-split",
        "Chromium 148 moves all pieces of a sticky box by the offset of the first one; swb places each piece",
    ),
];

/// A page that shows `html`, loaded.
fn open(html: &str, size: Size) -> Page {
    let mut page = new_page(Arc::new(OnePage::with_data_urls(html)), 2, size);
    page.set_javascript(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page
}

const CTRL: Modifiers = Modifiers {
    shift: false,
    ctrl: true,
    alt: false,
    meta: false,
};

const SHIFT: Modifiers = Modifiers {
    shift: true,
    ctrl: false,
    alt: false,
    meta: false,
};

/// The key that a `key` step of the probe tool names.
fn key(name: &str) -> Key {
    match name {
        "ArrowUp" => Key::ArrowUp,
        "ArrowDown" => Key::ArrowDown,
        "ArrowLeft" => Key::ArrowLeft,
        "ArrowRight" => Key::ArrowRight,
        "Home" => Key::Home,
        "End" => Key::End,
        other => Key::Character(other.into()),
    }
}

/// Runs the input steps of a case.
fn run_steps(page: &mut Page, steps: &[Value]) {
    let mut pointer = (0.0, 0.0);
    let mut modifiers = Modifiers::NONE;
    for step in steps {
        let (kind, argument) = step.as_object().unwrap().iter().next().unwrap();
        let point = |a: &Value| (number(&a[0]) as f32, number(&a[1]) as f32);
        let press = |page: &mut Page, name: &str| {
            let (chord, name) = match name.strip_prefix("Control+") {
                Some(name) => (CTRL, name),
                None => (modifiers, name),
            };
            page.key_down(&key(name), chord);
            page.key_up(&key(name), chord);
        };
        match kind.as_str() {
            "click" | "hover" => {
                pointer = point(argument);
                page.mouse_move(pointer.0, pointer.1);
                if kind == "click" {
                    page.mouse_down(pointer.0, pointer.1, MouseButton::Primary, modifiers, 1);
                    page.mouse_up(pointer.0, pointer.1, MouseButton::Primary);
                }
            }
            "mousedown" => {
                page.mouse_down(pointer.0, pointer.1, MouseButton::Primary, modifiers, 1);
            }
            "mouseup" => {
                page.mouse_up(pointer.0, pointer.1, MouseButton::Primary);
            }
            "key" => press(page, argument.as_str().unwrap()),
            "type" => argument
                .as_str()
                .unwrap()
                .chars()
                .for_each(|c| press(page, &c.to_string())),
            "keydown" => modifiers = SHIFT,
            "keyup" => modifiers = Modifiers::NONE,
            "eval" => {
                answer(page, argument.as_str().unwrap());
            }
            other => panic!("unknown step {other}"),
        }
    }
}

/// swb's colors at the points of a `pixels` row, as the probe gives them.
fn colors(page: &mut Page, query: &Value) -> Value {
    let shot = page.screenshot(true).unwrap();
    let points = query["points"].as_array().unwrap();
    points
        .iter()
        .map(|point| {
            let at = |i: usize| u32::try_from(point[i].as_u64().unwrap()).unwrap();
            let color = shot.pixel(at(0), at(1)).map_or([255; 3], |p| {
                let p = p.demultiply();
                [p.red(), p.green(), p.blue()]
            });
            Value::from(color.to_vec())
        })
        .collect::<Vec<_>>()
        .into()
}

fn rgb_of(color: &Value) -> [i32; 3] {
    [0, 1, 2].map(|i| number(&color[i]) as i32)
}

fn near(a: [i32; 3], b: [i32; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() <= TOLERANCE)
}

/// What differs between swb's answer `got` and the answer `want` for `query`;
/// with `shades`, the pairs of [`DARK_SHADES`] are equal.
fn compare(query: &Value, got: &Value, want: &Value, shades: bool) -> Option<String> {
    if query["js"].is_string() {
        return (got != want).then(|| differences(want, got));
    }
    let points = query["points"].as_array().unwrap();
    let pairs = got.as_array().unwrap().iter().zip(want.as_array().unwrap());
    let wrong: Vec<String> = points
        .iter()
        .zip(pairs)
        .filter(|(_, (got, want))| {
            let (got, want) = (rgb_of(got), rgb_of(want));
            let shade = shades
                && DARK_SHADES.iter().any(|&(ours, theirs)| {
                    near(got, ours.map(i32::from)) && near(theirs.map(i32::from), want)
                });
            !shade && !near(got, want)
        })
        .map(|(point, (got, want))| format!("{point}: swb {got}, expected {want}"))
        .collect();
    let examples = wrong.iter().take(4).cloned().collect::<Vec<_>>().join("; ");
    (!wrong.is_empty()).then(|| {
        format!(
            "{} of {} points differ, e.g. {examples}",
            wrong.len(),
            points.len()
        )
    })
}

/// Loads a case and gives swb's answer for each of its rows.
fn swb_answers(case: &Value, results: &Value) -> Vec<Value> {
    let viewport = results["viewport"].as_array().unwrap();
    let size = Size::new(number(&viewport[0]) as f32, number(&viewport[1]) as f32);
    let mut page = open(case["html"].as_str().unwrap(), size);
    if let Some(steps) = case["steps"].as_array() {
        run_steps(&mut page, steps);
    }
    case["measure"]
        .as_array()
        .unwrap()
        .iter()
        .map(|query| match query["js"].as_str() {
            Some(expression) => answer(&mut page, expression),
            None => colors(&mut page, query),
        })
        .collect()
}

/// The failures of a case; `departed` is swb's listed answer for a case of
/// [`DEPARTURES`].
fn run_case(
    case: &'static Value,
    results: &'static Value,
    departed: Option<&'static Value>,
) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    assert_eq!(results["name"], name, "the answers are of other cases");
    let got = swb_answers(case, results);
    let queries = case["measure"].as_array().unwrap();
    let rows = results["results"].as_array().unwrap();
    let chromium: Vec<String> = queries
        .iter()
        .zip(&got)
        .zip(rows)
        .filter_map(|((query, got), row)| {
            let key = if query["js"].is_string() {
                "value"
            } else {
                "pixels"
            };
            compare(query, got, &row[key], true)
        })
        .collect();
    let Some(listed) = departed else {
        return chromium
            .into_iter()
            .map(|d| format!("{name}: {d}"))
            .collect();
    };
    if chromium.is_empty() {
        return vec![format!("{name}: as in Chromium now")];
    }
    queries
        .iter()
        .zip(&got)
        .enumerate()
        .filter_map(|(i, (query, got))| compare(query, got, &listed[i], false))
        .map(|d| format!("{name}: not the listed departure: {d}"))
        .collect()
}

fn load(path: &str) -> &'static Value {
    let text = std::fs::read_to_string(repo_root().join(path)).unwrap();
    Box::leak(Box::new(serde_json::from_str(&text).unwrap()))
}

#[test]
fn cases_as_in_chromium() {
    let probe = load("tools/probes/multi-column-paint.json");
    let answers = load("crates/engine/tests/data/multi-column-paint.json");
    let departed = load("crates/engine/tests/data/multi-column-paint-swb.json");
    let cases = probe["cases"].as_array().unwrap();
    let results = answers["cases"].as_array().unwrap();
    assert_eq!(cases.len(), results.len());
    assert_eq!(departed.as_object().unwrap().len(), DEPARTURES.len());
    let names = |name: &str| cases.iter().any(|c| c["name"] == name);
    assert!(DEPARTURES.iter().all(|d| names(d.0)));
    let runs = cases
        .iter()
        .zip(results)
        .map(|(case, result)| {
            let name = case["name"].as_str().unwrap();
            let listed = DEPARTURES.iter().any(|d| d.0 == name).then(|| {
                departed
                    .get(name)
                    .expect("an answer of swb for each departure")
            });
            move || run_case(case, result, listed)
        })
        .collect::<Vec<_>>();
    let failures: Vec<String> = on_page_threads(runs).into_iter().flatten().collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
