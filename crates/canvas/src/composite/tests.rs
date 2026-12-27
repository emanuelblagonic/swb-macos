//! The composite operations against Chromium's 8 x 8 tables of fills (the
//! answers of `tools/probes/canvas-2d.json`, cases `composite-*`, key
//! `fill`), through the canvas as the probe draws them: a 1 x 1 canvas, the
//! destination filled with `copy`, the source filled with the operation, the
//! pixel read back.

use crate::{Canvas, Composite, DocumentCanvasState, FillStyle};

const DSTS: [[u8; 4]; 8] = [
    [0, 0, 0, 0],
    [200, 100, 50, 255],
    [200, 100, 50, 128],
    [255, 0, 0, 64],
    [20, 200, 120, 200],
    [255, 255, 255, 255],
    [0, 0, 0, 255],
    [90, 90, 90, 30],
];

const SRCS: [[u8; 4]; 8] = [
    [50, 150, 250, 255],
    [50, 150, 250, 128],
    [10, 20, 30, 32],
    [0, 0, 0, 0],
    [255, 255, 255, 255],
    [128, 128, 128, 255],
    [240, 30, 60, 200],
    [255, 128, 0, 1],
];

/// The cells where swb departs from Chromium: (operation, destination
/// index, source index).
const DEPARTURES: &[(&str, usize, usize)] = &[
    // The measured 224.49 becomes 225 in Chromium (a rounding of the
    // division that the tables do not explain); swb divides exactly.
    ("color-dodge", 1, 1),
];

fn hex(p: [u8; 4]) -> String {
    let [r, g, b, a] = p;
    format!("{r:02x}{g:02x}{b:02x}{a:02x}")
}

/// The answers of the probe file.
fn answers() -> serde_json::Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../engine/tests/data/canvas-2d.json"
    );
    let text = std::fs::read_to_string(path).expect("the probe answers are in the repository");
    serde_json::from_str(&text).expect("the probe answers are JSON")
}

fn fill(canvas: &mut Canvas, rgba: [u8; 4]) {
    canvas.state_mut().fill = FillStyle {
        color: rgba,
        text: None,
        gradient: None,
        pattern: None,
    };
    canvas.fill_rect(0.0, 0.0, 1.0, 1.0);
}

#[test]
fn fills_composite_as_in_chromium() {
    let answers = answers();
    let cases = answers["cases"].as_array().expect("cases");
    let memory = DocumentCanvasState::default();
    let mut failures = Vec::new();
    let mut departing = vec![false; DEPARTURES.len()];
    for case in cases {
        let name = case["name"].as_str().unwrap_or_default();
        let Some(op_name) = name.strip_prefix("composite-") else {
            continue;
        };
        let Some(op) = Composite::from_name(op_name) else {
            continue;
        };
        let want = case["results"][0]["value"]["fill"]
            .as_str()
            .expect("a fill list");
        let want: Vec<&str> = want.split(' ').collect();
        let mut canvas = Canvas::new(1, 1, false, &memory);
        for (di, d) in DSTS.iter().enumerate() {
            for (si, s) in SRCS.iter().enumerate() {
                canvas.state_mut().composite = Composite::Copy;
                fill(&mut canvas, *d);
                canvas.state_mut().composite = op;
                fill(&mut canvas, *s);
                let mut out = [0u8; 4];
                canvas.read_pixels(0, 0, 1, 1, &mut out);
                let got = hex(out);
                let expected = want[di * 8 + si];
                let departure = DEPARTURES
                    .iter()
                    .position(|&(o, dd, ss)| o == op_name && dd == di && ss == si);
                match departure {
                    Some(i) => departing[i] = got != expected,
                    None if got != expected => failures.push(format!(
                        "{op_name} dst {d:?} src {s:?}: swb {got}, Chromium {expected}"
                    )),
                    None => {}
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(
        departing.iter().all(|d| *d),
        "a departure is equal to Chromium now: {departing:?}"
    );
}

#[test]
fn names_round_trip_and_case_matters() {
    for name in [
        "source-over",
        "lighter",
        "clear",
        "luminosity",
        "destination-atop",
    ] {
        assert_eq!(Composite::from_name(name).map(Composite::name), Some(name));
    }
    for bad in ["Source-Over", "plus-lighter", "darker", "", " lighter"] {
        assert_eq!(Composite::from_name(bad), None);
    }
}

/// M23 step 6: `store` rounds as `round_ties_even` does, at the levels, the points halfway
/// between two levels and their neighbours, outside 0..=1, and for the special values.
#[test]
fn store_rounds_ties_to_even() {
    let reference = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round_ties_even() as u8;
    let mut values = vec![
        0.0,
        -0.0,
        1.0,
        -1.0,
        2.0,
        1e-45,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ];
    for k in 0..=1024u16 {
        let x = f32::from(k) / 1020.0;
        values.extend([x, x.next_up(), x.next_down()]);
        let half = (f32::from(k) + 0.5) / 255.0;
        values.extend([half, half.next_up(), half.next_down()]);
    }
    for x in values {
        assert_eq!(super::store(x), reference(x), "{x:e}");
    }
}
