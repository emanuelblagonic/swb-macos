//! M28 step 10, the exit test: each of the 10 works items of M28 (`docs/milestone-records.md`,
//! "M28", "M28 plan", and the sections "M28 step N: results") against its tests, one
//! module per item, with the verdict of the item. A module starts with the map: the tests, the
//! probe files and cases with the answer files, the tool runs (with the step that ran them and
//! the numbers), the hostile cases, the departures with their backlog lines, and what no test
//! checks. The pattern is `m27_exit.rs`; the helpers of the guards are in
//! `crates/engine/tests/common/exit_guards.rs` (`check_probe`, `Files`, `backlog_items`, ...).
//!
//! This file reads the repository's files only: it needs no Chromium, no network, no local
//! fixture, no GPU and no display, so it runs in every build. The guards check that a named
//! function is a `#[test]` (or a `family!` test, or a Python `def`) in its file (the source), not
//! that it runs in this build.
//!
//! The tool runs are those of the steps that the maps name: steps 1 to 9 (the probes in Chromium
//! 148, three equal runs each, and the hostile cases) and the exit measurements at `e3cc702d`,
//! the commit of step 9 (`out/m28/exit/`, local; the base is the M27 exit, `out/m27/exit/`). This
//! step ran no tool run of its own.
//!
//! # Verdicts
//!
//! | Item | Verdict |
//! |------|---------|
//! | 1. CSS nesting | met with departures: step 1 (ADR 0074); `css_nesting.rs`, `css-nesting.json` (216 cases); 5 departure entries (6 rows), none about nesting itself; four hostile cases |
//! | 2. The scroll that moves pixels | met, exact: step 2 (ADR 0075); `scroll_oracle.rs`, `paint/src/damage/scroll/tests.rs`; every frame after a scroll equals a full raster byte for byte (the oracle has no tolerance: a guard of this file); two hostile cases |
//! | 3. The Web Animations API | met with departures: steps 3a and 3b (ADR 0076); `script_animations.rs`, `web-animations.json` (7 cases, 95 rows); 5 departure entries, one of them (the composite order of a CSS animation that the next style change creates) a decision for the owner's review; ten hostile cases |
//! | 4. `aspect-ratio` on controls | met with departures: step 4 (ADR 0077 section 1); `aspect_ratio_controls.rs`, `aspect-ratio-controls.json` (551 cases); 43 departure rows; three hostile cases |
//! | 5. The small properties and the rare records | met with departures: step 5 (ADR 0077 sections 2 to 8); `css_second_set_small.rs`, `css-second-set-small.json` (115 cases); 22 departure rows (8 of `js` answers, 14 of other rows; 30 before ADR 0208); five hostile cases |
//! | 6. `border-image` | met with departures: step 6 (ADR 0077 section 10); `border_image.rs`, `border-image.json` (145 cases); 34 departure rows (30 of `js` answers, 4 of other rows); five hostile cases |
//! | 7. 3D transforms | met with departures: step 7 (ADR 0077 section 11); `transforms_3d.rs`, `transforms-3d.json` (38 cases); 4 departure rows (1 of `js` answers, 3 of pixels); five hostile cases |
//! | 8. Smooth scrolling | met: step 8 (ADR 0077 section 12); `smooth_scrolling.rs`, `smooth-scrolling.json` (38 cases); no departure row; the tolerances of the real-time samples are departures in effect, named in the test; the animated wheel and keys in the GUI are a decision for the owner's review; five hostile cases |
//! | 9. Scroll snap | met with departures: step 9 (ADR 0077 section 13); `scroll_snap.rs`, `scroll-snap.json` (148 cases); 18 departure rows; four hostile cases |
//! | 10. Exit | met: measured at `e3cc702d` (`out/m28/exit/`): page fixtures 14 of 14 equal to the M27 exit; JavaScript fixtures 17 rows, equal or higher; hostile set: default build 1,022 cases, 976 ok, the known failure `nest-div-100000`, 43 skipped, two cases that failed in the full run and pass alone; media build 42 of 42; WebGL build 10 of 10 |
//!
//! # The tests of this file
//!
//! - [`guards::every_test_of_the_map_exists`]: each test that a map or a probe part names is a
//!   `#[test]` (Rust; also a `family!` test), or a `def` (Python), in its file; each named file
//!   exists.
//! - [`guards::every_probe_case_has_its_answer_and_a_test`]: every case of the 8 probe files
//!   that M28 added (`git diff --name-status 58787c54 HEAD -- tools/probes`: 1,258 cases in all)
//!   is claimed by one part of its map, has its answer (Chromium 148) with rows, and has a test
//!   (or a reason that starts with `backlog:` or `tool:`) that names the probe file and the
//!   answer file; each answer file holds exactly the cases that the maps give it. No other probe
//!   file of the M28 areas exists.
//! - [`guards::the_departure_tables_have_the_sizes_of_the_maps`]: the rows of the `DEPARTURES`
//!   and `OTHER_DEPARTURES` tables of the M28 probe tests.
//! - [`guards::the_backlog_lines_of_the_maps_exist`]: each departure that a map gives to the
//!   backlog has its item in the backlog of `docs/roadmap.md` (also the line of the M28 exit in
//!   "Load-sensitive tests").
//! - [`guards::the_hostile_cases_are_exactly_the_named_ones`]: the 43 cases of the 9 hostile files
//!   of M28.
//! - [`guards::the_damage_oracle_compares_through_the_tested_function`]: item 2's exactness guard
//!   (the unit test of `first_difference` exists; `step` compares only through it).
//! - [`guards::the_scores_of_the_fixtures_are_at_least_the_ones_of_item_10`]: the 14 rows of
//!   `fixtures/scores.json` (the file did not change in M28).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]
// The module docs name `Element.animate()`, `DocumentTimeline` and others as the text of the
// maps.
#![allow(clippy::doc_markdown)]

mod common;

use common::exit_guards::Named;

// The test files that many parts name.
const NESTING: &str = "crates/engine/tests/css_nesting.rs";
const ORACLE: &str = "crates/engine/tests/scroll_oracle.rs";
const ANIMATIONS: &str = "crates/engine/tests/script_animations.rs";
const ASPECT: &str = "crates/engine/tests/aspect_ratio_controls.rs";
const SMALL: &str = "crates/engine/tests/css_second_set_small.rs";
const BORDER_IMAGE: &str = "crates/engine/tests/border_image.rs";
const TRANSFORMS_3D: &str = "crates/engine/tests/transforms_3d.rs";
const SMOOTH: &str = "crates/engine/tests/smooth_scrolling.rs";
const SNAP: &str = "crates/engine/tests/scroll_snap.rs";
const DAMAGE: &str = "crates/engine/tests/common/damage.rs";
const DAMAGE_ORACLE_TESTS: &str = "crates/engine/tests/damage_oracle.rs";

// The ADR of the later steps.
const ADR_0074: &str = "docs/adr/0074-css-nesting.md";
const ADR_0075: &str = "docs/adr/0075-scroll-moves-pixels.md";
const ADR_0076: &str = "docs/adr/0076-web-animations-api.md";
const ADR_0077: &str = "docs/adr/0077-css-properties-second-set.md";

// The hostile files of M28 (each one is checked by `the_hostile_cases_are_exactly_the_named_ones`).
const NESTING_PY: &str = "tools/swbtools/hostile_cases/css_nesting.py";
const SHIFT_PY: &str = "tools/swbtools/hostile_cases/scroll_shift.py";
const ANIMATIONS_PY: &str = "tools/swbtools/hostile_cases/web_animations.py";
const ASPECT_PY: &str = "tools/swbtools/hostile_cases/aspect_ratio.py";
const SMALL_PY: &str = "tools/swbtools/hostile_cases/css_small_properties.py";
const BORDER_IMAGE_PY: &str = "tools/swbtools/hostile_cases/border_image.py";
const TRANSFORMS_3D_PY: &str = "tools/swbtools/hostile_cases/transforms_3d.py";
const SMOOTH_PY: &str = "tools/swbtools/hostile_cases/smooth_scrolling.py";
const SNAP_PY: &str = "tools/swbtools/hostile_cases/scroll_snap.py";

// ----- Item 1: CSS nesting -----

mod item1_css_nesting {
    //! Works item 1: CSS Nesting 1 (ADR 0074): style rules in style rules, `&` at any place in a
    //! selector, nested selectors with a leading combinator or without `&`, `@media`, `@supports`,
    //! `@container` and `@layer` in style rules, declarations after nested rules
    //! (`CSSNestedDeclarations`), the specificity of `&` as that of `:is()`; the CSSOM:
    //! `CSSStyleRule.cssRules`, `insertRule()`, `deleteRule()`, `selectorText` and `cssText`.
    //! The parser keeps `&`; the stylist resolves it (the compounds of a parent of one selector
    //! for a leftmost `&`, else `:is()`) with caps of 2^14 components for a list and 2^18 for a
    //! stylist (a warning). A top-level `&` is `:scope` with specificity 0. Verdict: **met with
    //! departures** (step 1).
    //!
    //! The probe: `css-nesting.json` (216 cases; answers `crates/engine/tests/data/css-nesting.json`,
    //! Chromium 148, three equal runs): the fork's sheets and script changes and the points that
    //! they lack. `css_nesting.rs` runs each case (`js`, `style` and `boxes` rows) and the case of
    //! `github-css.json` that nests. Unit tests: the selector code of `swb-css`
    //! (`selector/nesting.rs`), the stylist and the sheet code of `swb-style`.
    //!
    //! The tool run: step 1. Hostile: `css_nesting.py`, 4 cases: 10,000 nested levels, selectors
    //! that grow at each of 30 levels, 100,000 nested rules in one rule, an `insertRule` loop.
    //! Cost on pages without nesting: the style sheet stage of the GitHub fixture +2.2 %, the
    //! style stage +1 %.
    //!
    //! Departures: the 5 entries (6 rows) of `DEPARTURES` of `css_nesting.rs`, none about
    //! nesting: `getComputedStyle(e, '::first-line')` and `'::selection'` give the element's style
    //! (the controls without nesting differ the same way: 4 entries), and `insertRule` of a style
    //! rule with a stray `}` after it (Chromium takes the first rule, swb throws; 1 entry with 2
    //! rows). Backlog lines: the two items that name `css-nesting.json`. Changed from the fork:
    //! `insertRule` of an `@layer` block into a style rule throws `HierarchyRequestError`, as in
    //! Chromium 148.
    //!
    //! What no test checks: the cost numbers above (a tool run).

    use super::{ADR_0074, NESTING, NESTING_PY, Named};

    pub(super) const TESTS: &[Named] = &[
        (NESTING, "the_probe_cases_match_chromium"),
        (NESTING, "departures_have_a_reason_and_name_a_case"),
        (NESTING, "styles_follow_changes_of_states_parents_and_rules"),
        (NESTING, "many_nested_rules_in_a_long_list_are_bounded"),
        (NESTING, "growing_selectors_are_bounded"),
        (
            "crates/css/src/selector/nesting.rs",
            "the_implied_nesting_selector",
        ),
        (
            "crates/css/src/selector/nesting.rs",
            "the_parent_replaces_the_nesting_selector",
        ),
        (
            "crates/style/src/stylist.rs",
            "nested_rules_are_resolved_in_the_stylist",
        ),
        (
            "crates/style/src/stylist.rs",
            "nested_selectors_are_bounded",
        ),
        (
            "crates/style/src/cssom/sheet/tests.rs",
            "rules_inside_a_style_rule",
        ),
    ];

    /// Hostile: `css_nesting.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (NESTING_PY, "css_nesting_10000_deep"),
        (NESTING_PY, "css_nesting_growing_selectors_30_levels"),
        (NESTING_PY, "css_nesting_100000_rules_in_one_rule"),
        (NESTING_PY, "css_nesting_insert_rule_loop"),
    ];

    pub(super) const FILES: &[&str] = &[
        ADR_0074,
        "crates/css/src/selector/nesting.rs",
        "crates/engine/tests/data/css-nesting-site.json",
    ];
}

// ----- Item 2: the scroll that moves pixels -----

mod item2_scroll_moves_pixels {
    //! Works item 2: a scroll of the viewport by whole device pixels at an equal scale moves the
    //! pixels of the last frame and draws only what differs: the strips that it exposes, the
    //! fixed and sticky boxes and what the edge of the viewport cuts (ADR 0075). The rule: each
    //! frame after a scroll equals a full raster of that frame, byte for byte; the damage oracle
    //! of the tests has no tolerance (the fork allowed 1 % of the pixels off by 2 levels). The
    //! raster subtracts the scroll offset after scaling, rounds halves up and draws linear
    //! gradients in bands of 256 device rows; the damage adds what the raster cannot draw alike at
    //! the two offsets (paths whose coordinates cross a power of two, images at other scales than
    //! powers of two, strokes in device px, transforms that are not translations, masks, frames,
    //! the bottom band of a rounded border with its top band). Verdict: **met, exact** (step 2).
    //!
    //! The tests: `scroll_oracle.rs` (sessions of boxes, groups with fixed content, images,
    //! canvases, view changes between scrolls, wheel and key scrolls with animations, and, in
    //! the later steps, border images, 3D transforms, smooth scrolls, snap scrolls, and the page
    //! fixtures; each frame goes through `DamageOracle::step`) and the unit tests of
    //! `paint/src/damage/scroll/tests.rs` (random scrolls against a full raster, whole device
    //! pixels, the covered cells, the parts that do not overlap, the exactness of `tiny-skia` for
    //! paths in one binade and for images at powers of two). The guard
    //! `the_damage_oracle_compares_through_the_tested_function` checks that the unit test
    //! `first_difference_finds_one_level_in_one_channel_of_one_pixel` exists (it fails when the
    //! comparison allows a difference) and that `step` of `common/damage.rs` compares only through
    //! `first_difference` (2 calls, 2 panics).
    //!
    //! The tool run: step 2: a wheel step (median, empty raster caches) on github-swb 5.7 to
    //! 3.5 ms at scale 1 and 16.3 to 9.0 ms at scale 2; Wikipedia and BBC about equal (BBC's
    //! fixed layer covers the viewport). The gradient bands change 4 snapshot files by at most 2
    //! levels (the pixel scores count differences above 32 levels). Hostile: `scroll_shift.py`,
    //! 2 cases: 20,000 rounded boxes, and gradients and paths across bands.
    //!
    //! Departures: none in the pixels. Backlog line: "What a scroll of the viewport still draws
    //! anew (ADR 0075, M28 step 2)": what the damage still redraws (a cost, not a difference).
    //!
    //! What no test checks: the timings above (a tool run, the GUI latency tool); the real GUI
    //! compositor (the oracle runs `Page::render_update`, as the GUI's composer does). The unit
    //! test `random_scrolls_render_like_a_full_raster` of `paint/src/damage/scroll/tests.rs`
    //! measures each pixel with `abs_diff(..).max()` over its channels and fails on any
    //! difference above 0 (`d.pixels > 0`): that is exact. Its count of pixels above 2 levels
    //! (`beyond`) is only part of the failure text. No guard reads that file.

    use super::{ADR_0075, DAMAGE, DAMAGE_ORACLE_TESTS, Named, ORACLE, SHIFT_PY};

    const TESTS_FILE: &str = "crates/paint/src/damage/scroll/tests.rs";

    pub(super) const TESTS: &[Named] = &[
        (ORACLE, "script_scrolls_of_boxes"),
        (ORACLE, "script_scrolls_of_groups_with_fixed_content"),
        (ORACLE, "script_scrolls_of_images"),
        (ORACLE, "script_scrolls_of_canvases"),
        (ORACLE, "scrolls_between_zoom_resize_and_scale_changes"),
        (ORACLE, "wheel_and_key_scrolls_with_animations"),
        (ORACLE, "scrolls_of_page_fixtures"),
        (
            DAMAGE_ORACLE_TESTS,
            "first_difference_finds_one_level_in_one_channel_of_one_pixel",
        ),
        (TESTS_FILE, "random_scrolls_render_like_a_full_raster"),
        (TESTS_FILE, "a_shift_moves_the_pixels"),
        (TESTS_FILE, "a_shift_is_a_whole_number_of_device_px"),
        (TESTS_FILE, "the_covered_cells_are_inside_the_damage"),
        (TESTS_FILE, "the_parts_do_not_overlap"),
        (
            TESTS_FILE,
            "a_scroll_by_more_than_the_viewport_is_a_full_raster",
        ),
        (TESTS_FILE, "tiny_skia_moves_paths_in_one_binade_exactly"),
        (
            TESTS_FILE,
            "tiny_skia_moves_images_scaled_by_powers_of_two_exactly",
        ),
    ];

    /// Hostile: `scroll_shift.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (SHIFT_PY, "scroll_shift_20000_rounded_boxes"),
        (SHIFT_PY, "scroll_shift_gradients_and_paths_across_bands"),
    ];

    pub(super) const FILES: &[&str] = &[
        ADR_0075,
        DAMAGE,
        "crates/paint/src/damage/scroll.rs",
        "docs/adr/0044-css-animations-and-transitions.md",
    ];
}

// ----- Item 3: the Web Animations API -----

mod item3_web_animations {
    //! Works item 3: the Web Animations API (ADR 0076): `Element.animate()`; the constructors of
    //! `Animation`, `KeyframeEffect`, `DocumentTimeline` and `AnimationPlaybackEvent`; the
    //! methods and attributes of `Animation` (`play()`, `pause()`, `finish()`, `cancel()`,
    //! `reverse()`, `updatePlaybackRate()`, `persist()`, `commitStyles()`), of the effects
    //! (`getTiming()`, `updateTiming()`, `setKeyframes()`, `getComputedTiming()`); the events
    //! `finish`, `cancel` and `remove`; the effect stack of each property with `replace`, `add`
    //! and `accumulate`; implicit keyframes; the removal of replaced animations. Records are of the
    //! same set as the CSS animations (one timeline, one frame schedule, the composited layers,
    //! the record limit), resting records cost no update; a late phase of the JS collector frees
    //! the animations of removed elements that nothing reaches. Verdict: **met with departures**
    //! (steps 3a and 3b).
    //!
    //! The probe: `web-animations.json` (7 cases, 95 rows; answers
    //! `crates/engine/tests/data/web-animations.json`, Chromium 148). `script_animations.rs` runs
    //! each case with the scripts of `tests/script_animations/*.js` in a page in virtual time and
    //! compares each row with Chromium's value; the other tests are the cost and lifetime tests
    //! (finished animations need no updates, the most animations of a page, animations without
    //! references, lost elements, hostile times, effects that callbacks move). `finish()` and
    //! `cancel()` queue their event only if a listener exists at the call, as in Chromium 148.
    //! Unit test: `crates/js/tests/late_roots.rs` (the late phase).
    //!
    //! The tool run: steps 3a and 3b. Hostile: `web_animations.py`, 10 cases (5 of each step): at
    //! most 2.6 s and 469 MiB. Cost: the animation stage of a stress page (2,000 elements with 2
    //! CSS animations each) within the noise of the base.
    //!
    //! Departures: the 4 entries of `DEPARTURES` of `script_animations.rs`: `cssOffset` names no
    //! property (swb has no `offset` shorthand); the composite order of a CSS animation that the
    //! next style change creates (swb keeps Web Animations 1 section 5.4.2 always, Chromium 148
    //! puts the CSS animation above the script's one when no style flush lies between; a decision
    //! for the owner's review, ADR 0076 section 11); the `animation-*` properties after
    //! `setKeyframes()`; `startTime` while a pause is pending. (`getTiming()` of a CSS animation
    //! computes the style first since ADR 0211.) Backlog lines: "Web Animations (M28 step 3b departures, ADR 0076
    //! section 11)", and the harness order of `ready` and `finished` (step 3a).
    //!
    //! What no test checks: `offset` and `cssOffset` (not supported); scroll and view timelines
    //! for scripts (not in M28; those of style sheets: ADR 0210).

    use super::{ADR_0076, ANIMATIONS, ANIMATIONS_PY, Named};

    pub(super) const TESTS: &[Named] = &[
        (ANIMATIONS, "the_probe_cases_match_chromium"),
        (ANIMATIONS, "finished_animations_need_no_updates"),
        (
            ANIMATIONS,
            "a_script_animation_costs_the_updates_of_a_css_animation",
        ),
        (ANIMATIONS, "a_script_sees_every_frame_of_its_animation"),
        (ANIMATIONS, "the_most_animations_of_a_page"),
        (ANIMATIONS, "animations_without_references_make_room"),
        (
            ANIMATIONS,
            "promises_of_an_animation_without_references_settle",
        ),
        (ANIMATIONS, "animations_of_lost_elements_go"),
        (ANIMATIONS, "animations_that_a_script_can_reach_stay"),
        (
            ANIMATIONS,
            "events_of_an_animation_without_references_arrive",
        ),
        (ANIMATIONS, "hostile_times"),
        (ANIMATIONS, "an_effect_that_callbacks_move_around"),
        (ANIMATIONS, "elements_that_go_to_another_document"),
        (
            ANIMATIONS,
            "a_moving_getter_animates_the_element_where_it_is",
        ),
        (ANIMATIONS, "many_keyframes_and_properties"),
    ];

    /// Hostile: `web_animations.py` (the first five are of step 3a, the others of step 3b).
    pub(super) const HOSTILE: &[Named] = &[
        (ANIMATIONS_PY, "web_animations_100000_on_one_element"),
        (ANIMATIONS_PY, "web_animations_10000_elements"),
        (ANIMATIONS_PY, "web_animations_1000_offsets_200_properties"),
        (ANIMATIONS_PY, "web_animations_infinite_tiny_durations"),
        (ANIMATIONS_PY, "web_animations_animate_each_frame"),
        (ANIMATIONS_PY, "web_animations_commit_styles_loop"),
        (ANIMATIONS_PY, "web_animations_finish_chain"),
        (ANIMATIONS_PY, "web_animations_replaced_each_frame"),
        (ANIMATIONS_PY, "web_animations_rate_loop"),
        (ANIMATIONS_PY, "web_animations_lost_elements"),
    ];

    pub(super) const FILES: &[&str] = &[
        ADR_0076,
        "crates/engine/tests/script_animations/page.html",
        "crates/js/tests/late_roots.rs",
        "crates/style/src/animation/records/script.rs",
    ];
}

// ----- Item 4: aspect-ratio on controls -----

mod item4_aspect_ratio {
    //! Works item 4: `aspect-ratio` on form controls and on flex and grid containers (ADR 0077
    //! section 1): buttons, check boxes, radio buttons, selects and text areas follow the ratio
    //! in both axes, the other controls take their height from their width; a flex or grid
    //! container with a ratio grows to its content (a single-line row only to the items that do
    //! not stretch); a ratio item that stretches in a row takes its flex base size from the
    //! ratio. Chromium 148 differs from the fork in the select, the text area and the grid area;
    //! swb follows Chromium 148. A separate fix: the content of a button that is higher than the
    //! button starts at the top (osm-zagreb at 700 px moves 1 px). Verdict: **met with
    //! departures** (step 4).
    //!
    //! The probe: `aspect-ratio-controls.json` (551 cases, 670 box rows; answers
    //! `crates/engine/tests/data/aspect-ratio-controls.json`, Chromium 148). `aspect_ratio_controls.rs`
    //! runs each case and compares the border boxes. Unit tests: `layout/src/aspect.rs`.
    //!
    //! The tool run: step 4. Hostile: `aspect_ratio.py`, 3 cases: extreme values, 10,000 buttons
    //! in a wrapping flex container, grids nested 50 deep: at most 1 s and 229 MiB.
    //!
    //! Departures: the 43 rows of `DEPARTURES` and `FIELDS` of `aspect_ratio_controls.rs` (61 before this port,
    //! where a slider has its own size and boxes with a ratio have a least width; on macOS 18, because the fields
    //! have the sizes of Chrome): the intrinsic sizes of `color` and `date` fields and of list boxes, `file`
    //! inputs as buttons, ratios of 1e-9, baselines of clipped inline controls,
    //! `1fr 2fr` columns with ratio items. Backlog line: "Layout, `aspect-ratio` (M28 step 4, ADR
    //! 0077; ...)".
    //!
    //! What no test checks: the sizes of controls in a real window (the probe runs the engine).

    use super::{ASPECT, ASPECT_PY, Named};

    pub(super) const TESTS: &[Named] = &[
        (ASPECT, "the_probe_cases_match_chromium"),
        (ASPECT, "departures_have_a_reason_and_name_a_case"),
        (ASPECT, "nested_buttons_with_ratios_lay_out_in_time"),
        (
            "crates/layout/src/aspect.rs",
            "buttons_check_boxes_selects_and_text_areas_follow_the_ratio_in_both_axes",
        ),
        (
            "crates/layout/src/aspect.rs",
            "flex_and_grid_containers_grow_to_their_content",
        ),
        (
            "crates/layout/src/aspect.rs",
            "a_stretched_ratio_item_has_its_flex_base_size_from_the_ratio",
        ),
        (
            "crates/layout/src/aspect.rs",
            "a_button_with_overflowing_content_keeps_its_content_at_the_top",
        ),
    ];

    /// Hostile: `aspect_ratio.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (ASPECT_PY, "aspect_ratio_extreme_values"),
        (ASPECT_PY, "aspect_ratio_10000_buttons_in_wrapping_flex"),
        (ASPECT_PY, "aspect_ratio_nested_grids_50_deep"),
    ];

    pub(super) const FILES: &[&str] = &[
        super::ADR_0077,
        "crates/layout/src/aspect.rs",
        "crates/layout/src/flex.rs",
    ];
}

// ----- Item 5: the small properties and the rare records -----

mod item5_small_properties {
    //! Works item 5: the rare records (ADR 0077 section 2): two shared records behind
    //! `ComputedStyle` for the properties that few elements set (16 bytes per style, no change of
    //! the peak RSS of three page fixtures); `caret-color`, `scrollbar-color`, `text-align-last`,
    //! `quotes` with nested levels and `quotes: auto` per language (59 measured tags),
    //! `paint-order` on text, `background-blend-mode`; parsed without an effect:
    //! `scrollbar-gutter`, `break-*` with the `page-break-*` names, `orphans`, `widows`,
    //! `print-color-adjust`, `text-rendering`, `font-optical-sizing`, `forced-color-adjust`.
    //! `caret-color` and `scrollbar-color` interpolate. Wikipedia's page fixture changes
    //! (straight quotation marks, as in Chromium); the scores are equal. Verdict: **met with
    //! departures** (step 5).
    //!
    //! The probe: `css-second-set-small.json` (115 cases, 1,512 answers; answers
    //! `crates/engine/tests/data/css-second-set-small.json`, Chromium 148). `css_second_set_small.rs`
    //! runs each case (`js`, `rects` and `pixels` rows) with the tolerances `TOLERANCE`,
    //! `PIXEL_TOLERANCE` and `STROKE_EDGE_TOLERANCE`. Unit tests: `style/src/values/quotes.rs`,
    //! `style/src/properties/rare.rs`.
    //!
    //! The tool run: step 5. Hostile: `css_small_properties.py`, 5 cases: 100,000 nested `q`,
    //! quotes with 10,000 pairs, 10,000 backgrounds with blend modes, blend mode lists of 100,000,
    //! rare properties set and unset on 100,000 elements: at most 2.7 s and 713 MiB (each quote's
    //! pseudo style is a copy; bounded; backlog).
    //!
    //! Departures: the 21 rows: 8 of `DEPARTURES` (answers of `js` rows) and 13 of
    //! `OTHER_DEPARTURES` of `css_second_set_small.rs`: text is not justified (`text-align: justify`
    //! and `text-align-last: justify` align to the start),
    //! `caret-color: AccentColor`, the `page-break-*` names with `var()`, `scrollbar-gutter` takes
    //! no space, strokes of 20 px, the client rectangles of text that an
    //! ellipsis cuts, nested quotes of different languages, the ellipsis of `-webkit-line-clamp`
    //! (ADR 0077 "Departures"). Backlog line: "Small properties of M28 step 5 (ADR 0077)".
    //!
    //! What no test checks: `scrollbar-color` transitions on hover in videojs.org (backlog).

    use super::{Named, SMALL, SMALL_PY};

    pub(super) const TESTS: &[Named] = &[
        (SMALL, "small_properties_match_chromium"),
        (
            "crates/style/src/values/quotes.rs",
            "languages_have_their_marks",
        ),
    ];

    /// Hostile: `css_small_properties.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (SMALL_PY, "css_small_100000_nested_q"),
        (SMALL_PY, "css_small_quotes_with_10000_pairs"),
        (SMALL_PY, "css_small_10000_backgrounds_with_blend_modes"),
        (SMALL_PY, "css_small_blend_mode_lists_of_100000"),
        (
            SMALL_PY,
            "css_small_rare_properties_set_and_unset_on_100000_elements",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        super::ADR_0077,
        "crates/style/src/properties/rare.rs",
        "crates/style/src/values/quotes.rs",
    ];
}

// ----- Item 6: border-image -----

mod item6_border_image {
    //! Works item 6: `border-image` and `-webkit-border-image` (ADR 0077 section 10): the five
    //! longhands in the rare records, one display item of nine parts with the four repeat modes,
    //! images and gradients; copies counted only in the visible part (a part with more than 1,024
    //! is stretched). A border image is damage after a scroll that moves pixels; the scroll
    //! oracle stays exact (`script_scrolls_of_border_images`). Verdict: **met with departures**
    //! (step 6).
    //!
    //! The probe: `border-image.json` (145 cases: 131 pixel cases `px-*` and 14 `g-*` cases of
    //! the grammar; answers `crates/engine/tests/data/border-image.json`, Chromium 148).
    //! `border_image.rs` runs each case (`js`, `boxes`, `rects` and `pixels` rows; the pixels are
    //! compared point by point within `PIXEL_TOLERANCE` after the palette of the case).
    //!
    //! The tool run: step 6; no page fixture changes. Hostile: `border_image.py`, 5 cases: slices
    //! of 0 and a billion, widths of a billion and a ten thousandth, one-pixel copies on a
    //! 30,000 px box, 10,000 elements with gradients, an outset of a million: at most 0.3 s.
    //!
    //! Departures: the 34 rows: 30 of `DEPARTURES` and 4 of `OTHER_DEPARTURES` of `border_image.rs`:
    //! no interpolation (4 rows), a wrapped inline box (one image for each fragment), a fractional
    //! percentage slice with `round`, a conic gradient with `repeat`, the text of the longhands
    //! (`-webkit-mask-box-image` is unknown), image forms that the parser does not share with
    //! Chromium. Backlog lines: "`border-image` (M28 step 6, ADR 0077 section 10)" and
    //! "`border-image` (M28 step 6 review)" (the `PAINT` table).
    //!
    //! What no test checks: `box-decoration-break: clone` (not supported; backlog).

    use super::{BORDER_IMAGE, BORDER_IMAGE_PY, Named};

    pub(super) const TESTS: &[Named] = &[
        (BORDER_IMAGE, "border_images_match_chromium"),
        (
            "crates/engine/tests/scroll_oracle.rs",
            "script_scrolls_of_border_images",
        ),
    ];

    /// Hostile: `border_image.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (
            BORDER_IMAGE_PY,
            "border_image_slices_of_zero_and_one_billion",
        ),
        (
            BORDER_IMAGE_PY,
            "border_image_widths_of_one_billion_and_one_ten_thousandth",
        ),
        (
            BORDER_IMAGE_PY,
            "border_image_one_pixel_copies_on_a_30000_px_box",
        ),
        (
            BORDER_IMAGE_PY,
            "border_image_10000_elements_with_gradients",
        ),
        (BORDER_IMAGE_PY, "border_image_outset_of_one_million"),
    ];

    pub(super) const FILES: &[&str] = &[
        super::ADR_0077,
        "crates/style/src/properties/border_image.rs",
    ];
}

// ----- Item 7: 3D transforms -----

mod item7_transforms_3d {
    //! Works item 7: 3D transforms (ADR 0077 section 11): the 3D functions and individual
    //! properties, `perspective`, `perspective-origin`, `transform-style`, `backface-visibility`,
    //! interpolation by decomposition; a projective matrix in the fragment tree (affine matrices
    //! keep their paths), planes painted by depth, the part behind the eye cut, perspective layers
    //! drawn with an inverse mapping; the hit test and input use the projective map. Verdict:
    //! **met with departures** (step 7).
    //!
    //! The probe: `transforms-3d.json` (38 cases: 29 `px-*` pixel cases and the cases of the
    //! geometry, the grammar and the interpolation; answers
    //! `crates/engine/tests/data/transforms-3d.json`, Chromium 148). `transforms_3d.rs` runs each
    //! case (`js`, `boxes`, `hits` and `pixels` rows; the pixels within `PIXEL_TOLERANCE`).
    //! `script_scrolls_of_3d_transforms` of `scroll_oracle.rs`: the scroll oracle stays exact.
    //!
    //! The tool run: step 7; no page fixture changes. Pages without 3D: the display list build
    //! 0.015 to 0.03 ms slower. Hostile: `transforms_3d.py`, 5 cases: 1,000 nested `preserve-3d`
    //! levels, 10,000 planes in one context, `matrix3d()` of huge, tiny and singular values,
    //! `perspective` of 1 px and a ten thousandth, 3D animations on 1,000 elements: at most 0.35 s.
    //!
    //! Departures: the 4 rows: 1 of `DEPARTURES` (the `js` answer of paint containment) and 3 of
    //! `OTHER_DEPARTURES` (256 points of `px-card-contain-paint`, 2 and 3 edge points) of
    //! `transforms_3d.rs`: planes of a 3D context that cross are not split (the order comes from
    //! their centres); `contain: paint` and `content-visibility` flatten the space (as the
    //! specification says; Chromium 148 keeps it); a sticky box in a 3D space is not a plane. The
    //! reasons are in ADR 0077 "Departures", step 7; the backlog line "3D transforms (M28 step 7,
    //! ADR 0077 section 11, \"Departures\")" (area Layers, paint order and compositing) names the
    //! first three. The cost on pages without 3D has the backlog line "Pages without 3D
    //! transforms: the display list build" (area Performance).
    //!
    //! What no test checks: the cost on pages without 3D (a tool run).

    use super::{Named, TRANSFORMS_3D, TRANSFORMS_3D_PY};

    pub(super) const TESTS: &[Named] = &[
        (TRANSFORMS_3D, "transforms_3d_match_chromium"),
        (TRANSFORMS_3D, "hostile_3d_transforms_render_in_time"),
        (
            "crates/engine/tests/scroll_oracle.rs",
            "script_scrolls_of_3d_transforms",
        ),
    ];

    /// Hostile: `transforms_3d.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (TRANSFORMS_3D_PY, "preserve_3d_nested_1000_deep"),
        (TRANSFORMS_3D_PY, "planes_10000_in_one_context"),
        (TRANSFORMS_3D_PY, "matrix3d_huge_tiny_and_singular"),
        (TRANSFORMS_3D_PY, "perspective_1px_and_one_ten_thousandth"),
        (TRANSFORMS_3D_PY, "animation_3d_on_1000_elements"),
    ];

    pub(super) const FILES: &[&str] = &[super::ADR_0077];
}

// ----- Item 8: smooth scrolling -----

mod item8_smooth_scrolling {
    //! Works item 8: smooth scrolling (ADR 0077 section 12): `scroll-behavior`, the `behavior` of
    //! the script calls, `focus()`, fragment links and the history; Chromium 148's curve
    //! (`sqrt(d) / 60` s, at most 1.5 s, `cubic-bezier(0.4, 0, 0, 1)`) and start frame;
    //! `scrollend`. Measured: Chromium 148 on Linux animates the wheel (a notch of 120 px in
    //! about 195 ms) and the keys (150 ms); the GUI does the same, tests and the automation API
    //! scroll at once unless they turn it on (a decision for the owner's review). Verdict:
    //! **met** (step 8).
    //!
    //! The probe: `smooth-scrolling.json` (38 cases: 19 script cases, 12 window cases `wheel-*` and
    //! `key-*`, 7 cases of fragments, the history and reduced motion; answers
    //! `crates/engine/tests/data/smooth-scrolling.json`, Chromium 148, three runs: the first is the
    //! data). `script_cases_match_chromium` runs the script cases; the window cases run through
    //! `Page::wheel` and `Page::key_down` with `set_smooth_user_scroll(true)`; the fragment and
    //! history cases are the table of `fragments_and_the_history_scroll_smoothly`. The two
    //! `reduced-motion` cases have no test: swb ignores `prefers-reduced-motion` for scrolling,
    //! as Chromium 148 on Linux does (the case has the same answers without the setting).
    //!
    //! The tolerances of the real-time samples are departures in effect (Chromium's frames are not
    //! exactly 16.67 ms apart and its input arrives at a place in the frame that virtual time does
    //! not have): the curve within 2 px plus the slope times 1.5 ms, the lag between the last
    //! change and `scrollend` 1 to 4 frames against 1 to 3, a retarget within 4 px, the first
    //! frames within 3 px, the window cases within 12 % of the distance. The wheel durations (195
    //! and 170 ms) and the end of a gesture (520 ms) are fits (ADR 0077 "Departures"). `DEPARTURES`
    //! of the test has no row.
    //!
    //! The tool run: step 8; no page fixture changes. Hostile: `smooth_scrolling.py`, 5 cases:
    //! a retarget in every frame, 10,000 containers, a `scrollend` chain, 10 million px, 10,000
    //! calls in one task.
    //!
    //! What no test checks: the animated wheel and keys in the real window (the GUI path is
    //! tested through `Page`; the setting is a decision for the owner's review).

    use super::{Named, SMOOTH, SMOOTH_PY};

    pub(super) const TESTS: &[Named] = &[
        (SMOOTH, "script_cases_match_chromium"),
        (
            SMOOTH,
            "the_data_has_every_case_and_the_departures_name_queries",
        ),
        (SMOOTH, "the_duration_and_the_curve_follow_the_distance"),
        (SMOOTH, "a_call_from_a_task_starts_at_the_next_frame"),
        (SMOOTH, "a_smooth_scroll_takes_frames_and_ends_once"),
        (SMOOTH, "the_property_makes_scrolls_smooth"),
        (SMOOTH, "the_viewport_takes_the_value_of_the_root_element"),
        (SMOOTH, "focus_and_scroll_into_view_follow_the_property"),
        (SMOOTH, "the_user_stops_a_smooth_scroll"),
        (SMOOTH, "a_scroll_to_the_same_target_goes_on"),
        (SMOOTH, "fragments_and_the_history_scroll_smoothly"),
        (SMOOTH, "scrollend_follows_each_kind_of_scroll"),
        (SMOOTH, "scrollend_comes_after_the_last_step"),
        (SMOOTH, "a_wheel_notch_moves_in_about_195_ms"),
        (SMOOTH, "a_wheel_notch_in_a_container_moves_it"),
        (SMOOTH, "keys_move_in_150_ms_whatever_the_distance"),
        (SMOOTH, "quick_keys_add_up"),
        (SMOOTH, "the_end_of_a_wheel_gesture_comes_after_a_pause"),
        (
            SMOOTH,
            "user_scrolls_are_instant_unless_the_page_animates_them",
        ),
        (
            "crates/engine/src/scroll_animation.rs",
            "a_smooth_scroll_moves_as_in_chromium",
        ),
        (
            "crates/engine/src/scroll_animation.rs",
            "keys_and_notches_move_as_in_chromium",
        ),
        (
            "crates/engine/src/scroll_animation.rs",
            "scrollend_comes_two_frames_after_the_last_step",
        ),
        (
            "crates/engine/tests/scroll_oracle.rs",
            "smooth_scrolls_of_scripts_the_wheel_and_the_keys",
        ),
    ];

    /// Hostile: `smooth_scrolling.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (SMOOTH_PY, "smooth_scroll_retarget_every_frame"),
        (SMOOTH_PY, "smooth_scroll_10000_containers"),
        (SMOOTH_PY, "smooth_scroll_scrollend_chain"),
        (SMOOTH_PY, "smooth_scroll_ten_million_px"),
        (SMOOTH_PY, "smooth_scroll_10000_calls_in_one_task"),
    ];

    pub(super) const FILES: &[&str] = &[super::ADR_0077, "crates/engine/src/scroll_animation.rs"];
}

// ----- Item 9: scroll snap -----

mod item9_scroll_snap {
    //! Works item 9: scroll snap (ADR 0077 section 13): `scroll-snap-type`, `scroll-snap-align`
    //! and `scroll-snap-stop`, the snap areas and the choice as Chromium 148 makes it (the
    //! mandatory and proximity types, the direction of a wheel or key, the areas that are not
    //! visible on the other axis, padding and margin); a layout keeps the container on its
    //! element. In a window the animated wheel snaps in its direction (the fork: nearest);
    //! without animation the notches add up and take the nearest position, as headless Chromium.
    //! Every scroll of scripts, of the automation API, of the history and of the zoom goes through
    //! one entry and snaps. Verdict: **met with departures** (step 9).
    //!
    //! The probe: `scroll-snap.json` (148 cases: 72 script cases, 76 cases with steps, 66 of them
    //! window cases; answers `crates/engine/tests/data/scroll-snap.json`, Chromium 148).
    //! `script_cases_match_chromium` runs the script cases; `the_wheel_and_the_keys_end_where_chromium_does`
    //! runs the cases with steps (the final offsets, within the lag class) and
    //! `the_frames_of_a_move_to_a_snap_position_follow_chromiums` compares the frames of nine of
    //! them. Unit tests: `engine/src/snap.rs`. `snap_scrolls_of_scripts_the_wheel_and_the_keys`
    //! keeps the scroll oracle exact.
    //!
    //! The tool run: step 9; no page fixture changes. Hostile: `scroll_snap.py`, 4 cases: 100,000
    //! areas, containers nested 1,000 deep, a layout change in every frame, a wheel storm of 3,000
    //! notches on 10,000 areas.
    //!
    //! Departures: the 18 rows of `DEPARTURES` of `scroll_snap.rs` (each pins both answers): no
    //! negative scroll offsets (`direction: rtl`), a target between two rows and two columns of a
    //! grid, a viewport that snaps on both axes. Backlog line: "Scroll snap (M28 step 9, ADR 0077
    //! section 13)".
    //!
    //! What no test checks: logical `scroll-margin-*` and `scroll-padding-*` (backlog); the
    //! animated wheel in the real window.

    use super::{Named, SNAP, SNAP_PY};

    pub(super) const TESTS: &[Named] = &[
        (SNAP, "script_cases_match_chromium"),
        (SNAP, "the_wheel_and_the_keys_end_where_chromium_does"),
        (
            SNAP,
            "the_frames_of_a_move_to_a_snap_position_follow_chromiums",
        ),
        (
            SNAP,
            "a_scroll_by_the_api_snaps_and_the_next_layout_keeps_it",
        ),
        (SNAP, "the_zoom_keeps_a_snapped_viewport_at_its_position"),
        (SNAP, "instant_wheel_notches_add_up_in_a_gesture"),
        (
            SNAP,
            "the_data_has_every_case_and_the_departures_name_cases",
        ),
        ("crates/engine/src/snap.rs", "mandatory_positions"),
        (
            "crates/engine/src/snap.rs",
            "proximity_reaches_a_third_of_the_scrollport",
        ),
        (
            "crates/engine/src/snap.rs",
            "a_new_layout_keeps_the_element",
        ),
        (
            "crates/engine/tests/scroll_oracle.rs",
            "snap_scrolls_of_scripts_the_wheel_and_the_keys",
        ),
    ];

    /// Hostile: `scroll_snap.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (SNAP_PY, "snap_100000_areas"),
        (SNAP_PY, "snap_containers_nested_1000_deep"),
        (SNAP_PY, "snap_layout_change_every_frame"),
        (SNAP_PY, "snap_wheel_storm"),
    ];

    pub(super) const FILES: &[&str] = &[super::ADR_0077, "crates/engine/src/snap.rs"];
}

// ----- Item 10: exit -----

mod item10_exit {
    //! Works item 10: the exit of M28: the exit-test file, the scores against the base, the
    //! hostile set (also the media and WebGL builds), the maintenance. Verdict: **met**. The
    //! measurements of `e3cc702d` (the commit of step 9; `out/m28/exit/`, local; the base is the
    //! M27 exit, `out/m27/exit/compare.log`):
    //!
    //! - page fixtures (`just compare`): 14 of 14 equal to the M27 exit (the base);
    //! - JavaScript fixtures (`compare --js --all`): 17 rows, equal or higher: `js-youtube-watch`
    //!   geometry 0.9843 to 0.9890 (relative 0.9908 to 0.9929, pixels 0.9406 to 0.9412),
    //!   `js-senko-rts` pixels 0.9980 (its high mode; it is bimodal at the base too, backlog) and
    //!   `js-super-on-and-off-road` 0.9860 (within its known spread); `git-kernel-org-challenge`
    //!   and `sunvale` have no JavaScript reference (as at the base);
    //! - hostile set: default build 1,022 cases, 976 ok, the known failure `nest-div-100000`, 43
    //!   skipped (media, WebGL), and two cases that failed in the full run and pass alone:
    //!   `dialog-modal-over-100000-nodes` (619 MiB over its limit of 600 MiB in the full run; alone
    //!   519, 523 and 543 MiB at the same commit, 518 MiB at the M27 base; backlog item
    //!   "Load-sensitive tests", "(M28 exit)") and `pointer-lock-motion` (a known flaky case; 3 of
    //!   3 alone); media build 42 of 42; WebGL build 10 of 10;
    //! - the checks of each step's commit (the load-sensitive failures and their reruns are in the
    //!   commit messages and the backlog item "Load-sensitive tests"); the maintenance commit's
    //!   checks.
    //!
    //! The guard of this file reads `fixtures/scores.json` (the file did not change in M28): its
    //! 14 rows are at least the values of `SCORES`. The JavaScript rows and the hostile results
    //! are a verdict here, not a guard. What no test checks: any of the numbers above (tool runs
    //! on the local fixtures, Chromium and the machine).

    pub(super) const TESTS: &[super::Named] = &[];

    pub(super) const FILES: &[&str] = &["fixtures/scores.json"];

    /// The 14 page fixtures: the geometry and pixel scores that `fixtures/scores.json` has at
    /// least (the values at the M28 base, unchanged since M23 step 1, 6f183877).
    pub(super) const SCORES: &[(&str, f64, f64)] = &[
        ("ars-technica", 1.0, 0.9991),
        ("bbc", 1.0, 0.9987),
        ("craigslist-posting", 1.0, 0.9994),
        ("github-swb", 1.0, 0.9992),
        ("hacker-news", 1.0, 0.9988),
        ("osm-zagreb", 1.0, 0.9993),
        ("senko-clock", 1.0, 0.9998),
        ("senko-net", 1.0, 0.9989),
        ("senko-rts", 1.0, 0.9996),
        ("sunvale", 1.0, 0.9996),
        ("super-on-and-off-road", 1.0, 1.0),
        ("videojs", 1.0, 0.9999),
        ("wikipedia-web-browser", 0.9977, 0.9948),
        ("youtube-watch", 1.0, 0.995),
    ];
}

// ----- The probe files -----

mod probes {
    use super::{ASPECT, BORDER_IMAGE, NESTING, SMALL, SMOOTH, SNAP, TRANSFORMS_3D};
    use crate::common::exit_guards::{
        Answer,
        How::{Gap, Tests},
        Part, Probe,
    };

    /// The files of M28 (`git diff --name-status 58787c54 HEAD -- tools/probes`, added files).
    pub(super) const FILES: &[&str] = &[
        "tools/probes/aspect-ratio-controls.json",
        "tools/probes/border-image.json",
        "tools/probes/css-nesting.json",
        "tools/probes/css-second-set-small.json",
        "tools/probes/scroll-snap.json",
        "tools/probes/smooth-scrolling.json",
        "tools/probes/transforms-3d.json",
        "tools/probes/web-animations.json",
    ];

    /// Item 1: CSS nesting; one test runs every case.
    const CSS_NESTING: Probe = Probe {
        file: "tools/probes/css-nesting.json",
        answers: "crates/engine/tests/data/css-nesting.json",
        count: 216,
        parts: &[Part {
            cases: "*",
            count: 216,
            answer: Answer::Probe,
            how: Tests(&[(NESTING, "the_probe_cases_match_chromium")]),
        }],
    };

    /// Item 3: the Web Animations API; one test runs the 7 cases (95 rows).
    const WEB_ANIMATIONS: Probe = Probe {
        file: "tools/probes/web-animations.json",
        answers: "crates/engine/tests/data/web-animations.json",
        count: 7,
        parts: &[Part {
            cases: "*",
            count: 7,
            answer: Answer::Probe,
            how: Tests(&[(super::ANIMATIONS, "the_probe_cases_match_chromium")]),
        }],
    };

    /// Item 4: `aspect-ratio` on controls.
    const ASPECT_RATIO: Probe = Probe {
        file: "tools/probes/aspect-ratio-controls.json",
        answers: "crates/engine/tests/data/aspect-ratio-controls.json",
        count: 551,
        parts: &[Part {
            cases: "*",
            count: 551,
            answer: Answer::Probe,
            how: Tests(&[(ASPECT, "the_probe_cases_match_chromium")]),
        }],
    };

    /// Item 5: the small properties.
    const SECOND_SET_SMALL: Probe = Probe {
        file: "tools/probes/css-second-set-small.json",
        answers: "crates/engine/tests/data/css-second-set-small.json",
        count: 115,
        parts: &[Part {
            cases: "*",
            count: 115,
            answer: Answer::Probe,
            how: Tests(&[(SMALL, "small_properties_match_chromium")]),
        }],
    };

    /// Item 6: `border-image`.
    const BORDER_IMAGE_PROBE: Probe = Probe {
        file: "tools/probes/border-image.json",
        answers: "crates/engine/tests/data/border-image.json",
        count: 145,
        parts: &[Part {
            cases: "*",
            count: 145,
            answer: Answer::Probe,
            how: Tests(&[(BORDER_IMAGE, "border_images_match_chromium")]),
        }],
    };

    /// Item 7: 3D transforms.
    const TRANSFORMS: Probe = Probe {
        file: "tools/probes/transforms-3d.json",
        answers: "crates/engine/tests/data/transforms-3d.json",
        count: 38,
        parts: &[Part {
            cases: "*",
            count: 38,
            answer: Answer::Probe,
            how: Tests(&[(TRANSFORMS_3D, "transforms_3d_match_chromium")]),
        }],
    };

    /// Item 8: smooth scrolling. The first part that fits claims a case.
    const SMOOTH_SCROLLING: Probe = Probe {
        file: "tools/probes/smooth-scrolling.json",
        answers: "crates/engine/tests/data/smooth-scrolling.json",
        count: 38,
        parts: &[
            // The fragment links and the history: the rows of one test's table.
            Part {
                cases: "fragment-",
                count: 2,
                answer: Answer::Probe,
                how: Tests(&[(SMOOTH, "fragments_and_the_history_scroll_smoothly")]),
            },
            Part {
                cases: "history-",
                count: 3,
                answer: Answer::Probe,
                how: Tests(&[(SMOOTH, "fragments_and_the_history_scroll_smoothly")]),
            },
            Part {
                cases: "reduced-",
                count: 2,
                answer: Answer::Probe,
                how: Gap(
                    "tool: `prefers-reduced-motion` changes nothing in Chromium 148 on Linux, \
                     and in swb; no test runs the two cases (the answers are the tool run of step 8)",
                ),
            },
            // The window cases.
            Part {
                cases: "wheel-",
                count: 5,
                answer: Answer::Probe,
                how: Tests(&[
                    (SMOOTH, "a_wheel_notch_moves_in_about_195_ms"),
                    (SMOOTH, "a_wheel_notch_in_a_container_moves_it"),
                    (SMOOTH, "quick_keys_add_up"),
                ]),
            },
            Part {
                cases: "key-",
                count: 7,
                answer: Answer::Probe,
                how: Tests(&[
                    (SMOOTH, "keys_move_in_150_ms_whatever_the_distance"),
                    (SMOOTH, "quick_keys_add_up"),
                ]),
            },
            Part {
                cases: "*",
                count: 19,
                answer: Answer::Probe,
                how: Tests(&[(SMOOTH, "script_cases_match_chromium")]),
            },
        ],
    };

    /// Item 9: scroll snap. The cases with steps are `key-*`, `wheel-*`, `head-*` and
    /// `window-resize-snap`; the others are script cases.
    const SCROLL_SNAP: Probe = Probe {
        file: "tools/probes/scroll-snap.json",
        answers: "crates/engine/tests/data/scroll-snap.json",
        count: 148,
        parts: &[
            Part {
                cases: "key-",
                count: 33,
                answer: Answer::Probe,
                how: Tests(&[(SNAP, "the_wheel_and_the_keys_end_where_chromium_does")]),
            },
            Part {
                cases: "wheel-",
                count: 32,
                answer: Answer::Probe,
                how: Tests(&[(SNAP, "the_wheel_and_the_keys_end_where_chromium_does")]),
            },
            Part {
                cases: "head-",
                count: 10,
                answer: Answer::Probe,
                how: Tests(&[(SNAP, "the_wheel_and_the_keys_end_where_chromium_does")]),
            },
            Part {
                cases: "window-resize-snap",
                count: 1,
                answer: Answer::Probe,
                how: Tests(&[(SNAP, "the_wheel_and_the_keys_end_where_chromium_does")]),
            },
            Part {
                cases: "*",
                count: 72,
                answer: Answer::Probe,
                how: Tests(&[(SNAP, "script_cases_match_chromium")]),
            },
        ],
    };

    /// The probe files of M28 with the item that runs them.
    pub(super) const ALL: &[(&str, &Probe)] = &[
        ("item 1", &CSS_NESTING),
        ("item 3", &WEB_ANIMATIONS),
        ("item 4", &ASPECT_RATIO),
        ("item 5", &SECOND_SET_SMALL),
        ("item 6", &BORDER_IMAGE_PROBE),
        ("item 7", &TRANSFORMS),
        ("item 8", &SMOOTH_SCROLLING),
        ("item 9", &SCROLL_SNAP),
    ];
}

/// The backlog items that the maps name: the item, a phrase that its text starts with (the text of
/// `docs/roadmap.md` under "## Backlog", white space collapsed, after `- `) and a phrase that its
/// text contains (`""`: none).
const BACKLOG: &[(&str, &str, &str)] = &[
    (
        "item 1",
        "CSSOM, `insertRule()` with text after the rule",
        "`css-nesting.json`",
    ),
    (
        "item 1",
        "`getComputedStyle(e, '::first-line')` and `getComputedStyle(e, '::selection')` give",
        "`css-nesting.json`",
    ),
    (
        "item 2",
        "What a scroll of the viewport still draws anew (ADR 0075, M28 step 2)",
        "",
    ),
    (
        "item 3",
        "Web Animations (M28 step 3b departures, ADR 0076 section 11)",
        "`startTime` is null while a pause is pending",
    ),
    (
        "item 3",
        "Tests: in the engine test harness (virtual time, no frames)",
        "`script_animations.rs`",
    ),
    (
        "item 4",
        "Layout, `aspect-ratio` (M28 step 4, ADR 0077;",
        "`crates/engine/tests/aspect_ratio_controls.rs`",
    ),
    (
        "item 5",
        "Small properties of M28 step 5 (ADR 0077)",
        "`scrollbar-gutter`",
    ),
    (
        "item 6",
        "`border-image` (M28 step 6, ADR 0077 section 10)",
        "`box-decoration-break: slice`",
    ),
    (
        "item 8",
        "Scrolling: `Running.to` of a smooth scroll",
        "not clamped again after a layout change",
    ),
    (
        "item 8",
        "Scrolling: the GUI scrolls 48 px for a wheel notch",
        "Chromium on Linux scrolls 120 px",
    ),
    (
        "item 9",
        "Scroll snap (M28 step 9, ADR 0077 section 13)",
        "`direction: rtl` containers have no negative offsets",
    ),
    (
        "item 9",
        "`style`/engine: the logical `scroll-margin-*` and `scroll-padding-*`",
        "`direction: rtl`",
    ),
    (
        "item 5",
        "Small properties of M28 step 5 (ADR 0077)",
        "Chromium starts a `scrollbar-color` transition",
    ),
    (
        "item 6",
        "`border-image` (M28 step 6 review)",
        "`PAINT` table",
    ),
    (
        "item 7",
        "3D transforms (M28 step 7, ADR 0077 section 11, \"Departures\")",
        "are not split",
    ),
    (
        "item 7",
        "Pages without 3D transforms: the display list build",
        "`is_transform_containing_block`",
    ),
    (
        "item 10",
        "`compare --js senko-rts` is bimodal",
        "(M27 exit)",
    ),
    (
        "item 10",
        "Load-sensitive tests",
        "`dialog-modal-over-100000-nodes` failed on its memory limit in the full hostile run of \
         the M28 exit",
    ),
    ("item 10", "Load-sensitive tests", "(M28 exit)"),
];

// ----- The guards -----

mod guards {
    //! The guards of the file (the module docs of the file).

    use std::collections::BTreeSet;

    use serde_json::Value;

    use super::{
        BACKLOG, Named, item1_css_nesting as i1, item2_scroll_moves_pixels as i2,
        item3_web_animations as i3, item4_aspect_ratio as i4, item5_small_properties as i5,
        item6_border_image as i6, item7_transforms_3d as i7, item8_smooth_scrolling as i8,
        item9_scroll_snap as i9, item10_exit as i10, probes,
    };
    use crate::common::exit_guards::{
        Files, How, backlog_items, check_hostile_files, check_probe, read, table_entries,
        test_problem,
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
            ("item 9", i9::TESTS, i9::FILES),
            ("item 10", i10::TESTS, i10::FILES),
        ]
    }

    /// The hostile cases that the maps name, by item.
    fn hostile() -> Vec<(&'static str, &'static [Named])> {
        vec![
            ("item 1", i1::HOSTILE),
            ("item 2", i2::HOSTILE),
            ("item 3", i3::HOSTILE),
            ("item 4", i4::HOSTILE),
            ("item 5", i5::HOSTILE),
            ("item 6", i6::HOSTILE),
            ("item 7", i7::HOSTILE),
            ("item 8", i8::HOSTILE),
            ("item 9", i9::HOSTILE),
        ]
    }

    /// Each test that a map or a probe part names is defined in its file as a test, and each file
    /// exists.
    #[test]
    fn every_test_of_the_map_exists() {
        let mut problems = Vec::new();
        for (item, tests, files) in all() {
            for (file, name) in tests {
                test_problem(item, file, name, false, &mut problems);
            }
            for file in files {
                if !repo_root().join(file).is_file() {
                    problems.push(format!("{item}: the file {file} is missing"));
                }
            }
        }
        for (item, probe) in probes::ALL {
            for part in probe.parts {
                if let How::Tests(tests) = part.how {
                    for (file, name) in tests {
                        test_problem(item, file, name, false, &mut problems);
                    }
                }
            }
        }
        for (item, cases) in hostile() {
            for (file, name) in cases {
                test_problem(item, file, name, false, &mut problems);
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// Every case of the M28 probe files has the count of its map, Chromium's answer, and a test
    /// or a reason; the probe files of the maps are the M28 ones, and no other probe file is about
    /// the M28 areas.
    #[test]
    fn every_probe_case_has_its_answer_and_a_test() {
        let mut problems = Vec::new();
        let mut files = Files::default();
        let mut mapped: BTreeSet<&str> = BTreeSet::new();
        let mut total = 0;
        for (item, probe) in probes::ALL {
            mapped.insert(probe.file);
            total += probe.count;
            check_probe(item, probe, &mut problems, &mut files);
        }
        assert_eq!(
            total, 1258,
            "the cases of the 8 probe files of M28 at e3cc702d (the count of the M28 exit results)"
        );
        let expected: BTreeSet<&str> = probes::FILES.iter().copied().collect();
        for file in expected.difference(&mapped) {
            problems.push(format!("{file} belongs to no item"));
        }
        for file in mapped.difference(&expected) {
            problems.push(format!("{file} is no M28 probe file"));
        }
        // No other probe file is about nesting, animations of scripts, aspect ratios of
        // controls, the small properties, border images, 3D transforms or scrolling: a new one
        // needs a map.
        for entry in std::fs::read_dir(repo_root().join("tools/probes")).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            let path = format!("tools/probes/{name}");
            let mine = name.starts_with("css-nesting")
                || name.starts_with("web-animations")
                || name.starts_with("aspect-ratio-controls")
                || name.starts_with("css-second-set")
                || name.starts_with("border-image")
                || name.starts_with("transforms-3d")
                || name.starts_with("smooth-scrolling")
                || name.starts_with("scroll-snap");
            if mine && !expected.contains(path.as_str()) {
                problems.push(format!("{path} is an M28 probe file with no map"));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The tables of departures have the sizes that the maps give: a new departure needs an entry
    /// in the map (the reason and its backlog line or ADR section).
    #[test]
    fn the_departure_tables_have_the_sizes_of_the_maps() {
        // (file, table, entries). An entry is a row of a case, a query, the values and the reason.
        for (file, name, count) in [
            // Item 1: 5 entries, 6 rows (`insertRule` has two rows in one entry).
            (super::NESTING, "DEPARTURES", 5),
            // Item 3: 4 entries; `getTiming()` reads the new style since ADR 0211.
            (super::ANIMATIONS, "DEPARTURES", 4),
            // Item 4: 18 + 25 = 43 rows (none in place of the 25 on macOS).
            (super::ASPECT, "DEPARTURES", 18),
            (super::ASPECT, "FIELDS", 25),
            // Item 5: 8 + 13 = 21 rows (`paint-order` on SVG since ADR 0213).
            (super::SMALL, "DEPARTURES", 8),
            (super::SMALL, "OTHER_DEPARTURES", 13),
            // Item 6: 32 + 4 = 36 rows.
            (super::BORDER_IMAGE, "DEPARTURES", 30),
            (super::BORDER_IMAGE, "OTHER_DEPARTURES", 4),
            // Item 7: 1 + 3 = 4 rows.
            (super::TRANSFORMS_3D, "DEPARTURES", 1),
            (super::TRANSFORMS_3D, "OTHER_DEPARTURES", 3),
            // Item 8: none (the tolerances are named in the test).
            (super::SMOOTH, "DEPARTURES", 0),
            // Item 9: 18 rows.
            (super::SNAP, "DEPARTURES", 18),
        ] {
            assert_eq!(table_entries(file, name), count, "{file}: {name}");
        }
    }

    /// Each departure that a map gives to the backlog has its item there (an item starts with the
    /// phrase and contains the second one).
    #[test]
    fn the_backlog_lines_of_the_maps_exist() {
        let items = backlog_items();
        let mut problems = Vec::new();
        for (item, phrase, contains) in BACKLOG {
            let head = format!("- {phrase}");
            match items.iter().find(|i| i.starts_with(&head)) {
                None => problems.push(format!("{item}: no backlog item starts with {phrase:?}")),
                Some(text) if !text.contains(contains) => {
                    problems.push(format!("{item}: the item {phrase:?} lacks {contains:?}"));
                }
                Some(_) => {}
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The cases of each Python file of M28 (the function after each `@case(`; the helpers `_png`
    /// and `storm_steps` are skipped) are exactly the named ones, and the files have the counts of
    /// the maps.
    #[test]
    fn the_hostile_cases_are_exactly_the_named_ones() {
        let named: Vec<&Named> = hostile().into_iter().flat_map(|(_, c)| c.iter()).collect();
        let files: &[(&str, &str, usize)] = &[
            (super::NESTING_PY, "", 4),
            (super::SHIFT_PY, "", 2),
            (super::ANIMATIONS_PY, "", 10),
            (super::ASPECT_PY, "", 3),
            (super::SMALL_PY, "", 5),
            (super::BORDER_IMAGE_PY, "", 5),
            (super::TRANSFORMS_3D_PY, "", 5),
            (super::SMOOTH_PY, "", 5),
            (super::SNAP_PY, "", 4),
        ];
        let named: Vec<&(&str, &str)> = named.into_iter().collect();
        let total = check_hostile_files(files, &named);
        assert_eq!(total, 43, "the hostile cases of M28");
    }

    /// Item 2's exactness guard. The behaviour is tested, not the text: the unit test
    /// `first_difference_finds_one_level_in_one_channel_of_one_pixel` (a map entry of item 2, so
    /// that `every_named_test_exists` finds it) fails when `first_difference` allows a difference.
    /// This guard checks that the test exists in `damage_oracle.rs` and that `step` of the
    /// oracle compares its two pairs of frames (the kept pixmap with a full render, and the
    /// cold raster with the cached one) only through `first_difference`.
    #[test]
    fn the_damage_oracle_compares_through_the_tested_function() {
        let unit = read(super::DAMAGE_ORACLE_TESTS);
        assert!(
            unit.contains("fn first_difference_finds_one_level_in_one_channel_of_one_pixel()"),
            "the unit test of `first_difference` is gone"
        );
        let source = read(super::DAMAGE);
        let start = source
            .find("pub(crate) fn step(")
            .expect("the oracle has a `step`");
        // The body of `step` ends at the first closing brace in column 4.
        let body = source[start..]
            .split("\n    }\n")
            .next()
            .expect("a function ends with `}`");
        assert_eq!(
            body.matches("first_difference(").count(),
            2,
            "`step` compares the damage frame and the raster caches with `first_difference`"
        );
        assert_eq!(
            body.matches("panic!(").count(),
            2,
            "a difference in either comparison panics"
        );
    }

    /// The rows of `fixtures/scores.json` are at least the values of item 10.
    #[test]
    fn the_scores_of_the_fixtures_are_at_least_the_ones_of_item_10() {
        let scores: Value = serde_json::from_str(&read("fixtures/scores.json")).unwrap();
        assert_eq!(
            scores.as_object().map(serde_json::Map::len),
            Some(i10::SCORES.len()),
            "fixtures/scores.json has other rows: update item 10"
        );
        let mut problems = Vec::new();
        for (name, geometry, pixels) in i10::SCORES {
            let row = &scores[*name];
            for (key, least) in [("geometry", geometry), ("pixels", pixels)] {
                match row[key].as_f64() {
                    Some(v) if v >= *least => {}
                    other => problems.push(format!("{name} {key}: {other:?}, at least {least}")),
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
}
