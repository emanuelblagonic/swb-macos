//! M15 step 7b2, the exit test (ADR 0048 "Implementation notes (M15 step 7b2)"): each of the 12
//! works items of M15 (`docs/milestone-records.md`, "M15") against its tests, one module per item.
//! A module starts with the map: the tests, probe files, budgets and hostile cases that check the
//! item, what each compares with Chromium, and what no test checks. The tests of a module fill
//! what the map found missing. The pattern is `crates/engine/tests/media_exit.rs` (M14).
//!
//! Run it with `just test-media` (the hero tests need the feature `media` and the local fixture
//! `fixtures/js/videojs-player`, git-ignored; they print `skipped: ...` and pass when either
//! is missing) or `cargo test -p swb-automation --features swb/media -p swb --test m15_exit`.
//! The tests of item 11 and the key list of item 5 read files only and run in every build; the
//! test of item 12 for the build without media runs only there (`just test`).
//!
//! The gap tests compare with Chromium 148 runs of five new scenarios of `tools/player/steps/`
//! (`digits`, `time`, `volume`, `fullscreen-exit`, and the first view of `menus`), three runs
//! each without picture-in-picture (`out/m15-f7b2/chromium-SCENARIO-nopip-N.json`, the replay
//! command of docs/testing.md "The videojs.org player"; the runs agree, except that the first
//! `resize` of a seek in `digits` has `readyState` 1 in one run and 4 in the others). The data
//! is the first run (`plog.py groups`, `plog.py fullscreen`, and the first-view state).
//! `common/player.rs` runs the groups.
//!
//! Chromium has no picture-in-picture button here: swb reports picture-in-picture as
//! unavailable (the one expected departure of item 1), so the Chromium runs delete its API.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

// ----- Item 1: the first view -----

mod item1_first_view {
    //! Works item 1: hls.js loads the stream over Media Source Extensions and the first view
    //! equals Chromium's (the first frame, the time, the controls; the picture-in-picture
    //! button is the one departure).
    //!
    //! The map: `videojs_player.rs` `the_hero_loads_to_canplay_at_960_by_540` (after the load
    //! and 2 s of page time: `readyState` 4, 960 x 540, `[0, 3.962]` buffered, the events of
    //! the page's `video` in order, the appends and `endOfStream` state of both source
    //! buffers, equal to Chromium's first run), `the_hero_plays_to_the_end` (the stream
    //! over the source: appends, removals, `resize`, `ended` at 35.925 s), and the hero
    //! scenarios' console checks (item 12). The probe files `mse-real.json` (Mux's real
    //! segments in a `MediaSource`) and `mse-playback.json` (`frames-at-paused-times`: the
    //! pixels of four videos fed from track buffers within 3 levels of Chromium's) check the
    //! first frames. `just compare --js videojs-player` scores the whole first view
    //! (geometry, pixels) against Chromium's reference (the numbers are in the notes of
    //! step 7b2 and in docs/targets.md); the GUI budgets (`hero:session`) have `canplay` and
    //! the first frame.
    //!
    //! What no test checked: the state of the page's own widgets in the first view against
    //! Chromium's: the time display, the controls' rectangles, the poster, the timeline
    //! preview, the menu entries. [`the_first_view_has_chromiums_state`] fills it.

    use std::time::Duration;

    use serde_json::{Value, json};

    use crate::common::player::{group_steps, hero, run_groups, state};

    const FIRST_VIEW: &str = include_str!("data/m15-exit-first-view.json");

    /// After the load, 2 s of page time and the pointer in the player (the first group of
    /// `menus`), the player's state is Chromium's: the video (paused at 0, `readyState` 4,
    /// 960 x 540, `[0, 3.962]` buffered, duration 35.95354), the controls, the poster, the
    /// timeline preview, the time display (`0:00`, `-0:35`), the menu entries, no dialog and
    /// no error. Chromium's `src` (a blob URL with a random part) is left out.
    #[test]
    fn the_first_view_has_chromiums_state() {
        crate::common::on_page_thread(|| {
            let Some(mut page) = hero(Duration::from_millis(2000)) else {
                return;
            };
            let groups = group_steps("menus");
            run_groups(&mut page, &groups[..1]);
            let got = state(&mut page);
            let want: Value = serde_json::from_str(FIRST_VIEW).unwrap();
            let mut problems = Vec::new();
            for (field, want) in want.as_object().unwrap() {
                let mut got = got[field].clone();
                if let Some(video) = got.as_object_mut() {
                    video.remove("src");
                }
                if &got != want {
                    problems.push(format!("{field}:\n  swb:      {got}\n  Chromium: {want}"));
                }
            }
            assert!(problems.is_empty(), "{}", problems.join("\n"));
            assert_eq!(got["video"]["err"], json!(null));
        });
    }
}

// ----- Item 2: play and pause, seek, the time display, mute and volume -----

mod item2_play_seek_volume {
    //! Works item 2: play and pause (the button, a click on the video, the keyboard), seek by a
    //! click and by a drag on the timeline, the time display during playback, mute and volume:
    //! states, events and frames as in Chromium.
    //!
    //! The map: `videojs_player.rs` `the_time_slider_and_the_play_button_give_chromiums_states`
    //! (scenario `seek`: a click and a drag on the time slider, pause and play by the button,
    //! a seek while paused, a click on the video; the places that the page seeks to, 17.2,
    //! 16.2 and 25.1, 3.6 s; the slider's `data-*`), `the_keyboard_shortcuts_give_chromiums_states`
    //! (item 5: Space and `k` play and pause, `m`, the arrows), `the_settings_menu_and_the_mute_button_give_chromiums_states`
    //! (the mute button and its volume slider popover: `muted`, `volumechange`, the open
    //! popovers), `the_hero_plays_to_the_end` (events and `ended`); the engine's frames:
    //! `media_frames.rs`, `media_video_paint.rs`, `mse-playback.json` (`frames-at-paused-times`)
    //! and the M14 media tests (the decoded frames, the seeks and the controls of the native
    //! player). The pixels of the hero's frames are in the GUI budgets (`hero:session`: the
    //! frames shown at 24 fps, the seeks) and in `compare --js videojs-player` (the first
    //! frame).
    //!
    //! What no test checked: the volume slider itself (a click and a drag on it: `volume`
    //! and `muted` after each) and the time display while the video plays (the group records
    //! leave the texts that follow the playhead out). [`the_volume_slider_gives_chromiums_states`]
    //! and [`the_time_display_follows_the_playhead_by_chromiums_rule`] fill them; the second
    //! compares only `paused` with Chromium's groups and the texts by a rule with a tolerance
    //! of 0.26 s (backlog). The frames after a seek are not compared pixel by pixel in the hero
    //! (a seek in Chromium takes 24 to 400 ms of decode time that swb's virtual clock does not
    //! count; the places are compared).

    use std::time::Duration;

    use serde_json::{Value, json};

    use crate::common::player::{group_steps, hero, run_groups, without_id};

    const VOLUME: &str = include_str!("data/videojs-player-volume.json");
    const TIMES: &str = include_str!("data/m15-exit-time.json");

    /// The mute button opens the volume slider (a vertical slider of 32 x 72 px above the
    /// button), a click on it sets `volume` to 0.5 and unmutes, a drag from 25 % to 90 % sets
    /// 0.9, and the mute button mutes again and closes the popover: after each group the
    /// video's `muted` and `volume`, its `volumechange` events, the slider's visibility and
    /// the open popovers equal Chromium's.
    #[test]
    fn the_volume_slider_gives_chromiums_states() {
        crate::common::on_page_thread(|| {
            let Some(mut page) = hero(Duration::from_millis(2000)) else {
                return;
            };
            let groups = group_steps("volume");
            let want: Vec<Value> = serde_json::from_str(VOLUME).unwrap();
            assert_eq!(groups.len(), want.len());
            let got = run_groups(&mut page, &groups);
            let mut problems = Vec::new();
            for (got, want) in got.iter().zip(&want) {
                let name = &got.name;
                let video = &got.state["video"];
                if video["muted"] != want["video"]["muted"]
                    || video["vol"] != want["video"]["volume"]
                {
                    problems.push(format!(
                        "{name}: muted {} volume {}, Chromium muted {} volume {}",
                        video["muted"],
                        video["vol"],
                        want["video"]["muted"],
                        want["video"]["volume"]
                    ));
                }
                if serde_json::to_value(&got.events).unwrap() != want["events"] {
                    problems.push(format!(
                        "{name}: events {:?}, Chromium {}",
                        got.events, want["events"]
                    ));
                }
                // The reductions of `plog.py groups`: the slider's opacity, visibility and
                // display; the open popovers without their generated ids.
                let slider = &got.state["volSlider"];
                let slider = if slider.is_null() {
                    Value::Null
                } else {
                    json!([slider["op"], slider["vis"], slider["disp"]])
                };
                if slider != want["volSlider"] {
                    problems.push(format!(
                        "{name} volSlider: swb {slider}, Chromium {}",
                        want["volSlider"]
                    ));
                }
                let popovers: Vec<Value> = got.state["popovers"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| json!(without_id(p.as_str().unwrap())))
                    .collect();
                if Value::Array(popovers.clone()) != want["popovers"] {
                    problems.push(format!(
                        "{name} popovers: swb {popovers:?}, Chromium {}",
                        want["popovers"]
                    ));
                }
            }
            assert!(problems.is_empty(), "{}", problems.join("\n"));
        });
    }

    /// The seconds of a displayed time (`0:12` is 12, `-0:23` is 23).
    fn seconds(text: &str) -> f64 {
        let (minutes, seconds) = text.trim_start_matches('-').split_once(':').unwrap();
        minutes.parse::<f64>().unwrap() * 60.0 + seconds.parse::<f64>().unwrap()
    }

    /// Whether the displayed `current` and `remaining` texts fit a playhead of `ct` s in a
    /// video of `duration` s. The page shows the whole seconds of the playhead at the last
    /// `timeupdate`, which comes every 250 ms, so the display lags by up to 0.26 s.
    fn display_fits(ct: f64, current: &str, remaining: &str, duration: f64) -> bool {
        let (c, r) = (seconds(current), seconds(remaining));
        c <= ct && ct < c + 1.26 && duration - ct - 1.0 < r && r <= duration - ct + 0.26
    }

    /// Chromium's own rows: the rule of [`display_fits`] holds for each of the 22 rows of the
    /// first runs of `time` and `digits` (and fails for a display that lags a second).
    #[test]
    fn the_rule_of_the_time_display_holds_in_chromiums_rows() {
        let data: Value = serde_json::from_str(TIMES).unwrap();
        for scenario in ["time", "digits"] {
            for row in data[scenario].as_array().unwrap() {
                let (ct, duration) = (row[0].as_f64().unwrap(), row[4].as_f64().unwrap());
                let (current, remaining) = (row[2].as_str().unwrap(), row[3].as_str().unwrap());
                assert!(
                    display_fits(ct, current, remaining, duration),
                    "{scenario}: {row}"
                );
                assert!(!display_fits(ct + 2.0, current, remaining, duration));
            }
        }
    }

    /// The time display while the video plays and after the pause. The scenario `time` plays
    /// for 11.7 s (seven groups of 1.8 s) and pauses with the button: after each group the
    /// display fits the playhead by the rule of Chromium's rows, it changes in every playing
    /// group, it does not change in the two groups after the pause, and the playhead of each
    /// group is where the clock puts it (1.8 s on in every group: the virtual clock has no
    /// decode lag, Chromium's groups are 1.80 to 1.81 s).
    #[test]
    fn the_time_display_follows_the_playhead_by_chromiums_rule() {
        crate::common::on_page_thread(|| {
            let Some(mut page) = hero(Duration::from_millis(2000)) else {
                return;
            };
            let groups = group_steps("time");
            let got = run_groups(&mut page, &groups);
            let data: Value = serde_json::from_str(TIMES).unwrap();
            // The data's first row is the state before the first group.
            let want = &data["time"].as_array().unwrap()[1..];
            assert_eq!(got.len(), want.len());
            let mut before = String::new();
            for (number, (got, want)) in got.iter().zip(want).enumerate() {
                let state = &got.state;
                let video = &state["video"];
                let (ct, duration) = (
                    video["ct"].as_f64().unwrap(),
                    video["dur"].as_f64().unwrap(),
                );
                let (current, remaining) = (
                    state["current"].as_str().unwrap(),
                    state["remaining"].as_str().unwrap(),
                );
                assert!(
                    display_fits(ct, current, remaining, duration),
                    "{}: {current} {remaining} at {ct} s of {duration} s",
                    got.name
                );
                assert_eq!(video["paused"], want[1], "{}: paused", got.name);
                let shown = format!("{current} {remaining}");
                if number > 0 && number < 7 {
                    assert_ne!(shown, before, "{}: the display did not change", got.name);
                }
                if number >= 8 {
                    assert_eq!(
                        shown, before,
                        "{}: the display changed while paused",
                        got.name
                    );
                }
                before = shown;
            }
        });
    }
}

// ----- Item 3: the thumbnails over the timeline -----

mod item3_thumbnails {
    //! Works item 3: the thumbnails over the timeline while the pointer is on it (the
    //! storyboard track and its image).
    //!
    //! The map: `videojs_player.rs` `the_time_slider_shows_the_storyboard_thumbnails` (scenario
    //! `hover-timeline`: the pointer at 25, 50 and 95 % of the time slider, at 0 % and out;
    //! after each group the popup's rectangle within 1 px and opacity, the `transform` of the
    //! tile, the slider's label and the preview's `data-*`, equal to Chromium's run without
    //! picture-in-picture and with the fullscreen button); the engine's text tracks:
    //! `crates/engine/tests/vtt_tracks.rs` and `vtt_cues.rs` (the parser, the track loading,
    //! `activeCues`, `cuechange` on the media clock: 18 probe cases of `vtt-tracks.json` and
    //! `vtt-cues.json`), `mse-real.json` `mux-storyboard-track` (the 36 cues of the hero's
    //! `storyboard.vtt`). The hero's `play-end` scenario has Chromium's 36 `cuechange` events.
    //!
    //! What no test checks: the thumbnail's pixels (the tile is compared by its geometry and
    //! transform; the image's pixels are the page's image), the rendering of captions (not in
    //! M15, the page has none).
}

// ----- Item 4: fullscreen -----

mod item4_fullscreen {
    //! Works item 4: fullscreen by the player's button, its key and the API; the button and the
    //! key leave it. In the GUI the window goes fullscreen and Escape leaves it; headless the
    //! container fills the viewport.
    //!
    //! The map: `videojs_player.rs` `the_fullscreen_scenario_gives_chromiums_states` (the
    //! scenario `fullscreen`: the button in, Escape out, `f` in, `f` out, the API on the
    //! container in and out, a double click on the video in, Escape out, the API on
    //! `documentElement`; after each group the fullscreen element, the skin's `data-*` and the
    //! calls and events of the Fullscreen API with the label of the button, equal to
    //! Chromium's; the container is 1280 x 800 in the `fullscreenchange`); the engine's
    //! `fullscreen_api.rs` (the 16 + 4 + 9 + 4 cases of the probe files `fullscreen-api`,
    //! `-focus`, `-frames`, `-controls`: the API, the style, the user activation, frames, the
    //! native controls' button) and `fullscreen_hostile.rs`; the GUI (the window, Escape, the
    //! notice) is checked by hand on Xvfb (docs/testing.md "Fullscreen (M15 step 5)") and by
    //! the unit test `gui/compose.rs` `the_fullscreen_notice_shows_and_goes_away`.
    //!
    //! What no test checked: the player's button as a way out (the scenario left fullscreen
    //! by Escape, `f` and the API only; the native controls' button has a probe case).
    //! [`the_fullscreen_button_leaves_fullscreen_as_in_chromium`] fills it, with the key's
    //! fullscreen left by the button. The GUI window is not in any test (no display in the
    //! tests; a desktop's own way out is not tried on Xvfb: no window manager).

    use std::time::Duration;

    use serde_json::Value;

    use crate::common::player::{group_steps, hero, run_groups};

    const WANT: &str = include_str!("data/videojs-player-fullscreen-exit.json");

    /// The button enters, the button leaves, `f` enters, the button leaves again, the button
    /// enters, the API leaves: after each group the fullscreen element, the skin's `data-*`
    /// and the Fullscreen API's calls and events with the button's label equal Chromium's.
    #[test]
    fn the_fullscreen_button_leaves_fullscreen_as_in_chromium() {
        crate::common::on_page_thread(|| {
            let Some(mut page) = hero(Duration::from_millis(2000)) else {
                return;
            };
            let groups = group_steps("fullscreen-exit");
            let want: Vec<Value> = serde_json::from_str(WANT).unwrap();
            assert_eq!(groups.len(), want.len());
            let got = run_groups(&mut page, &groups);
            for (got, want) in got.iter().zip(&want) {
                let name = &got.name;
                assert_eq!(
                    got.state["fsEl"], want["fsEl"],
                    "{name}: the fullscreen element"
                );
                assert_eq!(
                    got.state["skin"], want["skin"],
                    "{name}: the skin's data attributes"
                );
                assert_eq!(
                    serde_json::to_value(&got.fullscreen).unwrap(),
                    want["events"],
                    "{name}: the Fullscreen API's calls and events"
                );
            }
        });
    }
}

// ----- Item 5: the keyboard shortcuts -----

mod item5_keys {
    //! Works item 5: the keyboard shortcuts of the player (17 keys and the digits).
    //!
    //! The map: `videojs_player.rs` `the_keyboard_shortcuts_give_chromiums_states` (scenario
    //! `keys`, 28 groups: Space and `k` twice, `m` twice, `ArrowRight`, `ArrowLeft`, `l`, `j`,
    //! `ArrowDown` twice, `ArrowUp`, the digits 5, 9 and 0, `End`, `Home`, `>` and `<`, `c`,
    //! `i`, `f`, `Escape`, `k` with the focus on the body, Space and Enter on the focused
    //! play button; after each group the video's `paused`, `muted`, `volume`, `playbackRate`
    //! and `ended`, its events, the skin's `data-*`, the indicators that open for a key, the
    //! fullscreen element and the focus, equal to Chromium's; the playhead as a jump of 10 s
    //! or a place).
    //!
    //! What no test checked: the digits 1 to 4 and 6 to 8 (each seeks to a tenth of the
    //! duration per digit: one formula in the page's script, but the places were measured for
    //! 5, 9 and 0 only). [`every_digit_seeks_to_its_tenth_as_in_chromium`] runs all ten
    //! after a play, in Chromium and in swb. [`the_keys_of_the_player_are_in_the_scenarios`]
    //! lists the 17 keys and the digits and checks that the steps of `keys` and `digits` press
    //! each. Known departures, each in the keys test: `i` (picture-in-picture is unavailable
    //! in swb: Chromium's run is the one without it) and the playback rate (after `>` swb
    //! plays at rate 1 while `playbackRate` reads 1.25; `ratechange` fires as in Chromium; the
    //! backlog line "`playbackRate` other than 1" of M14).

    use std::time::Duration;

    use serde_json::Value;

    use crate::common::player::{group_steps, hero, run_groups};

    const DIGITS: &str = include_str!("data/videojs-player-digits.json");

    /// The keys of the player (`docs/player-diagnosis.md` section 3.6): Space, `k`, `m`, the
    /// four arrows' two pairs (`ArrowLeft`, `ArrowRight`, `ArrowUp`, `ArrowDown`), `j`, `l`,
    /// Home, End, `>`, `<`, `f`, `c`, `i`, and Enter on a focused button (the 17th), with the
    /// digits (0 to 9).
    const KEYS: [&str; 17] = [
        "Space",
        "k",
        "m",
        "ArrowLeft",
        "ArrowRight",
        "ArrowUp",
        "ArrowDown",
        "j",
        "l",
        "Home",
        "End",
        ">",
        "<",
        "f",
        "c",
        "i",
        "Enter",
    ];

    /// The keys that the step groups of a scenario press.
    fn pressed(scenario: &str) -> Vec<String> {
        group_steps(scenario)
            .iter()
            .flat_map(|g| g["steps"].as_array().unwrap().clone())
            .filter_map(|s| s["key"].as_str().map(str::to_owned))
            .collect()
    }

    /// The scenarios `keys` and `digits` press every key of the list and every digit.
    #[test]
    fn the_keys_of_the_player_are_in_the_scenarios() {
        let mut all = pressed("keys");
        all.extend(pressed("digits"));
        let mut missing: Vec<String> = KEYS
            .iter()
            .map(|k| (*k).to_owned())
            .chain((0..10).map(|d| d.to_string()))
            .filter(|k| !all.contains(k))
            .collect();
        missing.sort();
        assert!(missing.is_empty(), "no step presses {missing:?}");
    }

    /// After a play and 2.5 s, each of 1 to 9 and 0 seeks to its tenth of the 35.925 s
    /// (3.6, 7.2, ..., 32.3, 0): the places that the page writes to `currentTime`, the
    /// video's state and events after each group equal Chromium's, and the playhead is at
    /// the place plus the time that passed (at most 2.5 s).
    #[test]
    fn every_digit_seeks_to_its_tenth_as_in_chromium() {
        crate::common::on_page_thread(|| {
            let Some(mut page) = hero(Duration::from_millis(2000)) else {
                return;
            };
            let groups = group_steps("digits");
            let want: Vec<Value> = serde_json::from_str(DIGITS).unwrap();
            assert_eq!(groups.len(), want.len());
            let got = run_groups(&mut page, &groups);
            let mut problems = Vec::new();
            for (got, want) in got.iter().zip(&want) {
                let name = &got.name;
                let targets: Vec<f64> = want["seekTargets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|t| t.as_f64().unwrap())
                    .collect();
                if got.seek_targets.len() != targets.len()
                    || got
                        .seek_targets
                        .iter()
                        .zip(&targets)
                        .any(|(a, b)| (a - b).abs() > 0.05)
                {
                    problems.push(format!(
                        "{name}: seeks to {:?}, Chromium {targets:?}",
                        got.seek_targets
                    ));
                }
                if serde_json::to_value(&got.events).unwrap() != want["events"] {
                    problems.push(format!(
                        "{name}: events {:?}, Chromium {}",
                        got.events, want["events"]
                    ));
                }
                let video = &got.state["video"];
                for (field, key) in [("paused", "paused"), ("muted", "muted"), ("ended", "ended")] {
                    if video[key] != want["video"][field] {
                        problems.push(format!(
                            "{name}: {field} {}, Chromium {}",
                            video[key], want["video"][field]
                        ));
                    }
                }
                if let Some(target) = targets.first() {
                    let ct = video["ct"].as_f64().unwrap();
                    if !(*target..=target + 2.5).contains(&ct) {
                        problems.push(format!("{name}: playhead {ct}, the place was {target}"));
                    }
                }
            }
            assert!(problems.is_empty(), "{}", problems.join("\n"));
        });
    }
}

// ----- Item 6: the controls hide -----

mod item6_autohide {
    //! Works item 6: during playback the controls hide 2.0 s after the last pointer or key
    //! input, and come back on the next one.
    //!
    //! The map: `videojs_player.rs` `the_controls_hide_two_seconds_after_the_last_input`
    //! (scenario `autohide`, 12 groups: the pointer resting in the player, a move, a key, a click
    //! on the video, `k`, the pointer leaving and coming back, the pointer on the controls;
    //! each hide 2000 ms after the last input (Chromium 2001 to 2025 ms) and each show within
    //! 50 ms, the same `data-user-active` and `data-controls-visible` changes as Chromium's),
    //! the engine's `focus_activation.rs` and `hover_refresh.rs` (the input paths), and the
    //! GUI check of step 6a (real X events: the hide after 2 s and the return on a move).
    //! Departure, in the test: the first hide after the load comes at 2.0 s in swb and 2.3 s
    //! in Chromium, whose scripts start 0.3 s later. No gap.
}

// ----- Item 7: the spinner -----

mod item7_spinner {
    //! Works item 7: the buffering spinner shows while the player waits for data (a slow or
    //! stalled replay) and goes away when the data comes.
    //!
    //! The map: `videojs_player.rs` `a_slow_replay_stalls_the_hero_and_shows_the_spinner`
    //! (scenario `slow`, the rule `count=2,delay=6000,match=/1\.m4s`: `waiting` at 3.9 s with
    //! `readyState` 2, the spinner 495 to 505 ms later and off within 2 ms of `playing`, 17
    //! groups with the calls on the source and its buffers), `without_a_slow_rule_the_same_scenario_does_not_stall`,
    //! the engine's `slow_replay.rs` (the late answers in page time), and the GUI case
    //! `swbtools media-gui hero:stall:full` (the playhead at the stall and the resume). Departures,
    //! in the test: the times of the events (Chromium's clock starts 70 to 90 ms after
    //! `playing`, its answer comes 50 to 60 ms after the delay), the playhead after the
    //! stall (Chromium 3.968 s, swb 3.879 s), `endOfStream()` 4 s earlier in swb. No gap.
}

// ----- Items 8 to 10: renditions, sync, budgets -----

mod item8_renditions {
    //! Works item 8: rendition switches (hls.js's own choice under a slow replay, and the
    //! quality menu) play without a glitch: no stall, no frame at the wrong size, no audio gap.
    //!
    //! The map: `videojs_player.rs` `the_quality_menu_switches_the_rendition_and_the_stream_goes_on`
    //! (the four choices: the same `remove` calls, appends, reopenings, `duration` writes,
    //! `endOfStream()` calls and `resize` events as Chromium, no error, no `waiting`),
    //! `the_quality_menu_gives_chromiums_states_after_each_choice` (6 groups of `quality`:
    //! the frame size after each choice, no spinner), `a_slow_replay_stalls_the_hero_and_shows_the_spinner`
    //! (hls.js's own levels 720p, 360p, 540p, 720p and the `resize` playheads),
    //! `crates/media/tests/feed_switch.rs` (a new decoder at the first frame of a new
    //! configuration, no frame lost), `media_source.rs` `mse_playback_matches_chromium`
    //! (`resize-on-new-init`, `resize-with-change-type`), and the GUI case `hero:quality`
    //! (no `waiting` at the three choices; the recording of `hero:sync` has no audio gap at
    //! the three switches). Misses (works item 8 and the roadmap backlog, "Media and memory",
    //! step 7c1): 25 to 35 frames drop in 28 s while the menu opens and closes (the main thread is
    //! 98 % busy; `quality.dropped` budget 40, works limit 0; listed in `HERO_WORKS`).
}

mod item9_sync {
    //! Works item 9: audio in sync with the video over the whole stream, after seeks and after
    //! rendition switches (M14 works item 4's trace).
    //!
    //! The map: no automated test runs the audio in the tests (no sound device): the GUI case
    //! `swbtools media-gui hero:sync:full --audio pw-private` measures `media - video` over the
    //! stream, after six seeks and after three quality choices (`sync_long`, `sync_seeks`,
    //! `sync_switches` budgets, `HERO_LIMITS`) and records the output for gaps
    //! (`--record-dir`); `tools/tests/test_media_gui_hero.py` checks the budgets against the
    //! works limits (`HERO_WORKS`). The engine's and the media crate's tests check the audio
    //! clock and the decoded sines (`swb-media` `tests/audio.rs`). Misses: the three raw maxima
    //! (74 to 82 ms over the stream and after seeks, 106 to 118 ms after the quality choices,
    //! against one frame period, 41.7 ms; step 7a and the backlog of step 7c1). Not a test
    //! of the exit file: it needs a display and the private PipeWire daemon.
}

mod item10_budgets {
    //! Works item 10: budgets in the GUI at 1280 x 720 and hostile streams.
    //!
    //! The map: the GUI cases `hero:session` and `hero:quality` (`swbtools media-gui --suite
    //! hero --check`, `HERO_LIMITS` and `HERO_WORKS` in `tools/swbtools/media_gui.py`; the
    //! tests are `tools/tests/test_media_gui_hero.py`): CPU, memory, dropped frames, `canplay`,
    //! the first frame, the seeks, the idle CPU after the pause and the end; the hostile
    //! set (`just hostile` and `just hostile-media`, `tools/swbtools/hostile_cases/mse.py`,
    //! `text_tracks.py`, `fullscreen.py`: 24 cases of step 7b1: broken segments while the video
    //! plays, boxes that claim 4 GiB, frames over 16 MiB, 65 configurations, a segment that
    //! never ends, appends past the quota, 33 and 4,096 buffers, 200,000 tiny frames, the
    //! worst overlap, `timestampOffset` of +-1e300, `remove()` past 4,096 ranges, attach and
    //! detach loops, WebVTT and cue floods, fullscreen request loops); the engine tests
    //! `media_source.rs` (`the_buffers_of_a_document_are_bounded`, `the_budget_comes_back_on_every_path`),
    //! `vtt_tracks.rs` (the limits and the three event floods), `fullscreen_hostile.rs`.
    //! Misses (`HERO_WORKS`): the dropped frames with the menu (item 8) and the peak memory at
    //! 2160p (+634 to +646 MiB above the page against 600; the settled value is 260 to 275).
    //! Every other budget is within its works limit. These need a display or the release
    //! binaries and are run by their tools, not by this file.
}

// ----- Item 11: the APIs behind the player -----

mod item11_probe_files {
    //! Works item 11: the APIs behind the player behave like Chromium's on the probe files of
    //! step 1 and the later steps: Media Source Extensions with ISO BMFF, WebVTT and text
    //! tracks, the Fullscreen API.
    //!
    //! The map: each probe file has its test in `crates/engine/tests/` that runs every case
    //! against Chromium's recorded answer (`crates/engine/tests/data/FILE.json`, `swbtools
    //! probe --json`, three equal runs) with the departures listed in the test with their
    //! reasons: [`PROBES`] names them. The files: `mse-support`, `mse-lifecycle`,
    //! `mse-buffers`, `mse-playback`, `mse-quota`, `mse-real` (`media_source.rs`),
    //! `vtt-tracks`, `vtt-cues` (`vtt_tracks.rs`), `fullscreen-api`, `-focus`, `-frames`,
    //! `-controls` (`fullscreen_api.rs`), `player-focus` (`player_input.rs`), `pointer-capture`
    //! (`pointer_capture.rs`). The worker files (`web-workers`, `workers-modules`,
    //! `workers-hls`) left M15 (owner, 2026-11-30; backlog "Dedicated workers").
    //!
    //! What no test checked: that every case of a file has a test. A new case in a probe file
    //! with no answer, or one that a test's skip list drops without a listed reason, passed
    //! unseen. [`every_case_of_the_probe_files_has_an_answer_and_a_test`] reads each file's
    //! case list and fails when a case has no answer in the data, when a file run by name has
    //! a case that its test source does not name, or when the skip list of the `run(` call
    //! that runs a whole file (`media_source.rs`) differs from the skipped cases listed here
    //! with their reasons and covering tests or backlog lines. Its limits: in a file run by
    //! name, a case counts as named when its quoted name is anywhere in the source (a comment
    //! counts); the tests that run every case in a loop of their own (`fullscreen-controls`,
    //! `player-focus`) have no skip list to read. The two probe files whose tests need local
    //! files (`mse-quota`: the noise streams in `out/media-local/`; `mse-real`:
    //! `fixtures/js/videojs`) skip when the files are missing (the roadmap's "Load-sensitive
    //! tests" are not involved).

    use std::collections::HashSet;

    use serde_json::Value;

    use crate::common::repo_root;

    /// How a test runs the cases of its probe file.
    #[derive(Clone, Copy)]
    enum Runs {
        /// Every case of the file, minus the cases that the test's skip list names.
        All,
        /// The cases that the test names in its source (a list of quoted case names).
        Named,
    }

    /// A case that the main test of its file does not run, with the reason.
    struct Skipped {
        case: &'static str,
        /// Why the main test skips it.
        reason: &'static str,
        /// The test that covers it (`file::name`), or the backlog line of the roadmap.
        covered: &'static str,
    }

    /// A probe file and the swb test that runs it.
    struct Probe {
        file: &'static str,
        /// The test source in `crates/engine/tests/`.
        source: &'static str,
        /// The test functions that run its cases.
        tests: &'static [&'static str],
        runs: Runs,
        skipped: &'static [Skipped],
    }

    const PROBES: &[Probe] = &[
        Probe {
            file: "mse-support",
            source: "media_source.rs",
            tests: &[
                "mse_support_matches_chromium",
                "without_the_feature_nothing_is_supported",
            ],
            runs: Runs::All,
            skipped: &[Skipped {
                case: "media-source-in-a-dedicated-worker",
                reason: "swb has no dedicated workers",
                covered: "roadmap backlog, \"Workers and messaging\": Media Source Extensions in workers (MediaSourceHandle)",
            }],
        },
        Probe {
            file: "mse-lifecycle",
            source: "media_source.rs",
            tests: &["mse_lifecycle_matches_chromium"],
            runs: Runs::All,
            skipped: &[],
        },
        Probe {
            file: "mse-buffers",
            source: "media_source.rs",
            tests: &["mse_buffers_match_chromium"],
            runs: Runs::All,
            skipped: &[],
        },
        Probe {
            file: "mse-playback",
            source: "media_source.rs",
            tests: &["mse_playback_matches_chromium", "frames_at_paused_times"],
            runs: Runs::All,
            skipped: &[Skipped {
                case: "frames-at-paused-times",
                reason: "the case waits for requestVideoFrameCallback, which swb lacks",
                covered: "media_source.rs::frames_at_paused_times (the same frames without the callback)",
            }],
        },
        Probe {
            file: "mse-quota",
            source: "media_source.rs",
            tests: &["mse_quota_matches_chromium"],
            runs: Runs::All,
            skipped: &[Skipped {
                case: "eviction-after-current-time",
                reason: "nine buffers of 150 MiB in one page share swb's page budget of 512 MiB",
                covered: "swb-media mse tests `eviction_takes_gops_before_the_playhead` (the rule with the same numbers); roadmap backlog, \"Memory, node and budget limits\": \"a removed, unreachable media element keeps its MediaSource\"",
            }],
        },
        Probe {
            file: "mse-real",
            source: "media_source.rs",
            tests: &["mse_real_matches_chromium"],
            runs: Runs::All,
            skipped: &[],
        },
        Probe {
            file: "vtt-tracks",
            source: "vtt_tracks.rs",
            tests: &[
                "the_parser_matches_chromium",
                "track_loading_matches_chromium",
                "add_text_track_and_vttcue_match_chromium",
                "cue_times_on_the_media_clock_match_chromium",
            ],
            runs: Runs::Named,
            skipped: &[],
        },
        Probe {
            file: "vtt-cues",
            source: "vtt_tracks.rs",
            tests: &["cue_edits_and_the_order_of_events_match_chromium"],
            runs: Runs::Named,
            skipped: &[],
        },
        Probe {
            file: "fullscreen-api",
            source: "fullscreen_api.rs",
            tests: &[
                "the_api_surface_matches_chromium",
                "enter_replace_exit_and_the_activation_match_chromium",
                "failures_and_targets_match_chromium",
                "style_and_the_viewport_match_chromium",
                "the_root_as_the_fullscreen_element_keeps_its_box_as_in_chromium",
                "removal_events_and_the_webkit_names_match_chromium",
                "frames_and_the_keys_match_chromium",
            ],
            runs: Runs::Named,
            skipped: &[],
        },
        Probe {
            file: "fullscreen-focus",
            source: "fullscreen_api.rs",
            tests: &["the_focus_stays_in_the_fullscreen_element_as_in_chromium"],
            runs: Runs::Named,
            skipped: &[],
        },
        Probe {
            file: "fullscreen-frames",
            source: "fullscreen_api.rs",
            tests: &[
                "one_activation_gives_one_request_in_the_frame_tree_as_in_chromium",
                "navigating_or_removing_the_fullscreen_frame_matches_chromium",
                "a_dialog_and_two_levels_in_fullscreen_match_chromium",
                "the_removal_events_of_a_webkit_request_match_chromium",
            ],
            runs: Runs::Named,
            skipped: &[],
        },
        Probe {
            file: "fullscreen-controls",
            source: "fullscreen_api.rs",
            tests: &["the_fullscreen_button_of_the_native_controls_matches_chromium"],
            runs: Runs::All,
            skipped: &[],
        },
        Probe {
            file: "player-focus",
            source: "player_input.rs",
            tests: &["focus_in_the_frame_after_the_content_became_rendered_matches_chromium"],
            runs: Runs::All,
            skipped: &[],
        },
        Probe {
            file: "pointer-capture",
            source: "pointer_capture.rs",
            tests: &[
                "a_capture_on_the_pressed_element_keeps_the_events_while_the_pointer_leaves_it",
                "a_capture_on_an_ancestor_moves_the_pointer_onto_it_and_the_click_goes_there",
                "a_click_with_a_capture_and_no_move_matches_chromium",
                "the_methods_throw_and_answer_as_chromium_does",
                "a_capture_target_that_leaves_the_document_loses_the_capture_at_the_document",
                "a_request_in_a_pointerup_listener_has_no_effect",
                "a_release_over_a_frame_goes_to_the_capture_target_and_ends_the_capture",
            ],
            runs: Runs::Named,
            skipped: &[],
        },
    ];

    /// The names of the cases in a probe file or an answer file (`{"cases": [{"name": ...}]}`).
    fn case_names(text: &str) -> Vec<String> {
        // Python writes `NaN` and `Infinity` in the answers; only the names are read.
        let text = text
            .replace("-Infinity", "null")
            .replace("Infinity", "null")
            .replace("NaN", "null");
        let parsed: Value = serde_json::from_str(&text).unwrap();
        parsed["cases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The case names in the skip argument of the `run(` call that runs `file`
    /// (`media_source.rs`: `run("tools/probes/FILE.json", include_str!("data/FILE.json"),
    /// &[skipped cases])`), or `None` when the source runs the file in another way.
    fn skip_list(source: &str, file: &str) -> Option<Vec<String>> {
        let probe = format!("\"tools/probes/{file}.json\"");
        let at = source
            .match_indices(&probe)
            .map(|(i, _)| i)
            .find(|&i| source[..i].trim_end().ends_with("run("))?;
        // The call's lines up to its `);`, without the comments (which may hold a `);`).
        let mut names = Vec::new();
        for line in source[at + probe.len()..].lines() {
            let line = line.trim_start();
            if line.starts_with("//") {
                continue;
            }
            names.extend(
                line.split('"')
                    .skip(1)
                    .step_by(2)
                    .filter(|text| !text.starts_with("data/"))
                    .map(str::to_owned),
            );
            if line.contains(");") {
                return Some(names);
            }
        }
        None
    }

    /// The problems of one probe file's entry.
    fn problems(probe: &Probe) -> Vec<String> {
        let root = repo_root();
        let read = |path: String| {
            std::fs::read_to_string(root.join(&path)).unwrap_or_else(|e| panic!("{path}: {e}"))
        };
        let file = probe.file;
        let cases = case_names(&read(format!("tools/probes/{file}.json")));
        let answered: HashSet<String> =
            case_names(&read(format!("crates/engine/tests/data/{file}.json")))
                .into_iter()
                .collect();
        let source = read(format!("crates/engine/tests/{}", probe.source));
        let mut out = Vec::new();
        for text in [
            format!("tools/probes/{file}.json"),
            format!("data/{file}.json"),
        ] {
            if !source.contains(&text) {
                out.push(format!("{file}: {} does not mention {text}", probe.source));
            }
        }
        for test in probe.tests {
            if !source.contains(&format!("fn {test}(")) {
                out.push(format!("{file}: {} has no test {test}", probe.source));
            }
        }
        for case in &cases {
            let skipped = probe.skipped.iter().find(|s| s.case == case);
            if !answered.contains(case) {
                out.push(format!("{file}: the case {case} has no answer in the data"));
            }
            let quoted = source.contains(&format!("\"{case}\""));
            match (skipped, probe.runs, quoted) {
                (Some(_), _, false) => out.push(format!(
                    "{file}: {case} is listed as skipped here but the test does not name it"
                )),
                (None, Runs::Named, false) => {
                    out.push(format!(
                        "{file}: no test of {} names the case {case}",
                        probe.source
                    ));
                }
                _ => {}
            }
        }
        let listed: Vec<&str> = probe.skipped.iter().map(|s| s.case).collect();
        match (probe.runs, skip_list(&source, file)) {
            (Runs::All, Some(skips)) => {
                for skip in &skips {
                    if !listed.contains(&skip.as_str()) {
                        out.push(format!(
                            "{file}: the test skips {skip}, which is not listed here with its reason"
                        ));
                    }
                }
                for case in &listed {
                    if !skips.iter().any(|s| s == case) {
                        out.push(format!(
                            "{file}: {case} is listed as skipped but the test's skip list lacks it"
                        ));
                    }
                }
            }
            (Runs::All, None) if !listed.is_empty() => out.push(format!(
                "{file}: cases are listed as skipped but no `run(` call with a skip list runs the file"
            )),
            _ => {}
        }
        for skipped in probe.skipped {
            if !cases.iter().any(|c| c == skipped.case) {
                out.push(format!(
                    "{file}: the skipped case {} is not in the file",
                    skipped.case
                ));
            }
            if skipped.reason.len() < 20 || skipped.covered.len() < 20 {
                out.push(format!(
                    "{file}: {}: say why and where it is covered",
                    skipped.case
                ));
            }
        }
        out
    }

    /// Every case of the 14 probe files of M15 has an answer from Chromium, a test that runs
    /// it, or a listed departure with its reason and covering test or backlog line.
    #[test]
    fn every_case_of_the_probe_files_has_an_answer_and_a_test() {
        let problems: Vec<String> = PROBES.iter().flat_map(problems).collect();
        assert!(problems.is_empty(), "{}", problems.join("\n"));
        let total: usize = PROBES
            .iter()
            .map(|p| {
                case_names(
                    &std::fs::read_to_string(
                        repo_root().join(format!("tools/probes/{}.json", p.file)),
                    )
                    .unwrap(),
                )
                .len()
            })
            .sum();
        assert_eq!(
            total, 122,
            "a probe file gained or lost a case: update the exit test"
        );
    }
}

// ----- Item 12: no script error, the other targets, the build without media -----

mod item12_errors_targets_no_media {
    //! Works item 12: no script error that Chromium does not have; the other targets keep their
    //! scores with JavaScript on and off; without the feature `media` swb builds and passes its
    //! tests, `MediaSource.isTypeSupported` answers false, and the player sets the master
    //! playlist as `src` and shows its error dialog.
    //!
    //! No script error: Chromium's runs of the hero (about 740 console lines in all the runs
    //! of steps 3c to 7b2) have only `log`, `info` and one `warning` (the analytics script drops its events
    //! for a bot); no error. In swb every hero scenario test ends with `assert_clean` or
    //! `assert_no_errors` in `videojs_player.rs`: no console message at the level `error`, no
    //! failure of the player log's hooks, no error of the video element (and no `waiting`
    //! outside the scenarios with a seek or a slow replay). They are `the_hero_loads_to_canplay_at_960_by_540`
    //! (`idle`), `the_hero_plays_to_the_end` (`play-end`), `the_quality_menu_switches_the_rendition_and_the_stream_goes_on`
    //! (`quality`), `the_time_slider_shows_the_storyboard_thumbnails` (`hover-timeline`),
    //! `the_fullscreen_scenario_gives_chromiums_states` (`fullscreen`), and, through `run_groups`,
    //! the tests of `keys`, `autohide`, `seek`, `menus`, `slow` and `quality` by group. The
    //! M13 test `videojs.rs` `values_match_chromium` also compares the warnings and errors of
    //! the page with Chromium's counts. The scenarios of this file call no more script than
    //! those, and [`the_new_scenarios_have_no_console_error`] adds the check to them.
    //!
    //! The other targets: `just compare` (JavaScript off; `fixtures/scores.json` ratchet,
    //! `crates/engine/tests/fixture_scores.rs`) and `compare --js` (the numbers in
    //! docs/targets.md and the notes of step 7b2); the exit tests of each target (`hacker_news.rs`,
    //! `wikipedia_web_browser.rs`, `ars_technica.rs`, `bbc.rs`, `craigslist_posting.rs`,
    //! `github_swb.rs`, `osm_zagreb.rs`, `videojs.rs`) run in `just check`.
    //!
    //! The build without media: `just check` builds and tests without the feature (the engine's
    //! `media_source.rs` `without_the_feature_nothing_is_supported`: `isTypeSupported` answers
    //! false for every type, `MediaSource` and `SourceBuffer` exist, `textTracks` is an empty
    //! list; `media_without_feature.rs`: a `src` fails with code 4 and no request).
    //! [`without_media_the_player_shows_its_error_dialog`] runs the hero in that build.

    use std::time::Duration;

    use serde_json::{Value, json};

    use crate::common::player::{group_steps, hero, player_log, run_groups};
    use crate::common::{
        console_errors, fixture, load_at_capture_animated, replay_with_init_script, value,
    };

    /// The three new scenarios end with no console error and no error of the video, and no
    /// hook of the player log failed.
    #[test]
    fn the_new_scenarios_have_no_console_error() {
        crate::common::on_page_thread(|| {
            for scenario in ["digits", "time", "volume", "fullscreen-exit"] {
                let Some(mut page) = hero(Duration::from_millis(2000)) else {
                    return;
                };
                run_groups(&mut page, &group_steps(scenario));
                assert_eq!(
                    console_errors(&page),
                    Vec::<String>::new(),
                    "{scenario}: console errors"
                );
                let log = player_log(&mut page);
                let hook: Vec<&Value> = log.iter().filter(|e| e["k"] == "hook-error").collect();
                assert!(
                    hook.is_empty(),
                    "{scenario}: the log's hooks failed: {hook:?}"
                );
                assert_eq!(
                    value(&mut page, "document.querySelector('video').error"),
                    Value::Null,
                    "{scenario}: the element's error"
                );
            }
        });
    }

    /// The events of a record without their times, messages and sources (as `videojs.rs`).
    fn events(record: &Value) -> Vec<String> {
        record["ev"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                let e = e.as_str().unwrap();
                let e = e.split_once(' ').map_or(e, |(_, rest)| rest);
                let e = e.split(" src=").next().unwrap();
                e.split_once(':').map_or(e, |(code, _)| code).to_owned()
            })
            .collect()
    }

    /// The elements and texts of the error dialog (the ids carry a React id).
    fn dialog(record: &Value) -> Vec<String> {
        record["dlg"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| {
                let d = d.as_str().unwrap();
                let (tag, rest) = d.split_once('#').unwrap();
                let text = rest.split_once(' ').map_or("", |(_, t)| t);
                format!("{tag} {text}")
            })
            .collect()
    }

    /// Without the feature `media` (the default build) the hero page finds
    /// `MediaSource.isTypeSupported` false for its H.264 and AAC types, so Video.js gives the
    /// `video` the master playlist as `src`; the load fails as it does in Chromium without
    /// `MediaSource` (`data/videojs-no-mse-chromium.json`, three equal runs): `loadstart`,
    /// then `error` with code 4, `networkState` 3, `readyState` 0, the same `src`, and the
    /// player's error dialog with Chromium's elements and texts. In a media build the test
    /// skips (the page then plays). The message of the error differs on purpose
    /// (`videojs.rs` `without_media_source_the_player_fails_and_shows_its_error_dialog`).
    #[test]
    fn without_media_the_player_shows_its_error_dialog() {
        let Some(dir) = fixture("videojs-player") else {
            eprintln!("skipped: fixtures/js/videojs-player is missing");
            return;
        };
        crate::common::on_page_thread(move || {
            // The events of the element are recorded as in Chromium's run, but `MediaSource` is
            // not deleted: the page finds it, and `isTypeSupported` answers false.
            let fetcher =
                replay_with_init_script(&dir, include_str!("data/m15-exit-events-init.js"));
            let mut page =
                load_at_capture_animated(&dir, Duration::from_millis(1500), fetcher, false);
            if value(
                &mut page,
                "document.createElement('video').canPlayType('video/mp4')",
            ) != json!("")
            {
                eprintln!("skipped: this build has media (the test is for the default build)");
                return;
            }
            assert_eq!(
                value(
                    &mut page,
                    "MediaSource.isTypeSupported('video/mp4; codecs=\"avc1.64001e\"') || MediaSource.isTypeSupported('audio/mp4; codecs=\"mp4a.40.2\"')"
                ),
                json!(false)
            );
            page.run_event_loop(Duration::from_millis(3000), Duration::from_secs(60));
            let got = value(&mut page, include_str!("data/videojs-no-mse-record.txt"));
            let got: Value = serde_json::from_str(got.as_str().unwrap()).unwrap();
            let chromium: Value =
                serde_json::from_str(include_str!("data/videojs-no-mse-chromium.json")).unwrap();
            let want = &chromium[1];
            assert_eq!(events(&got), events(want), "{got}");
            assert_eq!((&got["ns"], &got["rs"]), (&want["ns"], &want["rs"]));
            assert_eq!(got["err"][0], want["err"][0]);
            assert_eq!(got["src"], want["src"]);
            assert_eq!(dialog(&got), dialog(want));
        });
    }
}
