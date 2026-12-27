//! M18 step 7b, the exit test (ADR 0051 section 16): each of the 9 works items of M18
//! (`docs/milestone-records.md`, "M18 plan": the racing game at iso3200.net/super-on-and-off-road,
//! target 12) against its tests, one module per item. A module starts with the map: the tests, the
//! probe cases and answer files, the tool runs (with the step that ran them and the numbers) and
//! the hostile cases that check the item, what each compares with Chromium, and what no test
//! checks. The pattern is `m17_exit.rs` (M17) and `crates/automation/tests/m16_exit.rs` (M16).
//!
//! The exit test lives in `swb-engine` because most of the game's tests do (`canvas_2d.rs`,
//! `canvas_text.rs`, `canvas_taint.rs`, `race_frames.rs`, `fixture_scores.rs`). The game's own test
//! `race_game.rs` is in `swb-automation` (it needs the step runner for real keys); this file only
//! reads its source. The file reads the repository's files only: sources, probe files and answers.
//! It needs no Chromium, no network and no local fixture (the game's fixtures are committed).
//! Items 5 and 9 also have real-time runs of the release binary (the GUI, the hostile set, the
//! other targets), so their modules name the runs and the numbers.
//!
//! The tests of this file close the gaps that the maps found:
//!
//! - [`guards::every_test_of_the_maps_exists`]: each test and file that a map names exists and a
//!   named test is a `#[test]` that runs; [`guards::the_ignored_release_test_is_ignored_and_covers_the_slow_cases`]
//!   does the same for the ignored release test of item 3.
//! - [`guards::every_game_case_has_an_answer_and_an_item`]: the 54 cases of
//!   `tools/probes/race-game.json` each have Chromium's answer in
//!   `crates/engine/tests/data/race-game.json` and belong to at least one of the items 1 to 4
//!   and 6.
//! - [`guards::every_canvas_case_has_an_answer_and_an_item`]: the 108 cases of
//!   `tools/probes/canvas-2d.json` each have an answer and belong to item 8 or item 6.
//! - [`guards::the_hostile_canvas_cases_are_in_the_set`]: the hostile cases of item 9 are the 28
//!   cases of `hostile_cases/canvas.py`, no more and no fewer, and each kind that item 9 names
//!   names its cases.
//! - [`guards::the_waf_script_of_ars_technica_has_no_canvas_gap_error`]: `CANVAS_GAP_ERRORS` of
//!   `crates/automation/tests/ars_technica.rs` is empty (the change of plan of step 2a).
//! - [`guards::the_game_fixture_is_ratcheted_at_one`]: the JS-off score row of the game is 1.0 in
//!   all four scores.
//!
//! The deterministic part of item 7 that step 7a could measure only by the tool (the pixels of
//! the black canvas) is `fixture_scores.rs`
//! `the_racing_game_without_javascript_is_chromiums_screenshot`, new in this step.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

/// A test that a map names: the file and the function.
type Named = (&'static str, &'static str);

// ----- Item 1: loading and title -----

mod item1_loading_and_title {
    //! Works item 1: the loading screen (the logo over a spinning tyre) and the title screen
    //! render as in Chromium: the canvas pixels at fixed page times (virtual time, the
    //! fixture's clock) equal Chromium's (whole-pixel draws exactly, anti-aliased edges and
    //! gradients within a small tolerance); no script error that Chromium does not have.
    //!
    //! The map: `race_game.rs` `the_race_game_matches_chromium_but_the_departures` runs the
    //! cases `init-script-contract`, `boot-before-frames`, `loading-default-step`,
    //! `loading-slow-step-5ms`, `loading-slow-step-2ms`, `title-frames`,
    //! `title-frames-page-pixels` and `title-t10` of `tools/probes/race-game.json` with the
    //! game's 17 scripts, the font and `race-init.js` (frames on request at exact multiples of
    //! 1/60 s, virtual `performance.now`, seeded `Math.random`; the same init file in both
    //! browsers) against Chromium's answers (`data/race-game.json`, three equal runs): the
    //! game's state exactly (the screen, the loading counters, the selection, the frame
    //! count), the FNV-1a hash of the 480 x 300 canvas, 540 sample points and the 24 x 15
    //! block means, and the screenshot under the canvas. A console error of the page is a
    //! difference (Chromium has none). The state is exact in all 8 cases; the hash differs in
    //! the cases with anti-aliased curves (`DEPARTURES`: at most 2 levels at the grid points,
    //! 1 in the block means; `init-script-contract` and `boot-before-frames` are equal in
    //! full). The draws that the loading and the title use are the probe cases of item 8
    //! (`drawimage-*`, `gradient-*`, `imagedata-*`). Tool run, step 7a: `compare --js
    //! super-on-and-off-road` geometry, size and relative 1.0000, pixels 0.5145 (departure
    //! below).
    //!
    //! Departures: the pixels of curves (the tyre and the logo's rounded parts: Chromium's
    //! rasterizer, ADR 0051 section 10); the tool's pixel score of the JS-on page is 0.5145
    //! because under `--virtual-time` `performance.now()` does not advance inside a task, so the
    //! game's loops "until 3 ms have passed" run to the 5 s limit and the screenshot shows the
    //! loading (roadmap backlog, "Automation API and virtual time"; in real time the loading ends).
    //! That is the tool's clock, not the game: the cases above use the probe's own clock and end
    //! the loading.
    //!
    //! What no test checks: the loading in real time against Chromium's (a real clock cannot
    //! be compared), the loading with a slow network, and Chromium's console on the game (the
    //! tools record none; the test asserts that swb's console has no error).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/automation/tests/race_game.rs",
            "the_race_game_matches_chromium_but_the_departures",
        ),
        (
            "crates/engine/tests/canvas_2d.rs",
            "canvas_2d_probe_cases_match_chromium_but_the_departures",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/race-game.json",
        "tools/probes/race-init.js",
        "crates/engine/tests/data/race-game.json",
        "fixtures/js/super-on-and-off-road/manifest.json",
    ];

    pub(super) const CASES: &[&str] = &[
        "init-script-contract",
        "boot-before-frames",
        "loading-default-step",
        "loading-slow-step-5ms",
        "loading-slow-step-2ms",
        "title-frames",
        "title-frames-page-pixels",
        "title-t10",
    ];
}

// ----- Item 2: menus -----

mod item2_menus {
    //! Works item 2: Enter and the arrow keys go through the title menu and start a race on Dust
    //! Bowl as in Chromium (the same screens after the same keys).
    //!
    //! The map: `race_game.rs` `the_race_game_matches_chromium_but_the_departures` runs the cases
    //! `menu-down-up`, `menu-wasd`, `menu-race-row-kind`, `menu-track-row-switch`,
    //! `menu-driver-rename`, `menu-high-scores`, `menu-almanac-profile-rows`,
    //! `menu-present-view`, `menu-keys-m-n-l`, `records-screen-query` (the keys of the title
    //! menu: the rows, the kinds of race, the tracks, the driver's name, the records, the
    //! almanac, the presentation view, `M`, `N`, `L`), `race-start-countdown` (Enter, a race
    //! on Dust Bowl, the countdown of 180 frames) and the cases with real keys through swb's own
    //! input path: `menu-real-keys-to-race` and `real-keys-menu-letters` (the steps `key`,
    //! `keydown` and `keyup` of `swb_automation::run_steps`; the other cases send synthetic
    //! events). The state (the screen, the selection, the race's mode and track) is exact in all
    //! of them, the hash of the canvas differs only by the edges of curves (`DEPARTURES`).
    //! `script_input.rs` `a_repeat_of_a_held_key_has_repeat_true` and `race_frames.rs`
    //! `held_keys_drive_the_car_and_repeats_are_marked` check `KeyboardEvent.repeat` (a held menu
    //! key must not repeat its action: the game ignores repeats), and `real_input.rs`
    //! `held_keys_are_released_only_by_keyup` the `keydown` and `keyup` steps.
    //!
    //! Departure: `menu-track-row-switch` keeps its first two track switches (a switch is a task of
    //! 1 to 5 s near the limit of 5 s; the later ones are not compared).
    //!
    //! What no test checks: the keys with a gamepad or touch (not in M18), a key sequence that
    //! visits every screen, and the real GUI's key path (winit's key events; the GUI is item 5).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/automation/tests/race_game.rs",
            "the_race_game_matches_chromium_but_the_departures",
        ),
        (
            "crates/engine/tests/script_input.rs",
            "a_repeat_of_a_held_key_has_repeat_true",
        ),
        (
            "crates/engine/tests/race_frames.rs",
            "held_keys_drive_the_car_and_repeats_are_marked",
        ),
        (
            "crates/automation/tests/real_input.rs",
            "held_keys_are_released_only_by_keyup",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/race-game.json",
        "crates/engine/tests/data/race-game.json",
    ];

    pub(super) const CASES: &[&str] = &[
        "menu-down-up",
        "menu-wasd",
        "menu-race-row-kind",
        "menu-track-row-switch",
        "menu-driver-rename",
        "menu-high-scores",
        "menu-almanac-profile-rows",
        "menu-present-view",
        "menu-keys-m-n-l",
        "menu-real-keys-to-race",
        "real-keys-menu-letters",
        "records-screen-query",
        "race-start-countdown",
    ];
}

// ----- Item 3: the race -----

mod item3_race {
    //! Works item 3: the frames of the game's demo race at several race times (`?demo&t=N`) equal
    //! Chromium's: track, cars, effects, the text of the HUD in the pixel font.
    //!
    //! The map: `race_game.rs` `the_race_game_matches_chromium_but_the_departures` runs
    //! `race-after-go-idle`, `race-page-pixels` (a race from the menu after GO, and the
    //! screenshot under the canvas), `demo-frames` (`?demo`, frames 1 to 1,418), `demo-t1`,
    //! `demo-t2`, `demo-t5`, `demo-t10`, `demo-t20`, `demo-t40` (`?demo&t=N`: N seconds of race
    //! at the boot), `demo-track-2` and `demo-track-3` (the other tracks), `demo-nocache-frames`
    //! (`?nocache`: the sprites built at load) and `fps-overlay` (`?fps`). The two cases whose
    //! tasks pass 3.9 s (`demo-t75-finish`: 75 s of race at the boot, the finish and the results;
    //! `demo-track-4`: the sprites of a vehicle class in one task) fail in the test profile
    //! against the 5 s limit of a task and run in the ignored test
    //! `the_slow_cases_of_the_race_game_match_chromium_but_the_departures` in the release build.
    //! Run, step 7a: `cargo test --release -p swb-automation --test race_game -- --ignored`:
    //! passed, 24.5 s. The game's state (the time, every car's position, heading, speed and
    //! lap, the effects' counters) is exact in all cases. The canvas differs from Chromium's in
    //! about 440 of 144,000 pixels a frame: the edges of the car shadows and wheels (ellipses and
    //! arcs); at most 3 levels at the 540 grid points in this item's cases (4 in some menu and
    //! real-key cases of items 2 and 4) and 1 level in the block means
    //! (`DEPARTURES`, one rule per case with the measured maxima; a rule that no row reaches
    //! fails). The layers (gradients, `lighter`, `multiply`, `screen`, `destination-out`) are
    //! exact (step 5: Chromium's gradient dither, ADR 0051 section 14). The HUD text is the
    //! pixel font (item 6). `canvas_2d.rs` runs the draws one by one (item 8) and `damage_oracle.rs`
    //! `a_canvas_that_changes` the frames of a changing canvas.
    //!
    //! Departures: the edges of curves (above); the ignored test is not in `just check` (the
    //! exit test names its run above).
    //!
    //! What no test checks: a whole race to the end in real time, the tracks 5 and later, the
    //! ghost laps and the records sent to the server (the fixture serves recorded answers),
    //! sound (not in M18).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/automation/tests/race_game.rs",
            "the_race_game_matches_chromium_but_the_departures",
        ),
        (
            "crates/engine/tests/canvas_2d.rs",
            "canvas_2d_probe_cases_match_chromium_but_the_departures",
        ),
        (
            "crates/engine/tests/damage_oracle.rs",
            "a_canvas_that_changes",
        ),
    ];

    /// The ignored test (the release build), `#[test]` and `#[ignore]`.
    pub(super) const IGNORED: &[Named] = &[(
        "crates/automation/tests/race_game.rs",
        "the_slow_cases_of_the_race_game_match_chromium_but_the_departures",
    )];

    /// The cases of `race_game.rs` `EXCLUDED`, run by the ignored test.
    pub(super) const SLOW: &[&str] = &["demo-t75-finish", "demo-track-4"];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/race-game.json",
        "crates/engine/tests/data/race-game.json",
    ];

    pub(super) const CASES: &[&str] = &[
        "race-start-countdown",
        "race-after-go-idle",
        "race-page-pixels",
        "demo-frames",
        "demo-t1",
        "demo-t2",
        "demo-t5",
        "demo-t10",
        "demo-t20",
        "demo-t40",
        "demo-t75-finish",
        "demo-track-2",
        "demo-track-3",
        "demo-track-4",
        "demo-nocache-frames",
        "fps-overlay",
    ];
}

// ----- Item 4: driving -----

mod item4_driving {
    //! Works item 4: the arrow keys and WASD steer, accelerate and brake; a fixed sequence of keys
    //! in virtual time gives the race state of Chromium (the positions and the times of the game).
    //!
    //! The map: `race_game.rs` `the_race_game_matches_chromium_but_the_departures` runs the 11
    //! cases `drive-*` (up arrow, W, steering left and right, A and D, braking, reversing,
    //! coasting, a false start, keys before GO, and `drive-a-lap-sequence`: 1,000 frames of a
    //! fixed key sequence), `race-pause-escape`, `race-pause-menu` and `race-fire-keys` (Escape,
    //! the pause menu, the other keys of a race) and the 4 cases with real keys through swb's own
    //! input path (`real-keys-drive-up`, `real-keys-drive-steer`, `real-keys-drive-wasd-brake`,
    //! `real-keys-pause-and-quit`): the state (every car's position, heading, speed, lap and the
    //! race time) exactly, in all of them; the canvas as in item 3. `race_frames.rs`
    //! `held_keys_drive_the_car_and_repeats_are_marked` (held `ArrowUp` with repeats drives the
    //! car) and `losing_the_window_focus_releases_the_games_held_keys` (the window's `blur`
    //! releases the held keys, as in Chromium) check the keys in the loop that the GUI runs;
    //! `real_input.rs` `held_keys_are_released_only_by_keyup` the steps.
    //!
    //! Departures: the edges of curves in the canvas (item 3). A fixed key sequence cannot drive
    //! a full lap (the cars end at walls; the state after them is still exact and the same in
    //! three Chromium runs).
    //!
    //! What no test checks: a full lap of driving, a gamepad or touch, and the keys in the GUI
    //! against a real X server (step 6 played them on a private Xvfb: Enter, the arrows, WASD,
    //! Escape and held keys reached the game).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/automation/tests/race_game.rs",
            "the_race_game_matches_chromium_but_the_departures",
        ),
        (
            "crates/engine/tests/race_frames.rs",
            "held_keys_drive_the_car_and_repeats_are_marked",
        ),
        (
            "crates/engine/tests/race_frames.rs",
            "losing_the_window_focus_releases_the_games_held_keys",
        ),
        (
            "crates/automation/tests/real_input.rs",
            "held_keys_are_released_only_by_keyup",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/race-game.json",
        "crates/engine/tests/data/race-game.json",
    ];

    pub(super) const CASES: &[&str] = &[
        "drive-up-arrow",
        "drive-wasd-up",
        "drive-steer-left",
        "drive-steer-right",
        "drive-wasd-steer",
        "drive-brake",
        "drive-reverse",
        "drive-coast",
        "drive-false-start",
        "drive-before-go",
        "drive-a-lap-sequence",
        "race-pause-escape",
        "race-pause-menu",
        "race-fire-keys",
        "real-keys-drive-up",
        "real-keys-drive-steer",
        "real-keys-drive-wasd-brake",
        "real-keys-pause-and-quit",
    ];
}

// ----- Item 5: the GUI -----

mod item5_gui {
    //! Works item 5: in the GUI the game runs and can be played with the keyboard; the canvas is
    //! scaled crisp to the window as in Chromium; swb repaints only the canvas (no layout in a
    //! frame). No frame-rate number (owner); slow frames are acceptable and the interpreter is
    //! not tuned for the game; step 6 measured the frame rate and the CPU for the record.
    //!
    //! The map: the tool runs are step 6's (a private Xvfb, release build, window 1280 x 840):
    //! `swbtools gui-latency super-on-and-off-road --js --trace race-drive --settle 10`: 39.9
    //! frames per second in a race (the `?demo` race alone: 39.4), frame interval median 22 ms,
    //! p90 35 ms, max 96 ms, page render 4 ms median (11 ms max), no style and no layout run in
    //! a frame, 96 % of one core; Chromium (`animation-cpu super-on-and-off-road --js --query
    //! ?demo`): 60 frames per second, 30.5 % (renderer 23 %, GPU 7 %). The main thread is
    //! saturated: of its busy time 77 % is the game's script (the interpreter) and 21 % the
    //! redraw. Every frame is a full raster: the canvas covers 88 % of the page, above the 50 %
    //! rule of ADR 0044 section 18. Screenshots of the title, the countdown, the race, steering
    //! and the pause menu showed the canvas scaled 2.5 times with nearest sampling.
    //!
    //! The tests (`race_frames.rs`, 5 tests, about 30 s, the game's own `requestAnimationFrame`
    //! loop in virtual time, and two generic ones in `script_input.rs`): every frame is asked for and no style or layout runs, and each frame
    //! equals a full render (`race_frames_at_1280_by_800_are_asked_for_and_lay_nothing_out`);
    //! at a window where the canvas covers less than half (2400 x 800) every damage rectangle lies
    //! in the canvas's box (`race_frames_at_a_wide_window_damage_the_canvas_only`); the box of
    //! `#screen` holds only the canvas's own colors, so the scale is nearest (it fails with
    //! `image-rendering: auto`: `the_canvas_is_scaled_with_nearest_sampling`); held keys, the
    //! window's `blur` and `focus` (`set_window_focus_fires_blur_and_focus_once`), and
    //! `KeyboardEvent.repeat`. `damage_oracle.rs` `a_canvas_that_changes` (the damage of a
    //! drawn canvas is its box and the region raster equals a full render). The probe cases
    //! `canvas-css-fit-*` (the game's `fit()` at 9 window sizes: 1200 x 750 at 1280 x 800),
    //! `canvas-css-image-rendering-values`, `canvas-css-render-*` and `canvas-css-scale-*` of
    //! `canvas-2d.json` (item 8's test) compare the scaled canvas with Chromium's.
    //!
    //! Departures: the frame rate (40 against 60 per second) and the CPU (96 % of a core against
    //! 30.5 %; the interpreter, not tuned: owner decision); `image-rendering: auto` scales a
    //! canvas up bilinear where Chromium uses another filter (roadmap backlog, "Canvas 2D"; the
    //! game uses `pixelated`); the 10 points of `PIXEL_DEPARTURES` in `canvas_2d.rs` (the cases
    //! `canvas-css-fit-1920x1080`, `canvas-css-fit-481x301` and
    //! `canvas-css-scale-480x300-to-481x301`): a device pixel whose center lies exactly on the
    //! edge between two source pixels shows the other source pixel in Chromium (its float
    //! rounding), at scales 3.5 and 481/480; not at the game's 2.5 at 1280 x 800 or 1280 x 900.
    //!
    //! What no test checks: any of the fps and CPU numbers (no Rust test runs the GUI or a wall
    //! clock; the numbers are step 6's runs), the winit key path (the GUI drops winit's synthetic
    //! key presses after a focus change; no test covers it: backlog), and the feel of the game on
    //! the owner's compositor (the owner plays at the end of M18).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/race_frames.rs",
            "race_frames_at_1280_by_800_are_asked_for_and_lay_nothing_out",
        ),
        (
            "crates/engine/tests/race_frames.rs",
            "race_frames_at_a_wide_window_damage_the_canvas_only",
        ),
        (
            "crates/engine/tests/race_frames.rs",
            "held_keys_drive_the_car_and_repeats_are_marked",
        ),
        (
            "crates/engine/tests/race_frames.rs",
            "losing_the_window_focus_releases_the_games_held_keys",
        ),
        (
            "crates/engine/tests/script_input.rs",
            "set_window_focus_fires_blur_and_focus_once",
        ),
        (
            "crates/engine/tests/race_frames.rs",
            "the_canvas_is_scaled_with_nearest_sampling",
        ),
        (
            "crates/engine/tests/script_input.rs",
            "a_repeat_of_a_held_key_has_repeat_true",
        ),
        (
            "crates/engine/tests/damage_oracle.rs",
            "a_canvas_that_changes",
        ),
        (
            "crates/engine/tests/canvas_2d.rs",
            "canvas_2d_probe_cases_match_chromium_but_the_departures",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/swbtools/gui_latency.py",
        "tools/traces/race-drive.json",
    ];

    /// The cases of `canvas-2d.json` that compare the scaled canvas (they are also item 8's).
    pub(super) const CSS_CASES: &[&str] = &[
        "canvas-css-fit-1280x800",
        "canvas-css-fit-1280x900",
        "canvas-css-fit-1000x600",
        "canvas-css-fit-700x500",
        "canvas-css-fit-1920x1080",
        "canvas-css-fit-800x600",
        "canvas-css-fit-481x301",
        "canvas-css-fit-960x600",
        "canvas-css-fit-500x700",
        "canvas-css-image-rendering-values",
        "canvas-css-render-2x2-to-6x6-pixelated",
        "canvas-css-render-2x2-to-6x6-crisp-edges",
        "canvas-css-scale-480x300-to-1200x750",
        "canvas-css-scale-480x300-to-960x600",
    ];
}

// ----- Item 6: the pixel font -----

mod item6_pixel_font {
    //! Works item 6: the pixel font in canvas text, loaded through `document.fonts.load` as the
    //! game asks.
    //!
    //! The map: `canvas_2d.rs` `canvas_2d_probe_cases_match_chromium_but_the_departures` runs the
    //! 8 cases of [`CANVAS_CASES`] against Chromium's answers: the loading states of an
    //! `@font-face` (the fallback until `document.fonts.load` resolves; `check` false before and
    //! true after; `status`; `ready`), the forms of `load` and `check`, the `font` strings and
    //! their serialization, Press Start 2P at 8, 16, 24 and 32 px with `textBaseline = 'top'`
    //! (crisp 1-bit glyphs, byte for byte, as rows of pixels), the alignments and baselines
    //! at fractional positions, the fill state and edge cases of text, and the fallback fonts.
    //! `canvas_text.rs` (a missing font file rejects `load` and the status follows; `ready`
    //! resolves when the loading ends and text starts a load; one `ready` promise per load
    //! cycle). `race_game.rs` runs the game's boot, which waits for
    //! `document.fonts.load('8px "Press Start 2P"')` (or 2.5 s), and the HUD, the menus and the
    //! records in the pixel font; the cases of [`GAME_CASES`] are the ones with the most text.
    //! The pixel font at whole-pixel positions and `document.fonts` (`load`, `check`, `ready`,
    //! `status`) equal Chromium's byte for byte (step 4); the game's title screen text is in the
    //! canvas hashes of the game cases.
    //!
    //! Departures: the system fonts (the fallbacks of `text-fallback-fonts` and
    //! `font-loading-states` `drawn_before_load`, the fallback before the load: Chromium hints
    //! them and its `top` baseline of the sans and serif families is 1 or 2 px higher; roadmap
    //! backlog, "Canvas 2D"); glyph coverage one level off in some pixels at fractional
    //! positions (`text-align-baseline-positions` at x 10.25 to 10.75 and `center_frac`,
    //! `text-fill-state-and-edge-cases` `translate_frac` and under a `maxWidth` compression,
    //! `maxwidth_narrow`: swb rounds the half coverage to 127, `FreeType` to 128);
    //! `text-fill-state-and-edge-cases` `measure` (`measureText` is not in M18).
    //! (`document.fonts` had no events and no `FontFace` constructor, and had `length` and
    //! `fonts[i]`; M26 step 4 gave it Chromium's members.)
    //!
    //! What no test checks: text with a font that fails to load in the game's own flow (the game
    //! waits 2.5 s then), other web fonts than Press Start 2P in canvas text beyond the web-font
    //! tests of `web_fonts.rs`, and `measureText` (not in M18; M19).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/canvas_2d.rs",
            "canvas_2d_probe_cases_match_chromium_but_the_departures",
        ),
        (
            "crates/engine/tests/canvas_text.rs",
            "a_missing_font_file_rejects_load_and_the_status_follows",
        ),
        (
            "crates/engine/tests/canvas_text.rs",
            "ready_resolves_when_the_loading_ends_and_text_starts_a_load",
        ),
        (
            "crates/engine/tests/canvas_text.rs",
            "ready_is_one_promise_per_load_cycle",
        ),
        (
            "crates/automation/tests/race_game.rs",
            "the_race_game_matches_chromium_but_the_departures",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/canvas-2d.json",
        "crates/engine/tests/data/canvas-2d.json",
        "fixtures/js/super-on-and-off-road/OFL.txt",
    ];

    /// The cases of `canvas-2d.json` for the font (not in item 8's list).
    pub(super) const CANVAS_CASES: &[&str] = &[
        "font-loading-states",
        "font-api-load-check-forms",
        "font-property-values",
        "text-pixel-font-sizes",
        "text-pixel-font-exact-rows",
        "text-align-baseline-positions",
        "text-fill-state-and-edge-cases",
        "text-fallback-fonts",
    ];

    /// The cases of `race-game.json` with the most text.
    pub(super) const GAME_CASES: &[&str] = &[
        "boot-before-frames",
        "title-frames",
        "title-frames-page-pixels",
        "menu-driver-rename",
        "menu-high-scores",
        "records-screen-query",
        "race-page-pixels",
        "demo-frames",
        "fps-overlay",
    ];
}

// ----- Item 7: JavaScript off -----

mod item7_javascript_off {
    //! Works item 7: with JavaScript off the page renders as in Chromium (the black canvas).
    //!
    //! The map: the committed fixture `fixtures/pages/super-on-and-off-road` (the page's HTML, its
    //! style sheet and the font; the scripts are not fetched with JavaScript off). Tool run, step
    //! 7a (`just compare --all`, equal to M17 step 4a for the 11 targets): `super-on-and-off-road`
    //! geometry 1.0000, size 1.0000, relative 1.0000, pixels 1.0000, missing 0, extra 0. The
    //! ratchet is the row `super-on-and-off-road` of `fixtures/scores.json` (all four 1.0),
    //! checked by `fixture_scores.rs` `fixture_geometry_scores_do_not_regress` and by
    //! [`super::guards::the_game_fixture_is_ratcheted_at_one`] (the row is not lowered). New in
    //! this step: `fixture_scores.rs` `the_racing_game_without_javascript_is_chromiums_screenshot`
    //! renders the fixture at 1280 x 800 and compares every pixel with Chromium's screenshot
    //! (`reference/screenshot.png`; no channel differs by more than 2): the black canvas.
    //! `javascript_setting.rs` `canvas_is_replaced_and_paints_nothing_with_javascript_on` is a
    //! test with scripts on (a canvas without a draw is replaced content and paints nothing); it
    //! is here for the canvas element's box, not for the black canvas of this item.
    //!
    //! What no test checks: the page without fonts or with a user style sheet, a window other
    //! than 1280 x 800 with JavaScript off, and the `<noscript>` of the page (the page has none).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/fixture_scores.rs",
            "fixture_geometry_scores_do_not_regress",
        ),
        (
            "crates/engine/tests/fixture_scores.rs",
            "the_racing_game_without_javascript_is_chromiums_screenshot",
        ),
        (
            "crates/engine/tests/javascript_setting.rs",
            "canvas_is_replaced_and_paints_nothing_with_javascript_on",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "fixtures/scores.json",
        "fixtures/pages/super-on-and-off-road/fixture.json",
        "fixtures/pages/super-on-and-off-road/reference/boxes.json",
        "fixtures/pages/super-on-and-off-road/reference/screenshot.png",
    ];
}

// ----- Item 8: Canvas 2D beyond the game -----

mod item8_canvas_2d {
    //! Works item 8: Canvas 2D beyond the game, as far as the probe cases of step 1 cover it, as
    //! in Chromium.
    //!
    //! The map: `canvas_2d.rs` `canvas_2d_probe_cases_match_chromium_but_the_departures` runs the
    //! 108 cases of `tools/probes/canvas-2d.json` (the 8 font cases are item 6's list, the other
    //! 100 are [`CASES`]) against Chromium's answers (`data/canvas-2d.json`, three equal runs),
    //! key by key: `fillRect` and `clearRect` (whole, fractional, negative, degenerate,
    //! outside), `fillStyle` parsing and serialization, `globalAlpha`, the 26 composite operations
    //! (8 x 8 tables of exact bytes for fills, `drawImage`, `drawImage` at alpha and
    //! `putImageData`), `drawImage` (3, 5 and 9 arguments, smoothing, quality, fractional
    //! destinations, transforms, errors, the origin-clean flag), `getImageData`, `putImageData`,
    //! `createImageData` (the premultiplied round trip for every alpha), paths (`rect`,
    //! `arc`, `ellipse`, lines, `clip`), `save` and `restore`, transforms, linear and radial
    //! gradients (with Chromium's ordered dither, `gradient-dither-*`), the canvas element
    //! (`width` and `height`, `getContext`, the CSS scaling with `image-rendering`), and the
    //! errors. `canvas_taint.rs` (the origin-clean flag: redirects, sandboxed frames, `srcset`,
    //! `picture`, `data:`), `canvas_text.rs` (`toDataURL`, `stroke` stubs, the `font` attribute).
    //! Unit tests in `swb-canvas` (the composite tables, coverage, paths, clips, images, text, the
    //! PNG, the limits). Step 4's run: 88 of the 106 cases of then equal in full; step 5 added
    //! the 2 `gradient-dither-*` cases and made every gradient key exact. The others are listed
    //! departures by key (a listed departure that is equal fails the test).
    //!
    //! Departures (ADR 0051 "Departures", roadmap backlog, "Canvas 2D"): the system fonts of the
    //! text cases (not item 8's own list: item 6); small circles (up to 81 levels of alpha at edge
    //! pixels: Chromium's polygons are squarer); rotated fills and images (Chromium supersamples,
    //! swb uses the exact area); one cell of `color-dodge`; `globalAlpha` on images (one level off
    //! in some cells); `image-rendering: auto` for a scale up; `createPattern`, `Path2D`,
    //! `roundRect`, strokes and `measureText` do not exist (`stroke` and `strokeText` draw nothing:
    //! stubs); `toDataURL` gives PNG for every type; the system colour `Highlight`.
    //!
    //! What no test checks: Chromium's behaviour beyond the 108 cases, curves of the second and
    //! third degree (no probe data), and the operations other than `source-over` with partial
    //! coverage (not measured).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/canvas_2d.rs",
            "canvas_2d_probe_cases_match_chromium_but_the_departures",
        ),
        (
            "crates/engine/tests/canvas_text.rs",
            "to_data_url_gives_a_png_and_data_comma_for_an_empty_canvas",
        ),
        (
            "crates/engine/tests/canvas_text.rs",
            // Renamed in M19 step 2 (`stroke` draws since then) and in M26 step 7
            // (`strokeText` too).
            "stroke_text_and_stroke_draw",
        ),
        (
            "crates/engine/tests/canvas_text.rs",
            "the_font_attribute_follows_the_element_and_keeps_its_value_when_invalid",
        ),
        (
            "crates/engine/tests/canvas_taint.rs",
            "a_redirect_to_another_origin_taints_and_a_same_origin_image_does_not",
        ),
        (
            "crates/engine/tests/canvas_taint.rs",
            "a_sandboxed_frame_has_an_opaque_origin_and_is_tainted_by_its_own_site",
        ),
        (
            "crates/canvas/src/tests.rs",
            "a_rectangle_with_a_nan_edge_covers_nothing",
        ),
        (
            "crates/canvas/src/tests.rs",
            "save_restore_and_the_size_reset",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/canvas-2d.json",
        "crates/engine/tests/data/canvas-2d.json",
    ];

    /// The cases of `canvas-2d.json` that belong to this item (the others are item 6's).
    pub(super) const CASES: &[&str] = &[
        "fillrect-whole",
        "fillrect-fractional",
        "fillrect-fractional-opaque-on-white",
        "fillrect-negative-and-degenerate",
        "fillrect-outside",
        "clearrect",
        "clearrect-state",
        "fillstyle-parse-and-serialize",
        "fillstyle-current-color-uses-canvas-color",
        "fillstyle-alpha-serialization",
        "fillstyle-non-strings",
        "fillstyle-keeps-old-on-invalid-and-default",
        "globalalpha-set-and-fill",
        "globalalpha-with-translucent-fill-and-white",
        "globalalpha-on-transparent-destination",
        "composite-source-over",
        "composite-source-in",
        "composite-source-out",
        "composite-source-atop",
        "composite-destination-over",
        "composite-destination-in",
        "composite-destination-out",
        "composite-destination-atop",
        "composite-lighter",
        "composite-copy",
        "composite-xor",
        "composite-multiply",
        "composite-screen",
        "composite-overlay",
        "composite-darken",
        "composite-lighten",
        "composite-color-dodge",
        "composite-color-burn",
        "composite-hard-light",
        "composite-soft-light",
        "composite-difference",
        "composite-exclusion",
        "composite-hue",
        "composite-saturation",
        "composite-color",
        "composite-luminosity",
        "composite-names-and-invalid",
        "composite-fillrect-translucent-on-gradient-bg",
        "composite-clip-and-restrict-to-source-area",
        "drawimage-canvas-3-5-9-args",
        "drawimage-smoothing-scales",
        "drawimage-smoothing-opaque-source",
        "drawimage-fractional-destination",
        "drawimage-smoothing-quality",
        "drawimage-smoothing-state-property",
        "drawimage-alpha-and-composite",
        "drawimage-large-layers-like-the-game",
        "drawimage-image-element",
        "drawimage-self-and-overlap",
        "drawimage-errors",
        "drawimage-transforms",
        "drawimage-negative-and-edge-scales-nosmooth",
        "imagedata-premultiplied-roundtrip-by-alpha",
        "imagedata-put-and-get-forms",
        "imagedata-get-forms-and-errors",
        "imagedata-create-forms-and-errors",
        "imagedata-put-get-translucent-grid",
        "path-rect-fill",
        "path-lines-and-close",
        "path-arc",
        "path-ellipse",
        "path-clip",
        "state-save-restore",
        "transform-fill-rect",
        "transform-get-and-matrix-values",
        "gradient-linear-rows",
        "gradient-linear-directions-and-transform",
        "gradient-radial",
        "gradient-errors-and-api",
        "gradient-radial-errors",
        "canvas-element-width-height",
        "canvas-getcontext",
        "canvas-css-fit-1280x800",
        "canvas-css-fit-1280x900",
        "canvas-css-fit-1000x600",
        "canvas-css-fit-700x500",
        "canvas-css-fit-1920x1080",
        "canvas-css-fit-800x600",
        "canvas-css-fit-481x301",
        "canvas-css-fit-960x600",
        "canvas-css-fit-500x700",
        "canvas-css-image-rendering-values",
        "canvas-css-render-2x2-to-6x6-auto",
        "canvas-css-render-2x2-to-6x6-pixelated",
        "canvas-css-render-2x2-to-6x6-crisp-edges",
        "canvas-css-render-2x2-to-6x6-pixelated-then-crisp",
        "canvas-css-scale-480x300-to-1200x750",
        "canvas-css-scale-480x300-to-960x600",
        "canvas-css-scale-480x300-to-700x437",
        "canvas-css-scale-480x300-to-481x301",
        "canvas-css-scale-16x16-to-40x40",
        "canvas-css-scale-16x16-to-24x24",
        "drawimage-taint",
        "gradient-dither-opaque",
        "gradient-dither-alpha-on-black",
    ];
}

// ----- Item 9: hostile pages, the other targets, no script error -----

mod item9_hostile {
    //! Works item 9: hostile canvas pages (huge canvases, millions of draws, huge `getImageData`,
    //! `NaN` and infinite arguments, deep `save` stacks, a canvas drawn into itself) do not crash
    //! or hang swb; the other targets keep their scores with JavaScript on and off (their scripts
    //! now find a 2D context); no script error that Chromium does not have.
    //!
    //! The map: the 28 hostile cases of steps 2a to 4 in `tools/swbtools/hostile_cases/canvas.py`
    //! ([`HOSTILE`]; `just hostile`; the older `canvas-huge-sizes-js-on` is in `inline_svg.py`).
    //! Step 7a (the whole default set, release build, 712 cases, 925.6 s): all 29 canvas cases
    //! ok (0.05 s to 5.07 s; the slowest `canvas-big-redrawn` 5.07 s, 237 MiB; the largest
    //! memory 390 MiB for `canvas-rotated-fill-loop`); the set's other results: 677 ok, the known
    //! failure `nest-div-100000`, 33 skipped (media only), and `color-mix-200000-distinct-colors`
    //! at 1,035 MiB over its limit of 1,024 (not a canvas case; the same code as at the end of M17,
    //! d50b6a1, gives 1,033 MiB today against 1,022 MiB then: the machine changed; the
    //! orchestrator raised the case's limit to 1,100 MiB). What each case compares with Chromium:
    //! nothing (the cases check that swb does not crash, hang or grow; Chromium has other limits).
    //! [`HOSTILE_KINDS`] names the cases of each kind of item 9. The limits are constants with unit
    //! tests (`limits_leave_canvases_without_a_bitmap`, `draws_count_their_work_and_stop_at_the_budget`,
    //! `huge_rotated_fills_stay_in_bounds`, `a_huge_text_and_a_huge_size_end_within_the_budget`,
    //! `a_one_pixel_source_scaled_to_a_huge_destination_is_bounded_by_the_bitmap`,
    //! `an_arc_with_a_non_finite_point_adds_nothing`, `blank_pngs_stop_at_the_work_budget_and_the_size_limits`
    //! and the memory budget of edge lists).
    //!
    //! The other targets (step 7a, against the M17 end `out/m17-s4a/`): JavaScript off (`just
    //! compare --all`): all 11 rows equal to M17 to 4 digits. JavaScript on (`swbtools compare
    //! --js --all`): equal in every row but `js-ars-technica` pixels 0.9990 or 0.9980 with one
    //! extra box (four runs of the same build: 0.9990, 0.9980, 0.9990, 0.9980); the page's A/B
    //! headline test picks its variant with `Math.random()`, which swb seeds at random per run
    //! (the variant is random per load in both browsers), so it is not a
    //! change of M18; `js-super-on-and-off-road` geometry, size and relative 1.0000, pixels 0.5145
    //! (item 1). With media (`swb --features media`): `js-videojs` 0.9986 and `js-videojs-player`
    //! 0.9987 pixels, geometry 0.9300 and 0.9300, as in M17. `fixture_scores.rs` is the ratchet of
    //! the JS-off rows.
    //!
    //! No script error: `race_game.rs` counts a console error of the game's page as a difference
    //! in every case (`add_console_errors` of `common/game_probe.rs`, since M19); the Ars Technica AWS WAF fingerprint (`challenge.js`: a 2D context, `rect`,
    //! `isPointInPath`, text, `toDataURL`, `stroke`) runs without an error
    //! ([`super::guards::the_waf_script_of_ars_technica_has_no_canvas_gap_error`]:
    //! `CANVAS_GAP_ERRORS` is empty; `ars_technica.rs` `ars_technica_works_with_javascript_on`,
    //! which needs the local fixture `fixtures/js/ars-technica`, not committed: without it the
    //! test returns early; with it, it ran in every full check of M18 in main);
    //! `osm_gaps.rs` has the OpenStreetMap canvas probe (a listed departure: `measureText`, M19).
    //!
    //! Departures and open: swb's console on the other targets with JavaScript on was not
    //! compared with Chromium's or with M17's (the tools record no console for Chromium); in 7a
    //! `swb.log` of `js-craigslist-search` has four `svs-boot-injectJs-error` lines, with no
    //! M17 log to compare, and `js-super-on-and-off-road` logs one swb warning, "an animation
    //! frame callback: terminated: the time limit was exceeded" (the virtual-time problem of item
    //! 1); no test of this file checks them.
    //!
    //! What no test checks: Chromium's console of the other targets, the hostile set with the
    //! media build, and a canvas that is drawn into itself with a transform and a clip (the
    //! cases draw whole images; the probe case `drawimage-self-and-overlap` of item 8 compares
    //! the result with Chromium's).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/canvas/src/tests.rs",
            "limits_leave_canvases_without_a_bitmap",
        ),
        (
            "crates/canvas/src/tests.rs",
            "huge_rotated_fills_stay_in_bounds",
        ),
        (
            "crates/canvas/src/image/tests.rs",
            "draws_count_their_work_and_stop_at_the_budget",
        ),
        (
            "crates/canvas/src/image/tests.rs",
            "a_one_pixel_source_scaled_to_a_huge_destination_is_bounded_by_the_bitmap",
        ),
        (
            "crates/canvas/src/text/tests.rs",
            "a_huge_text_and_a_huge_size_end_within_the_budget",
        ),
        (
            "crates/canvas/src/path.rs",
            "an_arc_with_a_non_finite_point_adds_nothing",
        ),
        (
            "crates/canvas/src/paths/tests.rs",
            "the_edge_list_is_charged_to_the_memory_budget_and_given_back",
        ),
        (
            "crates/automation/tests/ars_technica.rs",
            "ars_technica_works_with_javascript_on",
        ),
        (
            "crates/engine/tests/fixture_scores.rs",
            "fixture_geometry_scores_do_not_regress",
        ),
        (
            "crates/automation/tests/race_game.rs",
            "the_race_game_matches_chromium_but_the_departures",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/swbtools/hostile_cases/canvas.py",
        "tools/swbtools/hostile_cases/inline_svg.py",
        "crates/automation/tests/osm_gaps.rs",
    ];

    /// The hostile canvas cases (the functions in `hostile_cases/canvas.py`).
    pub(super) const HOSTILE: &[&str] = &[
        "canvas_huge",
        "canvas_many",
        "canvas_huge_get_image_data",
        "canvas_million_fill_rects",
        "canvas_deep_save_stack",
        "canvas_nan_and_infinite_arguments",
        "canvas_width_in_a_loop",
        "canvas_copy_loop",
        "canvas_rotated_fill_loop",
        "canvas_overflowing_transform",
        "canvas_big_redrawn",
        "canvas_draw_image_one_pixel_scaled",
        "canvas_draw_image_into_itself",
        "canvas_draw_image_big_into_itself",
        "canvas_draw_image_bad_rectangles",
        "canvas_draw_image_tainting_image",
        "canvas_path_million_segments",
        "canvas_path_huge_arcs",
        "canvas_clip_nested_deep",
        "canvas_clip_in_a_loop",
        "canvas_gradients_many_stops",
        "canvas_gradients_many_large",
        "canvas_gradients_bad_numbers",
        "canvas_text_megabyte",
        "canvas_text_huge_font",
        "canvas_text_many_fonts",
        "canvas_fonts_load_in_a_loop",
        "canvas_to_data_url_huge",
    ];

    /// The kinds of item 9 and their cases (a case may serve several kinds).
    pub(super) const HOSTILE_KINDS: &[(&str, &[&str])] = &[
        (
            "huge canvases",
            &["canvas_huge", "canvas_many", "canvas_width_in_a_loop"],
        ),
        (
            "millions of draws",
            &[
                "canvas_million_fill_rects",
                "canvas_copy_loop",
                "canvas_rotated_fill_loop",
                "canvas_big_redrawn",
                "canvas_clip_in_a_loop",
                "canvas_path_million_segments",
                "canvas_gradients_many_large",
            ],
        ),
        (
            "huge getImageData",
            &["canvas_huge_get_image_data", "canvas_to_data_url_huge"],
        ),
        (
            "NaN and infinite arguments",
            &[
                "canvas_nan_and_infinite_arguments",
                "canvas_overflowing_transform",
                "canvas_draw_image_bad_rectangles",
                "canvas_gradients_bad_numbers",
                "canvas_path_huge_arcs",
            ],
        ),
        (
            "deep save stacks",
            &["canvas_deep_save_stack", "canvas_clip_nested_deep"],
        ),
        (
            "a canvas drawn into itself",
            &[
                "canvas_draw_image_into_itself",
                "canvas_draw_image_big_into_itself",
            ],
        ),
    ];
}

// ----- The guards -----

mod guards {
    //! The guards of the file (the module docs of the file).

    use serde_json::Value;

    use super::{
        Named, item1_loading_and_title as i1, item2_menus as i2, item3_race as i3,
        item4_driving as i4, item5_gui as i5, item6_pixel_font as i6, item7_javascript_off as i7,
        item8_canvas_2d as i8, item9_hostile as i9,
    };
    use crate::common::exit_guards::{check_probe_cases, defines, hostile_functions, read};
    use crate::common::repo_root;

    /// The tests and files of every map.
    fn all() -> Vec<(&'static str, &'static [Named], &'static [&'static str])> {
        vec![
            ("item 1", i1::TESTS, i1::FILES),
            ("item 2", i2::TESTS, i2::FILES),
            ("item 3", i3::TESTS, i3::FILES),
            ("item 4", i4::TESTS, i4::FILES),
            ("item 5", i5::TESTS, i5::FILES),
            ("item 6", i6::TESTS, i6::FILES),
            ("item 7", i7::TESTS, i7::FILES),
            ("item 8", i8::TESTS, i8::FILES),
            ("item 9", i9::TESTS, i9::FILES),
        ]
    }

    /// Each test that a map names is defined in its file as a test that runs, and each file
    /// exists.
    #[test]
    fn every_test_of_the_maps_exists() {
        let mut problems = Vec::new();
        for (item, tests, files) in all() {
            for (file, name) in tests {
                match std::fs::read_to_string(repo_root().join(file)) {
                    Ok(source) if defines(file, &source, name, false) => {}
                    Ok(_) => problems.push(format!("{item}: {file} has no test {name}")),
                    Err(e) => problems.push(format!("{item}: {file}: {e}")),
                }
            }
            for file in files {
                if !repo_root().join(file).is_file() {
                    problems.push(format!("{item}: the file {file} is missing"));
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The ignored release test of item 3 is a `#[test]` with `#[ignore]` (`just check` does not
    /// run it; the map of item 3 has its run), and the cases that it runs are the `EXCLUDED` cases
    /// of `race_game.rs`, no more and no fewer, all in item 3's list.
    #[test]
    fn the_ignored_release_test_is_ignored_and_covers_the_slow_cases() {
        for (file, name) in i3::IGNORED {
            let source = read(file);
            assert!(
                defines(file, &source, name, true),
                "{file} has no ignored test {name}"
            );
        }
        let source = read("crates/automation/tests/race_game.rs");
        let excluded = source
            .split("const EXCLUDED")
            .nth(1)
            .and_then(|s| s.split("];").next())
            .expect("race_game.rs has EXCLUDED");
        for slow in i3::SLOW {
            assert!(
                excluded.contains(&format!("\"{slow}\"")),
                "{slow} is not in EXCLUDED"
            );
            assert!(i3::CASES.contains(slow), "{slow} is not in item 3's list");
        }
        // An entry is a tuple whose first field is the case's name: a `(` followed by a string,
        // whether rustfmt wrote the entry on one line or on several.
        let entries = excluded
            .match_indices('(')
            .filter(|(at, _)| excluded[at + 1..].trim_start().starts_with('"'))
            .count();
        assert_eq!(
            entries,
            i3::SLOW.len(),
            "EXCLUDED changed: update item 3's SLOW"
        );
    }

    /// Every case of `race-game.json` has Chromium's answer with rows and belongs to one of the
    /// items 1 to 4 and 6 (a case in two items is allowed); the test of `race_game.rs` runs each
    /// of them (the slow two in the ignored test).
    #[test]
    fn every_game_case_has_an_answer_and_an_item() {
        let problems = check_probe_cases(
            "tools/probes/race-game.json",
            "crates/engine/tests/data/race-game.json",
            54,
            &[
                ("item 1", i1::CASES),
                ("item 2", i2::CASES),
                ("item 3", i3::CASES),
                ("item 4", i4::CASES),
                ("item 6", i6::GAME_CASES),
            ],
        );
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// Every case of `canvas-2d.json` has Chromium's answer and belongs to item 8 or item 6
    /// (the font cases); the lists of the two items do not overlap; item 5's list of scaling
    /// cases is made of cases of item 8.
    #[test]
    fn every_canvas_case_has_an_answer_and_an_item() {
        let problems = check_probe_cases(
            "tools/probes/canvas-2d.json",
            "crates/engine/tests/data/canvas-2d.json",
            108,
            &[
                ("item 8", i8::CASES),
                ("item 6", i6::CANVAS_CASES),
                ("item 5", i5::CSS_CASES),
            ],
        );
        assert!(problems.is_empty(), "{}", problems.join("\n"));
        for name in i6::CANVAS_CASES {
            assert!(
                !i8::CASES.contains(name),
                "{name} is in the lists of items 6 and 8"
            );
        }
        for name in i5::CSS_CASES {
            assert!(
                i8::CASES.contains(name),
                "{name} of item 5 is not in item 8's list"
            );
        }
        assert_eq!(i8::CASES.len() + i6::CANVAS_CASES.len(), 108);
    }

    /// The 28 hostile canvas cases of item 9 are the cases of `hostile_cases/canvas.py`, no more
    /// and no fewer (a helper does not start with `canvas_`), each function has its decorator,
    /// and each kind that item 9 names has cases that exist.
    #[test]
    fn the_hostile_canvas_cases_are_in_the_set() {
        let (mut cases, decorators) =
            hostile_functions("tools/swbtools/hostile_cases/canvas.py", "canvas_");
        // M19 step 2 added the stroke cases (`canvas_stroke_*`, ADR 0052) to
        // the module; they are not item 9's.
        let strokes = cases
            .iter()
            .filter(|c| c.starts_with("canvas_stroke_"))
            .count();
        cases.retain(|c| !c.starts_with("canvas_stroke_"));
        let decorators = decorators - strokes;
        let mut expected = i9::HOSTILE.to_vec();
        expected.sort_unstable();
        assert_eq!(
            cases, expected,
            "the cases of canvas.py and of item 9 differ"
        );
        assert_eq!(
            decorators,
            cases.len(),
            "a case has no decorator or a helper has one"
        );
        assert_eq!(cases.len(), 28);
        // The five kinds of works item 9 (a canvas drawn into itself included), plus the rest.
        assert_eq!(i9::HOSTILE_KINDS.len(), 6);
        for (kind, names) in i9::HOSTILE_KINDS {
            assert!(!names.is_empty(), "the kind {kind} has no case");
            for name in *names {
                assert!(
                    i9::HOSTILE.contains(name),
                    "{kind}: {name} is no hostile canvas case"
                );
            }
        }
        // The case of an older module that item 9 names in its map.
        let (old, _) = hostile_functions("tools/swbtools/hostile_cases/inline_svg.py", "canvas_");
        assert_eq!(old, ["canvas_huge_sizes_js_on"]);
    }

    /// `CANVAS_GAP_ERRORS` of `ars_technica.rs` is empty: the AWS WAF fingerprint of the page
    /// runs without a console error (works item 9; the change of plan of step 2a).
    #[test]
    fn the_waf_script_of_ars_technica_has_no_canvas_gap_error() {
        let source = read("crates/automation/tests/ars_technica.rs");
        let line = source
            .lines()
            .find(|l| l.starts_with("const CANVAS_GAP_ERRORS"))
            .expect("ars_technica.rs has CANVAS_GAP_ERRORS");
        assert_eq!(
            line.trim(),
            "const CANVAS_GAP_ERRORS: &[&str] = &[];",
            "a canvas gap error is listed again"
        );
        assert!(
            source.contains("assert_eq!(console_errors(&page), CANVAS_GAP_ERRORS);"),
            "the test no longer compares the console errors with the list"
        );
    }

    /// The row of the game in `fixtures/scores.json` is 1.0 in all four scores (works item 7: the
    /// black canvas of the JS-off page equals Chromium's); the ratchet must not be lowered.
    #[test]
    fn the_game_fixture_is_ratcheted_at_one() {
        let scores: Value = serde_json::from_str(&read("fixtures/scores.json")).unwrap();
        let row = &scores["super-on-and-off-road"];
        for key in ["geometry", "pixels", "relative", "size"] {
            assert_eq!(row[key].as_f64(), Some(1.0), "{key} of the game's row");
        }
    }
}
