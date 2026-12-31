//! The hero of videojs.org for the player tests (`videojs_player.rs`, the exit test of M15
//! `m15_exit.rs`): the page with the player log of `tools/player/player-log.js` before its
//! scripts (as the Chromium runs of `swbtools replay --init-script`), the steps of a scenario run
//! group by group, and the reductions of the log that the tests compare with `tools/player/plog.py`'s
//! (`plog.py groups`, `moments`, `fullscreen`, `expected`). The comparisons with Chromium's data
//! and their tolerances are in the test files.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use swb_engine::Page;
use swb_net::{Fetcher, SlowFetcher, SlowRules};

use super::{fixture, load_at_capture_animated, replay_with_init_script, take_steps, value};

/// The player log, run before the page's scripts.
pub(crate) const PLAYER_LOG: &str = include_str!("../../../../tools/player/player-log.js");

/// What `tools/player/plog.py expect` reduced of Chromium's first run of each scenario.
pub(crate) const CHROMIUM: &str = include_str!("../data/videojs-player-chromium.json");

/// The steps of each scenario (`tools/player/swb_run.py steps`).
pub(crate) const STEPS: &str = include_str!("../data/videojs-player-steps.json");

/// The step groups of the scenarios `keys`, `autohide`, `seek`, `menus` and the others for swb
/// (`python3 tools/player/swb_run.py group-steps-data`): `tools/player/steps/SCENARIO.json` with
/// the time that Playwright's calls take in Chromium's first run added as a wait at the end of
/// each group (swb's steps take none), and the `:has-text()` clicks converted.
const GROUP_STEPS: &str = include_str!("../data/videojs-player-groups-steps.json");

/// The hero's page with the player log, `settle` of page time after the load, animations on,
/// media on. `None` (the test skips) without the fixture or without media.
pub(crate) fn hero(settle: Duration) -> Option<Page> {
    hero_slow(settle, &[])
}

/// [`hero`] with the slow replay rules `rules` (`swb --replay-slow`, the text of the replay
/// tool's `--slow`): the answers to the requests that match are late in page time.
pub(crate) fn hero_slow(settle: Duration, rules: &[&str]) -> Option<Page> {
    let Some(dir) = fixture("videojs-player") else {
        eprintln!("skipped: fixtures/js/videojs-player is missing");
        return None;
    };
    let replay = replay_with_init_script(&dir, PLAYER_LOG);
    let fetcher: Arc<dyn Fetcher> = if rules.is_empty() {
        replay
    } else {
        Arc::new(SlowFetcher::new(
            replay,
            SlowRules::parse_all(rules).unwrap(),
        ))
    };
    let mut page = load_at_capture_animated(&dir, settle, fetcher, true);
    let media = value(
        &mut page,
        "document.createElement('video').canPlayType('video/mp4')",
    );
    if media == json!("") {
        eprintln!("skipped: this build has no media (the Cargo feature `media`)");
        return None;
    }
    Some(page)
}

/// The log of the player so far.
pub(crate) fn player_log(page: &mut Page) -> Vec<Value> {
    let dump = value(page, "window.__finalDump = true, window.__plogDump()");
    let dump: Value = serde_json::from_str(dump.as_str().unwrap()).unwrap();
    dump["log"].as_array().unwrap().clone()
}

/// The page's state (`window.__pstate()`: the video, the skin, the controls, the time display,
/// the menus).
pub(crate) fn state(page: &mut Page) -> Value {
    value(page, "JSON.parse(window.__pstate())")
}

/// The page's state and the length of the player log, after the load and after each group:
/// what the `record` step of the Chromium runs writes.
pub(crate) struct Snapshot {
    state: Value,
    len: usize,
}

/// The [`Snapshot`] of `page` now.
pub(crate) fn snapshot(page: &mut Page) -> Snapshot {
    let len = value(page, "window.__plog.length").as_u64().unwrap();
    Snapshot {
        state: state(page),
        len: usize::try_from(len).unwrap(),
    }
}

/// What a step group did, as far as the exit test compares it.
#[derive(Debug)]
pub(crate) struct Group {
    /// The group's name in the steps file.
    pub(crate) name: String,
    /// The page's state after the group.
    pub(crate) state: Value,
    /// The events of the page's video (the throttled ones left out; `resize` only in a group
    /// with a seek, as `plog.py groups`).
    pub(crate) events: Vec<String>,
    /// The values that the page wrote to `currentTime`, rounded to 0.1 s.
    pub(crate) seek_targets: Vec<f64>,
    /// The calls and events of the Fullscreen API with the changes of the fullscreen button's
    /// label (`plog.py fullscreen`).
    pub(crate) fullscreen: Vec<String>,
}

/// Runs the groups (`[{name, steps}]`, the format of `tools/player/steps/*.json`) on `page`
/// and returns what each did.
pub(crate) fn run_groups(page: &mut Page, groups: &[Value]) -> Vec<Group> {
    let mut seen = player_log(page).len();
    let mut out = Vec::new();
    for group in groups {
        take_steps(page, group["steps"].as_array().unwrap()).unwrap();
        let log = player_log(page);
        let part = &log[seen.min(log.len())..];
        seen = log.len();
        let (events, _, targets) = video_events(part);
        out.push(Group {
            name: group["name"].as_str().unwrap().to_owned(),
            state: state(page),
            events: events
                .iter()
                .map(|e| e.as_str().unwrap().to_owned())
                .collect(),
            seek_targets: targets.iter().map(|t| t.as_f64().unwrap()).collect(),
            fullscreen: fullscreen_events(part),
        });
    }
    out
}

/// The step groups of `scenario` in `data/videojs-player-groups-steps.json`.
pub(crate) fn group_steps(scenario: &str) -> Vec<Value> {
    let all: Value = serde_json::from_str(GROUP_STEPS).unwrap();
    all[scenario].as_array().unwrap().clone()
}

/// `x` rounded to `digits` decimals.
pub(crate) fn round(x: f64, digits: i32) -> f64 {
    let k = 10f64.powi(digits);
    (x * k).round() / k
}

/// The text that `plog.py` prints for the value of an attribute in the log (`None` for null).
pub(crate) fn attr_text(v: &Value) -> String {
    match v {
        Value::Null => "None".to_owned(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The kinds of the source buffers of `log` (`video`, `audio`), in the order of the
/// `addSourceBuffer` calls: the buffer `sb#N` has the kind at index N - 1.
pub(crate) fn buffer_kinds(log: &[Value]) -> Vec<String> {
    log.iter()
        .filter(|e| e["k"] == "call" && e["m"] == "addSourceBuffer")
        .map(|e| {
            e["a"][0]
                .as_str()
                .unwrap()
                .split('/')
                .next()
                .unwrap()
                .to_owned()
        })
        .collect()
}

/// The kind of the source buffer that the log entry `entry` is about (its object `sb#N`), if it
/// is about one.
pub(crate) fn buffer_of<'a>(entry: &Value, kinds: &'a [String]) -> Option<&'a str> {
    let n = entry["o"]
        .as_str()?
        .strip_prefix("sb#")?
        .parse::<usize>()
        .ok()?;
    kinds.get(n.checked_sub(1)?).map(String::as_str)
}

/// The events of the page's video in a part of the log (the throttled ones left out; `resize`
/// only in a part with a seek), the sizes of all its `resize` events, and the values that the
/// page wrote to `currentTime` (to 0.1 s).
pub(crate) fn video_events(part: &[Value]) -> (Vec<Value>, Vec<Value>, Vec<Value>) {
    let events: Vec<&Value> = part
        .iter()
        .filter(|e| {
            e["k"] == "media-ev"
                && e["o"] == "video#1"
                && !["timeupdate", "progress", "stalled", "suspend"]
                    .contains(&e["ev"].as_str().unwrap())
        })
        .collect();
    let seeks = events.iter().any(|e| e["ev"] == "seeking");
    let names = events
        .iter()
        .filter(|e| seeks || e["ev"] != "resize")
        .map(|e| e["ev"].clone())
        .collect();
    let resizes = events
        .iter()
        .filter(|e| e["ev"] == "resize")
        .map(|e| json!([e["vw"], e["vh"]]))
        .collect();
    let targets = part
        .iter()
        .filter(|e| e["k"] == "set" && e["p"] == "currentTime")
        .map(|e| json!(round(e["v"].as_f64().unwrap(), 1)))
        .collect();
    (names, resizes, targets)
}

/// The calls and events of the Fullscreen API in order in a part of the log, and the changes of
/// the fullscreen button's `data-fullscreen` and `aria-label` (`plog.py`'s `fullscreen_groups`).
pub(crate) fn fullscreen_events(part: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    for entry in part {
        let kind = entry["k"].as_str().unwrap();
        if kind == "fs" && entry.get("later").is_none() {
            let name = entry["m"]
                .as_str()
                .or_else(|| entry["ev"].as_str())
                .unwrap();
            match entry["target"].as_str().or_else(|| entry["on"].as_str()) {
                Some(target) => out.push(format!("{name} {target}")),
                None => out.push(name.to_owned()),
            }
        } else if kind == "attr"
            && entry["el"]
                .as_str()
                .unwrap()
                .contains("media-fullscreen-button")
            && ["aria-label", "data-fullscreen"].contains(&entry["name"].as_str().unwrap())
        {
            out.push(format!(
                "attr {}={}",
                entry["name"].as_str().unwrap(),
                attr_text(&entry["v"])
            ));
        }
    }
    out
}

/// An element description (`tag#id.class`) without its generated id.
pub(crate) fn without_id(text: &str) -> String {
    let mut out = String::new();
    let mut skipping = false;
    for c in text.chars() {
        if c == '#' {
            skipping = true;
            continue;
        }
        if skipping && (c == '.' || c == '=' || c.is_whitespace()) {
            skipping = false;
        }
        if !skipping {
            out.push(c);
        }
    }
    out
}

/// A menu entry with the rendition that "Auto" has chosen taken out (`Auto (540p)`).
fn without_auto_rendition(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("Auto (") {
        let after = &rest[i + 6..];
        let digits = after.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && after[digits..].starts_with("p)") {
            out.push_str(&rest[..i]);
            out.push_str("Auto (?p)");
            rest = &after[digits + 2..];
        } else {
            out.push_str(&rest[..i + 6]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// The attribute changes whose values follow the time of the video, not the step group.
const TIMED_ATTRIBUTES: [&str; 3] = [
    "remaining-time-value",
    "current-time-value",
    "duration-value",
];

/// The attribute changes in a part of the log, as `ELEMENT NAME=VALUE` (each once; the labels that
/// follow the time and the tool's mark left out), and the changes of `data-user-active` with the
/// ms since the last input of the whole `log`.
fn attribute_changes(part: &[Value], log: &[Value]) -> (BTreeSet<String>, Vec<Value>) {
    let mut attrs = BTreeSet::new();
    let mut active: Vec<Value> = Vec::new();
    for e in part.iter().filter(|e| e["k"] == "attr") {
        let el = e["el"].as_str().unwrap();
        if e["name"] == "data-user-active" {
            let t = e["t"].as_f64().unwrap();
            let since = log
                .iter()
                .rfind(|i| i["k"] == "input" && i["t"].as_f64().unwrap() <= t)
                .map(|i| round(t - i["t"].as_f64().unwrap(), 0));
            let item = json!([el, e["v"], since]);
            if !active.iter().any(|a| a[0] == item[0] && a[1] == item[1]) {
                active.push(item);
            }
        } else if e["name"] != "data-swbpick" && !TIMED_ATTRIBUTES.iter().any(|s| el.ends_with(s)) {
            attrs.insert(format!(
                "{} {}={}",
                without_id(el),
                e["name"].as_str().unwrap(),
                attr_text(&e["v"])
            ));
        }
    }
    (attrs, active)
}

/// `tools/player/plog.py groups`: what each step group did, from the snapshots before and
/// after it and the whole player log (see `plog.py`'s `player_groups` for the fields).
pub(crate) fn group_records(snapshots: &[Snapshot], log: &[Value], media: bool) -> Vec<Value> {
    let strings = |v: &Value| -> Vec<Value> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|e| json!(without_id(e.as_str().unwrap())))
            .collect()
    };
    snapshots
        .windows(2)
        .map(|pair| {
            let (before, record) = (&pair[0], &pair[1]);
            let part = &log[before.len.min(log.len())..record.len.min(log.len())];
            let (state, last) = (&record.state, &before.state);
            let started = part
                .iter()
                .find(|e| e["k"] == "input")
                .map_or(last["t"].as_f64().unwrap(), |e| e["t"].as_f64().unwrap());
            let (events, resizes, targets) = video_events(part);
            let (attrs, active) = attribute_changes(part, log);
            let (video, was) = (&state["video"], &last["video"]);
            let playing = video["paused"] == json!(false);
            let ct = video["ct"].as_f64().unwrap();
            let at_input = ct
                - if playing {
                    (state["t"].as_f64().unwrap() - started) / 1000.0
                } else {
                    0.0
                };
            let was_at_input = was["ct"].as_f64().unwrap()
                + if was["paused"] == json!(false) {
                    (started - last["t"].as_f64().unwrap()) / 1000.0
                } else {
                    0.0
                };
            let controls = &state["controls"];
            let slider = &state["volSlider"];
            let mut extra = json!({});
            if media {
                let spinner = &state["buffering"];
                extra = json!({
                    "media": media_calls(log, part),
                    "buffering": [spinner["data"], spinner["op"], spinner["vis"]],
                    "size": [video["vw"], video["vh"]],
                });
            }
            let mut record = json!({
                "video": {
                    "paused": video["paused"],
                    "ended": video["ended"],
                    "muted": video["muted"],
                    "volume": round(video["vol"].as_f64().unwrap(), 4),
                    "rate": video["rate"],
                    "seeking": video["seeking"],
                    "readyState": video["rs"],
                },
                "ct": ct,
                "ctAtInput": round(at_input, 3),
                "jump": round(at_input - was_at_input, 3),
                "events": events,
                "resizes": resizes,
                "seekTargets": targets,
                "attrs": attrs,
                "userActive": active,
                "skin": state["skin"],
                "controls": [controls["op"], controls["vis"]],
                "volSlider": if slider.is_null() {
                    Value::Null
                } else {
                    json!([slider["op"], slider["vis"], slider["disp"]])
                },
                "menu": state["menu"].as_array().unwrap().iter()
                    .map(|m| json!(without_auto_rendition(m.as_str().unwrap()))).collect::<Vec<_>>(),
                "popovers": strings(&state["popovers"]),
                "expanded": strings(&state["expanded"]),
                "pressed": strings(&state["pressed"]),
                "active": without_id(state["active"].as_str().unwrap()),
                "dialogs": state["dialogs"],
                "fsEl": state["fsEl"],
            });
            record
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            record
        })
        .collect()
}

/// `plog.py`'s `media_calls`: the calls on the source and its buffers in `part` of `log`, as
/// `{video, audio, source}` lists (`append BYTES`, `remove START END`, `duration N`,
/// `endOfStream`, the source's events). The kind of a buffer comes from the
/// `addSourceBuffer` calls of the whole `log`.
fn media_calls(log: &[Value], part: &[Value]) -> Value {
    let kinds = buffer_kinds(log);
    let mut out = json!({"video": [], "audio": [], "source": []});
    let mut push = |list: &str, text: String| out[list].as_array_mut().unwrap().push(json!(text));
    for e in part {
        let name = e["m"].as_str().or_else(|| e["ev"].as_str()).unwrap_or("");
        let buffer = buffer_of(e, &kinds);
        match e["k"].as_str().unwrap() {
            "call" if buffer.is_some() && name == "appendBuffer" => {
                push(buffer.unwrap(), format!("append {}", e["bytes"]));
            }
            "call" if buffer.is_some() && name == "remove" => {
                let (a, b) = (e["a"][0].as_f64().unwrap(), e["a"][1].as_f64().unwrap());
                push(buffer.unwrap(), format!("remove {a:.3} {b:.3}"));
            }
            "call" if name == "endOfStream" => push("source", "endOfStream".to_owned()),
            "set" if e["p"] == "duration" => push("source", format!("duration {}", e["v"])),
            "ms-ev" => push("source", name.to_owned()),
            _ => {}
        }
    }
    out
}

/// `plog.py moments` of a log (without `requests`: swb has no resource timing for `XMLHttpRequest`):
/// the playback events, the spinner, the appends, removals and source calls, with the time in
/// ms since the first click, and the sizes at the `resize` events.
pub(crate) fn moments(log: &[Value]) -> Value {
    let click = log
        .iter()
        .find(|e| e["k"] == "input" && e["ev"] == "click")
        .map(|e| e["t"].as_f64().unwrap())
        .expect("the run has a click");
    let kinds = buffer_kinds(log);
    let mut out = json!({
        "events": [], "spinner": [], "appends": {"video": [], "audio": []},
        "removes": [], "source": [], "resizes": [],
    });
    let mut push = |list: &str, item: Value| out[list].as_array_mut().unwrap().push(item);
    let mut appends: Vec<(String, Value)> = Vec::new();
    for e in log {
        let name = e["m"].as_str().or_else(|| e["ev"].as_str()).unwrap_or("");
        let dt = (e["t"].as_f64().unwrap() - click).round();
        let buffer = buffer_of(e, &kinds);
        match e["k"].as_str().unwrap() {
            "call" if buffer.is_some() && name == "appendBuffer" => {
                appends.push((buffer.unwrap().to_owned(), json!([e["bytes"], dt])));
            }
            "call" if buffer.is_some() && name == "remove" => {
                let (a, b) = (e["a"][0].as_f64().unwrap(), e["a"][1].as_f64().unwrap());
                push(
                    "removes",
                    json!([buffer.unwrap(), round(a, 3), round(b, 3), dt]),
                );
            }
            "call" if name == "endOfStream" => push("source", json!(["endOfStream", dt])),
            "set" if e["p"] == "duration" => {
                push("source", json!([format!("duration {}", e["v"]), dt]));
            }
            "ms-ev" => push("source", json!([name, dt])),
            "media-ev" if e["o"] == "video#1" && MOMENT_EVENTS.contains(&name) => {
                let size = format!("{}x{}", e["vw"], e["vh"]);
                let ct = round(e["ct"].as_f64().unwrap(), 3);
                push("events", json!([name, dt, ct, e["rs"], size]));
                if name == "resize" {
                    push("resizes", json!([e["vw"], e["vh"], round(ct, 2)]));
                }
            }
            "attr" if e["name"] == "data-visible" && e["el"] == "div.media-buffering-indicator" => {
                let state = if e["v"].is_null() { "off" } else { "on" };
                push("spinner", json!([state, dt]));
            }
            _ => {}
        }
    }
    for (kind, item) in appends {
        out["appends"][kind.as_str()]
            .as_array_mut()
            .unwrap()
            .push(item);
    }
    out
}

/// The events of the page's video that [`moments`] keeps (`plog.py`'s `MOMENT_EVENTS`).
const MOMENT_EVENTS: [&str; 12] = [
    "playing",
    "waiting",
    "canplay",
    "canplaythrough",
    "seeking",
    "seeked",
    "pause",
    "play",
    "ended",
    "resize",
    "emptied",
    "error",
];
