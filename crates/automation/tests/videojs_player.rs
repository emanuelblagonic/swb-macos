//! M15 step 3c, the hero player of videojs.org (Video.js 10 with hls.js 1.7.4 over Media
//! Source Extensions) against Chromium: JavaScript on, media on, the replay of the local
//! fixture `fixtures/js/videojs-player` (git-ignored; the tests skip when it is missing, and
//! in a build without the feature `media`), 1280 x 800, the page clock in virtual time from
//! the capture's time, animations on. The pipelines decode in real time.
//!
//! The page runs with `tools/player/player-log.js` before its scripts, as Chromium's runs
//! (`swbtools replay --init-script`, docs/testing.md "The videojs.org player"), and a test
//! compares what `tools/player/plog.py expect` reduces of the log with Chromium's reduction of
//! the first of three runs (`data/videojs-player-chromium.json`; the runs agree except in
//! the playhead of a `resize` by up to 0.03 s and in the clicks of the quality menu, see
//! below): the events of the page's `video` in order with `readyState` and size, the playhead at
//! each `resize` (within [`RESIZE_TOLERANCE`]), the appends and removals of each source buffer
//! (bytes, ranges) and the events and calls of the source (`duration`, `sourceopen`,
//! `endOfStream()`, `sourceended`). The steps are the scenarios `idle`, `play-end` and
//! `quality` of `tools/player/steps/` (`data/videojs-player-steps.json`, made by
//! `tools/player/swb_run.py`): swb's steps take no real time, so the quality menu's clicks
//! wait to come at the playheads of Chromium's first run (7.1, 15.6 and 24.0 s).
//!
//! What the tests check, by the works items of M15 in `docs/milestone-records.md`:
//!
//! - [`the_hero_loads_to_canplay_at_960_by_540`]: after the load and 2 s of page time the
//!   source holds the first segments (`readyState` 4, 960 x 540, `[0, 3.962]` buffered), with
//!   Chromium's events (item 1).
//! - [`the_hero_plays_to_the_end`]: a click on play plays the stream to `ended` at 35.925 s:
//!   the switch to 720p appends the init segment and the segments of the level, `resize` to
//!   1280 x 720 at segment 1 (3.96 s), `endOfStream()` after the last append, `pause` and
//!   `ended` (items 1, 8, 9).
//! - [`the_quality_menu_switches_the_rendition_and_the_stream_goes_on`]: the four choices
//!   (1080p 8.6 Mbit/s, 360p, 2160p, Auto): the same `remove` calls, appends, reopenings of
//!   the ended source (`sourceopen`), `duration` writes, `endOfStream()` calls and `resize`
//!   events as Chromium, with no error and no `waiting` (item 8).
//! - [`the_time_slider_shows_the_storyboard_thumbnails`]: the hover over the time slider shows
//!   the popup with the tile of the cue under the pointer and the time (item 3, M15 step 4b).
//!
//! In all of them no console error (item 12). One departure from Chromium's first run:
//! after the choice of 360p Chromium appends the first segment of the audio rendition
//! (51,283 bytes, `0 to 3.968 s`) before the segments ahead of the playhead, because the
//! playlist of the audio rendition arrives while its `remove()` calls still run (they finish
//! some ms after the call, as the reopening of the ended source goes through the demuxer), and
//! hls.js then takes the start position as its load position. swb's `remove()` is finished
//! by the time the playlist arrives, so hls.js loads at the playhead. The segment plays
//! nothing (the playhead is at 15 s).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::player::{
    CHROMIUM, PLAYER_LOG, STEPS, buffer_kinds, buffer_of, fullscreen_events, group_records,
    group_steps, hero, hero_slow, moments, player_log, round, snapshot, state,
};
use common::{console_errors, fixture, on_page_thread, replay_with_init_script, take_steps, value};
use serde_json::{Value, json};
use swb_engine::Page;
use swb_net::{Fetcher, ReplayFetcher};

/// The most that the playhead at a `resize` may differ from Chromium's (its three runs differ
/// by 0.03 s; the event comes when the first frame of the new size is current).
const RESIZE_TOLERANCE: f64 = 0.1;

/// The audio append that Chromium makes after the choice of 360p and swb does not (see the
/// module comment): the first segment of `audio-lo-0`.
const AUDIO_SEGMENT_0_OF_LO: &str = "append 51283";

/// Runs the steps of `scenario`.
fn run_scenario(page: &mut Page, scenario: &str) {
    let steps: Value = serde_json::from_str(STEPS).unwrap();
    let steps = steps[scenario].as_array().unwrap();
    take_steps(page, steps).unwrap();
}

/// `tools/player/plog.py`'s `expected` for the log of a run: the parts that the tests compare.
fn expected(log: &[Value]) -> Value {
    let kinds = buffer_kinds(log);
    let mut out = json!({"element": [], "resize": [], "video": [], "audio": [], "source": []});
    let push = |out: &mut Value, part: &str, text: String| {
        out[part].as_array_mut().unwrap().push(json!(text));
    };
    for entry in log {
        let kind = entry["k"].as_str().unwrap();
        let name = entry["m"]
            .as_str()
            .or_else(|| entry["ev"].as_str())
            .unwrap_or("");
        let object = entry["o"].as_str().unwrap_or("");
        let buffer = buffer_of(entry, &kinds);
        match kind {
            "call" if buffer.is_some() && name == "appendBuffer" => {
                push(
                    &mut out,
                    buffer.unwrap(),
                    format!("append {}", entry["bytes"]),
                );
            }
            "call" if buffer.is_some() && name == "remove" => {
                let (a, b) = (
                    entry["a"][0].as_f64().unwrap(),
                    entry["a"][1].as_f64().unwrap(),
                );
                push(&mut out, buffer.unwrap(), format!("remove {a:.3} {b:.3}"));
            }
            "call" if name == "endOfStream" => push(&mut out, "source", "endOfStream".to_owned()),
            "set" if entry["p"] == "duration" => {
                push(&mut out, "source", format!("duration {}", entry["v"]));
            }
            "ms-ev" => push(&mut out, "source", name.to_owned()),
            "media-ev"
                if object == "video#1"
                    && !["timeupdate", "progress", "stalled", "suspend"].contains(&name) =>
            {
                let (w, h) = (&entry["vw"], &entry["vh"]);
                push(
                    &mut out,
                    "element",
                    format!("{name} rs={} {w}x{h}", entry["rs"]),
                );
                if name == "resize" {
                    let ct = round(entry["ct"].as_f64().unwrap(), 2);
                    out["resize"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!([w, h, ct]));
                }
            }
            _ => {}
        }
    }
    out
}

/// The differences between swb's reduced log and Chromium's `scenario`, `departures` removed
/// from Chromium's part `part` first.
fn differences(scenario: &str, log: &[Value], departures: &[(&str, &str)]) -> Vec<String> {
    let chromium: Value = serde_json::from_str(CHROMIUM).unwrap();
    let mut want = chromium[scenario].clone();
    for (part, text) in departures {
        let list = want[part].as_array_mut().unwrap();
        let before = list.len();
        list.retain(|v| v != text);
        assert!(
            list.len() < before,
            "{scenario}: Chromium's {part} has no {text:?} (departure)"
        );
    }
    let got = expected(log);
    let mut problems = Vec::new();
    for part in ["element", "video", "audio", "source"] {
        if got[part] != want[part] {
            problems.push(format!(
                "{scenario} {part}:\n  swb:      {}\n  Chromium: {}",
                got[part], want[part]
            ));
        }
    }
    let (got, want) = (
        got["resize"].as_array().unwrap(),
        want["resize"].as_array().unwrap(),
    );
    let sizes = |list: &[Value]| {
        list.iter()
            .map(|r| (r[0].clone(), r[1].clone()))
            .collect::<Vec<_>>()
    };
    if sizes(got) != sizes(want) {
        problems.push(format!(
            "{scenario} resize sizes: swb {got:?}, Chromium {want:?}"
        ));
    }
    for (g, w) in got.iter().zip(want) {
        let (g, w) = (g[2].as_f64().unwrap(), w[2].as_f64().unwrap());
        if (g - w).abs() > RESIZE_TOLERANCE {
            problems.push(format!("{scenario} resize at {g} s, Chromium at {w} s"));
        }
    }
    problems
}

/// No console error, no failure of the log's own hooks, no `waiting` of the page's video
/// and no error of the element.
fn assert_clean(page: &mut Page, log: &[Value], scenario: &str) {
    assert_no_errors(page, log, scenario);
    let waiting = log
        .iter()
        .any(|e| e["k"] == "media-ev" && e["ev"] == "waiting");
    assert!(!waiting, "{scenario}: the video waited for data");
}

/// [`assert_clean`] without the check for `waiting` (a scenario with seeks has it).
fn assert_no_errors(page: &mut Page, log: &[Value], scenario: &str) {
    assert_eq!(
        console_errors(page),
        Vec::<String>::new(),
        "{scenario}: console errors"
    );
    let hook: Vec<&Value> = log.iter().filter(|e| e["k"] == "hook-error").collect();
    assert!(
        hook.is_empty(),
        "{scenario}: the log's hooks failed: {hook:?}"
    );
    assert_eq!(
        value(page, "document.querySelector('video').error"),
        Value::Null,
        "{scenario}: the element's error"
    );
}

#[test]
fn the_hero_loads_to_canplay_at_960_by_540() {
    on_page_thread(|| {
        let Some(mut page) = hero(Duration::from_millis(2000)) else {
            return;
        };
        run_scenario(&mut page, "idle");
        let log = player_log(&mut page);
        let state = value(
            &mut page,
            "(() => { const v = document.querySelector('video'); \
             return [v.readyState, v.videoWidth, v.videoHeight, v.paused, v.ended, v.currentTime, \
             v.buffered.length, v.buffered.start(0), Math.round(v.buffered.end(0) * 1000) / 1000, \
             v.duration]; })()",
        );
        assert_eq!(
            state,
            json!([4, 960, 540, true, false, 0, 1, 0, 3.962, 35.95354])
        );
        assert_eq!(differences("idle", &log, &[]), Vec::<String>::new());
        assert_clean(&mut page, &log, "idle");
    });
}

#[test]
fn the_hero_plays_to_the_end() {
    on_page_thread(|| {
        let Some(mut page) = hero(Duration::from_millis(2000)) else {
            return;
        };
        run_scenario(&mut page, "play-end");
        let log = player_log(&mut page);
        let state = value(
            &mut page,
            "(() => { const v = document.querySelector('video'); \
             return [v.readyState, v.videoWidth, v.videoHeight, v.paused, v.ended, \
             Math.round(v.currentTime * 1000) / 1000, v.duration]; })()",
        );
        assert_eq!(state, json!([4, 1280, 720, true, true, 35.925, 35.925_333]));
        assert_eq!(differences("play-end", &log, &[]), Vec::<String>::new());
        assert_clean(&mut page, &log, "play-end");
    });
}

#[test]
fn the_quality_menu_switches_the_rendition_and_the_stream_goes_on() {
    on_page_thread(|| {
        let Some(mut page) = hero(Duration::from_millis(2000)) else {
            return;
        };
        run_scenario(&mut page, "quality");
        let log = player_log(&mut page);
        let problems = differences("quality", &log, &[("audio", AUDIO_SEGMENT_0_OF_LO)]);
        assert_eq!(problems, Vec::<String>::new());
        // The 360p choice shows 640 x 360 at its playhead, and the last frame is 2160p.
        let got = expected(&log);
        let resize: Vec<(u64, u64)> = got["resize"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (r[0].as_u64().unwrap(), r[1].as_u64().unwrap()))
            .collect();
        assert_eq!(
            resize,
            [
                (960, 540),
                (1280, 720),
                (1920, 1080),
                (640, 360),
                (3840, 2160)
            ]
        );
        let at_360 = got["resize"][3][2].as_f64().unwrap();
        assert!((19.9..=20.1).contains(&at_360), "640 x 360 at {at_360} s");
        let ended = value(
            &mut page,
            "(() => { const v = document.querySelector('video'); \
             return [v.ended, v.videoWidth, v.videoHeight, Math.round(v.currentTime * 1000) / 1000]; })()",
        );
        assert_eq!(ended, json!([true, 3840, 2160, 35.925]));
        assert_clean(&mut page, &log, "quality");
    });
}

/// The groups of steps of the scenario `hover-timeline` (a move into the player, then the
/// pointer at 25, 50 and 95 % of the time slider and at 0 %, and out of it).
const HOVER_STEPS: &str = include_str!("../../../tools/player/steps/hover-timeline.json");

/// What `tools/player/plog.py thumbs` reduced of Chromium's run of `hover-timeline` after
/// each group: the popup of the preview, its image's transform and the slider's label.
const THUMBNAILS: &str = include_str!("data/videojs-player-thumbnails.json");

/// The state of the timeline preview, reduced as `plog.py thumbs` does.
const THUMBNAIL_STATE: &str = "(() => { const s = JSON.parse(window.__pstate()); \
    const t = s.thumb || {}; const i = s.thumbImg || {}; const p = s.preview || {}; \
    return {popup: t.r, opacity: t.op, transform: i.tr, image: [i.w, i.h, i.nw, i.nh], \
    label: s.timeValue, preview: p.data}; })()";

/// M15 step 4b, works item 3: the hover over the time slider shows the popup with the
/// storyboard tile of the cue under the pointer and the time, as Chromium (diagnosis 3.4:
/// (-577, -110) at 0:08, (-1, -1) at 0:00, 190 x 106 popup that follows the pointer, a fade
/// out when it leaves). The reference is Chromium's run without picture-in-picture
/// (`out/m15-f4b/chromium-hover-timeline-nopip-1.json`, `--init-eval 'window.__PLAYER_OPTS =
/// {delete: ["requestPictureInPicture", "pictureInPictureEnabled"]}'`; the three runs agree):
/// swb reports picture-in-picture unavailable, so the skin renders no button for it, and with
/// the Fullscreen API (M15 step 5) it renders the fullscreen button, so the time slider is as
/// narrow as in that run (936.6 px wide before step 5, when the skin had neither button; 866
/// px with both). The same pointer gives 0:17 and 0:32 and the thumbnail offsets (-385, -326)
/// and (-385, -651); with neither button they were 0:16 and 0:31 and (-193, ...).
#[test]
fn the_time_slider_shows_the_storyboard_thumbnails() {
    on_page_thread(|| {
        let Some(mut page) = hero(Duration::from_millis(2000)) else {
            return;
        };
        let groups: Vec<Value> = serde_json::from_str(HOVER_STEPS).unwrap();
        let want: Vec<Value> = serde_json::from_str(THUMBNAILS).unwrap();
        assert_eq!(groups.len(), want.len());
        for (group, want) in groups.iter().zip(&want) {
            let steps = group["steps"].as_array().unwrap();
            take_steps(&mut page, steps).unwrap();
            let got = value(&mut page, THUMBNAIL_STATE);
            let name = group["name"].as_str().unwrap();
            // The popup of a hidden preview sits at a sub-pixel position that Chromium
            // rounds to 110 and 111 in different runs of the same state: 1 px.
            let near = |a: &Value, b: &Value| {
                let (a, b) = (a.as_array().unwrap(), b.as_array().unwrap());
                a.len() == b.len()
                    && a.iter()
                        .zip(b)
                        .all(|(x, y)| (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() <= 1.0)
            };
            assert!(
                near(&got["popup"], &want["popup"]),
                "{name}: popup {} against Chromium's {}",
                got["popup"],
                want["popup"]
            );
            for key in ["opacity", "transform", "image", "label", "preview"] {
                assert_eq!(got[key], want[key], "{name}: {key}");
            }
        }
        let log = player_log(&mut page);
        assert_eq!(
            differences("hover-timeline", &log, &[]),
            Vec::<String>::new()
        );
        assert_clean(&mut page, &log, "hover-timeline");
        // The track holds the storyboard, and no cue is active while the video has not
        // played (Chromium: none until the first seek or start of playback).
        assert_eq!(
            value(
                &mut page,
                "(() => { const t = document.querySelector('video').textTracks[0]; \
                 return [t.cues.length, t.activeCues.length, t.mode]; })()"
            ),
            json!([36, 0, "hidden"])
        );
    });
}

/// The groups of steps of the scenario `fullscreen`: the button, Escape (a key of the page in
/// headless Chromium), the key `f`, the API, a double click and `documentElement`.
const FULLSCREEN_STEPS: &str = include_str!("../../../tools/player/steps/fullscreen.json");

/// What `tools/player/plog.py fullscreen` reduced of Chromium's run of `fullscreen` (the three
/// runs agree) after each group: the fullscreen element, the skin's `data-*` and the calls and
/// events of the Fullscreen API with the changes of the button's label.
const FULLSCREEN: &str = include_str!("data/videojs-player-fullscreen.json");

/// M15 step 5, works item 4: the fullscreen scenario of the hero (the player's button, `f`, a
/// double click, the API on the container and on `documentElement`, and Escape, which is a key
/// of the page in headless Chromium) gives Chromium's states after each group: the fullscreen
/// element, the skin's `data-*` attributes, and the calls and events of the Fullscreen API with
/// the label of the button (`Enter fullscreen`, `Exit fullscreen`). The reference is Chromium's
/// run without picture-in-picture (`out/m15-f5/chromium-fullscreen-nopip-1.json`; the plain
/// runs give the same groups). The container fills the viewport: the log's `rect` of the
/// `fullscreenchange` is 0, 0, 1280 x 800.
#[test]
fn the_fullscreen_scenario_gives_chromiums_states() {
    on_page_thread(|| {
        let Some(mut page) = hero(Duration::from_millis(2000)) else {
            return;
        };
        let groups: Vec<Value> = serde_json::from_str(FULLSCREEN_STEPS).unwrap();
        let want: Vec<Value> = serde_json::from_str(FULLSCREEN).unwrap();
        assert_eq!(groups.len(), want.len());
        let mut seen = 0;
        for (group, want) in groups.iter().zip(&want) {
            let name = group["name"].as_str().unwrap();
            take_steps(&mut page, group["steps"].as_array().unwrap()).unwrap();
            let state = state(&mut page);
            assert_eq!(
                state["fsEl"], want["fsEl"],
                "{name}: the fullscreen element"
            );
            assert_eq!(
                state["skin"], want["skin"],
                "{name}: the skin's data attributes"
            );
            let log = player_log(&mut page);
            let events = fullscreen_events(&log[seen..]);
            seen = log.len();
            let want_events: Vec<String> = want["events"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e.as_str().unwrap().to_owned())
                .collect();
            assert_eq!(
                events, want_events,
                "{name}: the Fullscreen API's calls and events"
            );
        }
        // The container filled the viewport while it was fullscreen.
        let log = player_log(&mut page);
        let rects: Vec<&Value> = log
            .iter()
            .filter(|e| e["k"] == "fs" && e["ev"] == "fullscreenchange" && e.get("rect").is_some())
            .collect();
        assert!(rects.len() >= 4);
        assert_eq!(rects[0]["rect"], json!([0, 0, 1280, 800]));
        assert_clean(&mut page, &log, "fullscreen");
    });
}

// ---- M15 step 6a: keys, auto-hide, seek and menus, group by group ----------------------------

/// What a scenario's comparison with Chromium looks at beyond the strict fields (`video`,
/// `events`, `attrs`, `skin`, `controls`, `volSlider`, `menu`, `popovers`, `expanded`,
/// `pressed`, `active`, `dialogs`, `fsEl`).
struct Compare<'a> {
    /// The groups whose playhead at the first input is compared (an absolute seek).
    absolute: &'a [&'a str],
    /// The groups whose jump is compared (a relative seek).
    relative: &'a [&'a str],
    /// Whether the changes of `data-user-active` are compared, with their delay after the
    /// last input.
    user_active: bool,
    /// Whether the values that the page wrote to `currentTime` are compared (the places that a
    /// click or a drag on the time slider gives, not the jumps of the keys).
    seek_targets: bool,
    /// Attribute changes that contain one of these texts are left out of the comparison (a
    /// departure, with its reason in the test).
    ignore_attrs: &'a [&'a str],
    /// Attribute changes (the whole entry, `ELEMENT NAME=VALUE`) that Chromium has in one group
    /// and swb does not, left out of the comparison in that group only: (group, entry).
    ignore_attrs_in: &'a [(&'a str, &'a str)],
    /// Calls on the source or a buffer (`append BYTES`, ...) that Chromium makes in one group
    /// and swb does not, left out of the comparison in that group only: (group, `video`,
    /// `audio` or `source`, call).
    ignore_calls_in: &'a [(&'a str, &'a str, &'a str)],
    /// Events of the video that come in another group in swb (a departure with its reason in
    /// the test), left out of the comparison in that group only: (group, event).
    ignore_events_in: &'a [(&'a str, &'a str)],
    /// The most that the playhead at the end of a group may differ from Chromium's, in seconds
    /// (`None`: not compared; the scenarios with a run of their own: [`MEDIA_CLOCK_LAG`]).
    ct_tolerance: Option<f64>,
    /// Fields that differ from Chromium in one group, with the reason in the test.
    departures: &'a [(&'a str, &'a str)],
    /// The groups that end in swb's record after the auto-hide of the controls began and in
    /// Chromium's before it (the steps take less real time in swb): the skin's
    /// `data-controls-visible` and the opacity of the controls are left out of the comparison
    /// in these groups; the rest of `skin` (`data-preset`, `data-theme`, ...) and the controls'
    /// `visibility` are compared.
    controls_faded_in: &'a [&'a str],
}

/// The most that a playhead may differ from Chromium's, in seconds: Chromium's three runs agree
/// within 0.4 s, and the time between a seek and `seeked` is real decode time that the page
/// clock of swb (virtual) does not count.
const PLAYHEAD_TOLERANCE: f64 = 0.6;

/// The most that a place that the page seeks to may differ from Chromium's, in seconds: the
/// pointer's x is the same and the width of the slider is that of Chromium's layout (the runs
/// of Chromium differ by 0.03 s: the pointer's sub-pixel place).
const SEEK_TOLERANCE: f64 = 0.15;

/// The most that the delay of a change of `data-user-active` after the last input may differ
/// from Chromium's, in ms (Chromium's three runs: 2002 to 2025).
const USER_ACTIVE_TOLERANCE: f64 = 50.0;

/// Whether two JSON values are equal, numbers by value (`1` and `1.0` are the same here).
fn same_json(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same_json(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| same_json(v, w)))
        }
        _ => a == b,
    }
}

/// The differences between swb's record of a group and Chromium's.
fn group_differences(name: &str, got: &Value, want: &Value, compare: &Compare<'_>) -> Vec<String> {
    let mut problems = Vec::new();
    // The fields of the slow and quality scenarios (`plog.py groups --media`) when the data has
    // them.
    let media_fields = ["media", "buffering", "size"]
        .into_iter()
        .filter(|f| want.get(*f).is_some());
    for field in [
        "video",
        "events",
        "attrs",
        "skin",
        "controls",
        "volSlider",
        "menu",
        "popovers",
        "expanded",
        "pressed",
        "active",
        "dialogs",
        "fsEl",
    ]
    .into_iter()
    .chain(media_fields)
    {
        if compare.departures.contains(&(name, field)) {
            continue;
        }
        let (g, w) = (
            compared(field, name, &got[field], compare),
            compared(field, name, &want[field], compare),
        );
        if !same_json(&g, &w) {
            problems.push(format!("{name} {field}:\n  swb:      {g}\n  Chromium: {w}"));
        }
    }
    problems.extend(timing_problems(name, got, want, compare));
    problems
}

/// The value of `field` in group `name` without what the departures of `compare` leave out.
fn compared(field: &str, name: &str, v: &Value, compare: &Compare<'_>) -> Value {
    if compare.controls_faded_in.contains(&name) {
        // `controls` is `[opacity, visibility]`.
        if field == "controls" {
            return json!([v[1]]);
        }
        if field == "skin" {
            let mut v = v.clone();
            if let Some(attributes) = v.as_object_mut() {
                attributes.remove("data-controls-visible");
            }
            return v;
        }
    }
    if field == "media" {
        // The calls that Chromium makes in this group and swb does not (a departure with its
        // reason in the test): (group, buffer, call).
        let mut v = v.clone();
        for (group, buffer, call) in compare.ignore_calls_in {
            if *group == name {
                v[buffer].as_array_mut().unwrap().retain(|c| c != call);
            }
        }
        return v;
    }
    if field == "events" {
        let kept = v.as_array().unwrap().iter().filter(|e| {
            !compare
                .ignore_events_in
                .iter()
                .any(|(group, event)| *group == name && e.as_str() == Some(event))
        });
        return Value::Array(kept.cloned().collect());
    }
    if field != "attrs" {
        return v.clone();
    }
    let entries = v.as_array().unwrap().iter();
    let kept = entries
        .filter(|a| {
            let entry = a.as_str().unwrap();
            !compare.ignore_attrs.iter().any(|t| entry.contains(t))
                && !compare
                    .ignore_attrs_in
                    .iter()
                    .any(|(group, e)| *group == name && *e == entry)
        })
        .cloned();
    Value::Array(kept.collect())
}

/// The differences in the playheads, the places that the page seeks to and the changes of
/// `data-user-active` of a group, as far as `compare` looks at them.
fn timing_problems(name: &str, got: &Value, want: &Value, compare: &Compare<'_>) -> Vec<String> {
    let mut problems = Vec::new();
    if let Some(tolerance) = compare.ct_tolerance {
        let (g, w) = (got["ct"].as_f64().unwrap(), want["ct"].as_f64().unwrap());
        if (g - w).abs() > tolerance {
            problems.push(format!("{name} playhead: swb {g}, Chromium {w}"));
        }
    }
    let mut near = |field: &str| {
        let (g, w) = (got[field].as_f64().unwrap(), want[field].as_f64().unwrap());
        if (g - w).abs() > PLAYHEAD_TOLERANCE {
            problems.push(format!("{name} {field}: swb {g}, Chromium {w}"));
        }
    };
    if compare.absolute.contains(&name) {
        near("ctAtInput");
    }
    if compare.relative.contains(&name) {
        near("jump");
    }
    if compare.seek_targets {
        let numbers = |v: &Value| -> Vec<f64> {
            v["seekTargets"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_f64().unwrap())
                .collect()
        };
        let (g, w) = (numbers(got), numbers(want));
        if g.len() != w.len()
            || g.iter()
                .zip(&w)
                .any(|(a, b)| (a - b).abs() > SEEK_TOLERANCE)
        {
            problems.push(format!("{name} seek targets: swb {g:?}, Chromium {w:?}"));
        }
    }
    if compare.user_active {
        let (g, w) = (
            got["userActive"].as_array().unwrap(),
            want["userActive"].as_array().unwrap(),
        );
        let kinds = |l: &[Value]| {
            l.iter()
                .map(|a| (a[0].clone(), a[1].clone()))
                .collect::<Vec<_>>()
        };
        if kinds(g) != kinds(w) {
            problems.push(format!(
                "{name} data-user-active changes:\n  swb:      {}\n  Chromium: {}",
                got["userActive"], want["userActive"]
            ));
        }
        for (a, b) in g.iter().zip(w) {
            if (a[2].as_f64().unwrap_or(0.0) - b[2].as_f64().unwrap_or(0.0)).abs()
                > USER_ACTIVE_TOLERANCE
            {
                problems.push(format!(
                    "{name} data-user-active delay: swb {a}, Chromium {b}"
                ));
            }
        }
    }
    problems
}

/// Runs the groups of `scenario` (after `settle` of page time) and compares each with the
/// reference `want` (`plog.py groups` of Chromium's first run without picture-in-picture).
/// Returns the problems and the page for further checks.
fn run_and_compare(scenario: &str, want: &str, settle: u64, compare: &Compare<'_>) -> Option<Page> {
    run_and_compare_slow(scenario, want, settle, compare, &[])
}

/// [`run_and_compare`] with the slow replay rules `rules` ([`hero_slow`]). The data of the
/// scenarios `slow` and `quality` (`plog.py groups --media`) also has the calls on the source,
/// the spinner and the frame size of each group.
fn run_and_compare_slow(
    scenario: &str,
    want: &str,
    settle: u64,
    compare: &Compare<'_>,
    rules: &[&str],
) -> Option<Page> {
    let mut page = hero_slow(Duration::from_millis(settle), rules)?;
    let groups = group_steps(scenario);
    let want: Vec<Value> = serde_json::from_str(want).unwrap();
    assert_eq!(groups.len(), want.len(), "{scenario}: the groups");
    let mut snapshots = vec![snapshot(&mut page)];
    for group in &groups {
        take_steps(&mut page, group["steps"].as_array().unwrap()).unwrap();
        snapshots.push(snapshot(&mut page));
    }
    let log = player_log(&mut page);
    let got = group_records(&snapshots, &log, want[0].get("media").is_some());
    let mut problems = Vec::new();
    for ((group, got), want) in groups.iter().zip(&got).zip(&want) {
        let name = group["name"].as_str().unwrap();
        problems.extend(group_differences(name, got, want, compare));
    }
    // The sizes of all `resize` events, in order: which group has the one at 3.96 s depends on
    // the real time of Chromium's run.
    let sizes = |records: &[Value]| -> Vec<Value> {
        records
            .iter()
            .flat_map(|r| r["resizes"].as_array().unwrap().clone())
            .collect()
    };
    if sizes(&got) != sizes(&want) {
        problems.push(format!(
            "{scenario} resize sizes: swb {:?}, Chromium {:?}",
            sizes(&got),
            sizes(&want)
        ));
    }
    assert!(problems.is_empty(), "{scenario}:\n{}", problems.join("\n"));
    assert_no_errors(&mut page, &log, scenario);
    Some(page)
}

/// What `plog.py groups` made of Chromium's first run of `keys` without picture-in-picture
/// (`out/m15-f6a/chromium-keys-nopip-1.json`; the three plain and the three `nopip` runs agree
/// in every compared field, except that a plain run has the picture-in-picture events and
/// button for the key `i`).
const KEYS: &str = include_str!("data/videojs-player-keys.json");

/// M15 step 6a, works item 5: the keyboard shortcuts of the hero. 28 groups (Space and `k`, `m`,
/// the arrows, `l` and `j`, the digits, Home and End, `>` and `<`, `c`, `i`, `f`, Escape, `k`
/// with the focus on the body, Space and Enter on the focused play button) give Chromium's
/// states: the video (`paused`, `muted`, `volume`, `playbackRate`, `ended`), its events, the
/// skin's `data-*`, the indicators that open for a key (`data-open`, `data-starting-style`,
/// `data-ending-style`), the fullscreen element, the focus. The playhead is compared where it is
/// not the real time of the run: a jump of 10 s for the arrows, `l` and `j`, the place for the
/// digits, Home and End (swb's virtual clock does not count the 0.05 to 0.4 s that a seek takes
/// in Chromium, so the playheads of the two drift apart by that much per seek).
///
/// Departures: none in the compared fields. The key `i` is compared with Chromium's run
/// without picture-in-picture (swb reports it unavailable: a plain Chromium run also has
/// `enterpictureinpicture` and `leavepictureinpicture` on the video and the button's
/// `data-pip`). After `>` swb plays at rate 1 while `playbackRate` reads 1.25 (owner decision:
/// other rates are not in M15); the group `>` runs while paused, so the playhead does not show
/// it, and `ratechange` is equal.
#[test]
fn the_keyboard_shortcuts_give_chromiums_states() {
    on_page_thread(|| {
        let compare = Compare {
            absolute: &["key 5", "key 9", "key 0", "key Home", "key End"],
            relative: &["key ArrowRight", "key ArrowLeft", "key l", "key j"],
            user_active: false,
            seek_targets: false,
            ignore_attrs: &[],
            ignore_attrs_in: &[],
            ignore_calls_in: &[],
            ignore_events_in: &[],
            ct_tolerance: None,
            departures: &[],
            controls_faded_in: &[],
        };
        let Some(mut page) = run_and_compare("keys", KEYS, 2000, &compare) else {
            return;
        };
        // The keys reached the page's listeners: Space and `k` paused and played it.
        assert_eq!(
            value(&mut page, "document.querySelector('video').playbackRate"),
            json!(1)
        );
    });
}

/// What `plog.py groups` made of Chromium's first run of `autohide` without picture-in-picture
/// (`out/m15-f6a/chromium-autohide-nopip-1.json`; the six runs agree).
const AUTOHIDE: &str = include_str!("data/videojs-player-autohide.json");

/// M15 step 6a, works item 6: the controls hide 2.0 s after the last pointer move, press or key
/// and come back on the next one. After each of the 12 groups (play; the pointer rests; it
/// moves; it rests; a key; it rests; a click on the video; paused, the pointer rests; `k`;
/// a move at the top of the page; a move back; the pointer rests on the controls) the changes of
/// `data-user-active` on the six elements of the controls come in Chromium's order, each hide
/// 2000 ms (Chromium: 2001 to 2025) after the last input and each show within 50 ms after the
/// input (Chromium: 1 to 4 ms; swb: the same millisecond), and the skin's
/// `data-controls-visible` is as in Chromium (the controls stay visible while the video is
/// paused). The state of the player after each group equals Chromium's.
///
/// The page runs 1.5 s before the first step, not 2: the controls hide 2.0 s after the load
/// when no input comes (Chromium: 2.3 s, because its scripts run 0.3 s into the load; swb's
/// run at once in virtual time), and Chromium's first input comes at 1.9 s. Each group ends with
/// the time that Playwright's calls took in Chromium's run (`GROUP_STEPS`).
#[test]
fn the_controls_hide_two_seconds_after_the_last_input() {
    on_page_thread(|| {
        let compare = Compare {
            absolute: &[],
            relative: &[],
            user_active: true,
            seek_targets: false,
            ignore_attrs: &[],
            ignore_attrs_in: &[],
            ignore_calls_in: &[],
            ignore_events_in: &[],
            ct_tolerance: None,
            departures: &[],
            controls_faded_in: &[],
        };
        let Some(mut page) = run_and_compare("autohide", AUTOHIDE, 1500, &compare) else {
            return;
        };
        // The scenario ends with the pointer on the controls, hidden under it.
        assert_eq!(
            value(
                &mut page,
                "document.querySelector('.video-controls-content').hasAttribute('data-user-active')"
            ),
            json!(false)
        );
    });
}

/// What `plog.py groups` made of Chromium's first run of `seek` without picture-in-picture
/// (`out/m15-f6a/chromium-seek-nopip-1.json`; the six runs agree).
const SEEK: &str = include_str!("data/videojs-player-seek.json");

/// M15 step 6a, works item 2: a click and a drag on the time slider, the pause and play by the
/// button and by a click on the video (which pauses after 200 ms), while playing and paused.
/// After each of the 7 groups the video's state and events, the skin, the slider's `data-*`
/// (`data-pointing`, `data-interactive`, `data-dragging`, `data-seeking`, `data-playing`), the
/// focus (a press on the slider focuses its thumb) and the places that the page seeks to
/// (17.2 s for 50 %, 16.2 and 25.1 s for the two moves of the drag, 3.6 s for 10 %) equal
/// Chromium's. The slider captures the pointer at `pointerdown` (`setPointerCapture`, new in
/// swb in this step): without it `pointerup` and the click go to the slider's children, and the
/// slider's pointer state is not set.
///
/// Departures: the playheads after a seek. Chromium's seek takes 24 to 400 ms of real decode
/// time before `seeked`, swb's virtual clock does not count it, so the playhead of swb is ahead
/// by that much per seek (the groups compare the places that the page seeks to, and the
/// playhead of the paused group). The opacity of the controls at the end of `click the video`:
/// the fade-out of the controls ran 92 ms in Chromium's record and had not started in swb's
/// (the controls hide 2000 ms after the last input in both, `autohide`).
#[test]
fn the_time_slider_and_the_play_button_give_chromiums_states() {
    on_page_thread(|| {
        let compare = Compare {
            absolute: &[],
            relative: &[],
            user_active: false,
            seek_targets: true,
            ignore_attrs: &[],
            ignore_attrs_in: &[],
            ignore_calls_in: &[],
            ignore_events_in: &[],
            ct_tolerance: None,
            departures: &[("click the video", "controls")],
            controls_faded_in: &[],
        };
        let Some(mut page) = run_and_compare("seek", SEEK, 2000, &compare) else {
            return;
        };
        // The video is playing after the last click on it (pause, then play).
        assert_eq!(
            value(&mut page, "document.querySelector('video').paused"),
            json!(false)
        );
    });
}

/// What `plog.py groups` made of Chromium's first run of `menus` without picture-in-picture
/// (`out/m15-f6a/chromium-menus-nopip-1.json`; the six runs agree).
const MENUS: &str = include_str!("data/videojs-player-menus.json");

/// M15 step 6a, works item 2: the mute button and its volume slider, the Settings popover
/// (`popover="manual"`) with its Quality, Speed and Captions entries, `aria-expanded` and
/// `aria-checked`, and Escape that closes a submenu and then the menu. After each of the 9
/// groups the video's `muted`, the open popovers (the volume slider's, the menu's), the
/// `aria-expanded` of the triggers, the items of the open menu with their `aria-checked`, the
/// focus (the first item of a menu gets it when it opens) and the attribute changes equal
/// Chromium's. The first item's focus is `focus({preventScroll: true})` in the animation frame
/// after `showPopover()`; swb refused it before this step (see `crates/engine/tests/
/// player_input.rs`).
///
/// Departure: `data-highlighted="pointer"` on the item under the pointer. In Chromium's run the
/// page marks the item that comes under the still pointer when a submenu opens or closes ~80 ms
/// after the change (a `pointerenter` that the page sees; the pointer events of Chromium after
/// content moves under a still pointer: backlog); swb sends boundary events at DOM changes, not
/// at the end of the layout, so that attribute comes later in swb (at the next move). The
/// highlights that the keyboard sets (`data-highlighted=""` and the `None` that clears it) are
/// compared everywhere, with two exceptions, each the clearing (`=None`) of the same pointer
/// highlight, which Chromium's page does when the item under the still pointer changes: in
/// "quality submenu" the radio item (the one that comes under the pointer when the submenu
/// opens) and in "back to the menu" the trigger item (the one that comes under it when the
/// submenu closes). No other group keeps an ignore for `=None`.
///
/// The group "speed submenu" has the `=None` of the radio item that the first item's focus
/// highlight gives way to, and swb has it only by a coincidence that is deterministic since
/// M15 step 7b2. A transition that moves the submenu under the still pointer asks for no hover
/// update in swb (the backlog line of step 6a), so the page's `pointerenter` came only when
/// something else asked for one: the page's analytics request, which the fixture lacks and which
/// is retried (one try completes at 13.0 s of page time in this scenario), ends with an error,
/// and its completion asks for the update. It asked only when `Page::pump` found the completion
/// queued, not when it arrived during a wait (`Page::accept_completion` dropped the result),
/// which depends on the real time that the request takes: the test failed in 2 of 3 runs, and
/// 12 of 12 runs pass with the note in `accept_completion`. Chromium has no such request (it
/// drops the events of its bot) and moves the highlight about 80 ms after the submenu opens.
#[test]
fn the_settings_menu_and_the_mute_button_give_chromiums_states() {
    on_page_thread(|| {
        let compare = Compare {
            absolute: &[],
            relative: &[],
            user_active: false,
            seek_targets: false,
            ignore_attrs: &["data-highlighted=pointer"],
            ignore_attrs_in: &[
                (
                    "quality submenu",
                    "div.media-menu-radio-item data-highlighted=None",
                ),
                (
                    "back to the menu",
                    "div.media-menu-trigger-item data-highlighted=None",
                ),
            ],
            ignore_calls_in: &[],
            ignore_events_in: &[],
            ct_tolerance: None,
            departures: &[],
            controls_faded_in: &[],
        };
        let Some(mut page) = run_and_compare("menus", MENUS, 2000, &compare) else {
            return;
        };
        // The menu is closed after the two Escapes.
        assert_eq!(
            value(
                &mut page,
                "document.querySelector('.media-settings-menu-trigger').getAttribute('aria-expanded')"
            ),
            json!("false")
        );
    });
}

// ---- M15 step 6b: the slow replay, the spinner, the renditions ------------------------------

/// How much earlier than Chromium's a moment of swb's run may be, and how much later, in ms
/// (the moments of a run are times since the click on play). Two departures, each measured in
/// the six Chromium runs of `out/m15-f6b/`:
///
/// - Chromium's media clock starts 70 to 90 ms after `playing` (a `timeupdate` at 250 ms reads
///   0.18 s; the audio renderer starts its clock): the playhead reaches 3.9 s at 3976 to 3991 ms
///   in Chromium, at 3879 ms in swb, whose clock starts with `playing`. The playheads are equal
///   (3.899 to 3.901 s, swb 3.879 s).
/// - Chromium's answer to a slow request comes 48 to 59 ms after its `delay` (the replay tool
///   carries the 1.9 MB of body through the `DevTools` protocol) and its pipeline resumes 17 to
///   28 ms after the append: `playing` at 6070 to 6087 ms, swb 6000 ms (the delay itself, in
///   page time: a request at the click and 6 s).
///
/// The window is asymmetric on purpose. Both departures make swb early, never late: Chromium
/// adds its protocol and pipeline times to the moments, swb's virtual clock has none (swb sits
/// 97 to 112 ms early, so the margin to the lower edge is 18 to 33 ms: a moment 130 ms or more
/// early fails). A moment later than Chromium's by more than 20 ms, about the spread of
/// Chromium's six runs (15 ms), has no explanation, so the upper edge is tight. A change that
/// moved `waiting` or `playing` up to 130 ms later in swb would pass this window; the length of
/// the spinner is checked on its own ([`spinner_problems`]: it shows 495 to 505 ms after
/// `waiting` and goes within 2 ms of `playing`), so a spinner that shows 100 ms early or late
/// fails.
const EARLIER_MS: f64 = 130.0;
const LATER_MS: f64 = 20.0;

/// The most that the playhead of a moment (a `waiting`, a `resize`) may differ from Chromium's,
/// in seconds (Chromium's six runs differ by 0.01 s).
const MOMENT_PLAYHEAD_TOLERANCE: f64 = 0.05;

/// The most that the playhead at the end of a group may differ from Chromium's in the scenarios
/// `slow` and `quality`, in seconds: the media clock starts 70 to 90 ms later in Chromium.
const MEDIA_CLOCK_LAG: f64 = 0.15;

/// The rule of the scenario `slow`: the two requests for segment 1 (the audio's at the load,
/// the video's at the click on play) are answered 6 s late.
const SLOW_RULE: &str = "count=2,delay=6000,match=/1\\.m4s";

/// Every other answer comes 1 ms late: in the order of the requests, not in that of the network
/// threads. hls.js estimates the bandwidth from each answer in turn, so another order of an audio
/// and a video segment gave other renditions after the stall (3 of 20 runs).
const IN_REQUEST_ORDER: &str = "delay=1,match=^";

/// What `plog.py groups --media` made of Chromium's first run of `slow` without
/// picture-in-picture (`out/m15-f6b/chromium-slow-nopip-1.json`, run with
/// `--slow 'count=2,delay=6000,match=/1\.m4s'`; the six runs agree, plain and `nopip`, in the
/// calls and events of each buffer and the sizes, within 15 ms in the times).
const SLOW: &str = include_str!("data/videojs-player-slow.json");

/// What `plog.py moments` made of the same run: the timeline since the click.
const SLOW_MOMENTS: &str = include_str!("data/videojs-player-slow-moments.json");

/// The first (or last) event `name` of a list of moments, `[name, ms, playhead, readyState,
/// size]`.
fn find(m: &Value, name: &str, last: bool) -> Option<Value> {
    let mut found = m["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e[0] == name);
    if last {
        found.next_back()
    } else {
        found.next()
    }
    .cloned()
}

/// Notes a problem if a time of swb is more than [`EARLIER_MS`] before Chromium's or
/// [`LATER_MS`] after it.
fn within(problems: &mut Vec<String>, what: &str, g: f64, w: f64) {
    let diff = g - w;
    if !(-EARLIER_MS..=LATER_MS).contains(&diff) {
        problems.push(format!("{what}: swb {g} ms, Chromium {w} ms ({diff:+} ms)"));
    }
}

/// The times of two lists of moments that name the same things, as problems.
fn moment_problems(got: &Value, want: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    let names = |m: &Value| -> Vec<String> {
        m["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e[0] != "resize")
            .map(|e| e[0].as_str().unwrap().to_owned())
            .collect()
    };
    if names(got) != names(want) {
        problems.push(format!(
            "events: swb {:?}, Chromium {:?}",
            names(got),
            names(want)
        ));
    }
    // The stall: `waiting` at the playhead 3.9 s with `readyState` 2, the data with `playing`.
    for (name, last) in [("waiting", false), ("playing", true)] {
        let (Some(g), Some(w)) = (find(got, name, last), find(want, name, last)) else {
            problems.push(format!("{name}: missing"));
            continue;
        };
        within(
            &mut problems,
            name,
            g[1].as_f64().unwrap(),
            w[1].as_f64().unwrap(),
        );
        // The playhead of `playing` after the stall is a departure (see the test).
        if name == "waiting" {
            if (g[2].as_f64().unwrap() - w[2].as_f64().unwrap()).abs() > MOMENT_PLAYHEAD_TOLERANCE {
                problems.push(format!("{name} playhead: swb {}, Chromium {}", g[2], w[2]));
            }
            if g[3] != w[3] {
                problems.push(format!(
                    "waiting readyState: swb {}, Chromium {}",
                    g[3], w[3]
                ));
            }
        }
    }
    problems.extend(spinner_problems(got, want));
    problems.extend(append_problems(got, want));
    problems.extend(resize_and_source_problems(got, want));
    problems
}

/// The spinner shows 0.5 s after `waiting` and goes in the same ms as `playing`.
fn spinner_problems(got: &Value, want: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    let spinner = |m: &Value| -> Vec<(String, f64)> {
        m["spinner"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (s[0].as_str().unwrap().to_owned(), s[1].as_f64().unwrap()))
            .collect()
    };
    let (gs, ws) = (spinner(got), spinner(want));
    if gs.iter().map(|s| &s.0).ne(ws.iter().map(|s| &s.0)) {
        problems.push(format!("spinner: swb {gs:?}, Chromium {ws:?}"));
    } else {
        for (label, m, s) in [("swb", got, &gs), ("Chromium", want, &ws)] {
            let at = |name: &str, last: bool| find(m, name, last).unwrap()[1].as_f64().unwrap();
            let on = s[0].1 - at("waiting", false);
            if !(495.0..=505.0).contains(&on) {
                problems.push(format!(
                    "{label}: the spinner shows {on} ms after `waiting`"
                ));
            }
            let off = s[1].1 - at("playing", true);
            if off.abs() > 2.0 {
                problems.push(format!(
                    "{label}: the spinner goes {off} ms after `playing`"
                ));
            }
        }
    }
    problems
}

/// The appends of each buffer, in bytes and order; the first append after the stall comes with
/// the data.
fn append_problems(got: &Value, want: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    for kind in ["video", "audio"] {
        let bytes = |m: &Value| -> Vec<Value> {
            m["appends"][kind]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a[0].clone())
                .collect()
        };
        if bytes(got) != bytes(want) {
            problems.push(format!(
                "{kind} appends:\n  swb:      {:?}\n  Chromium: {:?}",
                bytes(got),
                bytes(want)
            ));
        }
        let late = |m: &Value| -> Option<f64> {
            let waiting = find(m, "waiting", false)?[1].as_f64()?;
            m["appends"][kind]
                .as_array()?
                .iter()
                .map(|a| a[1].as_f64().unwrap())
                .find(|t| *t > waiting)
        };
        if let (Some(g), Some(w)) = (late(got), late(want)) {
            within(
                &mut problems,
                &format!("the first {kind} append after the stall"),
                g,
                w,
            );
        }
    }
    problems
}

/// The sizes and playheads of the `resize` events (hls.js's own levels: 720p, 360p, 540p, 720p,
/// at the playheads of Chromium), the source's calls and events, and the removals.
fn resize_and_source_problems(got: &Value, want: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    let resizes = |m: &Value| m["resizes"].as_array().unwrap().clone();
    let (gr, wr) = (resizes(got), resizes(want));
    let sizes = |l: &[Value]| {
        l.iter()
            .map(|r| (r[0].clone(), r[1].clone()))
            .collect::<Vec<_>>()
    };
    if sizes(&gr) != sizes(&wr) {
        problems.push(format!("resize sizes: swb {gr:?}, Chromium {wr:?}"));
    }
    for (g, w) in gr.iter().zip(&wr) {
        if (g[2].as_f64().unwrap() - w[2].as_f64().unwrap()).abs() > MOMENT_PLAYHEAD_TOLERANCE {
            problems.push(format!("resize at {}, Chromium at {}", g[2], w[2]));
        }
    }
    // The source's calls and events in order (`endOfStream()` comes 4 s later in Chromium: see
    // the test), and no removal.
    let source = |m: &Value| -> Vec<String> {
        m["source"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s[0].as_str().unwrap().to_owned())
            .collect()
    };
    if source(got) != source(want) {
        problems.push(format!(
            "source: swb {:?}, Chromium {:?}",
            source(got),
            source(want)
        ));
    }
    if got["removes"] != want["removes"] {
        problems.push(format!(
            "removes: swb {}, Chromium {}",
            got["removes"], want["removes"]
        ));
    }
    problems
}

/// M15 step 6b, works item 7 and the first half of item 8: the slow replay (`--replay-slow`,
/// `count=2,delay=6000,match=/1\.m4s`: the two requests for segment 1 are 6 s late in page
/// time) makes the hero stall at 3.9 s, show its buffering spinner and choose its own
/// renditions, as in Chromium. The 17 groups of the scenario `slow` (a click on play, then
/// 16 waits of 3 s) equal Chromium's after each one (the video's state, events and size, the
/// attribute changes, the spinner's `data-visible`, the calls on the source and its buffers),
/// and the timeline since the click equals it in its order, and in its times within the
/// departures of [`EARLIER_MS`] and [`LATER_MS`]: `waiting` at the playhead 3.9 s with
/// `readyState` 2, the spinner 500 ms later, the data 6 s after the request with `playing`
/// and the spinner's end in the same ms, then 720p (segment 1), 360p (segments 1 and 2 over
/// the same range), 540p (segment 3) and 720p (segments 4 to 8) as hls.js chooses from the
/// bandwidth that the delay gives, and the `resize` events at the playheads 3.97, 7.95, 11.95
/// and 15.95 s (swb 3.96, 7.97, 11.97, 15.97).
///
/// Departures, each measured in Chromium's six runs (`out/m15-f6b/`):
///
/// - the times (see [`EARLIER_MS`]);
/// - after the stall Chromium's `playing` reads the playhead 3.968 s and comes after `resize`
///   (`resize`, `canplay`, `playing`, `canplaythrough` within 6 ms); swb's `playing` reads 3.879
///   s and `resize` comes 83 ms later, when the first frame of 720p is current (Chromium's
///   clock resumes at the end of the audio that it had given to the device; swb's headless
///   clock has no output latency and resumes where it stopped);
/// - `endOfStream()` (with `sourceended` and the `durationchange` to 35.925 s) comes 4 s after
///   the data in Chromium (+10.3 s since the click) and 200 ms after it in swb (so the three
///   are in the group "wait 6 s" in swb and "wait 9 s" in Chromium). hls.js's audio controller
///   asks for the end of the stream only when its audio track switch is complete, and the
///   switch completes at a tick (every 100 ms) that finds the playing fragment changed. The
///   appends and level switches after the data take 130 ms in Chromium (13 appends of 0.1 to 2.7
///   MB, the decoder, 4 `isTypeSupported` rounds) and no page time in swb's virtual clock
///   (an append finishes at the page time of its call, ADR 0048), so a tick falls inside the
///   burst in Chromium and the last switch (to 720p) starts after it, and ends at the
///   next change of the playing audio fragment (ct 8.06 s); in swb the tick follows the burst
///   and the switch completes at the first change (ct 4.08 s). hls.js's own debug log of both
///   runs (docs/testing.md) has the same messages in the same order;
/// - the tooltip of the Replay button opens 628 to 639 ms after `ended` in five of Chromium's
///   six runs (1491 ms in one) and 1400 ms in swb, so its attribute changes and the popover come
///   in the group after the end in swb and in the first run (the controls fade in by a
///   transition, and swb finds the button under the still pointer when the next hover update
///   runs, not when the transition makes it visible: backlog of step 6a).
#[test]
fn a_slow_replay_stalls_the_hero_and_shows_the_spinner() {
    on_page_thread(|| {
        let tooltip = [
            "button.media-button.media-play-button data-open=",
            "button.media-button.media-play-button data-starting-style=",
            "button.media-button.media-play-button data-starting-style=None",
            "div.media-popup.media-popup-safe-area data-starting-style=None",
            "kbd.media-tooltip-shortcut data-starting-style=None",
            "span data-starting-style=None",
        ];
        let tooltip_in = |group: &'static str| tooltip.map(|entry| (group, entry));
        let ignored_attrs: Vec<(&str, &str)> = tooltip_in("wait 33 s")
            .into_iter()
            .chain(tooltip_in("wait 36 s"))
            .collect();
        let compare = Compare {
            absolute: &[],
            relative: &[],
            user_active: false,
            seek_targets: false,
            ignore_attrs: &[],
            ignore_attrs_in: &ignored_attrs,
            ignore_calls_in: &[
                ("wait 6 s", "source", "endOfStream"),
                ("wait 6 s", "source", "sourceended"),
                ("wait 9 s", "source", "endOfStream"),
                ("wait 9 s", "source", "sourceended"),
            ],
            ignore_events_in: &[
                ("wait 6 s", "durationchange"),
                ("wait 9 s", "durationchange"),
            ],
            ct_tolerance: Some(MEDIA_CLOCK_LAG),
            departures: &[("wait 33 s", "popovers")],
            controls_faded_in: &[],
        };
        // The page runs 7.8 s before the first step, as Chromium's (the harness waits for the
        // answer of the first late request, which was asked at the load).
        let Some(mut page) =
            run_and_compare_slow("slow", SLOW, 7800, &compare, &[SLOW_RULE, IN_REQUEST_ORDER])
        else {
            return;
        };
        let log = player_log(&mut page);
        let problems =
            moment_problems(&moments(&log), &serde_json::from_str(SLOW_MOMENTS).unwrap());
        assert!(
            problems.is_empty(),
            "slow moments:\n{}",
            problems.join("\n")
        );
        // The stream plays to its end after the stall: the last state of the scenario.
        let ended = value(
            &mut page,
            "(() => { const v = document.querySelector('video'); \
             return [v.ended, v.videoWidth, v.videoHeight, Math.round(v.currentTime * 1000) / 1000]; })()",
        );
        assert_eq!(ended, json!([true, 1280, 720, 35.925]));
    });
}

/// The `slow` scenario with the rule leaves the other scenarios alone: without a rule the same
/// steps do not stall (`waiting` never fires, the spinner never shows), as in Chromium's
/// unthrottled replay (`docs/player-diagnosis.md` 3.9: 540p for segment 0, then 720p).
#[test]
fn without_a_slow_rule_the_same_scenario_does_not_stall() {
    on_page_thread(|| {
        let Some(mut page) = hero(Duration::from_millis(2000)) else {
            return;
        };
        let all = group_steps("slow");
        for group in &all[..3] {
            take_steps(&mut page, group["steps"].as_array().unwrap()).unwrap();
        }
        let log = player_log(&mut page);
        let m = moments(&log);
        let names: Vec<&str> = m["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e[0].as_str().unwrap())
            .collect();
        assert!(!names.contains(&"waiting"), "{names:?}");
        assert_eq!(m["spinner"], json!([]));
        let resizes = m["resizes"].as_array().unwrap();
        assert_eq!(
            (&resizes[1][0], &resizes[1][1]),
            (&json!(1280), &json!(720))
        );
    });
}

/// What `plog.py groups --media` made of Chromium's first run of `quality` without
/// picture-in-picture (`out/m15-f6b/chromium-quality-nopip-1.json`; the six runs agree in the
/// calls on each buffer, the events and the sizes).
const QUALITY: &str = include_str!("data/videojs-player-quality.json");

/// M15 step 6b, the second half of works item 8: the four choices of the quality menu (1080p HD
/// 8.6 Mbps, 360p, 2160p 4K, Auto), each in a group of the scenario `quality`, equal
/// Chromium's after each group: the `remove()` calls (the range ahead of the next segment, then
/// the back buffer, on both buffers for 360p and 2160p's audio group), the reopening of the
/// ended source (`sourceopen`), `duration`, the init segments and the segments that follow,
/// `endOfStream()` and `sourceended`, the `resize` events and the size of the frame, no
/// `waiting` and no spinner (`data-visible` of the buffering indicator stays off) and no
/// error. The clicks come at Chromium's playheads (the steps wait for Playwright's real time
/// before each click: `swb_run.py` `GROUP_EXTRAS`).
///
/// Departures, each measured in Chromium's six runs (`out/m15-f6b/`):
///
/// - after the choice of 360p Chromium appends the first segment of the audio rendition (51,283
///   bytes) before the segments ahead of the playhead, because its `remove()` of the ended
///   source finishes some ms after the call (backlog of step 3c); swb's `remove()` is done in
///   its task, so hls.js loads at the playhead;
/// - the controls' auto-hide: Playwright's calls after the last Escape of a group take real time
///   (1.3 s against 0.6 s in swb's steps), so the controls (`data-controls-visible`, the
///   `data-visible` of the six parts, their opacity) have faded in swb's record and not yet in
///   Chromium's. The auto-hide is the scenario `autohide`'s;
/// - the playhead at the end of a group is 0.08 to 0.09 s ahead in swb (Chromium's media clock
///   starts 70 to 90 ms after `playing`).
#[test]
fn the_quality_menu_gives_chromiums_states_after_each_choice() {
    on_page_thread(|| {
        let compare = Compare {
            absolute: &[],
            relative: &[],
            user_active: false,
            seek_targets: false,
            ignore_attrs: &[
                "data-controls-visible",
                "div.video-controls",
                "div.video-time-slider-group data-visible",
            ],
            ignore_attrs_in: &[],
            ignore_calls_in: &[("choose 360p", "audio", "append 51283")],
            ignore_events_in: &[],
            ct_tolerance: Some(MEDIA_CLOCK_LAG),
            departures: &[],
            // The groups of the three choices that end after the controls' auto-hide
            // began in swb's record and not yet in Chromium's (see above).
            controls_faded_in: &["choose 1080p HD 8.6 Mbps", "choose 360p", "choose 2160p"],
        };
        let Some(mut page) = run_and_compare("quality", QUALITY, 1800, &compare) else {
            return;
        };
        let log = player_log(&mut page);
        let waiting = log
            .iter()
            .any(|e| e["k"] == "media-ev" && e["ev"] == "waiting");
        assert!(!waiting, "the video waited for data");
        // The spinner never showed.
        let spinner = log.iter().any(|e| {
            e["k"] == "attr"
                && e["name"] == "data-visible"
                && e["el"] == "div.media-buffering-indicator"
                && !e["v"].is_null()
        });
        assert!(!spinner, "the buffering indicator showed");
        let state = value(
            &mut page,
            "(() => { const v = document.querySelector('video'); \
             return [v.ended, v.videoWidth, v.videoHeight, Math.round(v.currentTime * 1000) / 1000]; })()",
        );
        assert_eq!(state, json!([true, 3840, 2160, 35.925]));
    });
}

/// The cost measurement's init script.
const COST_SCRIPT: &str = include_str!("data/videojs-player-cost.js");

/// A page of the hero in real time (the page clock runs from the capture's time), with
/// `script` before the page's scripts if given, 1.5 s after the load.
fn real_time_hero(dir: &std::path::Path, script: Option<&str>) -> Page {
    let meta: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("fixture.json")).unwrap()).unwrap();
    let fetcher: Arc<dyn Fetcher> = match script {
        Some(script) => replay_with_init_script(dir, script),
        None => Arc::new(ReplayFetcher::load(dir).unwrap()),
    };
    let (mut page, url) = common::replay_page_with(dir, true, fetcher, true);
    page.set_media(true);
    let captured: jiff::Timestamp = meta["captured"].as_str().unwrap().parse().unwrap();
    page.set_clock(swb_engine::PageClock::new(
        swb_engine::ClockMode::Real,
        Some(captured.as_millisecond() as f64),
    ));
    page.navigate(url);
    assert!(page.wait_until_loaded(Duration::from_secs(60)));
    page.run_event_loop(Duration::from_millis(1500), Duration::from_secs(60));
    page
}

/// The cost of one read of the media members that the page makes thousands of times, in ns
/// (a loop of 200,000 reads; the cost of the loop's own call is taken off).
fn read_costs(page: &mut Page) -> Value {
    value(
        page,
        "(() => { const v = document.querySelector('video'); const N = 200000; \
         const time = (f) => { const t0 = performance.now(); let s = 0; \
           for (let i = 0; i < N; i++) s += f(); return (performance.now() - t0) * 1e6 / N; }; \
         const base = time(() => 1); \
         const net = (f) => Math.round((time(f) - base) * 10) / 10; \
         return { loop: Math.round(base * 10) / 10, currentTime: net(() => v.currentTime), \
           paused: net(() => v.paused ? 1 : 0), readyState: net(() => v.readyState), \
           bufferedLength: net(() => v.buffered.length), \
           bufferedEnd: net(() => v.buffered.end(0)) }; })()",
    )
}

/// The window's frame loop without a window, as `swb --frame-loop-ms` runs it but with no scroll
/// (the hero stays in view): runs for `seconds`, calls `at` after each turn with the time since
/// the start and the page.
fn frame_loop(page: &mut Page, seconds: f64, mut at: impl FnMut(f64, &mut Page)) {
    page.set_paints_frames(true);
    let (w, h) = swb_engine::device_size(page.viewport(), page.scale()).unwrap();
    let mut pixmap = swb_engine::Pixmap::new(w, h).unwrap();
    page.render(&mut pixmap);
    let started = std::time::Instant::now();
    while started.elapsed().as_secs_f64() < seconds {
        page.process_network();
        page.pump();
        if page.frame_outdated() {
            page.render_update(&mut pixmap);
        }
        at(started.elapsed().as_secs_f64(), page);
        let now = std::time::Instant::now();
        let until = page
            .next_task_instant()
            .map_or(now + Duration::from_millis(5), |t| {
                t.min(now + Duration::from_millis(5))
            });
        std::thread::sleep(until.saturating_duration_since(now));
    }
}

/// M15 step 3c, works item 10: the costs of the hero on the page thread, in real time with the
/// media pipelines (run it in a release build; it prints the numbers):
/// `cargo test --release --features swb/media -p swb-automation -p swb --test videojs_player
/// -- --ignored --nocapture`. The numbers are in the notes of ADR 0048 (M15 step 3c).
#[test]
#[ignore = "a measurement: it prints numbers and asserts nothing about them"]
fn the_costs_of_the_hero_on_the_page_thread() {
    on_page_thread(|| {
        let Some(dir) = fixture("videojs-player") else {
            return;
        };
        // The cost of the reads, on a page without the counting script.
        let mut plain = real_time_hero(&dir, None);
        println!("reads (ns each): {}", read_costs(&mut plain));
        drop(plain);
        let mut page = real_time_hero(&dir, Some(COST_SCRIPT));
        let load = value(&mut page, "JSON.stringify(window.__cost.t)");
        println!("load times (ms since the navigation): {load}");
        let before = page.media_counters();
        let counters = std::cell::RefCell::new(Vec::new());
        take_steps(
            &mut page,
            &[
                json!({"hover": [640, 300]}),
                json!({"click": ".media-play-button:visible >> nth=0"}),
            ],
        )
        .unwrap();
        let mut first_shown = None;
        frame_loop(&mut page, 26.0, |t, page| {
            let c = page.media_counters();
            if first_shown.is_none() && c.shown > before.shown {
                first_shown = Some(t);
            }
            // One sample a second.
            let mut done = counters.borrow_mut();
            if t >= done.len() as f64 + 1.0 {
                done.push((t, c));
            }
        });
        println!(
            "first frame shown {first_shown:?} s after the click (shown before: {})",
            before.shown
        );
        let done = counters.borrow();
        let dropped: Vec<u64> = done.iter().map(|(_, c)| c.dropped).collect();
        println!("dropped frames at each second: {dropped:?}");
        let (a, b) = (done[4], done[24]);
        println!(
            "20 s at 720p: {:.2} s: shown {}, dropped {}, decoded {}, converted {} (due {:.0})",
            b.0 - a.0,
            b.1.shown - a.1.shown,
            b.1.dropped - a.1.dropped,
            b.1.decoded - a.1.decoded,
            b.1.converted - a.1.converted,
            (b.0 - a.0) * 24.0
        );
        let cost = value(&mut page, "JSON.stringify(window.__cost)");
        let cost: Value = serde_json::from_str(cost.as_str().unwrap()).unwrap();
        println!("reads by the page in the whole run: {}", cost["reads"]);
        let appends = cost["appends"].as_array().unwrap();
        let slowest = appends
            .iter()
            .map(|a| a["ms"].as_f64().unwrap())
            .fold(0.0, f64::max);
        let video: Vec<f64> = appends
            .iter()
            .filter(|a| a["kind"] == "video" && a["bytes"].as_u64().unwrap() > 100_000)
            .map(|a| a["ms"].as_f64().unwrap())
            .collect();
        println!(
            "appendBuffer calls: {}, slowest {slowest:.2} ms; video segments {} (ms each): {video:.2?}",
            appends.len(),
            video.len()
        );
        println!("{}", cost["xhr"]);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A log of a play with one switch, as `player-log.js` writes it.
    fn log() -> Vec<Value> {
        vec![
            json!({"k": "call", "m": "addSourceBuffer", "a": ["video/mp4;codecs=avc1.640020"]}),
            json!({"k": "call", "m": "addSourceBuffer", "a": ["audio/mp4;codecs=mp4a.40.2"]}),
            json!({"k": "call", "o": "sb#1", "m": "appendBuffer", "bytes": 676}),
            json!({"k": "call", "o": "sb#2", "m": "appendBuffer", "bytes": 620}),
            json!({"k": "media-ev", "o": "video#1", "ev": "resize", "rs": 1, "vw": 960, "vh": 540, "ct": 0}),
            json!({"k": "media-ev", "o": "video#1", "ev": "timeupdate", "rs": 4, "vw": 960, "vh": 540, "ct": 1}),
            json!({"k": "media-ev", "o": "video#2", "ev": "volumechange", "rs": 0, "vw": 0, "vh": 0, "ct": 0}),
            json!({"k": "call", "o": "sb#1", "m": "remove", "a": [12.971_288, 35.925_333]}),
            json!({"k": "set", "o": "ms#1", "p": "duration", "v": 35.95354}),
            json!({"k": "ms-ev", "o": "ms#1", "ev": "sourceopen", "rs": "open"}),
            json!({"k": "call", "o": "ms#1", "m": "endOfStream", "a": []}),
        ]
    }

    #[test]
    fn the_reduction_keeps_the_parts_in_order() {
        let got = expected(&log());
        assert_eq!(got["video"], json!(["append 676", "remove 12.971 35.925"]));
        assert_eq!(got["audio"], json!(["append 620"]));
        assert_eq!(got["element"], json!(["resize rs=1 960x540"]));
        assert_eq!(got["resize"], json!([[960, 540, 0.0]]));
        assert_eq!(
            got["source"],
            json!(["duration 35.95354", "sourceopen", "endOfStream"])
        );
    }

    #[test]
    fn a_different_log_is_a_difference() {
        let problems = differences("idle", &log(), &[]);
        let parts: Vec<&str> = problems
            .iter()
            .map(|p| p.split(':').next().unwrap())
            .collect();
        assert_eq!(
            parts,
            ["idle element", "idle video", "idle audio", "idle source"]
        );
    }

    #[test]
    fn a_missing_departure_fails_the_comparison() {
        let result =
            std::panic::catch_unwind(|| differences("idle", &log(), &[("audio", "append 1")]));
        assert!(result.is_err());
    }

    #[test]
    fn the_checked_in_data_has_the_three_scenarios_and_the_steps() {
        let chromium: Value = serde_json::from_str(CHROMIUM).unwrap();
        let steps: Value = serde_json::from_str(STEPS).unwrap();
        for scenario in ["idle", "play-end", "quality"] {
            assert_ne!(chromium[scenario]["element"].as_array().unwrap().len(), 0);
            assert_ne!(steps[scenario].as_array().unwrap().len(), 0);
        }
        assert!(PLAYER_LOG.len() > 1000);
    }
}
