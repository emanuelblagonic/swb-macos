//! M24 step 6d, the exit test: each of the 9 works items of M24 (`docs/roadmap.md`, "M24 plan": page
//! zoom in the GUI, ADR 0063) against its tests, one module per item, with the verdict of the
//! item. A module starts with the map: the tests, the probe files and cases with the answer files,
//! the tool runs (with the step that ran them and the numbers), the hostile cases, the departures
//! with their backlog lines, and what no test checks. The pattern is `m23_exit.rs`.
//!
//! This file reads the repository's files only: it needs no Chromium, no network, no local
//! fixture, no GPU and no display, so it runs in every build. The tests that it names and that
//! need a display, a build feature or a local fixture (the GUI tools, `swb` with `media` or
//! `webgl`) count as tests: the guards check that the named function is a `#[test]` (or a Python
//! `def test_...`) in its file (the source), not that it runs in this build.
//!
//! The tool runs are those of the steps that the maps name: step 1b and 1c (Chromium's zoom, the
//! references), step 4 (the layout rules), step 5 (`gui-zoom`), step 6a (the tools), step 6b (the
//! hostile set and the comparison tables at the final code), step 6c (the timing run on Xvfb) and
//! the owner's try (2026-12-26). This step ran no tool run.
//!
//! # Verdicts
//!
//! | Item | Verdict |
//! |------|---------|
//! | 1. Keys and wheel | met: Chromium's steps and input rules (step 1b, `zoom-chromium.json`), swb's engine tests (`zoom.rs` window cases, `keypad.rs`, `scrolling.rs`, the unit tests of `page/zoom.rs`), `gui-zoom` 54 checks (step 5, three runs); the owner: one zoom step per wheel notch on Wayland (2026-12-26) |
//! | 2. The whole page zooms, the page sees the zoom | met with departures: `zoom.rs`, `zoom_scale.rs` (the `z4-*` cases and its 9 departure rows), the `srcset` rows of `image_source` (138), the layout and line height tests; the departures of `zoom_scale.rs` and `zoom.rs` with their backlog lines |
//! | 3. The toolbar and the percent button | met: the unit tests of `crates/swb/src/gui/` (`toolbar.rs`, `compose.rs`) and `gui-zoom`'s button checks |
//! | 4. The zoom per host | met: the per-host cases of `zoom.rs`, `zoom_loading.rs` and `zoom-loading.json` (a zoom during a load, the step 6a fix), `gui-zoom`'s per-host checks |
//! | 5. Scroll rule and input at every zoom | met with departures: the scroll cases of `zoom.rs` and `zoom_scale.rs`; `gui-zoom` clicks, double click and drag at 67 and 150 %; `gui-zoom --robust` (fullscreen, pointer lock, fast presses); the pointer lock `movementX` under a zoom is not measured in Chromium (backlog) |
//! | 6. Rendering at the zoom levels | met with the owner's decision: the run of step 6b (all pairs and means); the misses (Wikipedia at 0.5, 0.9 and 1.1, JavaScript `git-kernel-org` at 0.667, 0.9 and 1.25) are rule B (margins and paddings in 1/64 device px), which the owner chose not to build (2026-12-26, after trying the zoom); the page mean at 1.1 (-0.0154) is Wikipedia alone; `bbc` at 2 and JavaScript Wikipedia at 1.25 (pixels) are the fixtures' missing `srcset` candidates and the failed image's alt rendering (backlog); at 100 %: `just snapshot` equal at each step, the 14 page fixtures within 0.001 of `fixtures/scores.json` |
//! | 7. A zoom step's first frame within 100 ms | partly met: GUI on Xvfb, `gui-latency --trace zoom-steps --settle 20`, 3 runs each: Wikipedia 46 ms median (max 51), GitHub 84 ms (max 114; Ctrl+0 106 to 108), YouTube 570 ms (max 2.1 s): the page's own `resize`, `ResizeObserver` and `matchMedia` listeners and the full layouts that they force; the owner put it in the backlog (2026-12-26) |
//! | 8. Robustness | met with departures: step 6b, the hostile set at 100, 25 and 500 % in the default (859 cases), media (41) and WebGL (10) builds: no panic, no slow case, no error, the known failure `nest-div-100000`; at 500 % `backdrop-filter-many-in-long-page` over its 1 GiB limit (1.12 GiB, headless only; backlog); five `inline-svg-*` cases (and `dialog-modal-over-100000-nodes` once at 500 %) inactive at 25 and 500 % (backlog); `gui-zoom --robust` (7 cases) on the default and full builds; `just check`, `just check-media` and `just check-webgl` of this commit pass |
//! | 9. The owner's try | met: 2026-12-26, "all looks fine": Wikipedia at every zoom and width up to 1920 px; one step per wheel notch; desktop scale 1, so desktop scales above 1 are tested by unit tests only |
//!
//! # The tests of this file
//!
//! - [`guards::every_test_of_the_map_exists`]: each test that a map names is a `#[test]` (Rust)
//!   or a `def` (Python) in its file, each named file exists.
//! - [`guards::every_probe_case_has_its_answer_and_a_test`]: every case of the 4 probe files
//!   that M24 added (`git diff --name-status ad8163e5 HEAD -- tools/probes` at the base of this
//!   step: `zoom-chromium.json` 72, `zoom-images.json` 152, `zoom-scale.json` 110 and
//!   `wikipedia-widths.json` 27) is claimed by one part of its map with Chromium's answer where a
//!   test reads it, and a test that names the file or the case, or a reason (`backlog:` or
//!   `tool:`); each answer file holds exactly the cases that the maps give it.
//! - [`guards::the_departure_tables_have_the_sizes_of_the_maps`]: the 9 rows of `DEPARTURES` in
//!   `zoom_scale.rs`, the 5 rules of `zoom.rs`, the 138 rows of the `srcset` table, no table in
//!   `zoom_loading.rs`.
//! - [`guards::the_backlog_lines_of_the_maps_exist`]: each departure that a map gives to the
//!   backlog has its item in the backlog of `docs/roadmap.md`.
//! - [`guards::the_zoom_constants_are_chromiums`]: `ZOOM_STEPS` (the 17 steps), `MIN_ZOOM` and
//!   `MAX_ZOOM`.
//! - [`guards::the_trace_presses_the_six_keys_of_item_7`]: the trace
//!   `tools/traces/zoom-steps.json` presses the six keys with Control held.
//! - [`guards::the_scores_of_the_fixtures_are_at_least_the_ones_of_item_6`]: the 14 rows of
//!   `fixtures/scores.json`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]
// The module docs name `ResizeObserver`, `YouTube` and others as the text of the maps.
#![allow(clippy::doc_markdown)]

mod common;

/// A test that a map names: the file and the function.
type Named = (&'static str, &'static str);

/// Where Chromium's answer of a probe case is.
#[derive(Clone, Copy)]
enum Answer {
    /// `{"cases": [{"name": ..., "results": [rows]}]}` in this file (under `crates/`); the
    /// covering test names its `tests/data/...` path.
    Cases(&'static str),
    /// An object with the case names as keys and a non-empty value in this file; the covering
    /// test names the case in quotes.
    Object(&'static str),
    /// The answer is a row of the covering test's own table: the test names the case in quotes.
    InTest,
    /// No committed answer that a test reads; the reason.
    Tool(&'static str),
}

/// What runs the cases of a part.
#[derive(Clone, Copy)]
enum How {
    /// These test files (each names the probe file, or the case in quotes where the answer needs
    /// it) with the tests that run them.
    Tests(&'static [&'static str]),
    /// No test; the reason, which starts with `backlog:` or `tool:`.
    Gap(&'static str),
}

/// The cases of a probe file that one answer and one cover serve: a name, a prefix that ends
/// with `-`, or `*` for all that no earlier part claims. The first part that fits claims a case.
struct Part {
    cases: &'static str,
    count: usize,
    answer: Answer,
    how: How,
}

/// A probe file that an item owns: the number of its distinct cases and its parts.
struct Probe {
    file: &'static str,
    count: usize,
    parts: &'static [Part],
}

// The test files that many cases name.
const ZOOM: &str = "crates/automation/tests/zoom.rs";
const SCALE: &str = "crates/automation/tests/zoom_scale.rs";
const LOADING: &str = "crates/automation/tests/zoom_loading.rs";
const IMAGE_SOURCE: &str = "crates/engine/src/image_source/tests.rs";
const ENGINE_ZOOM: &str = "crates/engine/src/page/zoom.rs";
const GUI: &str = "crates/swb/src/gui/mod.rs";
const TOOLBAR: &str = "crates/swb/src/gui/toolbar.rs";
const COMPOSE: &str = "crates/swb/src/gui/compose.rs";
const LAYOUT_SCALE: &str = "crates/layout/src/scale_tests.rs";
const GUI_ZOOM_PY: &str = "tools/tests/test_gui_zoom.py";
const ROBUST_PY: &str = "tools/tests/test_gui_zoom_robust.py";
const HOSTILE_PY: &str = "tools/tests/test_hostile.py";
const PROBE_PY: &str = "tools/tests/test_probe_zoom.py";

// ----- Item 1: keys and wheel -----

mod item1_keys {
    //! Works item 1: Ctrl+Plus (Ctrl+= and Ctrl+Shift+=, numpad +) zooms in one step, Ctrl+Minus
    //! (numpad -) zooms out, Ctrl+0 (numpad 0) resets; Ctrl + wheel zooms; the steps are Chromium's
    //! 25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400 and 500 %; held
    //! keys, steps per notch and who gets the event first follow Chromium. Verdict: **met**.
    //!
    //! The probe: the cases `steps`, `form-*`, `cancel-*`, `held-key*`, `wheel-*` and `events` of
    //! `tools/probes/zoom-chromium.json` (answers `crates/automation/tests/data/zoom-chromium.json`:
    //! Chromium 148 with real key and wheel input on a window on a private Xvfb, three equal runs,
    //! step 1b). `zoom.rs` runs them in swb headless with the same `xkey` and `xwheel` steps. What
    //! the maps check: the page gets `keydown` (Control, then the key) and `keyup`, no `keypress`;
    //! a cancelled `keydown` keeps the zoom, a cancelled `keypress` or `keyup` does not; a held
    //! key zooms one step; one step per notch; `wheel` with `ctrlKey` and `deltaY` 120 divided by
    //! the zoom; a non-passive cancelling listener keeps the zoom, a passive one does not; Num Lock
    //! off turns numpad 0 into `Insert`, which does nothing.
    //!
    //! The tool runs: `gui-zoom` on Xvfb (step 5): 54 of 54 checks in three runs, among them the
    //! zoom keys of the main row and the keypad with Num Lock on and off, Ctrl + wheel, a page that
    //! cancels the key and one that cancels the wheel, and the keys with the address field focused.
    //! XTEST gives two wheel events per notch (the tool's workaround); the owner's real mouse on
    //! Wayland gives one step per notch (2026-12-26).
    //!
    //! Departures: `zoom.rs` leaves out the `visualViewport` fields and events (swb has none; the
    //! page of the cases gets a stand-in) and the repeats of a held key (swb has no key repeat
    //! of a host); a wheel event shows the zoom from before its notch (Chromium's varies between
    //! runs; step 3). Backlog: `web`: no `window.visualViewport`; pixel deltas of a touchpad add
    //! up per 120 units (not measured in Chromium).
    //!
    //! What no test checks: the keys on a keyboard layout where `=` and `+` are other keys (the
    //! tools press by key symbol), a Wayland compositor that sends only smooth scroll values
    //! (several notches per step; step 5), the repeat of a held key in the GUI (the winit event
    //! has `repeat`; the engine test of `zoom_input_is_bounded_and_repeats_do_not_zoom` covers the
    //! engine's rule).

    use super::{ENGINE_ZOOM, GUI, GUI_ZOOM_PY, Named, PROBE_PY, ZOOM};

    pub(super) const TESTS: &[Named] = &[
        (ZOOM, "window_cases"),
        (ZOOM, "zoom_input_is_bounded_and_repeats_do_not_zoom"),
        (
            ENGINE_ZOOM,
            "steps_are_chromiums_and_stop_at_25_and_500_percent",
        ),
        (
            ENGINE_ZOOM,
            "the_zoom_keys_are_those_with_control_and_without_alt_and_meta",
        ),
        (
            "crates/engine/tests/keypad.rs",
            "keypad_enter_submits_a_form_and_activates_buttons_and_links",
        ),
        (
            "crates/engine/tests/keypad.rs",
            "numpad_digits_and_the_point_type_with_num_lock_on",
        ),
        (
            "crates/engine/tests/keypad.rs",
            "keypad_navigation_keys_edit_with_num_lock_off",
        ),
        (
            "crates/engine/tests/keypad.rs",
            "the_page_sees_the_keypad_key_of_chromium",
        ),
        (
            "crates/engine/tests/scrolling.rs",
            "keypad_navigation_keys_scroll_like_their_plain_keys",
        ),
        (
            GUI,
            "keypad_keys_are_keypad_keys_with_the_state_of_num_lock",
        ),
        (GUI, "a_typed_numpad_key_is_a_keypad_key_for_the_page"),
        (GUI_ZOOM_PY, "test_the_scenario_passes_in_the_real_gui"),
        (PROBE_PY, "test_key_combinations"),
        (
            PROBE_PY,
            "test_the_wheel_moves_the_pointer_holds_modifiers_and_turns_notches",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/zoom-chromium.json",
        "crates/automation/tests/data/zoom-chromium.json",
        "tools/swbtools/gui_zoom.py",
        "docs/adr/0063-page-zoom.md",
    ];
}

// ----- Item 2: the whole page zooms, the page sees the zoom -----

mod item2_whole_page {
    //! Works item 2: the whole page zooms (text, boxes, borders, images, SVG, canvases, frames);
    //! the width in CSS px changes, so the page lays out again; the page sees `devicePixelRatio`,
    //! `innerWidth` and `innerHeight`, the `resize` event and `matchMedia` changes; `srcset`
    //! images load again for the new density. Verdict: **met with departures**.
    //!
    //! The probes: `zoom-chromium.json` (what the page sees: the cases `events`, `scroll-*`,
    //! `desktop-scale-2`; `zoom.rs`), `zoom-scale.json` (the 86 `z4-*` cases at six or eight
    //! device scales, answers `crates/automation/tests/data/zoom-scale.json`, step 4a;
    //! `zoom_scale.rs`: lengths, lines, text, borders, flex, resolved values, controls, metrics,
    //! web fonts, leading and scroll), `zoom-images.json` (138 `srcset` rows at a page scale,
    //! steps 1c and 4b; `image_source/tests.rs`), and the line heights (`wikipedia-widths.json`
    //! `lh-x*`, rule A, step 4d and 4e: `computed.rs`). The rules that the tests check: layout in
    //! device px at a page scale S other than 1 (border widths down to whole device px, text
    //! shaped at the device size, line metrics, the half-leading, line heights in 1/64 device
    //! px, `width` and `height` px lengths, form control widths, flex line breaking), with the
    //! same results as before at S = 1 (`scale_one_lays_out_as_before`); the `srcset` rule of step 4b
    //! (`f32` arithmetic in a given order); `innerHeight` rounded down to 1/64 px; the events of a
    //! step in Chromium's order (`resize`, `scroll`, `matchMedia`, then `ResizeObserver`);
    //! `(resolution: Ndpi)` equals the ratio.
    //!
    //! The tool runs: the scale effect of step 6b (`compare --scale Z` and `--width-only`: 14
    //! page fixtures at 8 scales, 15 JavaScript fixtures at 4; item 6 has the numbers).
    //!
    //! Departures, with their backlog lines. `zoom_scale.rs` has 9 rows in `DEPARTURES`:
    //! `vertical-align: super` at 0.9 one device px off (backlog "`vertical-align: super`");
    //! scale 1 only: line heights not cut to layout units, up to 0.14 px of drift over 70 lines
    //! (backlog "Layout units for the other lengths"); flex item positions within 2/64 device px;
    //! `input size=20` 8.2 CSS px wider at 1.1 (backlog "`input size=20`"); the `select` 1 px
    //! narrower at scale 1 and 1 to 2 device px higher, the text area and the select 0.5 to 2
    //! device px off in width (backlog "Form controls under a page scale"); `outline-width:
    //! medium` computes to 3 device px in Chromium (backlog "`getComputedStyle().outlineWidth`");
    //! the document's `scrollHeight` 1 px more in swb in `z4-scroll-08`. `zoom.rs` has 5 rules in
    //! its module comment: `visualViewport` (backlog "`web`: no `window.visualViewport`"), the
    //! window's interface and the X screen, the first visible line far down a page (within 0.25
    //! px; `scroll-wrapped` within 4 px: margins are not in layout units; backlog "Layout units
    //! for the other lengths"), timestamps and the pointer's place between notches, and the
    //! repeats of a held key. `innerWidth` is rounded to the nearest (backlog "Page zoom (M24
    //! step 3): `innerWidth`"). Other backlog lines of step 4: `lh` and `rlh` with `normal`, the
    //! `f32` order of the other viewport units, the line metrics of fractional sizes, interpolated
    //! borders.
    //!
    //! What no test checks: the pixels of the zoomed page (item 6's tool runs), SVG, canvas, WebGL
    //! and video at a zoom in a test of the engine apart from the device-pixel-ratio rows that the
    //! map names (the pages in `gui-zoom --robust`: item 8), a desktop scale other than 1 in the
    //! GUI (unit tests only: the rules hold at the real scales 1.5 and 2 of the `z4-*` cases).

    use super::{ENGINE_ZOOM, IMAGE_SOURCE, LAYOUT_SCALE, Named, SCALE, ZOOM};

    pub(super) const TESTS: &[Named] = &[
        (ZOOM, "window_cases"),
        (ZOOM, "srcset_candidates_follow_the_zoom"),
        (SCALE, "z4_cases_match_chromium"),
        (
            IMAGE_SOURCE,
            "srcset_choice_under_a_page_scale_follows_chromium",
        ),
        (
            "crates/engine/tests/responsive_images.rs",
            "sources_are_selected_again_after_a_viewport_or_scale_change",
        ),
        (
            "crates/engine/tests/responsive_images.rs",
            "density_descriptors_follow_the_scale",
        ),
        (
            "crates/engine/tests/auto_sizes.rs",
            "a_new_scale_selects_again_with_the_same_width",
        ),
        (
            "crates/css/src/media.rs",
            "a_zooms_resolution_in_dpi_equals_its_ratio",
        ),
        (
            ENGINE_ZOOM,
            "a_zoom_divides_the_viewport_and_multiplies_the_scale",
        ),
        (
            ENGINE_ZOOM,
            "the_viewport_is_the_window_times_the_inverse_zoom",
        ),
        (LAYOUT_SCALE, "scale_one_lays_out_as_before"),
        (
            LAYOUT_SCALE,
            "text_is_shaped_and_measured_at_the_device_size",
        ),
        (LAYOUT_SCALE, "borders_are_whole_device_px"),
        (LAYOUT_SCALE, "sizes_are_layout_units_of_device_px"),
        (
            LAYOUT_SCALE,
            "flex_lines_break_in_layout_units_of_device_px",
        ),
        (LAYOUT_SCALE, "text_fields_are_whole_device_px_wide"),
        (
            "crates/layout/src/fonts.rs",
            "line_metrics_are_whole_device_px",
        ),
        (
            "crates/style/src/computed.rs",
            "line_height_in_layout_units_at_a_scale",
        ),
        (
            "crates/style/src/computed.rs",
            "line_height_is_unrounded_at_scale_one_and_normal_is_the_callers",
        ),
        (
            "crates/style/src/properties/compute.rs",
            "border_widths_are_whole_device_px_at_a_scale",
        ),
        (
            "crates/style/src/properties/compute.rs",
            "sizes_are_layout_units_at_a_scale",
        ),
        (
            "crates/style/src/properties/compute.rs",
            "a_scale_that_is_not_positive_counts_as_1",
        ),
        (
            "crates/style/src/cssom/resolved/tests.rs",
            "layout_units_are_device_px_at_a_scale",
        ),
        (
            "crates/engine/tests/inline_svg.rs",
            "inline_svg_paints_at_the_device_pixel_ratio",
        ),
        (
            "crates/engine/tests/svg_images.rs",
            "img_renders_at_the_device_pixel_ratio",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/zoom-chromium.json",
        "tools/probes/zoom-scale.json",
        "tools/probes/zoom-images.json",
        "tools/probes/wikipedia-widths.json",
        "crates/automation/tests/data/zoom-scale.json",
        "docs/adr/0063-page-zoom.md",
    ];
}

// ----- Item 3: the toolbar and the percent button -----

mod item3_toolbar {
    //! Works item 3: the toolbar and the status bubble do not zoom; when the zoom is not 100 %, a
    //! button at the right end of the address field shows it ("110%"); a click resets to 100 %.
    //! Verdict: **met**.
    //!
    //! The tests: `toolbar.rs` (the text in whole percent, the hit area only while the button
    //! shows, the lines of at least one device px below scale 1, the display list with the
    //! button only for a zoom, a narrow field hides it, the caret stays left of it) and
    //! `compose.rs` (a zoom changes the page and adds the button under the same toolbar; the
    //! toolbar and the bubble at a scale with an edge row and at a scale of two; new layers for a
    //! new size or scale). `pointer.rs` has the click on the button (`press_toolbar`) and no
    //! test of its own: `gui-zoom` clicks it. The tool run: `gui-zoom` (step 5), the button's
    //! pixels (shown, different for two zooms, equal for the same zoom) and a click that resets.
    //!
    //! No departures. What no test checks: the text of the button in a real window (the checks
    //! compare pixels; the text is the unit test of `zoom_percent`), the button at a desktop scale
    //! above 1 in the GUI (the compose tests at scale 2 only).

    use super::{COMPOSE, GUI_ZOOM_PY, Named, TOOLBAR};

    pub(super) const TESTS: &[Named] = &[
        (TOOLBAR, "the_button_shows_the_zoom_in_whole_percent"),
        (TOOLBAR, "the_zoom_button_is_hit_only_while_it_shows"),
        (TOOLBAR, "the_lines_are_whole_device_pixels_below_scale_one"),
        (TOOLBAR, "the_display_list_has_the_button_only_for_a_zoom"),
        (TOOLBAR, "a_narrow_field_hides_the_zoom_button"),
        (TOOLBAR, "the_caret_stays_left_of_the_zoom_button"),
        (
            COMPOSE,
            "a_zoom_changes_the_page_and_adds_the_button_under_the_same_toolbar",
        ),
        (COMPOSE, "toolbar_and_bubble_at_a_scale_with_an_edge_row"),
        (COMPOSE, "toolbar_and_bubble_at_a_scale_of_two"),
        (COMPOSE, "a_new_size_or_scale_makes_new_layers"),
        (GUI_ZOOM_PY, "test_the_scenario_passes_in_the_real_gui"),
    ];

    pub(super) const FILES: &[&str] = &[
        "crates/swb/src/gui/pointer.rs",
        "tools/swbtools/gui_zoom.py",
    ];
}

// ----- Item 4: the zoom per host -----

mod item4_host {
    //! Works item 4: the zoom belongs to the host (the port does not count; `localhost` is another
    //! host); a navigation to another host shows that host's zoom (100 % at first); Back, Forward
    //! and Reload keep it; swb keeps the zooms while it runs. Verdict: **met**.
    //!
    //! The probes: the cases `host-navigation`, `host-independent`, `host-history`,
    //! `host-blank-and-file` and `host-frames` of `zoom-chromium.json` (`zoom.rs`; every frame has
    //! the top page's zoom), and `load-parts` and `load-late-headers` (a zoom during a load,
    //! answers `crates/automation/tests/data/zoom-loading.json`, `zoom_loading.rs`): Chromium
    //! commits the zoom to the new host once the response head has arrived, else the page that is
    //! shown keeps it. Step 6a found a bug (F1: a zoom key pressed while the document loaded was
    //! lost when it committed) and fixed it (`swb_net::HeadSeen`; the engine reads the head of a
    //! top-level navigation). The map of hosts is in the page (ADR 0063 section 3, amended). The
    //! tool run: `gui-zoom` (step 5) per-host checks (two local hosts, Back); `gui-zoom --robust`,
    //! the case `zoom-while-loading` (a server that pauses 3 s in the body: three Ctrl+= give 150 %
    //! on the new host).
    //!
    //! No departures: swb's own choices (the shown page keeps its zoom and layout while the head is
    //! in; Stop; a new navigation after the head) are tests in `zoom_loading.rs`, not measured.
    //! What no test checks: zooms on disk (not built, by the plan), a zoom in a second window.

    use super::{ENGINE_ZOOM, GUI_ZOOM_PY, LOADING, Named, ROBUST_PY, ZOOM};

    pub(super) const TESTS: &[Named] = &[
        (ZOOM, "window_cases"),
        (ENGINE_ZOOM, "the_zoom_of_a_host_has_no_scheme_and_no_port"),
        (LOADING, "zoom_during_the_body_goes_to_the_new_host"),
        (
            LOADING,
            "zoom_during_the_wait_for_the_head_goes_to_the_shown_host",
        ),
        (
            LOADING,
            "zoom_during_a_navigation_to_the_same_host_zooms_the_shown_page",
        ),
        (
            LOADING,
            "the_zoom_of_the_head_window_stays_with_the_new_host",
        ),
        (
            "crates/net/src/head_seen.rs",
            "a_redirect_and_an_empty_status_are_not_a_head",
        ),
        (GUI_ZOOM_PY, "test_the_scenario_passes_in_the_real_gui"),
        (ROBUST_PY, "test_the_set_has_the_cases_of_the_brief"),
        (
            ROBUST_PY,
            "test_the_load_server_sends_the_page_in_two_halves",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/zoom-chromium.json",
        "crates/automation/tests/data/zoom-loading.json",
        "docs/adr/0063-page-zoom.md",
    ];
}

// ----- Item 5: scroll rule and input at every zoom -----

mod item5_scroll_input {
    //! Works item 5: after a zoom step the part of the page at the top of the window stays there
    //! as in Chromium; clicks, hover, scrolling, selection, the caret, fullscreen and pointer lock
    //! work at every zoom level. Verdict: **met with departures**.
    //!
    //! The probes: the cases `scroll-5000`, `scroll-top`, `scroll-end`, `scroll-short`,
    //! `scroll-anchor-none`, `scroll-middle-of-line`, `scroll-wrapped` and `scroller-*` of
    //! `zoom-chromium.json` (`zoom.rs`) and `z4-scroll-*` of `zoom-scale.json` (`zoom_scale.rs`).
    //! The rules: `scrollY` in CSS px stays and is limited to the new maximum (going back does not
    //! restore a limited position); under a scale the offsets and ranges of the document and of
    //! elements are whole device px, `round(v * S) / S`; Chromium keeps no scroll anchoring across
    //! a zoom step (the first visible paragraph changes); a zoom step fires `scroll` at a scrolled
    //! document also when `scrollY` does not change. The scroll indicator uses the range without
    //! the zoom's rounding (`scroll_indicator.rs`).
    //!
    //! The tool runs: `gui-zoom` (step 5): a click, a double click and a drag selection at 67 and
    //! 150 % land on the right element, the scroll offset after a step; `gui-zoom --robust` (step
    //! 6a and 6b, 7 cases on the default and the full build): fast presses, the extremes on a
    //! script page, a zoom while loading, element fullscreen (a click at each zoom), pointer lock
    //! (zoom steps and moves while locked), a WebGL canvas on llvmpipe, a muted video.
    //!
    //! Departures: the first visible line far down a page, within 0.25 px (`scroll-wrapped` within
    //! 4 px; backlog "Layout units for the other lengths"); the document's `scrollHeight` 1 px in
    //! `z4-scroll-08` (a `DEPARTURES` row of item 2); the scroll indicators of element scroll
    //! containers use whole CSS px ranges under a zoom, and the pointer lock `movementX` under a
    //! zoom is not measured in Chromium (backlog "Page zoom in the GUI (M24 step 5)").
    //!
    //! What no test checks: hover and the caret at every level in a real window (`gui-zoom` checks
    //! clicks and selection at 67 and 150 % only), the pointer lock `movementX` against Chromium.

    use super::{GUI, GUI_ZOOM_PY, Named, ROBUST_PY, SCALE, ZOOM};

    pub(super) const TESTS: &[Named] = &[
        (ZOOM, "window_cases"),
        (SCALE, "z4_cases_match_chromium"),
        (
            "crates/engine/src/scrollers.rs",
            "offsets_are_whole_device_px_at_a_scale",
        ),
        (
            "crates/paint/src/scroll_indicator.rs",
            "a_range_that_is_not_whole_css_px_places_the_thumb_by_it",
        ),
        (GUI, "a_window_position_maps_to_the_page_at_the_page_scale"),
        (GUI_ZOOM_PY, "test_the_scenario_passes_in_the_real_gui"),
        (ROBUST_PY, "test_the_set_has_the_cases_of_the_brief"),
        (ROBUST_PY, "test_expect_zoom_passes_when_the_zoom_stays"),
        (
            ROBUST_PY,
            "test_expect_zoom_fails_when_the_zoom_moves_after_it_showed",
        ),
        (ROBUST_PY, "test_step_to_presses_until_the_zoom_is_there"),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/swbtools/gui_zoom.py",
        "tools/swbtools/gui_zoom_robust.py",
    ];
}

// ----- Item 6: rendering at the zoom levels -----

mod item6_rendering {
    //! Works item 6: the fixtures at 50, 67, 80, 90, 110, 125, 150 and 200 % compared with
    //! Chromium at the same zoom; at 100 % nothing changes (`just snapshot` equal). The numbers
    //! (step 1): the scale effect (the scores at scale Z minus the scores of both browsers at
    //! scale 1 with the same CSS width) is at least -0.05 in geometry and -0.02 in pixels for
    //! every fixture and scale, and the mean at each scale at least -0.01 in both. Verdict: **met
    //! with the owner's decision**.
    //!
    //! The tests: the layout and style tests of item 2 and the comparison of the references by
    //! `zoom_scale.rs` (the roundings that the scale effect came from). The probes:
    //! `wikipedia-widths.json` (step 4c to 4f: `multicol-refs-*` and `fit-*` at the widths of the
    //! zoom levels, `lh-x*` rule A, `mp-x*` and `mp-neg-x*` rule B) and the `z9-*` cases of
    //! `zoom-chromium.json` and `zoom-scale.json` (boxes, pixels and text widths at the scales,
    //! compared by `probe --with-swb`).
    //!
    //! The tool runs: step 4a (the first scores after the layout rules), 4e (rule A) and 6b (the
    //! run at the final code: `compare --scale` and `--width-only`, 14 page fixtures at 0.5,
    //! 0.667, 0.8, 0.9, 1.1, 1.25, 1.5 and 2, 15 JavaScript fixtures at 0.667, 0.9, 1.25 and 2;
    //! `out/m24/s6b/report.md` and `tables.md`, local): every scale effect mean is within -0.01
    //! except the page mean at 1.1 (geometry -0.0154), which is Wikipedia alone (without it
    //! -0.001). `just snapshot` at 100 % equal at steps 3, 4a, 4b, 4e, 5 and 6b (418 files; the 12
    //! `@2` shots moved towards Chromium in 4a and 4e).
    //!
    //! The misses, with their causes. Rule B (margins and paddings truncated to 1/64 device px,
    //! F(L * S)): Wikipedia at 0.5 (-0.057), 0.9 (-0.072) and 1.1 (-0.216 before 4e, 0.78 against
    //! 0.998 after) and JavaScript `git-kernel-org` at 0.667, 0.9 and 1.25 (geometry -0.06 to
    //! -0.22). With Chromium's truncated values injected as CSS swb gives the width-only geometry
    //! (step 4f). The owner tried the zoom in the GUI (2026-12-26) and saw no difference on
    //! Wikipedia at any zoom level and width up to 1920 px, and chose not to build it; the backlog
    //! keeps it ("Layout units for the other lengths"). The fixtures' missing `srcset`
    //! candidates and the failed image's alt rendering: `bbc` at 2 and JavaScript Wikipedia at 1.25
    //! (pixels -0.040 and -0.054; backlog "The fixtures hold the `srcset` candidates" and "A
    //! failed `img` with `alt`"; the `missing-*` cases of `zoom-images.json`). Not diagnosed:
    //! `github-swb` at 0.667 and `ars-technica` at 0.5 (pixels), `osm-zagreb` (JavaScript, not
    //! deterministic), Wikipedia at 1.25 JavaScript, `senko-rts` `@2` (all backlog; the first two
    //! under "`osm-zagreb` (JavaScript) is not deterministic", the last under "The `@2` snapshot
    //! of `senko-rts`"). Not from the zoom: Wikipedia's multi-column layout at the widths of 1024
    //! and of 1422 to 2560 CSS px (backlog "Layout: multi-column layout"), a line fit 1/64 px apart
    //! (backlog "Line fit when a line starts inside a text item"), the inline `li` (backlog "An
    //! inline `li`"), GitHub and Craigslist at 640 CSS px (backlog "Narrow windows").
    //!
    //! At scale 1 the page fixtures equal `fixtures/scores.json` within 0.001 (step 6b); the
    //! guard of this file reads the committed scores.
    //!
    //! What no test checks: any score of a scale other than 1 (the comparisons need Chromium and the
    //! local fixtures: tool runs of steps 4 and 6b), the JavaScript fixtures at a scale.

    use super::{LAYOUT_SCALE, Named, SCALE};

    pub(super) const TESTS: &[Named] = &[
        (SCALE, "z4_cases_match_chromium"),
        (LAYOUT_SCALE, "scale_one_lays_out_as_before"),
        (
            "crates/style/src/computed.rs",
            "line_height_in_layout_units_at_a_scale",
        ),
        (
            "crates/engine/src/image_source/tests.rs",
            "srcset_choice_under_a_page_scale_follows_chromium",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/wikipedia-widths.json",
        "fixtures/scores.json",
        "docs/adr/0063-page-zoom.md",
    ];

    /// The 14 page fixtures at 100 %: the geometry and pixel scores that `fixtures/scores.json`
    /// has at least.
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

// ----- Item 7: the first frame of a zoom step -----

mod item7_timing {
    //! Works item 7: in the GUI, the time from a zoom key to the first frame at the new zoom is at
    //! most 100 ms on each of the Wikipedia, YouTube and GitHub fixtures (step 1 set the target;
    //! Chromium's reference, step 1: Wikipedia 27 ms, YouTube 68 ms, GitHub 38 ms). Verdict:
    //! **partly met**: Wikipedia and GitHub pass, YouTube does not.
    //!
    //! The tool run (step 6c, the owner's agreement, 2026-12-26; GUI on Xvfb, release build): `swbtools
    //! gui-latency <fixture> --js --trace zoom-steps --settle 20`, 3 runs each; the data is
    //! `out/m24/timing-gui/settle20/report.md` (local). From a zoom key to the first frame:
    //! Wikipedia 46 ms median (max 51), GitHub 84 ms (max 114; Ctrl+0 106 to 108 ms), YouTube 570 ms
    //! (max 2.1 s). YouTube's own `resize`, `ResizeObserver` and `matchMedia` listeners take 0.4 to
    //! 1.6 s per step, with 20 to 45 forced layouts of about 10 ms each; the steps across 125 and
    //! 150 % (853 CSS px) are the slowest. With the default settle of 1 s YouTube was still
    //! starting; the first run's numbers are not used. Headless numbers of step 4a (median of 10):
    //! 43, 28 and 98 ms. The owner put YouTube in the backlog (2026-12-26: "A change of the page
    //! width on YouTube"); GitHub's full style that runs twice per step is another backlog item
    //! ("A zoom step on the GitHub fixture runs the full style twice").
    //!
    //! The trace `tools/traces/zoom-steps.json` (Control held, Ctrl+= three times, Ctrl+- twice and
    //! Ctrl+0, each key 80 ms, 1.5 s apart) exists and is checked by `test_traces.py` and by the
    //! guard of this file. No test checks a time: the run needs the GUI, a display and the local
    //! fixtures, and a timing test would depend on the load of the machine (CLAUDE.md: no timing
    //! hunts beyond the hostile set). A window resize fires the same events as a zoom step and
    //! probably costs the same on YouTube (not measured).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[(
        "tools/tests/test_traces.py",
        "test_the_zoom_steps_trace_presses_the_zoom_keys_under_control",
    )];

    pub(super) const FILES: &[&str] = &[
        "tools/traces/zoom-steps.json",
        "tools/swbtools/gui_latency.py",
    ];
}

// ----- Item 8: robustness -----

mod item8_robustness {
    //! Works item 8: zoom steps on the hostile pages at 25 and 500 %, fast key repeats, a zoom while
    //! the page loads, in fullscreen, with pointer lock, with a WebGL canvas and with a video: no
    //! crash, no hang; the hostile set and the checks pass. Verdict: **met with departures**.
    //!
    //! The tools (step 6a): `swbtools hostile --zoom Z` (each case in a 1280 x 800 window at zoom Z,
    //! the viewport in device px, results in `out/hostile-zoom-Z/`; also `--media`, `--webgl-build`)
    //! and `swbtools gui-zoom --robust` (7 cases: `fast-presses`, `script-page-extremes`,
    //! `zoom-while-loading`, `fullscreen`, `pointer-lock`, `webgl-canvas`, `video`; a panic in the
    //! GUI log or a GUI that does not answer fails a case). The tests are the Python tests of
    //! the two tools. The engine's rules: a zoom input is bounded (a huge wheel delta makes at
    //! most the steps to the end of the list; `zoom_input_is_bounded_and_repeats_do_not_zoom`),
    //! a scale that is not finite or not above 0 counts as 1.
    //!
    //! The tool runs: step 6b, the hostile set at 100, 25 and 500 % in the default build (859
    //! cases), the media build (41) and the WebGL build (10): no panic, no slow case, no error; the
    //! known failure `nest-div-100000` (the same at every zoom). `gui-zoom --robust` (steps 6a and
    //! 6b): 7 cases on the default and on the full build (the video case needs `ffprobe`; the
    //! WebGL case needs the feature). The checks of the commit pass: `just check`, `just
    //! check-media` and `just check-webgl`.
    //!
    //! No new hostile case file: the set is the same, run at three zooms. Departures, with their
    //! backlog lines: at 500 % `backdrop-filter-many-in-long-page` takes 1.12 GiB (limit 1 GiB):
    //! the page is 30,140 CSS px high in a 256 px wide viewport, its full-page screenshot reaches
    //! the cap of 128 Mpx and its encoding doubles that (the same without filters; headless only;
    //! backlog "A full-page screenshot at its cap"); five `inline-svg-*` cases (paint budget,
    //! opaque fills, separate spans, dashed thin and dashed lines) and once
    //! `dialog-modal-over-100000-nodes` are inactive at 25 and 500 % (the limit's warning does not
    //! act at that zoom; backlog "`hostile --zoom 0.25` and `--zoom 5`").
    //!
    //! What no test checks: the hostile set itself (a tool run of step 6b: the engine tests take
    //! the cases of `just hostile`), the cases that the build cannot run (the case is skipped, not
    //! passed: `test_a_case_that_the_build_cannot_run_is_skipped_not_passed`).

    use super::{HOSTILE_PY, Named, ROBUST_PY};

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/automation/tests/zoom.rs",
            "zoom_input_is_bounded_and_repeats_do_not_zoom",
        ),
        (
            HOSTILE_PY,
            "test_the_command_at_zoom_1_is_the_command_of_today",
        ),
        (
            HOSTILE_PY,
            "test_a_zoom_runs_a_window_of_1280_by_800_device_px",
        ),
        (
            HOSTILE_PY,
            "test_the_zoom_must_be_between_the_limits_of_the_engine",
        ),
        (
            HOSTILE_PY,
            "test_the_results_of_a_zoom_have_their_own_directory",
        ),
        (
            HOSTILE_PY,
            "test_a_case_with_its_own_size_or_scale_is_not_run_at_a_zoom",
        ),
        (
            HOSTILE_PY,
            "test_a_known_failure_that_passes_at_a_zoom_is_a_line_not_a_failure",
        ),
        (HOSTILE_PY, "test_the_zoom_reaches_the_command_of_a_case"),
        (
            HOSTILE_PY,
            "test_the_zoom_works_with_media_and_with_a_webgl_build",
        ),
        (ROBUST_PY, "test_the_set_has_the_cases_of_the_brief"),
        (
            ROBUST_PY,
            "test_a_case_that_the_build_cannot_run_is_skipped_not_passed",
        ),
        (ROBUST_PY, "test_a_missing_fixture_skips_the_case"),
        (
            ROBUST_PY,
            "test_a_panic_in_the_log_fails_the_case_and_an_error_is_a_failed_check",
        ),
        (ROBUST_PY, "test_a_gui_that_does_not_answer_fails_the_case"),
        (ROBUST_PY, "test_the_command_line_takes_robust_and_case"),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/swbtools/hostile.py",
        "tools/swbtools/gui_zoom_robust.py",
    ];
}

// ----- Item 9: the owner's try -----

mod item9_owner {
    //! Works item 9: the owner's try in the GUI. Verdict: **met**. 2026-12-26: "all looks fine";
    //! Wikipedia looks right at every zoom level and window width up to 1920 px, so rule B is not
    //! built (item 6); one zoom step per wheel notch on the owner's Wayland desktop (item 1);
    //! desktop scale 1, so desktop scales above 1 are tested by unit tests only (items 2, 3 and 5).
    //! The owner put the YouTube timing in the backlog (item 7). No test.

    use super::Named;

    pub(super) const TESTS: &[Named] = &[];

    pub(super) const FILES: &[&str] = &["docs/roadmap.md"];
}

// ----- The probe files -----

mod probes {
    use super::{
        Answer::{Cases, InTest, Object, Tool},
        How::{Gap, Tests},
        IMAGE_SOURCE, LOADING, Part, Probe, SCALE, ZOOM,
    };

    /// The files of M24 (`git diff --name-status ad8163e5 HEAD -- tools/probes`).
    pub(super) const FILES: &[&str] = &[
        "tools/probes/zoom-chromium.json",
        "tools/probes/zoom-images.json",
        "tools/probes/zoom-scale.json",
        "tools/probes/wikipedia-widths.json",
    ];

    /// Items 1, 4 and 5: Chromium's zoom on a window (step 1a and 1b).
    const ZOOM_CHROMIUM: Probe = Probe {
        file: "tools/probes/zoom-chromium.json",
        count: 72,
        parts: &[
            Part {
                cases: "z9-",
                count: 15,
                answer: Tool(
                    "boxes, pixels and ink at the zoom scales: `probe --with-swb` and `compare --scale` (steps 1b, 1c and 6b); the 15 pages are also in zoom-scale.json",
                ),
                how: Gap("tool: the scale comparison of item 6 (no answer file that a test reads)"),
            },
            Part {
                cases: "timing-",
                count: 3,
                answer: Tool("Chromium's time of a zoom step (step 1c, median of three runs)"),
                how: Gap("tool: the timing runs of item 7 (a time depends on the machine)"),
            },
            Part {
                cases: "load-",
                count: 2,
                answer: Object("crates/automation/tests/data/zoom-loading.json"),
                how: Tests(&[LOADING]),
            },
            Part {
                cases: "*",
                count: 52,
                answer: Cases("crates/automation/tests/data/zoom-chromium.json"),
                how: Tests(&[ZOOM]),
            },
        ],
    };

    /// Item 2: the `z4-*` cases (step 4a) and the `z9-*` pages at a real scale (step 1c).
    const ZOOM_SCALE: Probe = Probe {
        file: "tools/probes/zoom-scale.json",
        count: 110,
        parts: &[
            Part {
                cases: "z9-",
                count: 24,
                answer: Tool(
                    "boxes and pixels at a real device scale, and the text widths at six font sizes: `probe --with-swb` and `compare --scale` (steps 1c and 6b)",
                ),
                how: Gap("tool: the scale comparison of item 6 (no answer file that a test reads)"),
            },
            Part {
                cases: "z4-",
                count: 86,
                answer: Cases("crates/automation/tests/data/zoom-scale.json"),
                how: Tests(&[SCALE]),
            },
        ],
    };

    /// Item 2: the `srcset` choice under a page scale (steps 1c and 4b); item 6: failed images.
    const ZOOM_IMAGES: Probe = Probe {
        file: "tools/probes/zoom-images.json",
        count: 152,
        parts: &[
            Part {
                cases: "missing-",
                count: 8,
                answer: Tool("Chromium's box of a failed image with `alt` (step 1c)"),
                how: Gap(
                    "backlog: \"A failed `img` with `alt`\": swb lays out a failed image differently; the cases run with `probe --with-swb`",
                ),
            },
            Part {
                cases: "srcsetb-pic25vw-",
                count: 3,
                answer: Tool("`<picture><source sizes>` at 1.1, 1.5 and 1.75 (step 4b)"),
                how: Gap(
                    "tool: the 138 rows of the Rust table are the `w` descriptors of `img`; these cases run with `probe --with-swb` (notes of step 4b)",
                ),
            },
            Part {
                cases: "srcsetb-x-desc-",
                count: 3,
                answer: Tool("`x` descriptors at 1.1, 1.5 and 1.75 (step 4b)"),
                how: Gap(
                    "tool: the 138 rows of the Rust table are the `w` descriptors of `img`; these cases run with `probe --with-swb` (notes of step 4b)",
                ),
            },
            Part {
                cases: "srcset-",
                count: 40,
                answer: InTest,
                how: Tests(&[IMAGE_SOURCE]),
            },
            Part {
                cases: "srcsetb-",
                count: 98,
                answer: InTest,
                how: Tests(&[IMAGE_SOURCE]),
            },
        ],
    };

    /// Items 2 and 6: the diagnosis of Wikipedia at the widths and scales of the zoom levels
    /// (steps 4c to 4f).
    const WIKIPEDIA_WIDTHS: Probe = Probe {
        file: "tools/probes/wikipedia-widths.json",
        count: 27,
        parts: &[
            Part {
                cases: "multicol-",
                count: 8,
                answer: Tool(
                    "Chromium's references in 2 columns at the widths of the zoom levels (step 4c)",
                ),
                how: Gap("backlog: \"Layout: multi-column layout\" (owner, 2026-12-25)"),
            },
            Part {
                cases: "fit-",
                count: 4,
                answer: Tool("a line fit at 1/64 px from a width (step 4c)"),
                how: Gap(
                    "backlog: \"Line fit when a line starts inside a text item\" (owner, 2026-12-25)",
                ),
            },
            Part {
                cases: "lh-",
                count: 6,
                answer: Tool(
                    "line heights at six scales: rule A (step 4d); swb gives them since step 4e",
                ),
                how: Gap(
                    "tool: rule A is built (`computed.rs` tests); the cases run with `probe --with-swb`",
                ),
            },
            Part {
                cases: "mp-",
                count: 9,
                answer: Tool(
                    "margins and paddings at six scales and negative ones: rule B (steps 4d and 4f)",
                ),
                how: Gap(
                    "backlog: \"Layout units for the other lengths under a page scale\" (rule B; the owner chose not to build it, 2026-12-26)",
                ),
            },
        ],
    };

    /// The probe files of M24 with the item that runs them.
    pub(super) const ALL: &[(&str, &Probe)] = &[
        ("item 1", &ZOOM_CHROMIUM),
        ("item 2", &ZOOM_SCALE),
        ("item 2", &ZOOM_IMAGES),
        ("item 6", &WIKIPEDIA_WIDTHS),
    ];
}

/// The backlog items that the maps name: the item and a phrase that its text starts with (the
/// text of `docs/roadmap.md` under "## Backlog", white space collapsed).
const BACKLOG: &[(&str, &str)] = &[
    (
        "item 2, 5, 6",
        "Layout units for the other lengths under a page scale",
    ),
    ("item 2", "`vertical-align: super` at a page scale of 0.9"),
    ("item 2", "`input size=20` at page scale 1.1"),
    ("item 2", "Form controls under a page scale"),
    (
        "item 2",
        "`getComputedStyle().outlineWidth` for `outline-width: medium`",
    ),
    ("item 2", "`web`: no `window.visualViewport`"),
    (
        "item 2",
        "Page zoom (M24 step 3): `innerWidth` under a zoom",
    ),
    (
        "item 2",
        "`lh` and `rlh` with `line-height: normal` (`LengthContext::normal_line_height`)",
    ),
    ("item 2", "The `f32` order of the viewport units"),
    ("item 2", "Line metrics of fractional font sizes"),
    (
        "item 2",
        "Under a page scale: interpolated border widths and `outline-offset`",
    ),
    (
        "item 5",
        "Page zoom in the GUI (M24 step 5): the scroll indicators",
    ),
    ("item 6", "The fixtures hold the `srcset` candidates"),
    ("item 6", "A failed `img` with `alt`"),
    (
        "item 6",
        "`osm-zagreb` (JavaScript) is not deterministic under",
    ),
    ("item 6", "The `@2` snapshot of `senko-rts`"),
    ("item 6", "Layout: multi-column layout"),
    ("item 6", "Line fit when a line starts inside a text item"),
    ("item 6", "An inline `li` that contains an inline `ul`"),
    ("item 6", "Narrow windows: at 640 CSS px"),
    ("item 7", "A change of the page width on YouTube"),
    (
        "item 7",
        "A zoom step on the GitHub fixture runs the full style twice",
    ),
    ("item 8", "A full-page screenshot at its cap of 128 Mpx"),
    ("item 8", "`hostile --zoom 0.25` and `--zoom 5`"),
];

// ----- The guards -----

mod guards {
    //! The guards of the file (the module docs of the file).

    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::Value;

    use super::{
        Answer, BACKLOG, How, Named, Part, Probe, item1_keys as i1, item2_whole_page as i2,
        item3_toolbar as i3, item4_host as i4, item5_scroll_input as i5, item6_rendering as i6,
        item7_timing as i7, item8_robustness as i8, item9_owner as i9, probes,
    };
    use crate::common::exit_guards::{probe_cases, read, table_entries, test_problem};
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

    /// Each test that a map names is defined in its file as a test (a `def` in a Python file), and
    /// each file exists.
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
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The parsed JSON files that the guards read, by path.
    #[derive(Default)]
    struct Files(BTreeMap<&'static str, Value>);

    impl Files {
        fn get(&mut self, file: &'static str) -> &Value {
            self.0.entry(file).or_insert_with(|| {
                // The probe tool writes `NaN` and `Infinity` for values that JSON lacks.
                let text = read(file)
                    .replace("-Infinity", "null")
                    .replace("Infinity", "null")
                    .replace("NaN", "null");
                serde_json::from_str(&text).expect("answers are JSON")
            })
        }
    }

    /// Whether the part `cases` claims the case `name`.
    fn claims(cases: &str, name: &str) -> bool {
        match cases {
            "*" => true,
            prefix if prefix.ends_with('-') => name.starts_with(prefix),
            exact => name == exact,
        }
    }

    /// The part of `probe` that claims `name`: the first that fits.
    fn part_of<'a>(probe: &'a Probe, name: &str) -> Option<&'a Part> {
        probe.parts.iter().find(|p| claims(p.cases, name))
    }

    /// Whether the case `name` has Chromium's answer of the kind `answer`, as a problem text if it
    /// has not.
    fn answer_problem(files: &mut Files, name: &str, answer: Answer) -> Option<String> {
        match answer {
            Answer::Cases(file) => {
                let found = files.get(file)["cases"]
                    .as_array()
                    .expect("answers have cases")
                    .iter()
                    .find(|a| a["name"] == name);
                match found {
                    None => Some(format!("{name} has no answer in {file}")),
                    Some(a) if a["results"].as_array().is_none_or(Vec::is_empty) => {
                        Some(format!("{name}: the answer in {file} has no rows"))
                    }
                    Some(_) => None,
                }
            }
            Answer::Object(file) => match files.get(file)[name].as_object() {
                Some(values) if !values.is_empty() => None,
                _ => Some(format!("{name} has no values in {file}")),
            },
            Answer::InTest => None,
            Answer::Tool(reason) => {
                assert_ne!(reason, "", "{name}");
                None
            }
        }
    }

    /// The problems of the cover of `name`: a test file that does not name the probe file, the
    /// answer file or the case where it must, and a reason without a kind.
    fn cover_problems(label: &str, probe: &Probe, name: &str, part: &Part, out: &mut Vec<String>) {
        match part.how {
            How::Gap(reason) => {
                if !(reason.starts_with("backlog:") || reason.starts_with("tool:")) {
                    out.push(format!("{label}: {name}: the reason has no kind: {reason}"));
                }
            }
            How::Tests(tests) => {
                assert!(!tests.is_empty(), "{name}");
                let short = probe.file.trim_start_matches("tools/probes/");
                for test in tests {
                    let source = read(test);
                    if !source.contains(probe.file) && !source.contains(short) {
                        out.push(format!("{label}: {test} does not name the file"));
                    }
                    let quoted = source.contains(&format!("\"{name}\""));
                    match part.answer {
                        Answer::Cases(file) => {
                            let tail = file.trim_start_matches("crates/automation/");
                            if !source.contains(tail) {
                                out.push(format!("{label}: {test} does not read {tail}"));
                            }
                        }
                        Answer::Object(_) | Answer::InTest if !quoted => {
                            out.push(format!("{label}: {test} does not name the case {name}"));
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// Checks one probe: the count, the claim of every case by one part, the counts of the parts,
    /// the answers, the cover, and that each answer file holds exactly the cases that it is given.
    fn check_probe(label: &str, probe: &Probe, problems: &mut Vec<String>, files: &mut Files) {
        let mut names = probe_cases(probe.file);
        names.sort_unstable();
        names.dedup();
        let label = format!("{label} {}", probe.file);
        if names.len() != probe.count {
            problems.push(format!(
                "{label} has {} cases, the exit test expects {}: update it",
                names.len(),
                probe.count
            ));
        }
        let mut claimed: BTreeMap<&str, usize> = BTreeMap::new();
        let mut answered: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for name in &names {
            let Some(part) = part_of(probe, name) else {
                problems.push(format!("{label}: {name} belongs to no part"));
                continue;
            };
            *claimed.entry(part.cases).or_default() += 1;
            if let Some(problem) = answer_problem(files, name, part.answer) {
                problems.push(format!("{label}: {problem}"));
            }
            if let Answer::Cases(file) | Answer::Object(file) = part.answer {
                answered.entry(file).or_default().insert(name);
            }
            cover_problems(&label, probe, name, part, problems);
        }
        for part in probe.parts {
            let got = claimed.get(part.cases).copied().unwrap_or(0);
            if got != part.count {
                problems.push(format!(
                    "{label}: the part {} claims {got} cases, the map says {}",
                    part.cases, part.count
                ));
            }
        }
        // An answer file holds the cases that the parts give it, no other.
        for (file, mine) in answered {
            let value = files.get(file);
            let in_file: BTreeSet<String> = match value["cases"].as_array() {
                Some(list) => list
                    .iter()
                    .map(|a| a["name"].as_str().unwrap_or_default().to_owned())
                    .collect(),
                None => value
                    .as_object()
                    .expect("an answer file is an object")
                    .keys()
                    .filter(|k| names.contains(k))
                    .cloned()
                    .collect(),
            };
            let mine: BTreeSet<String> = mine.iter().map(|n| (*n).to_owned()).collect();
            if in_file != mine {
                problems.push(format!(
                    "{label}: {file} and the map differ: {:?}",
                    in_file.symmetric_difference(&mine).collect::<Vec<_>>()
                ));
            }
        }
    }

    /// Every case of the M24 probe files has the count of its map, Chromium's answer where a test
    /// reads it, and a test (or a reason), and the probe files of the maps are the M24 ones.
    #[test]
    fn every_probe_case_has_its_answer_and_a_test() {
        let mut problems = Vec::new();
        let mut files = Files::default();
        let mut mapped: BTreeSet<&str> = BTreeSet::new();
        for (item, probe) in probes::ALL {
            mapped.insert(probe.file);
            check_probe(item, probe, &mut problems, &mut files);
        }
        let expected: BTreeSet<&str> = probes::FILES.iter().copied().collect();
        for file in expected.difference(&mapped) {
            problems.push(format!("{file} belongs to no item"));
        }
        for file in mapped.difference(&expected) {
            problems.push(format!("{file} is no M24 probe file"));
        }
        // No other probe file is about the zoom: a new one needs a map.
        for entry in std::fs::read_dir(repo_root().join("tools/probes")).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            let path = format!("tools/probes/{name}");
            if (name.starts_with("zoom-") || name.starts_with("wikipedia-widths"))
                && !expected.contains(path.as_str())
            {
                problems.push(format!("{path} is a zoom probe file that no map names"));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The number of `Departure {` rows in the table `name` of the source `file`.
    fn rows(file: &str, name: &str) -> usize {
        let source = read(file);
        let start = source
            .find(&format!("const {name}:"))
            .unwrap_or_else(|| panic!("{file} has no table {name}"));
        source[start..]
            .split("\n];")
            .next()
            .expect("a table ends with `];`")
            .matches("    Departure {")
            .count()
    }

    /// The tables of departures have the sizes that the maps give: a new departure needs an
    /// entry in the map (the reason and its backlog line).
    #[test]
    fn the_departure_tables_have_the_sizes_of_the_maps() {
        assert_eq!(
            rows(super::SCALE, "DEPARTURES"),
            9,
            "item 2: DEPARTURES of zoom_scale.rs"
        );
        // `zoom.rs` has rules in its module comment (a bullet each), and the two tolerances that
        // they name.
        let zoom = read(super::ZOOM);
        let rules = zoom
            .lines()
            .take_while(|l| l.starts_with("//!"))
            .filter(|l| l.starts_with("//! - "))
            .count();
        assert_eq!(rules, 5, "item 2: the rules of zoom.rs");
        for constant in ["const FAR_DOWN:", "const MARGINS:", "struct Departures"] {
            assert!(zoom.contains(constant), "zoom.rs lost {constant}");
        }
        // `zoom_loading.rs` has no departure: its tests are measured in Chromium or swb's own
        // choice, as its module comment says.
        let loading = read(super::LOADING);
        assert!(
            !loading.contains("DEPARTURES") && !loading.contains("Departure"),
            "item 4: zoom_loading.rs has a departure: add it to the map"
        );
        // The rows of the `srcset` table (every `w` case of `zoom-images.json` but the six with
        // `<picture>` and `x` descriptors).
        assert_eq!(
            table_entries(super::IMAGE_SOURCE, "SCALE_CASES"),
            138,
            "item 2: SCALE_CASES of image_source/tests.rs"
        );
    }

    /// The items of `docs/roadmap.md` under "## Backlog" (a line that starts with `- ` opens one),
    /// each with its white space collapsed to one space.
    fn backlog_items() -> Vec<String> {
        let roadmap = read("docs/roadmap.md");
        let start = roadmap
            .find("\n## Backlog")
            .expect("the roadmap has a backlog");
        let mut items: Vec<String> = Vec::new();
        for line in roadmap[start..].lines() {
            if line.starts_with("- ") {
                items.push(String::new());
            }
            if let Some(item) = items.last_mut() {
                item.push(' ');
                item.push_str(line.trim());
            }
        }
        items
            .iter()
            .map(|i| i.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect()
    }

    /// Each departure that a map gives to the backlog has its item there (an item starts with the
    /// phrase), and each item names its M24 step (`web` is the one of M15 that the zoom cases
    /// read).
    #[test]
    fn the_backlog_lines_of_the_maps_exist() {
        let items = backlog_items();
        let mut problems = Vec::new();
        for (item, phrase) in BACKLOG {
            let head = format!("- {phrase}");
            match items.iter().find(|i| i.starts_with(&head)) {
                None => problems.push(format!("{item}: no backlog item starts with {phrase:?}")),
                Some(text) => {
                    if !text.contains("M24") && !phrase.starts_with("`web`") {
                        problems.push(format!("{item}: the item {phrase:?} names no M24 step"));
                    }
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The zoom steps are Chromium's 17, the limits are 25 and 500 % (item 1), as the source says.
    #[test]
    fn the_zoom_constants_are_chromiums() {
        let source = read("crates/engine/src/page/zoom.rs");
        let table = source
            .split("pub const ZOOM_STEPS: [f64; 17] = [")
            .nth(1)
            .expect("ZOOM_STEPS has 17 steps")
            .split("];")
            .next()
            .unwrap();
        let steps: Vec<&str> = table
            .lines()
            .map(|l| l.trim().trim_end_matches(','))
            .filter(|l| !l.is_empty())
            .collect();
        assert_eq!(
            steps,
            [
                "0.25",
                "1.0 / 3.0",
                "0.5",
                "2.0 / 3.0",
                "0.75",
                "0.8",
                "0.9",
                "1.0",
                "1.1",
                "1.25",
                "1.5",
                "1.75",
                "2.0",
                "2.5",
                "3.0",
                "4.0",
                "5.0"
            ],
            "ZOOM_STEPS: Chromium's 25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, \
             250, 300, 400 and 500 %"
        );
        assert!(source.contains("pub const MIN_ZOOM: f64 = 0.25;"));
        assert!(source.contains("pub const MAX_ZOOM: f64 = 5.0;"));
        // The engine's own test checks the values, not only the text.
        assert_eq!(swb_engine::ZOOM_STEPS.len(), 17);
        assert!((swb_engine::MIN_ZOOM - 0.25).abs() < f64::EPSILON);
        assert!((swb_engine::MAX_ZOOM - 5.0).abs() < f64::EPSILON);
        assert!((swb_engine::ZOOM_STEPS[1] - 1.0 / 3.0).abs() < 1e-12);
        assert!((swb_engine::ZOOM_STEPS[3] - 2.0 / 3.0).abs() < 1e-12);
    }

    /// The trace `zoom-steps` exists and presses the six keys of item 7 with Control held: three
    /// `equal`, two `minus` and one `0`, each released.
    #[test]
    fn the_trace_presses_the_six_keys_of_item_7() {
        let trace: Value = serde_json::from_str(&read("tools/traces/zoom-steps.json")).unwrap();
        let events = trace["events"].as_array().expect("a trace has events");
        let keys = |kind: &str| -> Vec<&str> {
            events
                .iter()
                .filter(|e| e["kind"] == kind)
                .filter_map(|e| e["key"].as_str())
                .collect()
        };
        assert_eq!(keys("keydown").first(), Some(&"Control_L"));
        assert_eq!(keys("keyup").last(), Some(&"Control_L"));
        let pressed: Vec<&str> = keys("keydown")
            .into_iter()
            .filter(|k| *k != "Control_L")
            .collect();
        assert_eq!(pressed, ["equal", "equal", "equal", "minus", "minus", "0"]);
        let released: Vec<&str> = keys("keyup")
            .into_iter()
            .filter(|k| *k != "Control_L")
            .collect();
        assert_eq!(released, pressed);
        assert_eq!(trace["window"], serde_json::json!([1280, 840]));
    }

    /// The rows of `fixtures/scores.json` that item 6 names are at least the ones of its map.
    #[test]
    fn the_scores_of_the_fixtures_are_at_least_the_ones_of_item_6() {
        let scores: Value = serde_json::from_str(&read("fixtures/scores.json")).unwrap();
        assert_eq!(
            scores.as_object().map(serde_json::Map::len),
            Some(i6::SCORES.len()),
            "fixtures/scores.json has other rows: update item 6"
        );
        let mut problems = Vec::new();
        for (name, geometry, pixels) in i6::SCORES {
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
