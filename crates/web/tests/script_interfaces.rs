//! The methods of `console` and `navigator.getGamepads()` (M25 step 3a): every query of the cases
//! of the Chromium probe `tools/probes/script-interfaces.json` against Chromium 148's values in
//! `data/script-interfaces.json` (three equal runs of `swbtools probe --json --compact`). Each
//! case runs with and without the GC stress mode, in virtual time. `DEPARTURES` lists the values
//! where swb differs on purpose. The text that the methods write is not in the probe (Chromium's
//! console text is out of its reach): `crates/js/tests/vm.rs` (`CONSOLE`) and
//! `crates/js/tests/console_limits.rs` have it, against the Console Standard.

#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

mod common;

use common::{answer, load_in, on_big_stack};
use serde_json::Value;
use swb_web::ClockMode;

const PROBE: &str = include_str!("../../../tools/probes/script-interfaces.json");
const CHROMIUM: &str = include_str!("data/script-interfaces.json");

/// The values where swb departs from Chromium on purpose: (case, query index, swb's value, why).
const DEPARTURES: &[(&str, usize, &str, &str)] = &[
    (
        "console-shape",
        0,
        r#""debug,error,info,log,warn,dir,dirxml,table,trace,group,groupCollapsed,groupEnd,clear,count,countReset,assert,profile,profileEnd,time,timeLog,timeEnd,timeStamp""#,
        NO_CONTEXT,
    ),
    (
        "gamepads",
        5,
        r#""Gamepad:undefined,GamepadEvent:undefined,GamepadButton:undefined,GamepadHapticActuator:undefined,GamepadPose:undefined,GamepadAxisMoveEvent:undefined,GamepadButtonEvent:undefined""#,
        NO_GAMEPAD_INTERFACES,
    ),
    (
        "gamepads",
        6,
        r#""ongamepadconnected:false:undefined,ongamepaddisconnected:false:undefined""#,
        NO_GAMEPAD_INTERFACES,
    ),
    (
        "gamepads",
        7,
        r#""ReferenceError: GamepadEvent is not defined|ReferenceError: GamepadEvent is not defined|ReferenceError: GamepadEvent is not defined|ReferenceError: GamepadEvent is not defined|ReferenceError: Gamepad is not defined|ReferenceError: GamepadEvent is not defined""#,
        NO_GAMEPAD_INTERFACES,
    ),
    (
        "gamepads",
        8,
        r#""error: ReferenceError: GamepadEvent is not defined""#,
        NO_GAMEPAD_INTERFACES,
    ),
];

/// Why swb lacks the interfaces of gamepads: it knows no gamepad, so no page can get an object of
/// them and no event of them happens; `getGamepads()` gives `null`s. Chromium has `Gamepad`,
/// `GamepadButton`, `GamepadHapticActuator`, `GamepadEvent` and the window's handlers
/// `ongamepadconnected` and `ongamepaddisconnected` (backlog: a page can test for them).
const NO_GAMEPAD_INTERFACES: &str = "the interfaces of gamepads are not in swb (backlog)";

/// Why swb lacks `console.context`, `console.createTask` and `console.memory`.
const NO_CONTEXT: &str = "Chromium's own members `context()`, `createTask()` and `memory` (a getter) are not in swb: no page of the targets calls them (backlog)";

fn queries(case: &Value) -> Vec<String> {
    case["measure"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["js"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn probe_cases_match_chromium() {
    let probe: Value = serde_json::from_str(PROBE).unwrap();
    let chromium: Value = serde_json::from_str(CHROMIUM).unwrap();
    let mut jobs = Vec::new();
    for case in probe["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap().to_owned();
        let html = case["html"].as_str().unwrap().to_owned();
        let queries = queries(case);
        let want: Vec<Value> = chromium["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name.as_str())
            .unwrap_or_else(|| panic!("no answer of Chromium for {name}"))["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["value"].clone())
            .collect();
        assert_eq!(want.len(), queries.len(), "{name}");
        jobs.push((name, html, queries, want));
    }
    let failures = on_big_stack(move || {
        let mut failures = Vec::new();
        for (name, html, queries, want) in jobs {
            for stress in [false, true] {
                let mut rt = load_in(&html, stress, ClockMode::Virtual);
                for (index, query) in queries.iter().enumerate() {
                    let departure = DEPARTURES.iter().find(|d| d.0 == name && d.1 == index);
                    let expected = departure.map_or_else(
                        || want[index].clone(),
                        |d| serde_json::from_str(d.2).unwrap(),
                    );
                    let got = answer(&mut rt, query);
                    if got != expected {
                        failures.push(format!(
                            "{name} #{index} (stress {stress}): {query}\n  expected: {expected}\n  actual:   {got}"
                        ));
                    }
                }
            }
        }
        failures
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Each departure names a query of its case.
#[test]
fn the_departures_name_queries() {
    let probe: Value = serde_json::from_str(PROBE).unwrap();
    for (name, index, ..) in DEPARTURES {
        let case = probe["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == *name)
            .unwrap();
        assert!(*index < queries(case).len(), "{name} {index}");
    }
}
