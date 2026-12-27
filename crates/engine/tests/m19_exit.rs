//! M19 step 6b, the exit test (ADR 0052 section 7): each of the 8 works items of M19
//! (`docs/milestone-records.md`, "M19 plan": the strategy game at
//! senko.net/vibecode-bench/2026/rts-opus-5.5.html, target 13) against its tests, one module per
//! item. A module starts with the map: the tests, the probe cases and answer files, the tool runs
//! (with the step that ran them and the numbers) and the hostile cases that check the item, what
//! each compares with Chromium, and what no test checks. The pattern is `m18_exit.rs` (M18).
//!
//! The exit test lives in `swb-engine` because most of the interface and stroke tests do
//! (`canvas_strokes.rs`, `css_radial_gradient.rs`, `css_ch_unit.rs`, `gui_input.rs`,
//! `fixture_scores.rs`). The game's own test `rts_game.rs` and `focus_fixup.rs` are in
//! `swb-automation` (they need the step runner for real input); this file only reads their source.
//! `rts_game.rs` and `race_game.rs` share `crates/automation/tests/common/game_probe.rs` (the
//! cases' site and page, the rules of the pixel departures, the retries and the verdict).
//! The file reads the repository's files only: sources, probe files and answers. It needs no
//! Chromium, no network and no local fixture (the game's fixtures are committed). Items 1, 7 and 8
//! also have real-time runs of the release binary (the GUI, the hostile set, the other targets),
//! so their modules name the runs and the numbers.
//!
//! The tests of this file close the gaps that the maps found:
//!
//! - [`guards::every_test_of_the_maps_exists`]: each test and file that a map names exists and a
//!   named test is a `#[test]` that runs; the other hostile cases that the maps name are defined.
//! - [`guards::the_ignored_test_of_all_cases_is_ignored_and_the_subset_covers_each_item`] checks
//!   that the ignored test of `rts_game.rs` runs all 35 cases, and that the subset that `just
//!   check` runs has a case of each of the items 2, 4, 5 and 6.
//! - [`guards::every_game_case_has_an_answer_and_an_item`]: the 35 cases of
//!   `tools/probes/rts-game.json` each have Chromium's answer in
//!   `crates/engine/tests/data/rts-game.json` and belong to at least one of the items 2 and 4 to 6.
//! - [`guards::every_stroke_case_has_an_answer_and_belongs_to_item_3`] and
//!   [`guards::every_interface_case_has_an_answer_and_belongs_to_item_1`]: the cases of
//!   `canvas-strokes.json`, `css-radial-gradient.json`, `css-ch-unit.json` and
//!   `rts-interface.json`.
//! - [`guards::the_hostile_stroke_cases_are_in_the_set`]: the hostile cases of item 8 are the
//!   `canvas-stroke-*` cases of `hostile_cases/canvas.py`, no more and no fewer, and each kind that
//!   item 8 names names its cases.
//! - [`guards::the_game_test_counts_a_console_error_as_a_difference`]: `rts_game.rs` fails a case
//!   whose page logs a script error, through `common/game_probe.rs` (the "no script error that
//!   Chromium does not have" of items 2 and 8; Chromium's run of the cases has none).
//! - [`guards::the_game_fixture_is_ratcheted_at_its_score_after_step_3`]: the JS-off score row of
//!   the game in `fixtures/scores.json` is not below its value after step 3.
//!
//! The deterministic part of item 1 that step 6a could measure only by the tool (the pixels of the
//! JS-off page) is `fixture_scores.rs`
//! `the_strategy_game_without_javascript_is_close_to_chromiums_screenshot`, new in this step.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

/// A test that a map names: the file and the function.
type Named = (&'static str, &'static str);

/// The test of the game in `swb-automation` that runs the subset of its cases in `just check`.
const GAME_TEST: Named = (
    "crates/automation/tests/rts_game.rs",
    "the_strategy_game_matches_chromium_but_the_departures",
);

// ----- Item 1: the interface -----

mod item1_interface {
    //! Works item 1: with JavaScript off and on, the page renders as in Chromium: the top bar, the
    //! console, the title card over the darkened map (CSS `radial-gradient()`), the help screen;
    //! the text of the `ch` boxes breaks at Chromium's words.
    //!
    //! The map: `css_radial_gradient.rs` `radial_gradient_probe_cases_match_chromium` runs the 28
    //! cases of `tools/probes/css-radial-gradient.json` (37,010 points: the shapes, the size
    //! keywords, explicit sizes, positions, stops and hints, translucent stops on three
    //! backgrounds, repeating gradients, tiles, the box sizes, the overlay of the game on colors,
    //! wood and bright stripes, with the card, in a small viewport, the dither, the syntax and the
    //! invalid forms) and the computed `background-image` of 35 forms
    //! (`css-radial-gradient-style.json`) against Chromium's answers (three equal runs): 27,313
    //! points equal, 8,571 within 2 levels, 46 within 3 (no dither in swb), 1,080 in listed
    //! departures. `css_ch_unit.rs` runs the 5 cases of `css-ch-unit.json` (`ch` and `ex` in the
    //! page's web fonts at several weights, with a fallback stack, the lede's `52ch`, the units
    //! in contexts, `text-wrap: balance`): every box within 0.02 px except `font-size-adjust` and
    //! `zoom`; the units follow a web font that loads late (a restyle) and start no transition.
    //! `the_strategy_games_interface_matches_chromium` runs the 6 cases of `rts-interface.json`
    //! (the card's shadow and its blur sizes, the inset shadow of `#view::after`, the
    //! `grayscale` and `brightness` filters of the icons, the text shadow): the pixel rows within
    //! 3 levels (a 10 px blur within 5). `rts_game.rs` runs the game's HTML interface with
    //! JavaScript on in every case: the `pixels` rows (the points under the top bar, the cards,
    //! the console and the panels), the `state` of the panels and the focus exactly. The unit tests
    //! of the shading are in `crates/paint/src/raster/radial.rs`.
    //! Tool runs, step 6a (release build): JavaScript off, `compare senko-rts` geometry 1.0000,
    //! pixels 0.9997 (before step 3: 0.9827 and 0.9655); the 11 older targets equal to M18 step 7a
    //! to 4 digits; JavaScript on, `compare --js senko-rts` geometry 1.0000, pixels 0.9979, 0.9980,
    //! 0.9990 and 0.7516 in four runs (the game picks a random map; backlog "the random map seed
    //! in `compare --js senko-rts`"). The row of `fixtures/scores.json` is the ratchet
    //! (`fixture_scores.rs` `fixture_geometry_scores_do_not_regress`, and
    //! [`super::guards::the_game_fixture_is_ratcheted_at_its_score_after_step_3`]);
    //! `the_strategy_game_without_javascript_is_close_to_chromiums_screenshot` (new in step 6b)
    //! bounds the pixels of the JS-off page against Chromium's screenshot.
    //!
    //! Departures: gradients have no dither (at most 3 levels), `background-origin: content-box`,
    //! `background-repeat: space` and `round`, `background-attachment: fixed` below the first
    //! screen, dashed borders and `in <color space>` (the 1,080 points of `DEPARTURES`); the blur
    //! of a 10 px shadow is up to 5 levels off; `font-size-adjust` and `zoom` for `ch`; media and
    //! container queries keep 0.5 em for `ch` and `ex`; glyph edges of the interface (up to 49
    //! levels at the points of the `pixels` rows of `rts_game.rs`, 17 to 38 in the panels, 8 or
    //! less in the bars and cards); the JS-on pixel score of `compare` depends on the random map
    //! (0.7516 to 0.9990).
    //!
    //! What no test checks: Chromium's `getComputedStyle` of forms outside the 35, a window
    //! other than 1280 x 800 or 800 x 640 with the interface, the interface after a long play,
    //! `-webkit-radial-gradient()` (paints nothing in swb; the game uses neither), and a page that Chromium would lay out with `ch` in `font-size-adjust`.

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/css_radial_gradient.rs",
            "radial_gradient_probe_cases_match_chromium",
        ),
        (
            "crates/engine/tests/css_ch_unit.rs",
            "ch_and_ex_units_match_chromium",
        ),
        (
            "crates/engine/tests/css_ch_unit.rs",
            "the_units_follow_a_web_font_that_loads_late",
        ),
        (
            "crates/engine/tests/css_ch_unit.rs",
            "the_measure_of_a_font_starts_no_transition",
        ),
        (
            "crates/engine/tests/css_ch_unit.rs",
            "the_strategy_games_interface_matches_chromium",
        ),
        (
            "crates/engine/tests/fixture_scores.rs",
            "fixture_geometry_scores_do_not_regress",
        ),
        (
            "crates/engine/tests/fixture_scores.rs",
            "the_strategy_game_without_javascript_is_close_to_chromiums_screenshot",
        ),
        (
            "crates/paint/src/raster/radial.rs",
            "default_is_the_farthest_corner_ellipse_at_the_center",
        ),
        (
            "crates/paint/src/raster/radial.rs",
            "translucent_stops_interpolate_premultiplied",
        ),
        ("crates/paint/src/raster/radial.rs", "hard_stops_and_hints"),
        super::GAME_TEST,
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/css-radial-gradient.json",
        "tools/probes/css-radial-gradient-style.json",
        "crates/engine/tests/data/css-radial-gradient.json",
        "crates/engine/tests/data/css-radial-gradient-style.json",
        "tools/probes/css-ch-unit.json",
        "crates/engine/tests/data/css-ch-unit.json",
        "tools/probes/rts-interface.json",
        "crates/engine/tests/data/rts-interface.json",
        "fixtures/pages/senko-rts/fixture.json",
        "fixtures/pages/senko-rts/reference/boxes.json",
        "fixtures/pages/senko-rts/reference/screenshot.png",
        "docs/adr/0053-font-relative-units-from-the-font.md",
    ];

    /// The cases of `css-radial-gradient.json`.
    pub(super) const GRADIENT_CASES: &[&str] = &[
        "rg-shapes",
        "rg-size-keywords",
        "rg-size-keywords-order-and-center",
        "rg-size-keywords-corner-and-outside",
        "rg-explicit-sizes",
        "rg-positions",
        "rg-positions-ellipse-default-size",
        "rg-stops",
        "rg-stops-ellipse",
        "rg-translucent-on-white",
        "rg-translucent-on-brown",
        "rg-translucent-on-dark",
        "rg-translucent-circle-on-brown",
        "rg-repeating",
        "rg-size-repeat-position",
        "rg-behind-text-and-over-background",
        "rg-box-sizes",
        "rg-box-sizes-circle",
        "rg-box-sizes-percent-ellipse",
        "rg-overlay-on-color",
        "rg-overlay-on-white",
        "rg-overlay-on-dark",
        "rg-overlay-on-wood",
        "rg-overlay-on-bright-stripes",
        "rg-overlay-with-card",
        "rg-overlay-small-viewport",
        "rg-dither",
        "rg-syntax-and-invalid",
    ];

    /// The cases of `css-ch-unit.json`.
    pub(super) const CH_CASES: &[&str] = &[
        "ch-web-font-weights",
        "ch-web-font-with-fallback-stack",
        "ch-lede-form",
        "ch-units-and-contexts",
        "ch-text-wrap-balance",
    ];

    /// The cases of `rts-interface.json`.
    pub(super) const INTERFACE_CASES: &[&str] = &[
        "rts-filter-grayscale-brightness-icon",
        "rts-inset-shadow-view-after",
        "rts-card-box-shadow",
        "rts-box-shadow-blur-sizes",
        "rts-card-shadow-bisect",
        "rts-text-shadow-and-wood",
    ];
}

// ----- Item 2: boot and title -----

mod item2_boot_and_title {
    //! Works item 2: no script error that Chromium does not have; the icons (the canvases as data
    //! URLs in CSS), the sprites and the map preview behind the title card at fixed seeds render as
    //! in Chromium: the canvas pixels at fixed frames equal Chromium's, draws of whole pixels
    //! exactly, anti-aliased edges, strokes and gradients within a small tolerance.
    //!
    //! The map: `rts_game.rs` runs the cases `init-script-contract`, `title-default-96` (the title
    //! at the default seed and map size), `title-seed-field`, `title-size-wildlife` (the options
    //! of the title card), `title-help-back` (the help screen and back) and `start-first-frames`
    //! of `tools/probes/rts-game.json` with the game's HTML and `rts-init.js` (frames on request at
    //! exact multiples of 1/60 s, virtual `performance.now()` that advances 3.5 ms per call,
    //! seeded `Math.random`; the same init file in both browsers) through swb's own input path
    //! against Chromium's answers (`data/rts-game.json`, four equal runs). The game's `state`
    //! (screen, seed, map, the chunks that are ready, the clock, the panels, the focus) is exact in
    //! every snapshot; the FNV-1a hash of the two canvases, the grid points (the middle of each
    //! square of 32 px, 8 px for the minimap) and the block means (64 or 16 px) are within the
    //! `DEPARTURES` rule of the case (the hash differs in every case: strokes, ADR 0052; grid
    //! points by up to 5 levels in the title cases, block means by 1). The icons are
    //! `toDataURL()` PNGs in a `<style>` element: the `pixels` rows under the icons of the
    //! console compare them as the page shows them (at most 38 levels in `start-first-frames`, at
    //! the glyph edges of the message and the panels; 8 in the title cases). The draws that
    //! the sprites use are the probe cases of M18 (`canvas_2d.rs`: `drawimage-*`, `gradient-*`,
    //! `imagedata-*`) and of item 3 (the strokes). The game's console is compared by
    //! [`super::guards::the_game_test_counts_a_console_error_as_a_difference`]: Chromium has no
    //! error in these cases, so a swb error is a difference. In step 2 the game booted without the
    //! error `c.strokeRect is not a function` (it threw at the start of M19).
    //! Tool run, step 6a: `compare --js senko-rts` geometry 1.0000, size and relative 1.0000
    //! (the title card over its map preview), pixels 0.9979 to 0.9990 on three maps.
    //! The test runs the cases in virtual time (ADR 0028 section 7: the page time moves 5 ns for
    //! each step of the interpreter's time countdown), so the terrain chunks appear over the
    //! frames; `just check` runs `init-script-contract`, `title-default-96` and
    //! `start-first-frames` (the subset), the ignored test all 35 cases.
    //!
    //! Departures: the hash and the anti-aliased edges as above; a title at a map size or a seed
    //! other than the cases' is not compared; the real-time loading of the terrain (a chunk is
    //! 0.65 s of interpreter in swb, 25 ms in Chromium: the title draws a frame every 0.4 s
    //! until the 36 chunks are ready, 33 s in the GUI against 0.6 s) is a speed difference that
    //! the owner accepts (works item 7).
    //!
    //! What no test checks: Chromium's console beyond these cases (the tools keep none), the
    //! title with a slow network or without the fonts, and the terrain phase in real time (step 5
    //! and 5b measured it).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        super::GAME_TEST,
        (
            "crates/automation/tests/rts_game.rs",
            "every_case_of_the_strategy_game_matches_chromium_but_the_departures",
        ),
        (
            "crates/engine/tests/canvas_2d.rs",
            "canvas_2d_probe_cases_match_chromium_but_the_departures",
        ),
        (
            "crates/engine/tests/canvas_strokes.rs",
            "canvas_stroke_probe_cases_match_chromium_within_the_bounds",
        ),
        (
            "crates/engine/tests/css_radial_gradient.rs",
            "radial_gradient_probe_cases_match_chromium",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/rts-game.json",
        "tools/probes/rts-init.js",
        "crates/engine/tests/data/rts-game.json",
        "fixtures/js/senko-rts/manifest.json",
    ];

    pub(super) const CASES: &[&str] = &[
        "init-script-contract",
        "title-default-96",
        "title-seed-field",
        "title-size-wildlife",
        "title-help-back",
        "start-first-frames",
    ];
}

// ----- Item 3: strokes -----

mod item3_strokes {
    //! Works item 3: Canvas 2D `stroke`, `strokeRect`, `lineWidth`, `lineCap`, `lineJoin`,
    //! `miterLimit`, `setLineDash`, `getLineDash` and `lineDashOffset` behave as in Chromium in the
    //! probe cases (the game's forms: lines, rectangles, arcs, ellipses and polygons, widths 0.6
    //! to 16, round caps, dashes of 3 to 5 px, under scale transforms; and their neighbours),
    //! within the tolerance of the M18 fills at curved edges.
    //!
    //! The map: `canvas_strokes.rs` `canvas_stroke_probe_cases_match_chromium_within_the_bounds`
    //! runs the 30 cases of `tools/probes/canvas-strokes.json` (1,457 keys: the state and its
    //! getters, horizontal, vertical, diagonal and shallow lines, caps, the three joins and the
    //! miter cutoff, subpaths, zero-length subpaths, `strokeRect`, arcs, ellipses and curves,
    //! dash patterns, offsets and shapes, degenerate dashes, transforms, hairlines, the styles
    //! (colors, a gradient, `globalAlpha`), a stroke against the fill of its outline, clip and
    //! composite operations, extremes, the canvas element, a closed degenerate path) against
    //! Chromium's answers (`data/canvas-strokes.json`, three equal runs) key by key: 687 keys equal,
    //! 736 within a measured bound of levels and of differing pixels per key (the bounds are the
    //! file `data/canvas-strokes-tolerances.tsv`, each with its reason in
    //! `canvas_strokes/tables.rs`), 34 listed departures (a bound or a departure that is looser
    //! than the measurement fails). All 81 keys of the game's curve shapes are within 81 levels
    //! except `circle_ring_r10_w3` (93: the excess is in the fill part of the case). The unit tests
    //! of `swb-canvas` (`stroke/tests.rs`: the outline, caps, the miter cutoff, dots, dashes, the
    //! transform at `stroke()` time, hairlines, curves, float32 values, the memory of dash lists;
    //! `hairline.rs`: Chromium's hairline bytes), and `canvas_text.rs` (`stroke` draws and
    //! `strokeText` draws nothing). `canvas-stroke-geometry.json` (the ends of dashes on circles,
    //! found with `isPointInStroke`) holds the measurements of ADR 0052's curve rules; no test reads
    //! it. Game: the sampled canvas pixels of `rts_game.rs` (the strokes of the sprites, the
    //! selection ellipses, the health bars, the minimap's rectangle) differ at 83 of 3,660 points
    //! by at most 5 levels (step 2).
    //!
    //! Departures (ADR 0052 "Departures", roadmap backlog, "Canvas 2D"): closed hairlines with
    //! round or square caps, Bezier loops, dash ends on curves (40 to 76 levels), the coverage of
    //! sloped edges (about 3 % thinner in Chromium at 45 degrees), round caps, the hairline corners
    //! of `strokeRect`, tiny dashes; 23 keys above 81 levels (closed hairlines, a cubic loop, tiny
    //! dashes, the corners, the ring, a hairline dot); `isPointInStroke`, `strokeText`, `Path2D`,
    //! `roundRect` and shadows do not exist.
    //!
    //! What no test checks: Chromium's behaviour beyond the 30 cases, strokes of text, a pattern as
    //! `strokeStyle`, and the cost of a stroke (a stroked circle of radius 12 costs 37 us, a frame
    //! of 200 strokes 2.7 ms in a release build: step 2's measure, no test).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/canvas_strokes.rs",
            "canvas_stroke_probe_cases_match_chromium_within_the_bounds",
        ),
        (
            "crates/engine/tests/canvas_text.rs",
            // Renamed in M26 step 7: `strokeText` draws since then.
            "stroke_text_and_stroke_draw",
        ),
        (
            "crates/canvas/src/stroke/tests.rs",
            "a_butt_line_is_its_rectangle",
        ),
        ("crates/canvas/src/stroke/tests.rs", "caps_add_their_area"),
        (
            "crates/canvas/src/stroke/tests.rs",
            "the_miter_cutoff_is_one_over_sin_half_theta",
        ),
        (
            "crates/canvas/src/stroke/tests.rs",
            "zero_length_subpaths_draw_dots_with_round_and_square_caps",
        ),
        (
            "crates/canvas/src/stroke/tests.rs",
            "dashes_cut_the_line_and_restart_per_subpath",
        ),
        (
            "crates/canvas/src/stroke/tests.rs",
            "a_closed_dashed_rectangle_joins_the_last_dash_to_the_first",
        ),
        (
            "crates/canvas/src/stroke/tests.rs",
            "the_pen_is_mapped_by_the_transform_at_stroke_time",
        ),
        (
            "crates/canvas/src/stroke/tests.rs",
            "hairlines_are_strokes_of_device_width_up_to_one",
        ),
        (
            "crates/canvas/src/stroke/tests.rs",
            "the_line_values_are_float32",
        ),
        (
            "crates/canvas/src/stroke/tests.rs",
            "strokes_cut_curves_finer_and_measure_dashes_on_their_own_polygon",
        ),
        (
            "crates/canvas/src/hairline.rs",
            "hairlines_give_chromiums_bytes",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/canvas-strokes.json",
        "tools/probes/canvas-stroke-geometry.json",
        "crates/engine/tests/data/canvas-strokes.json",
        "crates/engine/tests/data/canvas-strokes-tolerances.tsv",
        "crates/engine/tests/data/canvas-stroke-geometry.json",
        "crates/engine/tests/canvas_strokes/tables.rs",
        "docs/adr/0052-canvas-2d-strokes.md",
    ];

    /// The cases of `canvas-strokes.json`.
    pub(super) const CASES: &[&str] = &[
        "stroke-state-defaults",
        "stroke-style-getter",
        "stroke-line-horizontal",
        "stroke-line-vertical",
        "stroke-line-diagonal",
        "stroke-line-shallow",
        "stroke-caps",
        "stroke-joins-miter",
        "stroke-joins-round",
        "stroke-joins-bevel",
        "stroke-miter-cutoff",
        "stroke-subpaths",
        "stroke-zero-length",
        "stroke-rect",
        "stroke-arcs",
        "stroke-ellipses",
        "stroke-curves",
        "stroke-dash-patterns",
        "stroke-dash-offset",
        "stroke-dash-shapes",
        "stroke-dash-degenerate",
        "stroke-transforms",
        "stroke-hairlines",
        "stroke-styles",
        "stroke-opaque",
        "stroke-vs-fill",
        "stroke-clip-composite",
        "stroke-extremes",
        "stroke-canvas-element",
        "stroke-close-degenerate",
    ];
}

// ----- Item 4: start and play with the mouse -----

mod item4_mouse {
    //! Works item 4: "Begin expedition" starts the game; click, Shift+click, a box drag and a
    //! double click select; a right-click on the gold mine and on trees sends the workers to
    //! gather, and they carry gold and wood to the Town Hall; the Build menu places a Farm and a
    //! Barracks (placement, cancel with Escape or a right-click); the Town Hall trains workers and
    //! the Barracks footmen (the queue, the rally point); a middle-button drag scrolls. A fixed
    //! sequence of inputs in virtual time gives Chromium's game state (resources, units,
    //! buildings, positions, the selection) and the same frames.
    //!
    //! The map: `rts_game.rs` runs the cases `start-first-frames` (the click on the button, the
    //! first frames), `select-click-unit-building`, `select-shift-add-remove`, `select-box-drag`,
    //! `select-double-click`, `select-escape-clears`, `gather-gold`, `gather-wood`,
    //! `gather-target-command` (`G` and a click: the target command), `build-place-cancel`, `build-requirements`,
    //! `build-farm`, `build-barracks`, `train-worker-queue-rally`, `train-footman-barracks`,
    //! `camera-middle-drag`, `camera-edge-scroll`, `hover-cursor` and the fast-forward pair
    //! `ff-frames` and `ff-fast` (the game's frames run with and without drawing give the same
    //! state and canvas hashes) of `tools/probes/rts-game.json`, with the mouse and the keyboard
    //! through swb's own input path (`swb_automation::run_steps`: buttons 0, 1 and 2, drags,
    //! double clicks with the 380 ms of the game's rule, Shift) against Chromium's answers. The
    //! state of all 223 snapshots of the 35 cases is exact: resources, every unit's position and
    //! order, the buildings, the queues, the selection, the camera, the cursor, the focus. Canvases
    //! as in item 2 (grid up to 7 levels in `build-farm`, 6 in `camera-middle-drag`; block means 1).
    //! `focus_fixup.rs` `the_focus_fixup_rule_runs_as_chromium_runs_it` (after "Begin expedition" the
    //! focus moves to the body as in Chromium: `tools/probes/focus-fixup.json`), `gui_input.rs`
    //! `the_middle_button_drags_with_a_capture_and_gives_auxclick` and
    //! `the_right_button_gives_the_page_its_events_and_nothing_else` (the page's own listeners get
    //! the events of the buttons 1 and 2; a prevented `contextmenu` and `auxclick`), and the unit
    //! tests of the virtual clock (`crates/web/src/clock.rs`: the work of the scripts moves the page
    //! time). The cases that wait for terrain chunks take 32 to 38 s each in `just check`'s
    //! profile; `just check` runs `start-first-frames`, `select-box-drag`, `gather-gold`,
    //! `build-farm` and `train-worker-queue-rally` of this item.
    //! Tool run, step 4b: the real-time play of the game at 1280 x 800 (title's 36 chunks at 33 s,
    //! then "Begin expedition": the game clock reads 0:10 and 0:20 on time).
    //!
    //! Departures: the canvases as in item 2; the cases pick a small map at 800 x 640 (the first
    //! frame after a map change renders the chunks on screen at once, 0.65 s each: 1,600 x 900 and
    //! 1,920 x 1,080 reach the 5 s task limit and the game stops there, the owner's decision:
    //! the limit stays and the owner plays in the default window); no case waits for all 36
    //! chunks; the inputs are Playwright's (a wait of 17 ms after each step).
    //!
    //! What no test checks: a long play (more than a few game minutes), the end of a game (not in
    //! M19), touch input (not in M19), a game that is played on a large map, and the GUI's own
    //! wiring of the buttons (item 7).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        super::GAME_TEST,
        (
            "crates/automation/tests/rts_game.rs",
            "every_case_of_the_strategy_game_matches_chromium_but_the_departures",
        ),
        (
            "crates/automation/tests/focus_fixup.rs",
            "the_focus_fixup_rule_runs_as_chromium_runs_it",
        ),
        (
            "crates/engine/tests/gui_input.rs",
            "the_middle_button_drags_with_a_capture_and_gives_auxclick",
        ),
        (
            "crates/engine/tests/gui_input.rs",
            "the_right_button_gives_the_page_its_events_and_nothing_else",
        ),
        (
            "crates/web/src/clock.rs",
            "virtual_time_moves_with_the_work_of_the_scripts",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/rts-game.json",
        "tools/probes/focus-fixup.json",
        "crates/engine/tests/data/rts-game.json",
        "crates/engine/tests/data/focus-fixup.json",
    ];

    pub(super) const CASES: &[&str] = &[
        "start-first-frames",
        "select-click-unit-building",
        "select-shift-add-remove",
        "select-box-drag",
        "select-double-click",
        "select-escape-clears",
        "gather-gold",
        "gather-wood",
        "gather-target-command",
        "build-place-cancel",
        "build-requirements",
        "build-farm",
        "build-barracks",
        "train-worker-queue-rally",
        "train-footman-barracks",
        "camera-middle-drag",
        "camera-edge-scroll",
        "hover-cursor",
        "ff-frames",
        "ff-fast",
    ];
}

// ----- Item 5: the minimap and the panels -----

mod item5_minimap_and_panels {
    //! Works item 5: a click and a drag on the minimap move the view, a right-click on it orders the
    //! selected units; the selection panel, the command card (hotkey letters, tooltips) and the top
    //! bar (resources, food, surveyed share, idle workers, clock) show what Chromium shows after
    //! the same inputs.
    //!
    //! The map: `rts_game.rs` runs `camera-minimap` (a click and a drag on the minimap),
    //! `camera-minimap-rightclick` (a right-click on it with workers selected, and the rally point
    //! of the Town Hall), `hover-tooltip` (the tooltip of a command button on hover, and its
    //! pixel rows), `keys-idle-and-center` (the idle-worker button and `.`), and the cases of item 4 whose snapshots
    //! carry the panels: `start-first-frames` (the top bar, the clock), `select-click-unit-building`
    //! (the selection panel of a unit and of a building), `gather-gold` (the resources),
    //! `train-worker-queue-rally` and `train-footman-barracks` (the queue in the panel, the food
    //! count). The `state` holds the panels' texts, the buttons' labels and states, the top bar's
    //! values and the minimap's camera rectangle: exact in every snapshot; the `pixels` rows
    //! compare the panels, the command card and the top bar with Chromium's screenshot (glyph
    //! edges up to 38 levels in the panels, 17 in the card and tooltips, 8 or less in the top bar
    //! and the gradient of the console; no dither). The minimap canvas: the `grid` at 8 px and the
    //! blocks of 16 px of the snapshots (`DEPARTURES`: the hash differs; no grid point of
    //! `camera-minimap` differs, up to 4 levels in `camera-minimap-rightclick`).
    //! `just check` runs `camera-minimap`, `start-first-frames`, `gather-gold` and
    //! `train-worker-queue-rally`.
    //!
    //! Departures: the glyph edges and the dither of the console as above (the interface's
    //! rasterizer and the missing dither of CSS gradients: ADR 0053 and the roadmap backlog,
    //! "Backgrounds, gradients and clipping"); the cases run at most a few game minutes, so a large
    //! surveyed share is not compared.
    //!
    //! What no test checks: a drag on the minimap that leaves the canvas, the tooltip near the
    //! window's edge, the idle count with many idle workers, and the panels of unit types that
    //! the cases do not select.

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        super::GAME_TEST,
        (
            "crates/automation/tests/rts_game.rs",
            "every_case_of_the_strategy_game_matches_chromium_but_the_departures",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/rts-game.json",
        "crates/engine/tests/data/rts-game.json",
    ];

    pub(super) const CASES: &[&str] = &[
        "start-first-frames",
        "select-click-unit-building",
        "gather-gold",
        "train-worker-queue-rally",
        "train-footman-barracks",
        "camera-minimap",
        "camera-minimap-rightclick",
        "hover-tooltip",
        "keys-idle-and-center",
    ];
}

// ----- Item 6: the keyboard -----

mod item6_keyboard {
    //! Works item 6: the command hotkeys, the arrows, control groups (Ctrl or Alt + digit, digit,
    //! twice to jump), `.`, Space, P, F10 and Escape (the menu, cancel) behave as in Chromium.
    //!
    //! The map: `rts_game.rs` runs `keys-command-hotkeys` (the letters of the command card), the
    //! arrows in `camera-arrow-keys`, `keys-control-groups` (Ctrl and Alt with digits, a digit,
    //! twice to jump), `keys-idle-and-center` (`.` and Space), `keys-pause` (P), `keys-menu`
    //! (F10, the menu, Escape), `keys-help` (the help screen), `select-escape-clears` and
    //! `build-place-cancel` (Escape clears the selection and cancels a placement) through swb's own
    //! key path (`key`, `keydown` and `keyup` steps with modifiers) against Chromium's answers: the
    //! game's state exact in every snapshot (the F10 key and the others reach the page with
    //! Chromium's `key`, `code`, `keyCode` and `which`). `focus_fixup.rs`
    //! `the_function_keys_make_the_events_of_chromium` (`tools/probes/function-keys.json`: F1 to F12,
    //! Pause, Insert and the lock keys with Chromium's key values), `gui_input.rs`
    //! `a_digit_with_ctrl_or_alt_reaches_the_page` and `f5_goes_to_the_page_first_and_a_prevented_keydown_says_so`
    //! (the GUI's key path in the engine: Ctrl or Alt + digit are no swb shortcut; F5 reloads only
    //! if the page does not prevent it). Canvases as in item 2. `just check` runs `keys-menu`
    //! and `keys-command-hotkeys`.
    //!
    //! Departures: F11 goes to the page (Chromium toggles fullscreen; roadmap backlog, "GUI and
    //! input"); `ContextMenu` is not in the key table; the canvases as in item 2.
    //!
    //! What no test checks: the key path of the GUI against a real X server (step 5 played F10,
    //! Ctrl+1, the arrows and the letters on a private Xvfb; a desktop may take F10 first: not
    //! tested), keys with another layout than the US one, and the keys held down with repeat in
    //! the game (the game's own repeat rules: only the generic `repeat` test of
    //! `script_input.rs`).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        super::GAME_TEST,
        (
            "crates/automation/tests/rts_game.rs",
            "every_case_of_the_strategy_game_matches_chromium_but_the_departures",
        ),
        (
            "crates/automation/tests/focus_fixup.rs",
            "the_function_keys_make_the_events_of_chromium",
        ),
        (
            "crates/engine/tests/gui_input.rs",
            "a_digit_with_ctrl_or_alt_reaches_the_page",
        ),
        (
            "crates/engine/tests/gui_input.rs",
            "f5_goes_to_the_page_first_and_a_prevented_keydown_says_so",
        ),
        (
            "crates/engine/tests/script_input.rs",
            "a_repeat_of_a_held_key_has_repeat_true",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/rts-game.json",
        "tools/probes/function-keys.json",
        "crates/engine/tests/data/rts-game.json",
        "crates/engine/tests/data/function-keys.json",
    ];

    pub(super) const CASES: &[&str] = &[
        "camera-arrow-keys",
        "select-escape-clears",
        "build-place-cancel",
        "keys-control-groups",
        "keys-idle-and-center",
        "keys-pause",
        "keys-menu",
        "keys-help",
        "keys-command-hotkeys",
    ];
}

// ----- Item 7: the GUI -----

mod item7_gui {
    //! Works item 7: in the GUI the owner can start the game, build a few buildings and train units
    //! with the mouse and the keyboard: the right-click over the map shows no swb menu, the cursor
    //! follows the game's `cursor`, the screen edge scrolls the view. No frame-rate number (owner):
    //! slow frames are acceptable, also the frames of the terrain phase; the frame rate and the
    //! CPU are measured against Chromium for the record.
    //!
    //! The map: the runs are step 5's and 5b's (a private Xvfb, release build, window 1280 x 900).
    //! Step 5: box drags, right-click orders (no menu), the middle-button pan, double clicks, held
    //! arrows, Ctrl+1, F10 and Escape (the menu), `B F` and `B B` (a Farm, a Barracks), `W` (a
    //! worker), the screen edge only while the window has the focus, the cursor (`pointer`,
    //! `crosshair`). The first frame after a map change in the default window takes 4.09 s and
    //! 3.94 s at scale 1 and 4.39 s and 4.18 s at scale 2, under the task limit of 5 s. Step 5b
    //! (the cache of box shadows, `crates/paint/src/raster/filter_cache.rs`): in play 28.8 frames
    //! a second (15.5 before; the page render 20.9 ms against 52.6; Chromium 60), the title with all
    //! chunks 17.9 (10.1), `swbtools gui-latency senko-rts --js --trace rts-play --settle 40`: the
    //! input to the end of the batch 54 ms (moves, median; 106 before). CPU: swb one busy core,
    //! Chromium 37 % in play and 51 % on the title (step 5). The terrain phase of the title (36
    //! chunks) shows a frame every 0.7 s. The tests under it: `gui_input.rs` (the right button
    //! gives the page its events and nothing else; the middle button drags with a capture and gives
    //! `auxclick`; a cursor that a script sets shows without a pointer move; F5 goes to the page
    //! first; Ctrl or Alt with a digit reaches the page), `script_input.rs`
    //! `set_window_focus_fires_blur_and_focus_once` (the screen edge scrolls only while
    //! `document.hasFocus()`), and for the speed of step 5b the unit tests of the filter cache
    //! (`filter_cache.rs`, `raster/tests/cache.rs`: a kept shadow gives the pixels of a raster
    //! without the cache; a shadow that changes keeps nothing; the key holds the size and the
    //! steps) and the hostile cases `cache-*`.
    //! Tool runs, step 6a: `compare --js senko-rts` as in item 2; the first frame after a map
    //! change 4.1 s (4.4 s at scale 2).
    //!
    //! Met by the GUI runs of steps 5 and 5b. The owner's own play in the GUI comes after the
    //! maintenance of M19 (`docs/milestone-records.md`, "M19 plan": "At the end the owner plays the
    //! game in the GUI"); until then item 7 has the runs of the steps and not the owner's verdict.
    //!
    //! Departures: the frame rate (28.8 a second in play against Chromium's 60; the title with all
    //! chunks 17.9; the terrain phase 1.8) and the CPU (one core; the interpreter is not tuned:
    //! owner decision); the first frame after a map change passes the 5 s limit from a window of
    //! 1,600 x 900 (the owner plays in the default window); F11 goes to the page; a button
    //! release that the window does not get leaves the press recorded (backlog).
    //!
    //! What no test checks: the GUI's wiring (which window button calls which engine function,
    //! `reload_key`, `refresh_cursor`: the engine paths are tested, the GUI is not; roadmap
    //! backlog, "GUI and input"), any frame rate or CPU number (no Rust test runs
    //! the GUI or a wall clock), the double click and Shift+click on a unit in the window, the
    //! frame rate at scale 2, and the feel of the game on the owner's compositor.

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/gui_input.rs",
            "the_right_button_gives_the_page_its_events_and_nothing_else",
        ),
        (
            "crates/engine/tests/gui_input.rs",
            "the_middle_button_drags_with_a_capture_and_gives_auxclick",
        ),
        (
            "crates/engine/tests/gui_input.rs",
            "a_script_changes_the_cursor_under_a_still_pointer",
        ),
        (
            "crates/engine/tests/gui_input.rs",
            "f5_goes_to_the_page_first_and_a_prevented_keydown_says_so",
        ),
        (
            "crates/engine/tests/gui_input.rs",
            "a_digit_with_ctrl_or_alt_reaches_the_page",
        ),
        (
            "crates/engine/tests/script_input.rs",
            "set_window_focus_fires_blur_and_focus_once",
        ),
        (
            "crates/paint/src/raster/filter_cache.rs",
            "a_result_is_kept_on_the_second_miss_and_bounded",
        ),
        (
            "crates/paint/src/raster/filter_cache.rs",
            "the_size_and_the_steps_are_in_the_key",
        ),
        (
            "crates/paint/src/raster/tests/cache.rs",
            "a_kept_shadow_gives_the_pixels_of_a_raster_without_the_cache",
        ),
        (
            "crates/paint/src/raster/tests/cache.rs",
            "a_shadow_that_changes_in_every_frame_keeps_nothing",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/swbtools/gui_latency.py",
        "tools/traces/rts-play.json",
        "tools/swbtools/hostile_cases/raster_cache.py",
        "crates/paint/src/raster/filter_cache.rs",
    ];
}

// ----- Item 8: hostile pages, the other targets, no script error -----

mod item8_hostile {
    //! Works item 8: hostile pages with strokes (huge widths, long dash lists and tiny dashes, `NaN`
    //! and infinite arguments, huge miter limits, paths with millions of segments) do not crash or
    //! hang swb. The other targets keep their scores with JavaScript on and off; no script error
    //! that Chromium does not have.
    //!
    //! The map: the 7 hostile cases of strokes (steps 2, 2b and 2c) in
    //! `tools/swbtools/hostile_cases/canvas.py` ([`HOSTILE`]; `just hostile`); [`HOSTILE_KINDS`]
    //! names the cases of each kind of the item. Step 6a (the whole default set, release build,
    //! 736 cases): 702 ok, the known failure `nest-div-100000`, 33 skipped (media only), none
    //! failed; the 7 `canvas-stroke-*` cases ok (at most 824 MiB: `canvas-stroke-curve-spans`,
    //! 4.6 s), the 8 `cache-*` cases ok (at most 143 MiB), the `raf-*` and `timer-*` cases ok (the
    //! budget cases of step 4b at most 77 MiB and 38 s,
    //! `raf-many-slow-callbacks-in-one-frame-js-on`; the older `timer-limit-js-on` 264 MiB,
    //! `raf-layout-loop-js-on` 105 MiB). What each case compares with Chromium: nothing (the
    //! cases check that swb does not crash, hang or grow; Chromium has other
    //! limits: it draws 1,000,000 segments in 0.36 s). The limits have unit tests in
    //! `crates/canvas/src/stroke/tests.rs` (`huge_values_draw_nothing_or_stay_bounded`,
    //! `tiny_patterns_draw_nothing_and_too_many_dashes_are_solid`,
    //! `far_segments_and_dashes_are_skipped`,
    //! `dash_lists_take_memory_from_the_document_until_the_last_state_drops_them`). The other
    //! hostile cases of M19 are in [`OTHER_HOSTILE`]: the gradients (step 3a), the units (3b), the
    //! virtual time and the focus fixup (4a), the animation frame budget (4b) and the shadow cache
    //! (5b).
    //!
    //! The other targets (step 6a, release build, against M18 step 7a, `out/m18-s7a/`): JavaScript
    //! off (`just compare --all`): all 11 older rows equal to 4 digits; JavaScript on (`swbtools
    //! compare --js --all`): equal in every row but `js-ars-technica` pixels 0.9990 (M18 0.9980;
    //! its A/B headline test uses `Math.random()`: 0.9980 to 0.9990 from run to run),
    //! `js-super-on-and-off-road` pixels 0.9865 (M18 0.5145: the virtual time inside a task of step
    //! 4a ended the M18 backlog problem) and `js-videojs` and `js-videojs-player` pixels 0.0002 and
    //! 0.0001 lower; the media build equal to M18. `fixture_scores.rs` is the ratchet of the JS-off
    //! rows ([`super::guards::the_game_fixture_is_ratcheted_at_its_score_after_step_3`]).
    //!
    //! No script error: `rts_game.rs` counts a console error of the game's page as a difference
    //! in every case ([`super::guards::the_game_test_counts_a_console_error_as_a_difference`]);
    //! `ars_technica.rs` `ars_technica_works_with_javascript_on` (needs the local fixture
    //! `fixtures/js/ars-technica`: returns early without it); in the logs of step 6a's JavaScript-on
    //! run (`out/compare/js-*/swb.log`, not committed) swb's console shows errors only on
    //! `js-craigslist-search` (as in M18; four `svs-boot-injectJs-error` lines, for four scripts
    //! that are not in the fixture).
    //!
    //! Departures and open: swb's console on the other targets was not compared with Chromium's
    //! (the tools keep no console for Chromium: the same open point as M18 item 9; the
    //! other targets' script errors are what swb's log shows, and no test checks them); the
    //! hostile set was not run with the media build in this step.
    //!
    //! What no test checks: Chromium's console of the other targets, the hostile set with the
    //! media build, and the strokes' cost in real time (the cases have time limits only).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/canvas/src/stroke/tests.rs",
            "huge_values_draw_nothing_or_stay_bounded",
        ),
        (
            "crates/canvas/src/stroke/tests.rs",
            "tiny_patterns_draw_nothing_and_too_many_dashes_are_solid",
        ),
        (
            "crates/canvas/src/stroke/tests.rs",
            "far_segments_and_dashes_are_skipped",
        ),
        (
            "crates/canvas/src/stroke/tests.rs",
            "dash_lists_take_memory_from_the_document_until_the_last_state_drops_them",
        ),
        (
            "crates/engine/tests/fixture_scores.rs",
            "fixture_geometry_scores_do_not_regress",
        ),
        (
            "crates/automation/tests/ars_technica.rs",
            "ars_technica_works_with_javascript_on",
        ),
        super::GAME_TEST,
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/swbtools/hostile_cases/canvas.py",
        "fixtures/scores.json",
    ];

    /// The hostile stroke cases (the functions in `hostile_cases/canvas.py`).
    pub(super) const HOSTILE: &[&str] = &[
        "canvas_stroke_huge_widths",
        "canvas_stroke_dashes",
        "canvas_stroke_million_segments",
        "canvas_stroke_million_subpaths",
        "canvas_stroke_many_dash_lists",
        "canvas_stroke_curve_spans",
        "canvas_stroke_bad_numbers",
    ];

    /// The kinds of item 8 and their cases (a case may serve several kinds).
    pub(super) const HOSTILE_KINDS: &[(&str, &[&str])] = &[
        (
            "huge widths",
            &["canvas_stroke_huge_widths", "canvas_stroke_bad_numbers"],
        ),
        (
            "long dash lists and tiny dashes",
            &["canvas_stroke_dashes", "canvas_stroke_many_dash_lists"],
        ),
        (
            "NaN and infinite arguments",
            &["canvas_stroke_bad_numbers", "canvas_stroke_dashes"],
        ),
        (
            "huge miter limits",
            &["canvas_stroke_huge_widths", "canvas_stroke_bad_numbers"],
        ),
        (
            "paths with millions of segments",
            &[
                "canvas_stroke_million_segments",
                "canvas_stroke_million_subpaths",
                "canvas_stroke_curve_spans",
            ],
        ),
    ];

    /// The other hostile cases of M19 (file, function): they check the other steps' work.
    pub(super) const OTHER_HOSTILE: &[Named] = &[
        (
            "tools/swbtools/hostile_cases/static_css.py",
            "radial_gradient_extreme_values",
        ),
        (
            "tools/swbtools/hostile_cases/static_css.py",
            "radial_gradient_many_stops",
        ),
        (
            "tools/swbtools/hostile_cases/static_css.py",
            "repeating_radial_gradient_tiny_periods",
        ),
        (
            "tools/swbtools/hostile_cases/static_css.py",
            "radial_gradient_masks",
        ),
        (
            "tools/swbtools/hostile_cases/static_css.py",
            "radial_gradient_tiles_in_60000_boxes",
        ),
        (
            "tools/swbtools/hostile_cases/fonts.py",
            "font_ch_ex_without_glyphs",
        ),
        (
            "tools/swbtools/hostile_cases/fonts.py",
            "font_ch_ex_many_faces",
        ),
        (
            "tools/swbtools/hostile_cases/virtual_time.py",
            "virtual_time_endless_wait",
        ),
        (
            "tools/swbtools/hostile_cases/virtual_time.py",
            "virtual_time_many_reads",
        ),
        (
            "tools/swbtools/hostile_cases/virtual_time.py",
            "focus_fixup_100000_changes",
        ),
        (
            "tools/swbtools/hostile_cases/dom.py",
            "raf_slow_frames_past_the_budget_js_on",
        ),
        (
            "tools/swbtools/hostile_cases/dom.py",
            "raf_many_slow_callbacks_in_one_frame_js_on",
        ),
        (
            "tools/swbtools/hostile_cases/dom.py",
            "timer_slow_tasks_js_on",
        ),
        (
            "tools/swbtools/hostile_cases/raster_cache.py",
            "cache_many_distinct_shadows",
        ),
        (
            "tools/swbtools/hostile_cases/raster_cache.py",
            "cache_animated_shadow",
        ),
        (
            "tools/swbtools/hostile_cases/raster_cache.py",
            "cache_moving_shadow",
        ),
        (
            "tools/swbtools/hostile_cases/raster_cache.py",
            "cache_huge_shadow",
        ),
    ];
}

// ----- The guards -----

mod guards {
    //! The guards of the file (the module docs of the file).

    use serde_json::Value;

    use super::{
        Named, item1_interface as i1, item2_boot_and_title as i2, item3_strokes as i3,
        item4_mouse as i4, item5_minimap_and_panels as i5, item6_keyboard as i6, item7_gui as i7,
        item8_hostile as i8,
    };
    use crate::common::exit_guards::{
        check_probe_cases, defines, hostile_functions, probe_cases, read,
    };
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

    /// The ignored test of `rts_game.rs`.
    const IGNORED_GAME_TEST: Named = (
        "crates/automation/tests/rts_game.rs",
        "every_case_of_the_strategy_game_matches_chromium_but_the_departures",
    );

    /// Each test that a map names is defined in its file as a test that runs (the ignored test
    /// of `rts_game.rs` as a test with `#[ignore]`), each file exists, and each other hostile
    /// case that item 8 names is defined in its module.
    #[test]
    fn every_test_of_the_maps_exists() {
        let mut problems = Vec::new();
        for (item, tests, files) in all() {
            for (file, name) in tests {
                let ignored = (*file, *name) == IGNORED_GAME_TEST;
                match std::fs::read_to_string(repo_root().join(file)) {
                    Ok(source) if defines(file, &source, name, ignored) => {}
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
        for (file, name) in i8::OTHER_HOSTILE {
            match std::fs::read_to_string(repo_root().join(file)) {
                Ok(source) if defines(file, &source, name, false) => {}
                Ok(_) => problems.push(format!("item 8: {file} has no case {name}")),
                Err(e) => problems.push(format!("item 8: {file}: {e}")),
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The quoted names in the constant `name` of `source` (`const NAME: &[&str] = &[...];`).
    fn quoted_names(source: &str, name: &str) -> Vec<String> {
        let list = source
            .split(&format!("const {name}"))
            .nth(1)
            .and_then(|s| s.split("];").next())
            .unwrap_or_else(|| panic!("rts_game.rs has {name}"));
        list.split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    }

    /// `rts_game.rs` has two tests: the one that `just check` runs, with `check_cases(true)` (the
    /// `SUBSET`), and the ignored one that runs all cases with `check_cases(false)`. The subset
    /// has a case of each of the items 2, 4, 5 and 6, and its names are cases of the probe file.
    #[test]
    fn the_ignored_test_of_all_cases_is_ignored_and_the_subset_covers_each_item() {
        let file = "crates/automation/tests/rts_game.rs";
        let source = read(file);
        let (subset_file, subset_name) = super::GAME_TEST;
        assert!(defines(subset_file, &source, subset_name, false));
        assert!(
            defines(file, &source, IGNORED_GAME_TEST.1, true),
            "the test of all cases is not an ignored test"
        );
        for (test, argument) in [
            (subset_name, "check_cases(true)"),
            (IGNORED_GAME_TEST.1, "check_cases(false)"),
        ] {
            let body = source
                .split(&format!("fn {test}()"))
                .nth(1)
                .and_then(|s| s.split("\n}").next())
                .expect("the test has a body");
            assert!(body.contains(argument), "{test} does not call {argument}");
        }
        let subset = quoted_names(&source, "SUBSET");
        let cases = probe_cases("tools/probes/rts-game.json");
        for name in &subset {
            assert!(cases.contains(name), "SUBSET has {name}, no probe case");
        }
        for (item, list) in [
            ("item 2", i2::CASES),
            ("item 4", i4::CASES),
            ("item 5", i5::CASES),
            ("item 6", i6::CASES),
        ] {
            assert!(
                subset.iter().any(|s| list.contains(&s.as_str())),
                "the subset that `just check` runs has no case of {item}"
            );
        }
    }

    /// Every case of `rts-game.json` has Chromium's answer with rows and belongs to one of the
    /// items 2 and 4 to 6 (a case in two items is allowed); the test of `rts_game.rs` runs each of
    /// them (the ignored test all, the other a subset).
    #[test]
    fn every_game_case_has_an_answer_and_an_item() {
        let problems = check_probe_cases(
            "tools/probes/rts-game.json",
            "crates/engine/tests/data/rts-game.json",
            35,
            &[
                ("item 2", i2::CASES),
                ("item 4", i4::CASES),
                ("item 5", i5::CASES),
                ("item 6", i6::CASES),
            ],
        );
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// Every case of `canvas-strokes.json` has Chromium's answer and belongs to item 3.
    #[test]
    fn every_stroke_case_has_an_answer_and_belongs_to_item_3() {
        let problems = check_probe_cases(
            "tools/probes/canvas-strokes.json",
            "crates/engine/tests/data/canvas-strokes.json",
            30,
            &[("item 3", i3::CASES)],
        );
        assert!(problems.is_empty(), "{}", problems.join("\n"));
        assert_eq!(i3::CASES.len(), 30);
    }

    /// Every case of `css-radial-gradient.json`, `css-ch-unit.json` and `rts-interface.json` has
    /// Chromium's answer and belongs to item 1.
    #[test]
    fn every_interface_case_has_an_answer_and_belongs_to_item_1() {
        for (probe, answers, count, list) in [
            (
                "tools/probes/css-radial-gradient.json",
                "crates/engine/tests/data/css-radial-gradient.json",
                28,
                i1::GRADIENT_CASES,
            ),
            (
                "tools/probes/css-ch-unit.json",
                "crates/engine/tests/data/css-ch-unit.json",
                5,
                i1::CH_CASES,
            ),
            (
                "tools/probes/rts-interface.json",
                "crates/engine/tests/data/rts-interface.json",
                6,
                i1::INTERFACE_CASES,
            ),
        ] {
            let problems = check_probe_cases(probe, answers, count, &[("item 1", list)]);
            assert!(problems.is_empty(), "{}", problems.join("\n"));
            assert_eq!(list.len(), count);
        }
    }

    /// The 7 hostile stroke cases of item 8 are the `canvas_stroke_*` cases of
    /// `hostile_cases/canvas.py`, no more and no fewer (a helper does not start with
    /// `canvas_`), each function of the module has its decorator, and each kind that item 8
    /// names has cases that exist.
    #[test]
    fn the_hostile_stroke_cases_are_in_the_set() {
        let path = "tools/swbtools/hostile_cases/canvas.py";
        let (all_cases, decorators) = hostile_functions(path, "canvas_");
        assert_eq!(
            decorators,
            all_cases.len(),
            "a case has no decorator or a helper has one"
        );
        let (strokes, _) = hostile_functions(path, "canvas_stroke_");
        let mut expected = i8::HOSTILE.to_vec();
        expected.sort_unstable();
        assert_eq!(
            strokes, expected,
            "the stroke cases of canvas.py and of item 8 differ"
        );
        assert_eq!(strokes.len(), 7);
        assert_eq!(i8::HOSTILE_KINDS.len(), 5);
        for (kind, names) in i8::HOSTILE_KINDS {
            assert!(!names.is_empty(), "the kind {kind} has no case");
            for name in *names {
                assert!(
                    i8::HOSTILE.contains(name),
                    "{kind}: {name} is no hostile stroke case"
                );
            }
        }
        // Each case serves a kind.
        for name in i8::HOSTILE {
            assert!(
                i8::HOSTILE_KINDS.iter().any(|(_, l)| l.contains(name)),
                "{name} serves no kind"
            );
        }
    }

    /// `rts_game.rs` adds a row for the console errors of the page (`add_console_errors` of
    /// `common/game_probe.rs`, which `race_game.rs` shares) and counts it as a difference in the
    /// state, so that a script error that Chromium does not have fails the case (works items 2
    /// and 8).
    #[test]
    fn the_game_test_counts_a_console_error_as_a_difference() {
        let source = read("crates/automation/tests/rts_game.rs");
        let call = "add_console_errors(&page, &mut rows);";
        let after = source
            .split(call)
            .nth(1)
            .unwrap_or_else(|| panic!("run_case no longer calls {call}"));
        assert!(
            after.trim_start().starts_with("Ok(rows)"),
            "run_case no longer returns the rows after the console row"
        );
        let shared = read("crates/automation/tests/common/game_probe.rs");
        let function = shared
            .split("pub(crate) fn add_console_errors")
            .nth(1)
            .expect("game_probe.rs has add_console_errors");
        let block = function.split("\n}\n").next().unwrap();
        assert!(
            block.contains("console_errors(page)")
                && block.contains("label: \"console errors\".to_owned()")
                && block.contains("state: true"),
            "a console error is no longer a difference in the state"
        );
    }

    /// The JS-off row of the game in `fixtures/scores.json` is not below its value after step 3
    /// (geometry and relative and size 1.0, pixels 0.9996): the ratchet must not be lowered. The
    /// tool prints the pixel score rounded (0.9997) and stores it rounded down to 4 digits
    /// (`floor4` in `tools/swbtools/compare.py`).
    #[test]
    fn the_game_fixture_is_ratcheted_at_its_score_after_step_3() {
        let scores: Value = serde_json::from_str(&read("fixtures/scores.json")).unwrap();
        let row = &scores["senko-rts"];
        for (key, least) in [
            ("geometry", 1.0),
            ("pixels", 0.9996),
            ("relative", 1.0),
            ("size", 1.0),
        ] {
            let value = row[key]
                .as_f64()
                .unwrap_or_else(|| panic!("{key} of the game's row"));
            assert!(
                value >= least,
                "{key} of the game's row is {value}, below {least}"
            );
        }
    }
}
