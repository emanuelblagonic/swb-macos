//! M17 step 4b, the exit test (ADR 0049 "Implementation notes (M17 step 4b)"): each of the 8
//! works items of M17 (`docs/milestone-records.md`, "M17 plan": the clock at senko.net/clock)
//! against its tests, one module per item. A module starts with the map: the tests, the probe cases
//! and answer files, the tool runs (with the step that ran them and the numbers) and the hostile
//! cases that check the item, what each compares with Chromium, and what no test checks. The
//! pattern is `crates/automation/tests/m16_exit.rs` (M16).
//!
//! The exit test lives in `swb-engine` because the clock's tests (`smil.rs`,
//! `svg_text_dash.rs`, `clock_frames.rs`) do. The file reads the repository's files only: the
//! sources, the probe files and the answers. It needs no fixture that is local (the clock's JS
//! fixture `fixtures/js/senko-clock` is committed), no Chromium and no network. Items 5 and 8
//! also have real-time runs of the release binary (the GUI CPU, the hostile set), so their
//! modules name the runs and the numbers.
//!
//! The tests of this file close three gaps that the maps found:
//!
//! - [`guards::every_test_of_the_maps_exists`]: each test and file that a map names exists (a
//!   renamed test would leave a map that points at nothing).
//! - [`guards::every_probe_case_of_the_clock_has_an_answer_and_an_item`]: the 44 cases of
//!   `tools/probes/smil-clock.json` each have Chromium's answer in
//!   `crates/engine/tests/data/smil-clock.json` and belong to at least one of the items 1 to 4
//!   (the lists in the modules). The comparison itself is `smil.rs`
//!   `smil_clock_probe_cases_match_chromium`.
//! - [`guards::the_hostile_smil_cases_are_in_the_set`] and
//!   [`guards::every_entry_of_the_step_1_hostile_list_is_mapped`]: the 19 hostile SMIL cases of
//!   item 8 are the cases of `hostile_cases/smil.py`, no more and no fewer, and each entry of the
//!   step 1 list (`docs/milestone-records.md`, M17 "Step 1 results", "Hostile cases for step 4")
//!   names its cases or says why it has none.
//!
//! The deterministic part of item 5 that step 4a could not measure (the next frame, the layout,
//! the damage box) is `clock_frames.rs`
//! `clock_frames_are_requested_lay_out_nothing_and_damage_the_clock_only`. The scores of the other
//! targets (item 8) are run by the tools; the numbers are in the ADR notes of step 4b.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

/// A test that a map names: the file and the function.
type Named = (&'static str, &'static str);

// ----- Item 1: the first view -----

mod item1_first_view {
    //! Works item 1: the first view with JavaScript on at fixed times (`--now`, the same clock in
    //! Chromium; 12 times of day and of the year): every ring, arc, tick, marker and label of
    //! the clock at Chromium's place, pixels and geometry at the level of the other targets.
    //!
    //! The map: `smil.rs` `smil_clock_probe_cases_match_chromium` runs the 12 cases
    //! `first-view-*` of `tools/probes/smil-clock.json` (equinox, solstice noon, 00:30 in
    //! winter, the capture time, a leap day, the day of the change of the summer time, the
    //! new year at 0 s and 1 s, just after midnight, the last second of a day, a month end,
    //! the hour of the sunrise) with `earth-clock.js` and a fixed clock and the time zone
    //! `Europe/Zagreb`, against Chromium's answers (`data/smil-clock.json`, three equal
    //! runs): the dash offsets, the matrices of the markers, the boxes of the lines and
    //! labels within 1.05 px, the `ink` within 1.5 % and its box within 1 px, the pixel
    //! points within 64 per channel. The pieces: the text (`svg_text_dash.rs`: the cases of
    //! `svg-text.json`, 55, and `svg-dash.json`, 96, ADR 0050), the layout of the label
    //! (`crates/layout/src/svg/tests.rs`) and the glyph outlines
    //! (`crates/text/tests/bundled.rs`). Tool run, step 4a: `swbtools compare --js
    //! senko-clock` geometry 1.0000, size 1.0000, pixels 0.9996 (two runs; the two
    //! screenshots are some tens of ms apart in page time; before step 3: 0.9965).
    //!
    //! Departures: five pixel points on the edges of the glyphs of the labels TK and SF
    //! (`PIXEL_DEPARTURES` of `smil.rs`: unhinted outlines, ADR 0050); the clock's `ink` is 1.0 %
    //! to 1.3 % above Chromium's (swb's strokes of circles have 2 % to 4 % more ink each:
    //! roadmap backlog, "SVG"); the dashes of a circle end up to 0.2 px before
    //! Chromium's (its circle is 0.1 % shorter).
    //!
    //! What no test checks: a time zone other than `Europe/Zagreb` in a test (the answers
    //! assume it; step 3b ran `smil-clock.json` also with `TZ=UTC`), a month other than the
    //! 12 times, and the clock with the system's own time (the JS-on score is taken at two
    //! screenshots, so it stays below 1 by the motion between them).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/smil.rs",
            "smil_clock_probe_cases_match_chromium",
        ),
        (
            "crates/engine/tests/svg_text_dash.rs",
            "svg_text_probe_cases_match_chromium",
        ),
        (
            "crates/engine/tests/svg_text_dash.rs",
            "svg_dash_probe_cases_match_chromium",
        ),
        (
            "crates/layout/src/svg/tests.rs",
            "text_anchor_moves_the_chunk_by_its_advance",
        ),
        (
            "crates/layout/src/svg/tests.rs",
            "dominant_baseline_moves_the_baseline_down",
        ),
        (
            "crates/layout/src/svg/tests.rs",
            "text_box_is_the_advance_by_ascent_and_descent",
        ),
        (
            "crates/text/tests/bundled.rs",
            "glyph_outlines_are_unhinted_paths_on_the_baseline_with_y_down",
        ),
        (
            "crates/style/src/smil/document/tests.rs",
            "the_clock_at_a_time",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/smil-clock.json",
        "tools/probes/earth-clock.js",
        "crates/engine/tests/data/smil-clock.json",
        "fixtures/js/senko-clock/manifest.json",
        "fixtures/pages/senko-clock/manifest.json",
    ];

    pub(super) const CASES: &[&str] = &[
        "first-view-equinox-01h",
        "first-view-solstice-noon",
        "first-view-winter-0030",
        "first-view-capture-time",
        "first-view-leap-day-noon",
        "first-view-dst-change-day",
        "first-view-new-year-start",
        "first-view-new-year-plus-1s",
        "first-view-just-after-midnight",
        "first-view-last-second-of-day",
        "first-view-month-end",
        "first-view-sunrise-hour",
    ];
}

// ----- Item 2: motion -----

mod item2_motion {
    //! Works item 2: at the page times 1 s, 15 s, 59.5 s and 61 s after the load, and across a
    //! full hour, the rings and markers equal Chromium's at the same page time; the second ring
    //! starts again at the full minute.
    //!
    //! The map: `smil.rs` `smil_clock_probe_cases_match_chromium` runs the cases `motion-t*` (16
    //! page times from 0 to 7,200.25 s: the cycle boundaries of the second ring at 59.5, 60 and
    //! 61 s, of the minute ring at 3,599, 3,600 and 3,601 s, and two hours), the 8 cases
    //! `motion-at-full-minute-t*` (a load at a full minute, times from 0 to 3,601 s),
    //! `motion-seek-order` (the same times in another order of `setCurrentTime()`),
    //! `midnight-redraw` (the clock's own redraw at midnight), `update-replaces-the-svg` (a new
    //! SVG with a new timeline at 0) and `time-mapping-date-and-smil` (`Date` and the SMIL time
    //! are independent: `begin="-X s"` puts the animation X seconds into its cycle at time 0).
    //! All 44 cases equal Chromium's (step 3a; step 3b also with `TZ=UTC`): the dash offsets
    //! `C * (1 - ((X + t) mod dur) / dur)`, the matrices of the markers at 1 s of 86,400 s
    //! (`7.2438e-05` at the off-diagonal), the pixels. Unit tests: `timing.rs` (negative
    //! begins, repeats, `the_clock_rings`), the document's (`the_clock_at_a_time`,
    //! `a_negative_begin_that_ended_before_zero_shows_nothing`) and the text of the values.
    //! Chromium's page time starts at the first rendering update after the `<svg>` is made
    //! (`docs/milestone-records.md`, M17 "Step 1 results"); the cases sample both browsers at a
    //! chosen SMIL time.
    //!
    //! What no test checks: motion in real time against Chromium's (the cases choose the time
    //! with `setCurrentTime()`; the real-time frames are item 5), a run of a full hour or of a
    //! day in real time, and the midnight redraw by the page's own timer at a real midnight (the
    //! owner dropped the midnight check from the works list on 2026-12-04; `midnight-redraw`
    //! calls the redraw).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/smil.rs",
            "smil_clock_probe_cases_match_chromium",
        ),
        ("crates/style/src/smil/timing.rs", "negative_begins"),
        ("crates/style/src/smil/timing.rs", "repeats"),
        ("crates/style/src/smil/timing.rs", "the_clock_rings"),
        (
            "crates/style/src/smil/document/tests.rs",
            "a_negative_begin_that_ended_before_zero_shows_nothing",
        ),
        (
            "crates/style/src/smil/document/tests.rs",
            "timelines_start_and_run",
        ),
        ("crates/style/src/smil/values.rs", "transforms"),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/smil-clock.json",
        "crates/engine/tests/data/smil-clock.json",
    ];

    pub(super) const CASES: &[&str] = &[
        "motion-t0",
        "motion-t1",
        "motion-t15",
        "motion-t29_5",
        "motion-t30",
        "motion-t31",
        "motion-t59_5",
        "motion-t60",
        "motion-t61",
        "motion-t90",
        "motion-t300",
        "motion-t1799_5",
        "motion-t3599",
        "motion-t3600",
        "motion-t3601",
        "motion-t7200_25",
        "motion-at-full-minute-t0",
        "motion-at-full-minute-t1",
        "motion-at-full-minute-t15",
        "motion-at-full-minute-t59_5",
        "motion-at-full-minute-t61",
        "motion-at-full-minute-t599_5",
        "motion-at-full-minute-t3599_5",
        "motion-at-full-minute-t3601",
        "motion-seek-order",
        "midnight-redraw",
        "update-replaces-the-svg",
        "time-mapping-date-and-smil",
    ];
}

// ----- Item 3: the theme button -----

mod item3_theme {
    //! Works item 3: the theme button switches to dark and back as in Chromium.
    //!
    //! The map: `smil.rs` `smil_clock_probe_cases_match_chromium` runs `theme-dark-first-view`
    //! (a click on the button, then the clock's first view in the dark theme) and
    //! `theme-dark-and-back` (dark, then light again: the colors from the custom properties
    //! through `getComputedStyle`, the SMIL values after the clock's `update()`, the pixels)
    //! and `update-replaces-the-svg` (the button calls `update()`, which makes a new SVG),
    //! against Chromium's answers. Hostile: `smil-clock-theme-button-1000` (the button clicked
    //! 1,000 times: old timelines and animations freed or capped; step 4a: 3.62 s, 185 MiB).
    //!
    //! Departure: the cost of `update()` grows with the number of calls (2.7 ms at the 400th
    //! call, 5.7 ms at the 2,000th; Chromium's is flat): roadmap backlog, "Layout, paint and
    //! frames", "SMIL script cost".
    //!
    //! What no test checks: the frames of the 0.3 s transition of the colors against Chromium's
    //! (the cases sample after it) and a button pressed by the keyboard or the pointer events
    //! (the cases call `click()`).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[(
        "crates/engine/tests/smil.rs",
        "smil_clock_probe_cases_match_chromium",
    )];

    pub(super) const FILES: &[&str] = &["tools/probes/smil-clock.json"];

    pub(super) const CASES: &[&str] = &[
        "theme-dark-first-view",
        "theme-dark-and-back",
        "update-replaces-the-svg",
    ];
}

// ----- Item 4: the narrow window -----

mod item4_narrow {
    //! Works item 4: a narrow window (the `max-width: 480px` rule) as in Chromium.
    //!
    //! The map: `smil.rs` `smil_clock_probe_cases_match_chromium` runs `narrow-first-view` and
    //! `narrow-motion-t61` (a viewport of 400 x 800: the sizes from the custom properties, the
    //! labels, the rings at 61 s) against Chromium's answers.
    //!
    //! Departure: the label boxes differ by up to 0.8 px (Chromium measures the font at the
    //! scaled size, ADR 0050; the box tolerance is 1.05 px).
    //!
    //! What no test checks: widths other than 400 px and a resize while the clock runs.

    use super::Named;

    pub(super) const TESTS: &[Named] = &[(
        "crates/engine/tests/smil.rs",
        "smil_clock_probe_cases_match_chromium",
    )];

    pub(super) const FILES: &[&str] = &["tools/probes/smil-clock.json"];

    pub(super) const CASES: &[&str] = &["narrow-first-view", "narrow-motion-t61"];
}

// ----- Item 5: the GUI -----

mod item5_gui {
    //! Works item 5: in the GUI the clock moves smoothly; swb repaints only the clock, and its CPU
    //! use is at most Chromium's.
    //!
    //! The map: the tool runs are step 4a's and 4c's (a private Xvfb, release build; `swbtools
    //! gui-latency senko-clock --js --trace idle-10s --idle 20`, three runs; Chromium's `swbtools
    //! animation-cpu senko-clock --js`, three runs of 20 s). Step 4a, before the fix of step 4c:
    //! 60.0 frames per second, no interval above 18.5 ms, `render` median 1.1 ms, swb 8.3 to 9.3
    //! % of a core, Chromium's process tree 6.0 to 6.4 % (the renderer 4.9 to 5.2, the GPU
    //! process 1.1 to 1.2). Step 4c (the region raster skips the paths whose outline touches no
    //! damaged pixel, `crates/paint/src/raster/cull.rs`, ADR 0044 section 18): the raster of a
    //! frame 1.0 -> 0.44 ms; the same three runs: 60 frames per second, longest interval 18.0
    //! ms, `render` median 0.6 ms (p90 0.7, max 1.0 to 1.1), CPU 5.3 to 5.8 % in the trace and
    //! 5.0 to 5.4 % idle. Damage (the frame logs of step 4a's runs): 1,864 to 1,866 frames per
    //! run, 2 or 3 of them full rasters (the first frame and the start), the others 3
    //! rectangles of 61,973 device px in all (238 x 254 at (521, 291), 27 x 31 and 36 x 19) of
    //! the full frame's 1,100,800.
    //!
    //! The tests: `clock_frames.rs` has the part that needs no GUI and no wall clock, in virtual
    //! time with painted frames: `clock_frames_equal_full_renders` (60 region frames equal the
    //! full renders), `clock_frames_skip_paths_that_touch_no_damage` (at least 8 paths skipped
    //! per frame), `clock_frames_are_requested_lay_out_nothing_and_damage_the_clock_only`
    //! (each of 60 ticks asks for a frame and a rendered frame is not outdated; no layout run,
    //! no fallback of the paint-only refresh; no full raster; each damage rectangle lies in the
    //! box of `earth-clock`, 500 x 500 CSS px at (390, 176.3), within 2 px) and
    //! `the_clock_box_is_where_the_test_expects_it`. `region_oracle.rs`
    //! `region_raster_equals_full_raster_on_the_clock` (random parts at scales 1 and 1.5). In
    //! `swb-paint`, `raster/tests/region_cull.rs` (10 cases, among them
    //! `a_miter_tip_under_a_shear_draws` from the review of step 4c) and the unit tests of
    //! `cull.rs`. In `swb-style`, `frames_only_while_an_animation_runs` (an `svg` that is hidden
    //! or paused asks for no frame). In `swb-layout`, `a_paint_change_of_a_text_keeps_its_glyphs`
    //! and `the_text_of_an_svg_is_shaped_once_per_box_tree` (a frame shapes nothing).
    //!
    //! Departures: the CPU of swb and of Chromium are of two kinds (swb's one process; Chromium's
    //! tree with the GPU process, 1.1 % of its 6.0 to 6.4 %); the target of step 4c of at most 5
    //! % was reached only by the idle number of one run (5.0 %), the aim of 0.4 ms of raster per
    //! frame was not (0.44 ms). What is left of the frame is the drawing of the paths that lie
    //! in the damage box (a damage box per changed item would save about 1 % CPU; ADR 0049
    //! section 6).
    //!
    //! What no test checks: any of the CPU and fps numbers (no Rust test runs the GUI or a wall
    //! clock), the smoothness of the real GUI on the owner's compositor (the owner looks at
    //! the clock at the end of M17), the frame rate of a page whose window is hidden, and a
    //! clock whose `svg` is off screen (it still asks for frames: roadmap backlog, "SVG styling and
    //! SMIL").

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/clock_frames.rs",
            "clock_frames_equal_full_renders",
        ),
        (
            "crates/engine/tests/clock_frames.rs",
            "clock_frames_skip_paths_that_touch_no_damage",
        ),
        (
            "crates/engine/tests/clock_frames.rs",
            "clock_frames_are_requested_lay_out_nothing_and_damage_the_clock_only",
        ),
        (
            "crates/engine/tests/clock_frames.rs",
            "the_clock_box_is_where_the_test_expects_it",
        ),
        (
            "crates/engine/tests/region_oracle.rs",
            "region_raster_equals_full_raster_on_the_clock",
        ),
        (
            "crates/paint/src/raster/tests/region_cull.rs",
            "a_miter_tip_under_a_shear_draws",
        ),
        (
            "crates/paint/src/raster/tests/region_cull.rs",
            "a_dashed_ring_is_skipped_or_drawn_like_a_solid_one",
        ),
        (
            "crates/paint/src/raster/cull.rs",
            "a_ring_around_the_region_is_skipped",
        ),
        (
            "crates/style/src/smil/document/tests.rs",
            "frames_only_while_an_animation_runs",
        ),
        (
            "crates/layout/src/svg/tests.rs",
            "a_paint_change_of_a_text_keeps_its_glyphs",
        ),
        (
            "crates/layout/src/svg/tests.rs",
            "the_text_of_an_svg_is_shaped_once_per_box_tree",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "crates/paint/src/raster/cull.rs",
        "tools/swbtools/gui_latency.py",
    ];
}

// ----- Item 6: JavaScript off -----

mod item6_javascript_off {
    //! Works item 6: with JavaScript off the page renders as in Chromium.
    //!
    //! The map: the committed fixture `fixtures/pages/senko-clock` (the owner's page with only
    //! `index.html`: swb does not fetch the script with JavaScript off). `swbtools compare
    //! senko-clock` (step 4a; `just compare` has the same rows): geometry 1.0000, size 1.0000,
    //! relative 1.0000, pixels 0.9999 (step 1: the same). The ratchet is the row
    //! `senko-clock` of `fixtures/scores.json` (geometry 1.0, pixels 0.9998), checked by
    //! `fixture_scores.rs` `fixture_geometry_scores_do_not_regress`.
    //!
    //! What no test checks: the pixel score of the page in a Rust test (the ratchet is the
    //! geometry; the pixel score is the tool's), and the page with a user style or without
    //! fonts.

    use super::Named;

    pub(super) const TESTS: &[Named] = &[(
        "crates/engine/tests/fixture_scores.rs",
        "fixture_geometry_scores_do_not_regress",
    )];

    pub(super) const FILES: &[&str] = &[
        "fixtures/scores.json",
        "fixtures/pages/senko-clock/manifest.json",
    ];
}

// ----- Item 7: SMIL beyond the page -----

mod item7_smil {
    //! Works item 7: SMIL beyond the page, as far as the probe cases of step 1 cover it:
    //! `<animate>`, `<set>` and `<animateTransform>` with `from`, `to`, `by` and `values`,
    //! `dur`, `begin` as an offset (negative too), `end`, `repeatCount`, `repeatDur`, `fill`,
    //! `calcMode` `linear` and `discrete`; numbers, lengths, colors and transforms.
    //!
    //! The map: `smil.rs` `smil_probe_cases_match_chromium_but_the_departures` (the 311 cases of
    //! `tools/probes/smil.json` against `data/smil.json`: 284 equal, 27 in `SMIL_DEPARTURES`
    //! with a reason each) and `smil_3b_probe_cases_match_chromium_but_the_departures` (the 96
    //! cases of `smil-3b.json`: 91 equal, 5 in `SMIL_3B_DEPARTURES`); a listed case that is
    //! equal fails (the list is out of date). The rows are by value (numbers within 0.01, boxes
    //! within 1.05 px, `ink` within 1.5 %, pixels within 64). Unit tests in `crates/style/src/
    //! smil/` (the clock values, the intervals, repeats, freezes, the µs grid, the values and
    //! transforms, colors, lists, paths, precedence, timelines, frames).
    //!
    //! Departures (`SMIL_DEPARTURES`, `SMIL_3B_DEPARTURES`; roadmap backlog, "SVG styling and
    //! SMIL"): not in M17 and out of the works list (`paced` and `spline`, syncbase and event
    //! times, `min`, `max`, `animateMotion`, the members of `SVGAnimationElement`, `animVal`,
    //! `getScreenCTM()`, the animation of `class`, `href` and `viewBox`, the `x` lists of text,
    //! paint servers); inside the list of the item: the computed value of a `currentColor` mix is
    //! `color(srgb ...)` in Chromium and `rgb(...)` in swb, a color at an exact
    //! half of an 8-bit step (Chromium's floats), `inherit` as a color, geometry
    //! as CSS properties (`rect { width: 50px !important }`) and the `to` value under an author
    //! style rule.
    //!
    //! What no test checks: Chromium's behaviour beyond the 311 + 96 cases, and SMIL events
    //! (`beginEvent`, `endEvent`, `repeatEvent` never fire in swb).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/smil.rs",
            "smil_probe_cases_match_chromium_but_the_departures",
        ),
        (
            "crates/engine/tests/smil.rs",
            "smil_3b_probe_cases_match_chromium_but_the_departures",
        ),
        ("crates/style/src/smil/timing.rs", "simple_interval"),
        ("crates/style/src/smil/timing.rs", "begin_lists_restart"),
        ("crates/style/src/smil/timing.rs", "ends"),
        ("crates/style/src/smil/values.rs", "from_to_and_values"),
        ("crates/style/src/smil/values.rs", "key_times_and_discrete"),
        ("crates/style/src/smil/values.rs", "colors_lists_and_paths"),
        ("crates/style/src/smil/values.rs", "sums_and_accumulation"),
        ("crates/style/src/smil/values.rs", "set_values"),
        ("crates/style/src/smil/color.rs", "parse_and_mix"),
        (
            "crates/style/src/smil/document/tests.rs",
            "the_later_begin_wins",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/smil.json",
        "tools/probes/smil-3b.json",
        "crates/engine/tests/data/smil.json",
        "crates/engine/tests/data/smil-3b.json",
    ];
}

// ----- Item 8: hostile SMIL pages, the other targets, no script error -----

mod item8_hostile {
    //! Works item 8: hostile SMIL pages (many animations, a tiny `dur`, a huge `repeatCount`,
    //! `begin` far in the past or the future, deep nesting) do not crash or hang swb; the other
    //! targets keep their scores with JavaScript on and off; no script error that Chromium does
    //! not have.
    //!
    //! The map: the 19 hostile cases of steps 3a and 3b in `tools/swbtools/hostile_cases/smil.py`
    //! ([`HOSTILE`]; `just hostile`; the 7 cases of `svg_text.py` of step 2 check the text and
    //! the dashes). Step 4a (the whole default set, 684 cases, 888 s): all 19 `smil-*` and the 7
    //! `svg-text-*` cases ok (2 to 3.6 s for the frame loops; memory 72 to 298 MiB, 1,102 MiB
    //! for `smil-100500-animations-by-innerhtml` against its limit of 2,048). The set's other
    //! results: 649 ok, the known failure `nest-div-100000`, 33 skipped (media only) and one
    //! `inactive` row (`large-message-to-a-frame-in-a-loop-js-on`: passes alone, 1.61 s, 679
    //! MiB; backlog). Step 4c's run of 24 cases of SVG, paths, dashes and SMIL: all ok. Every
    //! entry of the step 1 list maps to cases or to a reason in
    //! [`super::guards::HOSTILE_LIST`]. The limits are constants with unit tests
    //! (`many_animations_and_hostile_times`, `hostile_numbers_cost_one_step`, `hostile_values`,
    //! `hostile_paths`, `nested_svgs_have_their_own_timelines`; the depth of groups in
    //! `swb-layout` `groups_are_limited_in_depth`). What each compares with Chromium: nothing in
    //! the hostile cases (Chromium has no limits for these; they check that swb does not
    //! crash, hang or grow).
    //!
    //! The other targets (step 4a, against the M16 end `out/m16-maint/`): JavaScript off
    //! (`just compare --all`) and on (`swbtools compare --js --all`) equal in every row but the
    //! clock's (0.9965 to 0.9996 pixels), also videojs and videojs-player with media; no row
    //! went down. `fixture_scores.rs` is the ratchet of the JS-off rows.
    //!
    //! No script error: `clock_frames.rs` `the_clock_writes_no_error_to_the_console` (the load,
    //! 60 frames and a click on the theme button: nothing at `error` and `warn`). Chromium's
    //! console on the clock was not recorded.
    //!
    //! What no test checks: the cases that the step 1 list names and no case has (the list in
    //! [`super::guards::HOSTILE_LIST`]), a timeline over an hour of frames, and a run of the
    //! hostile set on the media build (`just hostile-media` has no SMIL case).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/style/src/smil/document/tests.rs",
            "many_animations_and_hostile_times",
        ),
        (
            "crates/style/src/smil/document/tests.rs",
            "nested_svgs_have_their_own_timelines",
        ),
        (
            "crates/style/src/smil/timing.rs",
            "hostile_numbers_cost_one_step",
        ),
        ("crates/style/src/smil/values.rs", "hostile_values"),
        ("crates/style/src/smil/path.rs", "hostile_paths"),
        (
            "crates/layout/src/svg/tests.rs",
            "groups_are_limited_in_depth",
        ),
        (
            "crates/layout/src/svg/tests.rs",
            "text_is_limited_by_the_characters_of_the_document",
        ),
        (
            "crates/engine/tests/clock_frames.rs",
            "the_clock_writes_no_error_to_the_console",
        ),
        (
            "crates/engine/tests/fixture_scores.rs",
            "fixture_geometry_scores_do_not_regress",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/swbtools/hostile_cases/smil.py",
        "tools/swbtools/hostile_cases/svg_text.py",
    ];

    /// The hostile SMIL cases (the functions in `hostile_cases/smil.py`).
    pub(super) const HOSTILE: &[&str] = &[
        "smil_10000_animations_on_one_attribute",
        "smil_100500_animations_by_innerhtml",
        "smil_tiny_durations_repeating",
        "smil_hostile_times",
        "smil_svg_replaced_every_frame",
        "smil_10000_svgs",
        "smil_nested_groups_animated",
        "smil_odd_structures",
        "smil_values_of_a_million_entries",
        "smil_begin_list_of_100000",
        "smil_paths_of_100000_segments",
        "smil_nested_groups_10000",
        "smil_nested_svgs_5000",
        "smil_set_attribute_loop",
        "smil_set_attribute_with_reads",
        "smil_set_attribute_with_seeks",
        "smil_resource_structures",
        "smil_geometry_extremes",
        "smil_clock_theme_button_1000",
    ];
}

// ----- The guards -----

mod guards {
    //! The guards of the file (the module docs of the file).

    use std::collections::BTreeSet;

    use serde_json::Value;

    use super::{
        Named, item1_first_view as i1, item2_motion as i2, item3_theme as i3, item4_narrow as i4,
        item5_gui as i5, item6_javascript_off as i6, item7_smil as i7, item8_hostile as i8,
    };
    use crate::common::exit_guards::{defines, hostile_functions, probe_cases, read};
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
        ]
    }

    /// Each test that a map names is defined in its file, and each file exists.
    #[test]
    fn every_test_of_the_maps_exists() {
        let mut problems = Vec::new();
        for (item, tests, files) in all() {
            for (file, name) in tests {
                let path = repo_root().join(file);
                match std::fs::read_to_string(&path) {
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

    /// Every case of `smil-clock.json` has Chromium's answer with rows, belongs to one of the
    /// items 1 to 4, and has no answer or assignment that is not a case; the test of `smil.rs`
    /// runs each of them.
    #[test]
    fn every_probe_case_of_the_clock_has_an_answer_and_an_item() {
        let probe = "tools/probes/smil-clock.json";
        let answer_file = "crates/engine/tests/data/smil-clock.json";
        let cases = probe_cases(probe);
        let answers: Value = serde_json::from_str(&read(answer_file)).unwrap();
        let answers = answers["cases"].as_array().unwrap();
        let assigned: BTreeSet<&str> = [i1::CASES, i2::CASES, i3::CASES, i4::CASES]
            .into_iter()
            .flatten()
            .copied()
            .collect();
        let mut problems = Vec::new();
        if cases.len() != 44 {
            problems.push(format!(
                "{probe} has {} cases, the exit test expects 44: update it",
                cases.len()
            ));
        }
        for name in &cases {
            match answers.iter().find(|a| a["name"] == name.as_str()) {
                None => problems.push(format!("{name} has no answer in {answer_file}")),
                Some(a) if a["results"].as_array().is_none_or(Vec::is_empty) => {
                    problems.push(format!("{name}: the answer has no rows"));
                }
                Some(_) => {}
            }
            if !assigned.contains(name.as_str()) {
                problems.push(format!("{name} belongs to none of the items 1 to 4"));
            }
        }
        for a in answers {
            let name = a["name"].as_str().unwrap_or_default();
            if !cases.iter().any(|c| c == name) {
                problems.push(format!("{answer_file}: {name} is not a case of {probe}"));
            }
        }
        for name in &assigned {
            if !cases.iter().any(|c| c == name) {
                problems.push(format!("a module lists {name}, which is no probe case"));
            }
        }
        let listed: usize = [i1::CASES, i2::CASES, i3::CASES, i4::CASES]
            .iter()
            .map(|l| l.len())
            .sum();
        // `update-replaces-the-svg` is in two modules (items 2 and 3).
        assert_eq!(listed, cases.len() + 1, "the lists of the modules changed");
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The 19 hostile SMIL cases of item 8 are the cases of `hostile_cases/smil.py`, no more and
    /// no fewer (a helper does not start with `smil_`), and each function has its decorator.
    #[test]
    fn the_hostile_smil_cases_are_in_the_set() {
        let (cases, decorators) =
            hostile_functions("tools/swbtools/hostile_cases/smil.py", "smil_");
        let mut expected = i8::HOSTILE.to_vec();
        expected.sort_unstable();
        assert_eq!(cases, expected, "the cases of smil.py and of item 8 differ");
        assert_eq!(
            decorators,
            cases.len(),
            "a case has no decorator or a helper has one"
        );
        assert_eq!(cases.len(), 19);
        let (text, _) = hostile_functions("tools/swbtools/hostile_cases/svg_text.py", "svg_text_");
        // The seven text cases of step 2; later steps added others.
        for case in [
            "svg_text_many_elements",
            "svg_text_very_long",
            "svg_text_huge_font_sizes",
            "svg_text_position_lists",
            "svg_text_deep_tspans",
            "svg_text_tiny_dashes",
            "svg_text_outline_budget",
        ] {
            assert!(text.iter().any(|name| name == case), "{case} is missing");
        }
    }

    /// An entry of the step 1 list of hostile cases (`docs/milestone-records.md`, M17 "Step 1
    /// results"), the cases that
    /// check it (function names of `smil.py`, `svg_text.py` or a test name), and, for an entry
    /// that no case checks, the reason and the test or backlog line that covers it.
    struct Entry {
        text: &'static str,
        cases: &'static [&'static str],
        reason: &'static str,
    }

    const fn e(text: &'static str, cases: &'static [&'static str], reason: &'static str) -> Entry {
        Entry {
            text,
            cases,
            reason,
        }
    }

    /// The step 1 list, entry by entry (35 entries; some lines of the records list several).
    const HOSTILE_LIST: &[Entry] = &[
        // Many.
        e(
            "10,000 <animate> on one attribute of one element",
            &["smil_10000_animations_on_one_attribute"],
            "",
        ),
        e(
            "10,000 elements with one animation each",
            &["smil_set_attribute_loop", "smil_10000_svgs"],
            "",
        ),
        e(
            "100,000 animation elements made by innerHTML",
            &["smil_100500_animations_by_innerhtml"],
            "",
        ),
        e(
            "begin lists of 100,000 entries",
            &["smil_begin_list_of_100000"],
            "",
        ),
        e(
            "values and keyTimes of 1e6 entries",
            &["smil_values_of_a_million_entries"],
            "",
        ),
        e(
            "d animation between paths of 1e5 commands",
            &["smil_paths_of_100000_segments"],
            "",
        ),
        e(
            "points of 1e6 numbers",
            &["smil_paths_of_100000_segments"],
            "the case has 99,000 points (198,000 numbers); the limit of 1,000,000 numbers per animation (`MAX_NUMBERS`, ADR 0049 section 9) is the unit test `hostile_values`",
        ),
        e(
            "10,000 <svg>s with a timeline each",
            &["smil_10000_svgs"],
            "",
        ),
        e(
            "one display:none <svg> with 10,000 animations",
            &[],
            "no case; the unit test `frames_only_while_an_animation_runs` (a hidden svg asks for no frame) and the refresh that skips it",
        ),
        // Tiny and huge numbers.
        e(
            "dur 1e-9s with repeatCount indefinite",
            &["smil_tiny_durations_repeating"],
            "",
        ),
        e("dur 1e-300s", &["smil_tiny_durations_repeating"], ""),
        e(
            "repeatCount 1e308 and 9999999999999999999999",
            &["smil_tiny_durations_repeating"],
            "1e308 only; the longer integer parses to the same finite number: unit test `durations_and_repeats` in `clock.rs`",
        ),
        e("repeatDur 1e300s", &["smil_hostile_times"], ""),
        e(
            "begin -1e15 s and -1e308 s with indefinite",
            &["smil_hostile_times"],
            "-1e308 (308 nines) and -86400000000.123s; -1e15 is the unit test `hostile_numbers_cost_one_step`",
        ),
        e("begin 1e300s", &["smil_hostile_times"], ""),
        e("begin -86400000000.123s", &["smil_hostile_times"], ""),
        e("begin NaN, INF and -INF", &["smil_hostile_times"], ""),
        e(
            "setCurrentTime of 1e300, -1e300 and 1.79e308, then reads",
            &["smil_hostile_times"],
            "",
        ),
        // Values.
        e(
            "width to 1e308 or NaN; r of 1e308",
            &["smil_geometry_extremes"],
            "",
        ),
        e(
            "stroke-dasharray 0.0001 0.0001 on a long path",
            &["svg_text_tiny_dashes"],
            "a static list on a line of 1e6 px and a circle of r = 1e5 (step 2, the limit of 100,000 dashes); animated: `smil_values_of_a_million_entries` animates dash lists",
        ),
        e(
            "dashes animated to Infinity or NaN",
            &[],
            "no case; `plain_number` refuses the non-finite numbers (ADR 0049 section 9) and `invalid_values_have_no_effect` and `hostile_values` check it",
        ),
        e(
            "stroke-dashoffset 1e308",
            &[],
            "no case; the number clamp of `hostile_values` (an overflow prints as 0) and the static case `svg_text_huge_font_sizes` for 1e30 sizes",
        ),
        e(
            "scale to 1e154; rotate by 1e300 degrees; matrices that overflow",
            &["smil_geometry_extremes", "smil_nested_groups_animated"],
            "",
        ),
        // Structure.
        e(
            "10,000 nested <g> each with an animateTransform",
            &["smil_nested_groups_10000", "smil_nested_groups_animated"],
            "",
        ),
        e(
            "5,000 nested <svg>s with animations",
            &["smil_nested_svgs_5000"],
            "",
        ),
        e(
            "animate inside animate; href to itself or to an ancestor",
            &["smil_odd_structures"],
            "",
        ),
        e(
            "a circular use with an animated href",
            &[],
            "no case; the animation of `href` is not in M17 (ADR 0049 section 8) and `use` cycles are the cases `inline-svg-symbol-chains` and the unit tests of the instance limits",
        ),
        e(
            "animations in defs, symbol, clipPath, mask, pattern, marker and foreignObject",
            &["smil_resource_structures", "smil_odd_structures"],
            "",
        ),
        // Mutation.
        e(
            "a script that removes the animation element, its target, its svg or the host, from a timer and from requestAnimationFrame",
            &["smil_svg_replaced_every_frame"],
            "the host's content is replaced from `requestAnimationFrame`; removal of the element, the target and the svg during a run are the probe cases `mutation-*` of `smil.json` (compared with Chromium) and the unit tests `targets_and_attributes` and `timelines_start_and_run`",
        ),
        e(
            "listeners for endEvent and repeatEvent",
            &[],
            "no case; the events are not in M17 (the listener never runs; ADR 0049 section 8)",
        ),
        e(
            "innerHTML replaces the SVG in every frame 100,000 times",
            &["smil_svg_replaced_every_frame"],
            "25,000 times (the limit of 10,000 kept timelines acts); 100,000 would cost minutes (backlog: the cost of `update()` grows with the number of calls)",
        ),
        e(
            "setAttribute of dur, begin and values 1e5 times with 1e4 siblings",
            &[
                "smil_set_attribute_loop",
                "smil_set_attribute_with_reads",
                "smil_set_attribute_with_seeks",
            ],
            "",
        ),
        e(
            "the theme button clicked 100,000 times",
            &["smil_clock_theme_button_1000"],
            "1,000 clicks; 100,000 take about 10 minutes (backlog: the cost of `update()` grows with the number of calls)",
        ),
        // Geometry.
        e(
            "a viewBox animated to 0 or a negative size",
            &["smil_geometry_extremes", "smil_nested_svgs_5000"],
            "",
        ),
        e(
            "animateTransform on the root <svg> or a <use> target with a singular matrix",
            &["smil_geometry_extremes"],
            "the use, a group and a shape; no case for an `animateTransform` on the root `svg` itself (the root's `width`, `height` and `viewBox` are animated)",
        ),
    ];

    /// Each entry of the step 1 list has cases (which exist in `smil.py` or `svg_text.py`) or a
    /// reason; an entry with cases and a reason says what the cases do not cover.
    #[test]
    fn every_entry_of_the_step_1_hostile_list_is_mapped() {
        let (smil, _) = hostile_functions("tools/swbtools/hostile_cases/smil.py", "smil_");
        let (text, _) = hostile_functions("tools/swbtools/hostile_cases/svg_text.py", "svg_text_");
        let mut problems = Vec::new();
        for entry in HOSTILE_LIST {
            if entry.cases.is_empty() && entry.reason.is_empty() {
                problems.push(format!("{}: no case and no reason", entry.text));
            }
            for case in entry.cases {
                if !smil.iter().chain(&text).any(|n| n == case) {
                    problems.push(format!("{}: {case} is no hostile case", entry.text));
                }
            }
        }
        assert_eq!(
            HOSTILE_LIST.len(),
            35,
            "the list changed: update the table and the docs"
        );
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The probe tool serves its own copy of the clock's script (`tools/probes/earth-clock.js`,
    /// the `files` of `smil-clock.json` and of the hostile cases), so that it does not depend on
    /// the fixture, whose file has the name of a content hash. The two must not drift: the copy
    /// is the script of the committed fixture.
    #[test]
    fn the_probe_copy_of_the_clock_script_is_the_fixtures_script() {
        let copy = read("tools/probes/earth-clock.js");
        let fixture = read("fixtures/js/senko-clock/files/e7f5c3a1c0b2befc.js");
        assert!(
            copy == fixture,
            "tools/probes/earth-clock.js differs from the script of fixtures/js/senko-clock: copy \
             the fixture's file again"
        );
    }
}
