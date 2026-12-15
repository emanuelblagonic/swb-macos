//! M20 step 8b, the exit test: each of the 7 works items of M20 (`docs/roadmap.md`, "M20 plan":
//! the YouTube watch page without playback, target 14, `https://www.youtube.com/watch?v=9RKrSF9d2SE`)
//! against its tests, one module per item, with the verdict of the item. A module starts with the
//! map: the tests, the probe cases and answer files, the tool runs (with the step that ran them and
//! the numbers) and the hostile cases that check the item, what each compares with Chromium, the
//! departures, and what no test checks. The pattern is `m19_exit.rs` and `m18_exit.rs`
//! (`swb-engine`) and `m15_exit.rs` (`swb-automation`).
//!
//! The exit test lives in `swb-automation` next to `youtube_watch.rs`, whose tests need the local
//! fixture `fixtures/js/youtube-watch` (JavaScript on; never committed: it holds YouTube's scripts)
//! and skip without it. This file reads the repository's files only (sources, probe files, answers,
//! the committed fixture `fixtures/pages/youtube-watch`, `fixtures/scores.json`): it needs no
//! Chromium, no network and no local fixture, so it runs in every build. The guard that the heap
//! bound is still asserted reads `youtube_watch.rs` as text for that reason. Items 1, 2, 4 and 6
//! have tests that skip without the local fixture; the tool runs and the owner's run of the live
//! page (item 6, after the maintenance) are the other part.
//!
//! The tool runs are those of step 8a (`out/m20-s8a/summary.md`, the release build of main at
//! 461a4335 on a quiet machine, load 0.7 to 1.4), and of the steps that the maps name.
//!
//! # Verdicts
//!
//! | Item | Verdict |
//! |------|---------|
//! | 1. The first view with JavaScript on | met with departures: the player (M21), the width of the title font, 7 missing and 14 extra elements of 8,870; the consent dialog shows at the load and "Reject all" hides it, as in Chromium; the boxes inside the dialog only by the tool |
//! | 2. The script heap | met; swb's heap is 3.4 times Chromium's (369 MiB against 109 MB), under the limit |
//! | 3. Images | met with departures: no animated AVIF, ICC or HDR; a cap of 16 Mi pixels for AVIF; 8 pinned edge cases of GIF, WebP and APNG; `drawImage` of an animated image in a headless page that has not painted since the frame changed gives the last painted frame; the WebP poster (M21) and the storyboards only as single WebP files, in no page comparison |
//! | 4. The interactions | met with departures: the scroll of a click on "Show less" (2044 px, Chromium 1504 px) |
//! | 5. JavaScript off | met: pixels 0.9951 (at least 0.995), geometry 1.0000 |
//! | 6. The GUI | partly met: the actions work in the window on the replay fixture and the frame times are measured (6.2 frames a second in the session; Chromium's frame callbacks 60); open: the live page, which the owner tries after the maintenance of M20 |
//! | 7. Hostile pages and the other targets | met: 744 of 778 hostile cases ok (the known failure `nest-div-100000`, 33 media cases skipped); the other targets equal M19 but known noise |
//!
//! # The tests of this file
//!
//! - [`guards::every_test_of_the_maps_exists`]: each test and file that a map names exists, and a
//!   named test is a `#[test]` that runs (`time_the_frames` is named as ignored, with its reason).
//! - [`guards::every_probe_case_has_its_answer_and_an_item`]: every case of each M20 probe file
//!   belongs to an item (the `PROBES` of the modules) and has Chromium's answer where its test
//!   reads it (rows, keys, or the test's source); a file that the tool compares only says so.
//! - [`guards::every_animation_behavior_case_has_a_covering_test_or_a_backlog_line`]: the 26 cases
//!   of `animated-behavior.json` have no answer file; each names its covering test or backlog line.
//! - [`guards::the_capture_steps_of_the_page_are_each_run_by_a_test`]: the 10 groups of
//!   `youtube-capture-steps.json` are each run by the comments test or the interactions test.
//! - [`guards::the_hostile_cases_are_in_the_set_and_each_has_a_kind`]: the M20 hostile cases of
//!   `animated.py`, `avif.py`, `document_all.py` and `line_clamp.py` are exactly the ones that item
//!   7 names, the other named cases are defined, and every case of any file whose description says
//!   "M20" is named.
//! - [`guards::the_javascript_off_row_of_the_page_is_at_least_its_score_of_the_works_list`]:
//!   `fixtures/scores.json`: pixels at least 0.995 and geometry 1.0.
//! - [`guards::the_youtube_tests_assert_the_heap_bound_of_item_2`]: `youtube_watch.rs` keeps the
//!   bound of 460 MiB, which is below the 90 % mark of the 512 MiB limit (`HEAP_LIMIT`), and
//!   each of its three heap tests still calls it.
//!
//! Gap tests that this step added: `fixture_scores.rs`
//! `the_youtube_watch_page_without_javascript_is_close_to_chromiums_screenshot` (item 5, the pixels
//! of the JS-off page) and `animated_images.rs` `draw_image_draws_the_current_frame` (item 3).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]
// The module docs name `YouTube`, `ImageMagick` and `ShadyDOM` as the text of the maps.
#![allow(clippy::doc_markdown)]

mod common;

/// A test (or a hostile case) that a map names: the file and the function.
type Named = (&'static str, &'static str);

/// How the Chromium answers of a probe file are kept.
enum Answers {
    /// `{"cases": [{"name": ..., "results": [rows]}]}` in this file: each case has rows.
    Rows(&'static str),
    /// A JSON object whose keys (inside the member `path` when it is not empty) are the case names.
    Keys(&'static str, &'static str),
    /// The case names appear, quoted, in this source file (the cases of a Rust test).
    Source(&'static str),
    /// No committed answer: `swbtools probe --with-swb` compares the file; the reason.
    Tool(&'static str),
}

/// A probe file (or the files of one group that share an answer file) that an item owns:
/// the number of its distinct cases and where Chromium's answers are.
struct Probe {
    files: &'static [&'static str],
    count: usize,
    answers: Answers,
}

// ----- Item 1: the first view with JavaScript on -----

mod item1_first_view {
    //! Works item 1: with JavaScript on, the first view renders as in Chromium, without the video:
    //! the consent dialog at the load, then the masthead, the title, the channel row with the
    //! avatar and Subscribe, the buttons with their icons, the description, the related list with
    //! thumbnails and durations; the player area shows swb's error box (playback is M21); no script
    //! error that Chromium does not have. Verdict: **met with departures**.
    //!
    //! The map. Step 2: `dom_cdata.rs` (the 3 cases of `tools/probes/dom-cdata.json` against
    //! Chromium's rows: `CDATASection` exists, `createCDATASection` throws in HTML documents, the
    //! parser makes text and comments; one departure, a CDATA section in `foreignObject`, which the
    //! HTML Standard turns into text and Chromium into a comment). Without it the page's ShadyDOM
    //! polyfill threw and the app did not start; `youtube_watch.rs`
    //! `the_app_starts_after_the_load_and_the_console_has_no_error` checks that the DOM has what
    //! only the app's templates make (the `css-build:shady` comments, the description's snippet)
    //! and that the console has no error or warning. Step 6a: `navigator.connection` and
    //! `navigator.deviceMemory` (`web/tests/navigator_connection.rs`, the case of
    //! `web-navigator-connection.json`, Chromium's values), which the page puts into its `next`
    //! requests; with them the replay finds the comments' entries.
    //! `the_comments_load_and_match_chromium_through_the_scroll` and
    //! `the_interactions_match_chromium_and_the_heap_stays_below_its_mark` compare records with
    //! Chromium's (`data/youtube-watch-comments.json`, `data/youtube-watch-interactions.json`,
    //! made with `swbtools replay youtube-watch --steps ... --record`): the masthead and a related
    //! lockup at the load, the comments' boxes and their first three threads, all within 0.05 px.
    //! The consent dialog: `the_comments_load_and_match_chromium_through_the_scroll` compares the
    //! record `CONSENT` with Chromium's (`CONSENT_CHROMIUM` in `youtube_watch.rs`, three equal
    //! runs, step 8): at the load the dialog and its "Reject all" button show (the dialog's box
    //! 700 x 800 px at x 290, one open backdrop), and after the group "reject consent" the dialog
    //! is hidden (`display: none`, no backdrop), with the element still in the DOM, as in
    //! Chromium. The review of step 8b found that no test checked it (the element count's
    //! tolerance of 100 hid the dialog); the step added it.
    //! Step 5: white space in flex and grid containers and `-webkit-line-clamp` (ADR 0046): the
    //! probe files `flex-whitespace.json` (77 cases, all equal with `--with-swb`),
    //! `webkit-line-clamp.json` (158 cases; all equal but the `<br>` ellipsis, the legacy
    //! horizontal box and `direction: rtl`) and the baseline of an inline `<button>`
    //! (`inline-block-baseline-scroll-child.json`, 16 rows, step 6b) are compared by the tool; the
    //! committed answers are the layout tests (`tests/layout/flex-whitespace-text.html`,
    //! `webkit-line-clamp.html` and the `inline-block-baseline*` files, run by
    //! `layout_refs.rs`), the unit tests of `line_clamp_tests.rs`, the computed `display` of every
    //! `-webkit-box` form (`legacy_box_display`) and `a_button_has_the_baseline_of_an_inline_block`.
    //! The thumbnails (AVIF, item 3) are in the first view: `avif.rs` `every_file_matches_chromium`.
    //!
    //! Tool runs (release, step 8a): `compare --js youtube-watch` geometry 0.9843, pixels 0.9406,
    //! missing 7, extra 14 (9a99a7c6: geometry 0.0000, pixels 0.323; step 5: 0.4982 and 0.9405;
    //! step 6a: 0.9843 and 0.9406: the numbers have not moved since). The console of swb in that
    //! run has no error; one warning of the fixture (a blocked `POST` to `api/stats/qoe`, a request
    //! without an entry). The other 15 JS targets' consoles: only `js-craigslist-search` has errors
    //! (four scripts that its fixture lacks, as in M18 and M19).
    //!
    //! Departures: what remains of the first view is the player (32 of the 53 boxes that differ
    //! most: its poster, button and control bar; M21), the width of the title font (the `h1`, "N
    //! Comments" and the dialog heading; backlog of step 5), 36 elements of the player that swb
    //! lacks, and the consent dialog's elements that Chromium keeps in its DOM for a while after
    //! "Reject all" (the element count is checked within 100). The 21 interfaces that the page
    //! tests for and swb lacks cause no error (step 2).
    //!
    //! What no test checks: the boxes inside the consent dialog and its pixels (the tool's
    //! `compare --js` only), Chromium's console on the page (the tools keep no
    //! Chromium console: the open point of M18 item 9 and M19 item 8; `youtube_watch.rs` asserts
    //! no console error in swb), the page with the network (the fixture is a replay), and the
    //! viewports other than 1280 x 800 (the page's requests hold the height).

    use super::{Answers, Named, Probe};

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/automation/tests/youtube_watch.rs",
            "the_app_starts_after_the_load_and_the_console_has_no_error",
        ),
        (
            "crates/automation/tests/youtube_watch.rs",
            "the_comments_load_and_match_chromium_through_the_scroll",
        ),
        (
            "crates/automation/tests/youtube_watch.rs",
            "the_interactions_match_chromium_and_the_heap_stays_below_its_mark",
        ),
        (
            "crates/engine/tests/dom_cdata.rs",
            "the_interface_has_chromiums_shape_and_create_cdata_section_throws_in_html",
        ),
        (
            "crates/engine/tests/dom_cdata.rs",
            "the_html_parser_makes_text_nodes_and_comments_of_cdata_sections",
        ),
        (
            "crates/engine/tests/dom_cdata.rs",
            "xml_documents_are_not_supported_so_no_cdata_section_node_exists",
        ),
        ("crates/web/tests/navigator_connection.rs", "probe_cases"),
        (
            "crates/engine/tests/layout_refs.rs",
            "layout_tests_match_chromium",
        ),
        (
            "crates/layout/src/line_clamp_tests.rs",
            "the_box_ends_at_the_clamped_line",
        ),
        (
            "crates/layout/src/line_clamp_tests.rs",
            "white_space_only_text_is_not_an_item_of_a_flex_or_grid_container",
        ),
        (
            "crates/layout/src/line_clamp_tests.rs",
            "the_ellipsis_keeps_the_boxes_after_the_cut",
        ),
        (
            "crates/layout/src/line_clamp_tests.rs",
            "blocks_after_line_n_stack_in_normal_flow",
        ),
        ("crates/style/src/cascade/tests.rs", "legacy_box_display"),
        (
            "crates/layout/src/control.rs",
            "a_button_has_the_baseline_of_an_inline_block",
        ),
        (
            "crates/engine/tests/fixture_scores.rs",
            "fixture_geometry_scores_do_not_regress",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/dom-cdata.json",
        "crates/engine/tests/data/dom-cdata.json",
        "tools/probes/web-navigator-connection.json",
        "tools/probes/flex-whitespace.json",
        "tools/probes/webkit-line-clamp.json",
        "tools/probes/inline-block-baseline-scroll-child.json",
        "tests/layout/flex-whitespace-text.html",
        "tests/layout/flex-whitespace-text.boxes.json",
        "tests/layout/webkit-line-clamp.html",
        "tests/layout/webkit-line-clamp.boxes.json",
        "tests/layout/inline-block-baseline-scroll.html",
        "crates/automation/tests/data/youtube-watch-comments.json",
        "crates/automation/tests/data/youtube-watch-interactions.json",
        "crates/automation/tests/data/youtube-watch-interactions.js",
        "fixtures/pages/youtube-watch/fixture.json",
        "docs/adr/0046-wide-colors-font-variants-and-small-properties.md",
    ];

    pub(super) const PROBES: &[Probe] = &[
        Probe {
            files: &["tools/probes/dom-cdata.json"],
            count: 3,
            answers: Answers::Rows("crates/engine/tests/data/dom-cdata.json"),
        },
        Probe {
            files: &["tools/probes/web-navigator-connection.json"],
            count: 1,
            answers: Answers::Source("crates/web/tests/navigator_connection.rs"),
        },
        Probe {
            files: &["tools/probes/flex-whitespace.json"],
            count: 77,
            answers: Answers::Tool(
                "box rows of Chromium 148 against swb's by the tool; the committed answers are tests/layout/flex-whitespace-text.boxes.json",
            ),
        },
        Probe {
            files: &["tools/probes/webkit-line-clamp.json"],
            count: 158,
            answers: Answers::Tool(
                "boxes and ink against swb's by the tool; the committed answers are tests/layout/webkit-line-clamp.boxes.json and line_clamp_tests.rs",
            ),
        },
        Probe {
            files: &["tools/probes/inline-block-baseline-scroll-child.json"],
            count: 16,
            answers: Answers::Tool(
                "the tool compares the 16 rows; control.rs `a_button_has_the_baseline_of_an_inline_block` holds Chromium's values for the button cases",
            ),
        },
    ];
}

// ----- Item 2: the script heap -----

mod item2_heap {
    //! Works item 2: the page runs without reaching the heap limit through the load, the
    //! interactions of item 4 and 10 minutes without input; swb's heap is measured against
    //! Chromium's. Verdict: **met**.
    //!
    //! The map. The limit is 512 MiB per runtime and 1 GiB per page since step 3a (ADR 0028
    //! amendment of 2026-12-10, ADR 0031's table); the scripts' allocations fail at 90 % of it,
    //! 460.8 MiB. `youtube_watch.rs` has three tests that sample the heap
    //! (`page.script_heap_size()`, every 50 ms of page time for the first 1.5 s, then every
    //! second) and assert that the runtime is alive and the peak is under `HEAP_BOUND`, 460 MiB:
    //! the comments test (the load and the five capture groups), the interactions test (the load,
    //! 14 groups and a minute) and `the_heap_stays_below_its_mark_in_ten_minutes_without_input`.
    //! [`super::guards::the_youtube_tests_assert_the_heap_bound_of_item_2`] reads the file for
    //! them, because they skip without the local fixture. The causes are fixed by step 3a (one key
    //! index per key list instead of one per shape: `shape.rs` `prefix_shapes_share_one_index`, 14.9
    //! MiB on the page) and step 3b (function bodies compile at their first call, ADR 0054:
    //! `lazy_functions.rs`, 5 tests: later calls from other closures and after a collection,
    //! generators, async functions and classes, the errors, positions and source text of the
    //! eager compile, modules, and the recursion budget of a first call deep in native re-entry,
    //! which is a departure of ADR 0054 section 5). `swb-js bench-compile --check-lazy` (tool, step
    //! 3b) compiles each of the 211,780 stubs of the JS fixtures and compares the code with the
    //! eager compile; test262 (41,842 pass; the stress subset 11,229 pass, 0 fail) and
    //! `compare --js` of 16 fixtures show that nothing else changed. A runtime that does reach the
    //! limit is dropped and the page stays: `event_loop.rs`
    //! `a_runtime_at_the_heap_limit_is_dropped_and_the_page_stays`, and the hostile cases of item 7.
    //!
    //! Chromium's heap (step 1b and 1a, `usedJSHeapSize` with precise memory info): 109 MB at 4.8 s
    //! and 119 MB at 9.3 s, 92 MiB after `gc()`; 8,870 elements. swb (step 8a, release): 369 MiB
    //! after the load (peak 412 MiB), peak 439 MiB through the interactions, peak 409 MiB in 10
    //! minutes without input (3 runs of step 6b: 437 to 439 MiB; the 21 MiB of headroom to the 90 %
    //! mark is the number to watch). Live data without free arena slots: 216 MiB at the level
    //! (step 3b), 2.3 times Chromium's 92 MiB (2.7 before step 3). The counted heap is 3.4 times
    //! Chromium's 109 MB because the arenas keep about 100 MiB of free slots after the app's render
    //! burst (backlog: count only occupied slots, or compact the object arena).
    //!
    //! Departures: swb's heap is larger than Chromium's (the numbers above); the source text of a
    //! script after its top-level code is collected is not charged (13 MiB; backlog); to add keys
    //! past the 8th to a shape in a loop is 5 to 9 % slower (backlog); a function that runs for the
    //! first time costs a second parse (a script whose 29,197 functions all run takes 348 ms
    //! instead of 199 ms; 1.FM +15 ms, GitHub +5 % load time).
    //!
    //! What no test checks: a heap over 10 minutes after the interactions (measured once by hand:
    //! peak 439 MiB, 418 MiB at the end), the page with the comments after other input than the
    //! capture's, and Chromium's heap in a test (the numbers above are measurements of steps 1a, 1b
    //! and 3b).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/automation/tests/youtube_watch.rs",
            "the_comments_load_and_match_chromium_through_the_scroll",
        ),
        (
            "crates/automation/tests/youtube_watch.rs",
            "the_interactions_match_chromium_and_the_heap_stays_below_its_mark",
        ),
        (
            "crates/automation/tests/youtube_watch.rs",
            "the_heap_stays_below_its_mark_in_ten_minutes_without_input",
        ),
        (
            "crates/js/tests/lazy_functions.rs",
            "functions_run_later_from_other_closures_and_after_a_collection",
        ),
        (
            "crates/js/tests/lazy_functions.rs",
            "generators_async_functions_and_classes_compile_at_their_first_call",
        ),
        (
            "crates/js/tests/lazy_functions.rs",
            "errors_positions_and_source_text_are_those_of_the_eager_compile",
        ),
        (
            "crates/js/tests/lazy_functions.rs",
            "modules_compile_their_functions_at_the_first_call",
        ),
        (
            "crates/js/tests/lazy_functions.rs",
            "a_first_call_deep_in_native_reentry_can_run_out_of_recursion_budget",
        ),
        (
            "crates/js/src/object/shape.rs",
            "prefix_shapes_share_one_index",
        ),
        (
            "crates/js/src/object/shape.rs",
            "large_shapes_build_an_index_on_the_second_lookup",
        ),
        (
            "crates/js/src/object/shape.rs",
            "collection_trims_key_lists_so_they_extend_again",
        ),
        (
            "crates/engine/tests/event_loop.rs",
            "a_runtime_at_the_heap_limit_is_dropped_and_the_page_stays",
        ),
        (
            "crates/web/tests/osm_gaps_limits.rs",
            "huge_image_data_fails_without_allocating",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "docs/adr/0054-lazy-function-compilation.md",
        "docs/adr/0028-javascript-in-the-browser.md",
        "docs/adr/0031-frames.md",
        "crates/web/src/runtime.rs",
    ];
}

// ----- Item 3: images -----

mod item3_images {
    //! Works item 3: the AVIF thumbnails, the WebP poster and storyboards and the animated WebP
    //! preview render as in Chromium. Verdict: **met with departures**, and the WebP poster and
    //! storyboards are checked only as single WebP files: the poster belongs to the player (M21,
    //! "Not in M20"), and no page comparison shows the storyboards.
    //!
    //! The map. AVIF (step 4a, ADR 0055, decoder `re_rav1d` behind swb's HEIF parser): `avif.rs`
    //! `every_file_matches_chromium` decodes each of the 47 case files of `tests/data/avif/` (the
    //! directory also holds the 4 `grid-tile-*` parts of the grid cases) and compares
    //! the pixels with Chromium's canvas (`avif-chromium.json`, the 47 cases of
    //! `tools/probes/avif-images.json`, run-length coded) within 3 levels of 255 (8-bit files within
    //! 1); `the_departures_are_still_departures` pins the 6 files where the browsers differ
    //! (`variant-brand-avis`, `variant-grid-too-large`, `variant-grid-tile-outside`,
    //! `variant-identity-420`, `variant-identity-420-full`, `variant-ispe-mismatch`, ADR 0055
    //! section 6). The size before the decode, detection by content, every prefix of three files,
    //! 300 single-byte mutations of four, the grid tile outside the output and `colr` against the
    //! sequence header have their tests. The 40 related thumbnails of the fixture match Chromium
    //! within 1 level (step 4a). `avif-selection.json` (4 cases: the `Accept` header of an image
    //! request, `<picture><source type="image/avif">`, `image-set()`) is compared by the tool
    //! (`probe --with-swb`); the tests are `accept_header_depends_on_destination`,
    //! `picture_sources_follow_chromium` and `source_types`. Animated images (step 4b, ADR 0056):
    //! `animated.rs` `frames_match_chromium_at_the_middle_of_each_frame` (236 frames of the 94 files
    //! of `tests/data/animated/` against `animated-chromium.json`, the cases of `animated-timing`,
    //! `-loops` and `-frames`, within 3 levels; 8 pinned departures) and
    //! `the_youtube_preview_matches_chromium` (the 18 frames of the hover preview, 25 points each,
    //! within 1 level; skips without the local fixture; `animated-youtube-chromium.json`).
    //! `animated_images.rs` runs the frame of the time in virtual time in all three formats, the
    //! sharing of one URL by an image and a background, the frames that a GUI page asks for (about
    //! 10 a second), an image out of view (no frames, the current frame when it comes into view), a
    //! finite animation that stops, an idle page, the exact frame of a long headless catch-up, the
    //! work bound, and (new in this step) `drawImage` of the current frame in a page that
    //! paints frames. Unit tests:
    //! `image_animation/tests.rs` (the delays raised to 100 ms, the loops, the scan of a GIF, the
    //! budget, a damaged frame) and `engine/src/resources.rs` (the budget of frame documents). The
    //! static lossy WebP of the poster and the storyboards is decoded by the same crate as the
    //! preview: the cases `webp-single` and `webp-lossy` of `animated-frames.json` compare single
    //! frames with Chromium; the poster is shown by the player (M21) and the storyboards are not in
    //! the first view, so no page comparison has them.
    //!
    //! Tool runs: `compare --js youtube-watch` after step 4a pixels 0.8433 to 0.9182 (the thumbnails;
    //! 0.9406 since step 6a); the preview takes 1.2 % of a core in the GUI (step 4b, Xvfb).
    //! Hostile files: [`super::item7_hostile::KINDS`] (11 `avif-*` and 15 `animated-*` cases).
    //!
    //! Departures: AVIF animation (`avis` shows its primary item), `iovl`, ICC profiles, HDR
    //! transfer functions and AVIF in SVG images; a cap of 16 Mi pixels for AVIF (a detailed
    //! 8,192 x 8,192 image took 24.7 s on the page thread); `image-set()` ignores `type()`; an
    //! `ispe` that differs from the AV1 frame is an error; 8 edges of the `image` crate's GIF, WebP
    //! and APNG decoders (GIF disposal 4, frames beyond the logical screen, a 0 x 0 screen, APNG
    //! "previous" after "background", cut GIF frames, a truncated animated WebP shown broken);
    //! setting `src` to the same URL does not restart an animation; a play over 1 Gi units of
    //! work shows its first frame; in a headless page that has not painted since the frame
    //! changed, `drawImage` gives the frame of the last paint (the first one at the start): the
    //! animations advance at a rendering update or a style flush for a paint (found in step 8b,
    //! new backlog line; `draw_image_draws_the_current_frame` runs a page that paints as the GUI
    //! does). The others are in the backlog of steps 4a and 4b.
    //!
    //! What no test checks: AVIF files that came from other encoders than FFmpeg and ImageMagick,
    //! the decode time of a multi-megapixel AVIF photograph, the first paint as the start of an
    //! animation (swb starts at the decode), an animated image in an SVG `<image>`, a scaled draw of
    //! a frame (`object-fit`), and the static WebP poster against Chromium in a page.

    use super::{Answers, Named, Probe};

    pub(super) const TESTS: &[Named] = &[
        ("crates/paint/tests/avif.rs", "every_file_matches_chromium"),
        (
            "crates/paint/tests/avif.rs",
            "the_departures_are_still_departures",
        ),
        (
            "crates/paint/tests/avif.rs",
            "colr_decides_the_range_and_the_matrix_as_in_chromium",
        ),
        (
            "crates/paint/tests/avif.rs",
            "a_grid_tile_outside_the_output_is_refused_before_it_decodes",
        ),
        ("crates/paint/tests/avif.rs", "every_file_has_an_answer"),
        (
            "crates/paint/tests/avif.rs",
            "the_size_is_known_before_the_decode",
        ),
        (
            "crates/paint/tests/avif.rs",
            "avif_is_recognized_by_its_content",
        ),
        (
            "crates/paint/tests/avif.rs",
            "a_truncated_file_is_an_error_at_every_length",
        ),
        ("crates/paint/tests/avif.rs", "damaged_files_end_cleanly"),
        (
            "crates/paint/tests/animated.rs",
            "frames_match_chromium_at_the_middle_of_each_frame",
        ),
        (
            "crates/paint/tests/animated.rs",
            "the_youtube_preview_matches_chromium",
        ),
        (
            "crates/engine/tests/animated_images.rs",
            "each_format_shows_the_frame_of_the_time",
        ),
        (
            "crates/engine/tests/animated_images.rs",
            "a_background_and_an_image_of_one_url_show_one_frame",
        ),
        (
            "crates/engine/tests/animated_images.rs",
            "a_page_in_the_gui_asks_for_a_frame_at_each_change_only",
        ),
        (
            "crates/engine/tests/animated_images.rs",
            "an_image_out_of_view_costs_nothing_and_shows_the_current_frame_when_scrolled_to",
        ),
        (
            "crates/engine/tests/animated_images.rs",
            "a_finite_animation_stops_on_its_last_frame",
        ),
        (
            "crates/engine/tests/animated_images.rs",
            "a_page_that_only_animates_images_is_idle",
        ),
        (
            "crates/engine/tests/animated_images.rs",
            "a_headless_paint_shows_the_exact_frame_of_a_catch_up_over_one_gui_update",
        ),
        (
            "crates/engine/tests/animated_images.rs",
            "an_animation_whose_play_is_over_the_work_bound_shows_its_first_frame",
        ),
        (
            "crates/engine/tests/animated_images.rs",
            "draw_image_draws_the_current_frame",
        ),
        (
            "crates/paint/src/image_animation/tests.rs",
            "short_delays_are_raised",
        ),
        (
            "crates/paint/src/image_animation/tests.rs",
            "a_gif_gives_its_delays_and_loops",
        ),
        (
            "crates/paint/src/image_animation/tests.rs",
            "a_damaged_frame_freezes_the_animation",
        ),
        (
            "crates/engine/src/resources.rs",
            "an_animated_image_that_does_not_fit_the_budget_fails_and_stops",
        ),
        (
            "crates/engine/src/image_source/tests.rs",
            "picture_sources_follow_chromium",
        ),
        ("crates/engine/src/image_source/tests.rs", "source_types"),
        (
            "crates/net/src/network/tests.rs",
            "accept_header_depends_on_destination",
        ),
    ];

    /// The tests that are `#[ignore]`d, with the reason.
    pub(super) const IGNORED: &[(Named, &str)] = &[(
        ("crates/paint/tests/animated.rs", "time_the_frames"),
        "a measurement of the decode time of one file (`SWB_ANIMATION_FILE`), not a check",
    )];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/avif-images.json",
        "tools/probes/avif-selection.json",
        "tools/probes/animated-timing.json",
        "tools/probes/animated-loops.json",
        "tools/probes/animated-frames.json",
        "tools/probes/animated-behavior.json",
        "tools/probes/animated-youtube.json",
        "crates/paint/tests/data/avif-chromium.json",
        "crates/paint/tests/data/animated-chromium.json",
        "crates/paint/tests/data/animated-youtube-chromium.json",
        "tools/make_avif_cases.py",
        "tools/make_animated_cases.py",
        "docs/adr/0055-avif-images.md",
        "docs/adr/0056-animated-images.md",
    ];

    pub(super) const PROBES: &[Probe] = &[
        Probe {
            files: &["tools/probes/avif-images.json"],
            count: 47,
            answers: Answers::Keys("crates/paint/tests/data/avif-chromium.json", ""),
        },
        Probe {
            files: &["tools/probes/avif-selection.json"],
            count: 4,
            answers: Answers::Tool(
                "the tool's `--with-swb` run; the tests are `accept_header_depends_on_destination` and `picture_sources_follow_chromium`; `image-set-type-unsupported-first` is a departure (backlog)",
            ),
        },
        // `gif-single` is in both `animated-loops.json` and `animated-frames.json`: 94 cases.
        Probe {
            files: &[
                "tools/probes/animated-timing.json",
                "tools/probes/animated-loops.json",
                "tools/probes/animated-frames.json",
            ],
            count: 94,
            answers: Answers::Keys("crates/paint/tests/data/animated-chromium.json", "cases"),
        },
        Probe {
            files: &["tools/probes/animated-youtube.json"],
            count: 1,
            answers: Answers::Keys(
                "crates/paint/tests/data/animated-youtube-chromium.json",
                "cases",
            ),
        },
    ];

    /// The cases of `animated-behavior.json` (26): Chromium's timelines were measured with the
    /// tool and are the rules of ADR 0056 section 3; the answers are not stored. Each case
    /// names the test that covers its rule (a test of this module's `TESTS`), or a backlog line.
    pub(super) const BEHAVIOR: &[(&str, &str)] = &[
        ("one-image", "each_format_shows_the_frame_of_the_time"),
        (
            "same-url-inserted-at-450",
            "a_background_and_an_image_of_one_url_show_one_frame",
        ),
        (
            "same-url-inserted-at-850",
            "a_background_and_an_image_of_one_url_show_one_frame",
        ),
        (
            "same-url-detached-attached-at-450",
            "a_background_and_an_image_of_one_url_show_one_frame",
        ),
        (
            "same-url-two-from-start",
            "a_background_and_an_image_of_one_url_show_one_frame",
        ),
        (
            "clone-at-450",
            "a_background_and_an_image_of_one_url_show_one_frame",
        ),
        (
            "set-same-src-at-650",
            "backlog: setting src to the same URL does not restart the animation (step 4b)",
        ),
        (
            "set-same-attribute-at-650",
            "backlog: setting src to the same URL does not restart the animation (step 4b)",
        ),
        (
            "reinsert-at-650",
            "an_image_out_of_view_costs_nothing_and_shows_the_current_frame_when_scrolled_to",
        ),
        (
            "remove-650-reinsert-1250",
            "an_image_out_of_view_costs_nothing_and_shows_the_current_frame_when_scrolled_to",
        ),
        (
            "remove-650-new-same-url-1250",
            "an_image_out_of_view_costs_nothing_and_shows_the_current_frame_when_scrolled_to",
        ),
        (
            "display-none-650-block-1250",
            "an_image_out_of_view_costs_nothing_and_shows_the_current_frame_when_scrolled_to",
        ),
        (
            "visibility-hidden-650-visible-1250",
            "an_image_out_of_view_costs_nothing_and_shows_the_current_frame_when_scrolled_to",
        ),
        (
            "opacity-0-650-1-1250",
            "an_image_out_of_view_costs_nothing_and_shows_the_current_frame_when_scrolled_to",
        ),
        (
            "scrolled-out-650-back-1250",
            "an_image_out_of_view_costs_nothing_and_shows_the_current_frame_when_scrolled_to",
        ),
        (
            "background-image",
            "a_background_and_an_image_of_one_url_show_one_frame",
        ),
        (
            "background-and-img-same-url",
            "a_background_and_an_image_of_one_url_show_one_frame",
        ),
        (
            "background-inserted-at-450",
            "a_background_and_an_image_of_one_url_show_one_frame",
        ),
        (
            "canvas-draw-at-350-550-1000",
            "draw_image_draws_the_current_frame",
        ),
        (
            "set-same-src-at-1000",
            "backlog: setting src to the same URL does not restart the animation (step 4b)",
        ),
        (
            "set-same-src-two-images-at-1000",
            "backlog: setting src to the same URL does not restart the animation (step 4b)",
        ),
        (
            "set-other-src-and-back-at-1000",
            "backlog: setting src to the same URL does not restart the animation (step 4b)",
        ),
        (
            "display-none-from-start-block-at-1000",
            "an_image_out_of_view_costs_nothing_and_shows_the_current_frame_when_scrolled_to",
        ),
        (
            "below-fold-first-visible-at-1000",
            "an_image_out_of_view_costs_nothing_and_shows_the_current_frame_when_scrolled_to",
        ),
        (
            "svg-image",
            "backlog: SVG `<image href=a.gif>` inside an inline SVG: Chromium's answer is not known (step 4b)",
        ),
        (
            "object-fit-scaled",
            "each_format_shows_the_frame_of_the_time",
        ),
    ];
}

// ----- Item 4: the interactions -----

mod item4_interactions {
    //! Works item 4: from the fixture, the interaction behaves as in Chromium: the description opens
    //! and closes, the comments load after a scroll, the "..." menu and the share dialog open, the
    //! search box shows suggestions, the guide menu opens, a hover on a related thumbnail shows its
    //! moving preview. Verdict: **met with departures**.
    //!
    //! The map: the 10 groups of `tools/probes/youtube-capture-steps.json` (step 1a; they all work
    //! in Chromium's replay). `the_comments_load_and_match_chromium_through_the_scroll` runs the
    //! first five (consent, the description open and closed, the wheel to the comments, back to the
    //! top) and compares the record of the comments with Chromium's (20 comments at the load, 32
    //! after the wheel, the boxes of `ytd-comments` and its first three threads within 0.05 px;
    //! both `next` requests find their entries). `the_interactions_match_chromium_and_the_heap_stays_below_its_mark`
    //! runs the 15 groups of `data/youtube-watch-interactions-steps.json` (the capture groups, the
    //! five that open and close split in two): after each, the record of
    //! `data/youtube-watch-interactions.js` (the boxes of the popup, the dialog, the suggestion
    //! list, the drawer and the preview, their counts, the focus, the page's boxes) equals
    //! Chromium's within 0.05 px (`data/youtube-watch-interactions.json`; three equal runs); the
    //! page's reads (`guide`, `get_share_panel`, `/complete/search`, `next`) all have entries; the
    //! console has no error. The share dialog's header shows since `document.all` (step 6c, ADR
    //! 0028): `crates/js/tests/html_dda.rs` (6 tests of the operators, the call, the built-ins and
    //! the dynamic scope), `crates/web/tests/document_all.rs` (the 6 cases of
    //! `tools/probes/document-all.json`, 297 queries with the values of Chromium 148, with and
    //! without the GC stress mode; the identity and cost tests) and
    //! `crates/engine/tests/frames/document_all.rs` (the case of `document-all-frames.json`, 20
    //! queries). The hover preview moves: `animated.rs` `the_youtube_preview_matches_chromium` and
    //! item 3's tests. The `compare --js` of the page does not show the interactions (its first view
    //! has no dialog).
    //!
    //! Departures: the interactions record has one departure, in the group "description close": the
    //! click scrolls the page to 2044 px in swb (it centers the element) and to 1504 px in Chromium
    //! before the page's handler runs, so the related list's continuation loads early in swb (the
    //! page is 5,403 px high; Chromium's 3,370 px until the wheel); both end at 495 px (`DEPARTURES`
    //! in `youtube_watch.rs`). `document.all`: two departures of the probe queries (V8 lists a name
    //! that is also an index twice; Chromium returns the same `HTMLCollection` for the same name
    //! while it lives). The count of the elements is checked within 100 (the player, the consent
    //! dialog). The search suggestions' images, the avatar and one icon, the telemetry
    //! (`log_event`, `att/log`, `qoe`) and the consent save have no entry in the fixture.
    //!
    //! What no test checks: the interactions that need the live network (sign-in, comment posting,
    //! replies, the sort menu: not in M20), the interactions with the keyboard (the capture's groups
    //! use the mouse and the wheel), the share targets' click, and a viewport other than 1280 x 800.

    use super::{Answers, Named, Probe};

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/automation/tests/youtube_watch.rs",
            "the_comments_load_and_match_chromium_through_the_scroll",
        ),
        (
            "crates/automation/tests/youtube_watch.rs",
            "the_interactions_match_chromium_and_the_heap_stays_below_its_mark",
        ),
        ("crates/js/tests/html_dda.rs", "the_operators_see_undefined"),
        (
            "crates/js/tests/html_dda.rs",
            "the_call_works_and_typeof_still_says_undefined",
        ),
        (
            "crates/js/tests/html_dda.rs",
            "the_builtins_find_the_object_callable",
        ),
        (
            "crates/js/tests/html_dda.rs",
            "a_dynamic_scope_sees_the_slot",
        ),
        ("crates/web/tests/document_all.rs", "probe_cases"),
        (
            "crates/web/tests/document_all.rs",
            "a_loop_over_a_large_document_is_linear",
        ),
        (
            "crates/web/tests/document_all.rs",
            "many_lookups_with_duplicates",
        ),
        (
            "crates/web/tests/document_all.rs",
            "the_collection_is_the_same_object",
        ),
        (
            "crates/engine/tests/frames/document_all.rs",
            "the_collection_of_a_frame_has_the_realm_and_the_slot_chromium_gives",
        ),
        (
            "crates/paint/tests/animated.rs",
            "the_youtube_preview_matches_chromium",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/youtube-capture-steps.json",
        "tools/probes/document-all.json",
        "tools/probes/document-all-frames.json",
        "crates/automation/tests/data/youtube-watch-interactions-steps.json",
        "crates/automation/tests/data/youtube-watch-interactions.json",
        "crates/automation/tests/data/youtube-watch-interactions.js",
        "crates/automation/tests/data/youtube-watch-comments.json",
        "crates/web/tests/document_all/cases.rs",
        "crates/engine/tests/data/document-all-frames.json",
        "docs/adr/0028-javascript-in-the-browser.md",
    ];

    pub(super) const PROBES: &[Probe] = &[
        Probe {
            files: &["tools/probes/document-all.json"],
            count: 6,
            answers: Answers::Source("crates/web/tests/document_all/cases.rs"),
        },
        Probe {
            files: &["tools/probes/document-all-frames.json"],
            count: 1,
            answers: Answers::Rows("crates/engine/tests/data/document-all-frames.json"),
        },
    ];

    /// The groups of `youtube-capture-steps.json` that the comments test runs by their names.
    pub(super) const COMMENTS_GROUPS: &[&str] = &[
        "reject consent",
        "description open",
        "description close",
        "scroll to the comments",
        "scroll to the top",
    ];

    /// The other groups of `youtube-capture-steps.json`, with the prefix of their open and close
    /// halves in `youtube-watch-interactions-steps.json`.
    pub(super) const INTERACTION_GROUPS: &[(&str, &str)] = &[
        ("more actions menu", "more actions"),
        ("share dialog", "share"),
        ("search suggestions", "search"),
        ("guide menu", "guide"),
        ("hover a related thumbnail", "hover"),
    ];
}

// ----- Item 5: JavaScript off -----

mod item5_javascript_off {
    //! Works item 5: with JavaScript off, the page renders as in Chromium (pixels 0.995 at the
    //! start, not lower). Verdict: **met**.
    //!
    //! The map: the committed fixture `fixtures/pages/youtube-watch` (22 entries, 14 MB, the public IP
    //! address replaced by `0.0.0.0`) with Chromium's `reference/boxes.json` and
    //! `reference/screenshot.png`. `fixture_scores.rs` `fixture_geometry_scores_do_not_regress`
    //! loads every row of `fixtures/scores.json` and compares the boxes with Chromium's (the row
    //! of the page is geometry 1.0, pixels 0.995, relative 1.0, size 1.0);
    //! `the_youtube_watch_page_without_javascript_is_close_to_chromiums_screenshot` (new in this
    //! step) renders the page at 1280 x 800 and counts the pixels that differ from Chromium's
    //! screenshot by more than 32 in a channel (the tool's threshold): 5,045 of 1,024,000, a score of
    //! 0.9951, and the test fails below 0.995.
    //! [`super::guards::the_javascript_off_row_of_the_page_is_at_least_its_score_of_the_works_list`]
    //! is the ratchet of the stored row. The layout changes of M20 that the page needed (steps 2 and
    //! 5: `layout_refs.rs`) have layout tests against Chromium (item 1).
    //!
    //! Tool runs (step 8a, release): `compare --all` with JavaScript off: `youtube-watch` geometry
    //! 1.0000, pixels 0.9951, missing 0, extra 0; the 11 older targets and the others equal to M19
    //! step 6a (`out/m19-s6a/`). Snapshots of the JS-off targets are byte-identical to the base
    //! of each step (steps 4a, 4b, 5, 6a to 7c).
    //!
    //! Departures: 0.0049 of the pixels (glyph edges and the fixture's images; 5,045 pixels), which
    //! is the margin of the item: the test allows 5,120. No departure of geometry.
    //!
    //! What no test checks: the page with a viewport other than 1280 x 800 or a full-page
    //! screenshot (the tool's `--full-page`), and the hidden sign-in frame's pages (3.5 MB of the
    //! fixture; backlog: probably not needed).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/fixture_scores.rs",
            "fixture_geometry_scores_do_not_regress",
        ),
        (
            "crates/engine/tests/fixture_scores.rs",
            "the_youtube_watch_page_without_javascript_is_close_to_chromiums_screenshot",
        ),
        (
            "crates/engine/tests/layout_refs.rs",
            "layout_tests_match_chromium",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "fixtures/pages/youtube-watch/fixture.json",
        "fixtures/pages/youtube-watch/manifest.json",
        "fixtures/pages/youtube-watch/reference/boxes.json",
        "fixtures/pages/youtube-watch/reference/screenshot.png",
        "fixtures/scores.json",
    ];
}

// ----- Item 6: the GUI -----

mod item6_gui {
    //! Works item 6: in the GUI the owner can open the live page, close the consent dialog, scroll,
    //! and open the description and the comments; the frame times are measured against Chromium's.
    //! Verdict: **partly met**. Met: the actions of the item (close the consent dialog, scroll,
    //! open the description and the comments) work in the window on the replay fixture, with real
    //! input on a private Xvfb (step 7a), and the frame times are measured against Chromium's
    //! (steps 7a to 7c and 8a; Chromium's numbers are frame callbacks of a headless page, so the
    //! comparison is not like for like). Open: the live page in the GUI, which the owner tries
    //! after the maintenance of M20; no run of swb has opened the live page in the window.
    //!
    //! The map. The runs are tools (real time, windows): `swbtools gui-latency youtube-watch --js
    //! --trace youtube-session --window 1280x840 --settle 20 --idle 10` (the trace
    //! `tools/traces/youtube-session.json`, 25 s: "Reject all", 55 wheel notches to the comments and
    //! back, "...more" and "Show less", a hover on a thumbnail; `idle-10s.json` for the idle page),
    //! Chromium's side with `swbtools replay youtube-watch --steps tools/probes/youtube-gui.json
    //! --init-script tools/probes/youtube-gui-init.js` (11 groups; the 10 named groups of the file are
    //! the setup, the consent click, the wheel to the comments, a rest, back, the description open,
    //! the wheel in the description, close, up, and the hover) and `swbtools animation-cpu`.
    //! The numbers and the method are in `docs/performance.md`, "The YouTube watch page in the
    //! GUI (M20 step 7)". In the window every state works (step 7a: screenshots of the Xvfb at 11
    //! times).
    //!
    //! The deterministic tests are those of the three fixes that the runs led to: step 7a, a restyled
    //! element that reads query containers no longer makes the restyle after a DOM change a full one
    //! (`style/src/container.rs`: `a_log_holds_the_reads_of_a_log_with_fewer_reads`,
    //! `a_log_holds_no_reads_of_a_container_with_other_axes_or_fonts`,
    //! `a_wider_log_has_the_reads_and_the_sizes_of_the_other`; `restyle_oracle.rs`: the targeted
    //! restyles equal the full ones on the page fixtures with and without JavaScript, and after
    //! script changes); step 7b, an attribute key for compounds without an ID, a class or a type
    //! (ADR 0042 amendment: `invalidation.rs` `attribute_key_sets`, `dom_tests.rs`
    //! `attribute_keys_follow_the_case_rules`, `reach.rs` `attribute_keys`, `restyle_oracle.rs`
    //! `script_attribute_only_compounds_equal_full_restyles` and
    //! `script_moves_after_removals_equal_full_restyles`, which fails without the fix of the
    //! removed nodes); step 7c, no frames for an animation out of view (ADR 0044 section 22:
    //! `animation_frames.rs`, `frame_oracle.rs`, `frame_outdated.rs`, `animation_bounds.rs`, the
    //! rotation reach in `visibility.rs`; the frame oracle checks that no frame is skipped that
    //! would change a pixel). The hostile case
    //! `animation-rotation-visibility-11000-offscreen` is item 7's.
    //!
    //! Tool runs (release, Xvfb, 1280 x 840; step 8a, two runs): 6.23 and 6.46 frames a second in
    //! the session (step 7a 4.4 to 4.7; 7b 6.6), CPU 35.4 and 34.2 %, pointer-move frames median 65
    //! and 67 ms, p90 225 and 207 ms, wheel frames median 23 and 21 ms, p90 136 and 138 ms, RSS
    //! peak 858 and 850 MiB. Idle (`idle-10s`, 1280 x 900): 1.8 frames a second, CPU 3.5 % during
    //! the trace and 6.7 % at rest (59.1 frames a second and 25 to 30 % before step 7c).
    //! Chromium: 60 frames a second in the session, a wheel to the next frame callback of 19 to 29
    //! ms (37 ms at most), a click to its frame callback 3.5 to 16 ms, 2.0 % of a core at rest
    //! (`animation-cpu`; 1.1 % at the top, 1.3 % at the comments).
    //!
    //! Departures: swb is slower than Chromium in the window: about 10 times fewer frames a
    //! second in the session, the wheel's p90 about 4 times Chromium's maximum, a click that takes
    //! 70 to 620 ms to its frame (Chromium's frame callback 3.5 to 16 ms; Chromium's numbers are frame
    //! callbacks of a headless page, not presented frames), RSS of 850 MiB, and 6.7 % of a core at
    //! rest against 2.0 %. The time goes to layout (2.5 s of the session) and to the page's
    //! tasks. Of five larger causes, the owner chose two for M20 (steps 7b and 7c); the other
    //! three are in the backlog of step 7a.
    //! The window must give a viewport of 1280 x 800: the page's `next` request holds the height.
    //!
    //! What no test checks: the frame times (they are real-time runs; `just check` has no window),
    //! the page in a window of another size, the live page (the owner's try), and the page with the
    //! network (the fixture is a replay).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/style/src/container.rs",
            "a_log_holds_the_reads_of_a_log_with_fewer_reads",
        ),
        (
            "crates/style/src/container.rs",
            "a_log_holds_no_reads_of_a_container_with_other_axes_or_fonts",
        ),
        (
            "crates/style/src/container.rs",
            "a_wider_log_has_the_reads_and_the_sizes_of_the_other",
        ),
        (
            "crates/engine/tests/restyle_oracle.rs",
            "targeted_restyles_equal_full_restyles_on_page_fixtures",
        ),
        (
            "crates/engine/tests/restyle_oracle.rs",
            "targeted_restyles_equal_full_restyles_on_js_fixtures",
        ),
        (
            "crates/engine/tests/restyle_oracle.rs",
            "script_dom_changes_equal_full_restyles",
        ),
        (
            "crates/engine/tests/restyle_oracle.rs",
            "script_attribute_only_compounds_equal_full_restyles",
        ),
        (
            "crates/engine/tests/restyle_oracle.rs",
            "script_moves_after_removals_equal_full_restyles",
        ),
        ("crates/style/src/invalidation.rs", "attribute_key_sets"),
        (
            "crates/style/src/cascade/dom_tests.rs",
            "attribute_keys_follow_the_case_rules",
        ),
        ("crates/css/src/selector/reach.rs", "attribute_keys"),
        (
            "crates/engine/tests/animation_frames.rs",
            "a_spinner_costs_frames_only_while_it_can_show",
        ),
        (
            "crates/engine/tests/animation_frames.rs",
            "a_spinner_whose_bounds_are_unknown_stays_visible",
        ),
        (
            "crates/engine/tests/animation_frames.rs",
            "an_absolute_owner_is_clipped_by_its_containing_block_chain_only",
        ),
        (
            "crates/engine/tests/animation_frames.rs",
            "an_element_without_a_box_is_no_clip_and_no_containing_block",
        ),
        (
            "crates/engine/tests/animation_frames.rs",
            "a_rotation_inside_a_rotation_counts_with_its_whole_disc",
        ),
        (
            "crates/engine/tests/animation_frames.rs",
            "the_disc_of_a_rotation_is_tight",
        ),
        (
            "crates/engine/tests/animation_frames.rs",
            "many_turning_elements_below_the_fold_cost_no_frames_and_little_time",
        ),
        (
            "crates/engine/tests/frame_oracle.rs",
            "animation_frames_are_asked_for_when_pixels_change",
        ),
        (
            "crates/engine/tests/frame_oracle.rs",
            "no_stale_frames_on_fixtures_without_javascript",
        ),
        (
            "crates/engine/tests/frame_outdated.rs",
            "a_spinner_below_the_fold_draws_no_frames_and_one_in_view_does",
        ),
        (
            "crates/engine/tests/frame_outdated.rs",
            "a_turning_box_just_below_the_viewport_draws_frames_when_its_corner_can_enter",
        ),
        (
            "crates/paint/src/animation_bounds.rs",
            "the_bound_of_a_rotation_is_the_disc_through_the_farthest_corner",
        ),
        (
            "crates/style/src/animation/visibility.rs",
            "rotations_only_have_the_rotation_reach",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "docs/performance.md",
        "tools/probes/youtube-gui.json",
        "tools/probes/youtube-gui-init.js",
        "tools/traces/youtube-session.json",
        "tools/traces/idle-10s.json",
        "docs/adr/0041-style-invalidation.md",
        "docs/adr/0042-style-invalidation-for-dom-changes.md",
        "docs/adr/0044-css-animations-and-transitions.md",
    ];

    /// The groups of `youtube-gui.json` (the Chromium side of the GUI runs).
    pub(super) const GUI_GROUPS: usize = 10;
}

// ----- Item 7: hostile pages and the other targets -----

mod item7_hostile {
    //! Works item 7: hostile pages (AVIF files that are truncated, huge or malformed; scripts that
    //! fill the heap under the new limit) do not crash or hang swb; the other targets keep their
    //! scores with JavaScript on and off. Verdict: **met**.
    //!
    //! The map: [`KINDS`] names the cases of each kind, and
    //! [`super::guards::the_hostile_cases_are_in_the_set_and_each_has_a_kind`] checks that the 11
    //! `avif-*`, 15 `animated-*`, 6 `document-all-*` and 9 `line-clamp-*`, `ellipsis-*` and
    //! `flex-white-space-*` cases are exactly those that the kinds name, and that every case whose
    //! description says "M20" is named. Step 8a (the whole default set, release build, 778
    //! cases): 744 ok, the known failure `nest-div-100000`, 33 skipped (media), none failed. The 11
    //! AVIF cases end in 0.05 to 0.21 s, under 100 MiB (step 4a; the cap of 16 Mi pixels, the grid's
    //! geometry checked before any tile decodes, an item with more than one AV1 frame refused
    //! before the decoder sees it); the 15 animated cases in 0.05 to 5.1 s, at most 265 MiB (step
    //! 4b); the line clamp cases in 0.05 to 1.2 s, at most 789 MiB (step 5; 100,000 white-space
    //! nodes in a flex and a grid container took 1,933 MiB before); the `document-all-*` cases in
    //! at most 1.1 s and 330 MiB, the change-and-read loop at its time limit as expected (step 6c;
    //! 8.99 s in step 8a). The heap: step 3a ran the 157 hostile cases that fill heaps or loop with
    //! the 512 MiB limit: all end within their limits, peak memory up to 1.83 times before (the
    //! largest 1,085 MiB of 2,000), the longest 21 s. The cases that were sized for 256 MiB
    //! changed (`messages-near-the-heap-limit-js-on`, the two `frames` message tests,
    //! `image-data-huge-sizes`, `osm_gaps_limits.rs`). Step 8b: the settle of
    //! `large-message-to-a-frame-in-a-loop-js-on` (twelve messages of 200 MiB, 1.6 s on a quiet
    //! machine, 1,080 MiB) is 3,000 ms instead of 1,500 ms, so it no longer fails on a busy
    //! machine (7 of 7 failures under load in step 7c): 3 of 3 runs ok. What each case compares
    //! with Chromium: nothing (they check that swb does not crash, hang or grow). The unit tests
    //! of the limits are those of the items (`avif.rs`, `animated.rs`, `image_animation/tests.rs`,
    //! `html_dda.rs`, `line_clamp_tests.rs`).
    //!
    //! The other targets (step 8a, release build, against M19 step 6a, `out/m19-s6a/`): JavaScript
    //! off (`compare --all`): every older target equal; JavaScript on (`swbtools compare --js
    //! --all`): equal but the known noise: `js-ars-technica` pixels 0.9980 (M19 0.9990; a random A/B
    //! test), `js-super-on-and-off-road` 0.9855 (M19 0.9865; 0.9843 to 0.9869 from run to run),
    //! `js-senko-rts` 0.7489 (the random map: 0.75 to 0.999), `js-github-swb` 0.9988 (0.9987);
    //! `js-craigslist-search`, `js-videojs` and `js-videojs-player` equal. The media build: `js-videojs`
    //! 0.9986 and `js-videojs-player` 0.9987, equal to M19. The console errors of swb with JavaScript
    //! on: only `js-craigslist-search` (four scripts that its fixture lacks); `js-youtube-watch` none.
    //! The JS-off rows are the ratchet of `fixture_scores.rs` (item 5).
    //!
    //! Departures and open: the hostile set was not run with the media build in this step
    //! (`just hostile-media`); the consoles of the other targets were not compared with Chromium's
    //! (the open point of M18 item 9 and M19 item 8).
    //!
    //! What no test checks: Chromium's behaviour on the hostile pages, the hostile set with the
    //! media build, and a script that fills the 1 GiB page limit with the page's own frames
    //! (`agents-two-frames-at-the-page-cap-js-on` does it).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/paint/tests/avif.rs",
            "a_truncated_file_is_an_error_at_every_length",
        ),
        ("crates/paint/tests/avif.rs", "damaged_files_end_cleanly"),
        (
            "crates/engine/tests/event_loop.rs",
            "a_runtime_at_the_heap_limit_is_dropped_and_the_page_stays",
        ),
        (
            "crates/engine/tests/fixture_scores.rs",
            "fixture_geometry_scores_do_not_regress",
        ),
        (
            "crates/paint/src/image_animation/tests.rs",
            "an_animation_whose_play_is_over_the_work_bound_does_not_animate",
        ),
        (
            "crates/engine/tests/animated_images.rs",
            "an_animation_whose_play_is_over_the_work_bound_shows_its_first_frame",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/swbtools/hostile_cases/avif.py",
        "tools/swbtools/hostile_cases/animated.py",
        "tools/swbtools/hostile_cases/document_all.py",
        "tools/swbtools/hostile_cases/line_clamp.py",
        "fixtures/scores.json",
    ];

    const AVIF: &str = "tools/swbtools/hostile_cases/avif.py";
    const ANIMATED: &str = "tools/swbtools/hostile_cases/animated.py";
    const DOCUMENT_ALL: &str = "tools/swbtools/hostile_cases/document_all.py";
    const LINE_CLAMP: &str = "tools/swbtools/hostile_cases/line_clamp.py";
    const FRAMES: &str = "tools/swbtools/hostile_cases/frames.py";

    /// The kinds of hostile cases that works item 7 names (and the M20 cases of the other
    /// items), each with its cases (file, function). A case may serve several kinds.
    pub(super) const KINDS: &[(&str, &[Named])] = &[
        (
            "AVIF files that are truncated",
            &[(AVIF, "avif_truncated"), (AVIF, "avif_damaged_av1")],
        ),
        (
            "AVIF files that are huge",
            &[
                (AVIF, "avif_ispe_huge"),
                (AVIF, "avif_small_ispe_large_frame"),
                (AVIF, "avif_grid_many_tiles"),
            ],
        ),
        (
            "AVIF files that are malformed",
            &[
                (AVIF, "avif_bad_box_sizes"),
                (AVIF, "avif_deep_nesting"),
                (AVIF, "avif_alpha_other_size"),
                (AVIF, "avif_iloc_extents"),
                (AVIF, "avif_grid_tile_outside"),
                (AVIF, "avif_two_frames"),
            ],
        ),
        (
            "scripts that fill the heap under the new limit",
            &[
                (FRAMES, "scripted_frame_heap_limit_js_on"),
                (FRAMES, "agents_frame_at_the_heap_limit_js_on"),
                (FRAMES, "agents_two_frames_at_the_page_cap_js_on"),
                (FRAMES, "messages_near_the_heap_limit_js_on"),
                (
                    FRAMES,
                    "runtime_at_the_heap_limit_with_waiting_messages_js_on",
                ),
                (FRAMES, "large_message_to_a_frame_in_a_loop_js_on"),
                (
                    "tools/swbtools/hostile_cases/inline_svg.py",
                    "promise_chain_heap_limit_js_on",
                ),
                (
                    "tools/swbtools/hostile_cases/osm_gaps.py",
                    "image_data_huge_sizes",
                ),
            ],
        ),
        (
            "animated images: frame bombs, huge canvases, many images (item 3)",
            &[
                (ANIMATED, "animated_gif_65535_frames"),
                (ANIMATED, "animated_gif_100000_frames"),
                (ANIMATED, "animated_gif_largest_frames"),
                (ANIMATED, "animated_play_over_the_bound"),
                (ANIMATED, "animated_flush_over_the_bound"),
                (ANIMATED, "animated_gif_canvas_over_the_limit"),
                (ANIMATED, "animated_gif_noisy_frames"),
                (ANIMATED, "animated_gif_frame_bomb"),
                (ANIMATED, "animated_1000_images"),
                (ANIMATED, "animated_one_image_20000_times"),
                (ANIMATED, "animated_gif_frames_outside"),
                (ANIMATED, "animated_webp_apng_limits"),
                (ANIMATED, "animated_apng_frame_counts"),
                (ANIMATED, "animated_truncated"),
                (ANIMATED, "animated_huge_canvas"),
            ],
        ),
        (
            "`document.all`: loops, huge strings and many duplicates (item 4)",
            &[
                (DOCUMENT_ALL, "document_all_indexed_100000"),
                (DOCUMENT_ALL, "document_all_named_100000"),
                (DOCUMENT_ALL, "document_all_call_huge_string"),
                (DOCUMENT_ALL, "document_all_duplicates_1000_lookups_100000"),
                (DOCUMENT_ALL, "document_all_duplicates_100000_lookups_100"),
                (DOCUMENT_ALL, "document_all_change_and_read_loop"),
            ],
        ),
        (
            "`-webkit-line-clamp`, the ellipsis and white space in flex containers (item 1)",
            &[
                (LINE_CLAMP, "line_clamp_100000_lines"),
                (LINE_CLAMP, "line_clamp_3_of_100000_lines"),
                (LINE_CLAMP, "line_clamp_nested_10000"),
                (LINE_CLAMP, "line_clamp_deep_blocks_250"),
                (LINE_CLAMP, "line_clamp_siblings_10000"),
                (LINE_CLAMP, "ellipsis_many_boxes_after_the_cut_20000"),
                (LINE_CLAMP, "line_clamp_long_words_1000"),
                (LINE_CLAMP, "line_clamp_blocks_after_20000"),
                (LINE_CLAMP, "flex_white_space_runs_100000"),
            ],
        ),
        (
            "rotating animations out of view (item 6)",
            &[(
                "tools/swbtools/hostile_cases/animations.py",
                "animation_rotation_visibility_11000_offscreen",
            )],
        ),
    ];
}

// ----- The guards -----

mod guards {
    //! The guards of the file (the module docs of the file).

    use std::collections::BTreeSet;

    use serde_json::Value;

    use super::{
        Answers, Named, Probe, item1_first_view as i1, item2_heap as i2, item3_images as i3,
        item4_interactions as i4, item5_javascript_off as i5, item6_gui as i6, item7_hostile as i7,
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
        ]
    }

    /// The probe files of every item.
    fn probes() -> Vec<(&'static str, &'static [Probe])> {
        vec![
            ("item 1", i1::PROBES),
            ("item 3", i3::PROBES),
            ("item 4", i4::PROBES),
        ]
    }

    /// Each test that a map names is defined in its file as a test that runs (the ignored tests
    /// as tests with `#[ignore]`, each with its reason), each file exists, and each hostile case
    /// that item 7 names is defined in its module.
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
        for ((file, name), reason) in i3::IGNORED {
            assert_ne!(*reason, "");
            match std::fs::read_to_string(repo_root().join(file)) {
                Ok(source) if defines(file, &source, name, true) => {}
                Ok(_) => problems.push(format!("item 3: {file} has no ignored test {name}")),
                Err(e) => problems.push(format!("item 3: {file}: {e}")),
            }
        }
        for (kind, cases) in i7::KINDS {
            assert!(!cases.is_empty(), "the kind {kind} has no case");
            for (file, name) in *cases {
                match std::fs::read_to_string(repo_root().join(file)) {
                    Ok(source) if defines(file, &source, name, false) => {}
                    Ok(_) => problems.push(format!("item 7: {file} has no case {name}")),
                    Err(e) => problems.push(format!("item 7: {file}: {e}")),
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The sorted distinct case names of the probe files of `probe`.
    fn case_names(probe: &Probe) -> Vec<String> {
        let mut names: Vec<String> = probe.files.iter().flat_map(|f| probe_cases(f)).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// The members of the JSON object at `path` (`""` for the root) of the file `file`.
    fn keys_of(file: &str, path: &str) -> BTreeSet<String> {
        let parsed: Value = serde_json::from_str(&read(file)).expect("answers are JSON");
        let object = if path.is_empty() {
            &parsed
        } else {
            &parsed[path]
        };
        object
            .as_object()
            .unwrap_or_else(|| panic!("{file} {path} is no object"))
            .keys()
            .cloned()
            .collect()
    }

    /// Every case of the M20 probe files of the items belongs to an item (the lists of the
    /// modules), has the count of the list, and has Chromium's answer where its test reads it:
    /// rows, keys, or in the source of the test; a file that the tool compares says why.
    #[test]
    fn every_probe_case_has_its_answer_and_an_item() {
        let mut problems = Vec::new();
        for (item, list) in probes() {
            for probe in list {
                let names = case_names(probe);
                let label = probe.files.join(" + ");
                if names.len() != probe.count {
                    problems.push(format!(
                        "{item}: {label} has {} cases, the exit test expects {}: update it",
                        names.len(),
                        probe.count
                    ));
                }
                match &probe.answers {
                    Answers::Rows(file) => rows_problems(item, &names, file, &mut problems),
                    Answers::Keys(file, path) => {
                        let keys = keys_of(file, path);
                        for name in &names {
                            if !keys.contains(name) {
                                problems.push(format!("{item}: {name} has no answer in {file}"));
                            }
                        }
                        for key in &keys {
                            if !names.contains(key) {
                                problems
                                    .push(format!("{item}: {file}: {key} is no case of {label}"));
                            }
                        }
                    }
                    Answers::Source(file) => {
                        let source = read(file);
                        for name in &names {
                            if !source.contains(&format!("\"{name}\"")) {
                                problems.push(format!("{item}: {name} is not in {file}"));
                            }
                        }
                    }
                    Answers::Tool(reason) => assert_ne!(*reason, "", "{label}"),
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The rows of the answers in `file` (`{"cases": [{"name", "results"}]}`) have the cases
    /// `names`, each with rows.
    fn rows_problems(item: &str, names: &[String], file: &str, problems: &mut Vec<String>) {
        let parsed: Value = serde_json::from_str(&read(file)).expect("answers are JSON");
        let answers = parsed["cases"].as_array().expect("answers have cases");
        for name in names {
            match answers.iter().find(|a| a["name"] == name.as_str()) {
                None => problems.push(format!("{item}: {name} has no answer in {file}")),
                Some(a) if a["results"].as_array().is_none_or(Vec::is_empty) => {
                    problems.push(format!("{item}: {name}: the answer has no rows"));
                }
                Some(_) => {}
            }
        }
        for a in answers {
            let name = a["name"].as_str().unwrap_or_default();
            if !names.iter().any(|n| n == name) {
                problems.push(format!("{item}: {file}: {name} is no probe case"));
            }
        }
    }

    /// The 26 cases of `animated-behavior.json` have no answer file: each is in the table of
    /// item 3 with a covering test (one of the item's tests) or a backlog line.
    #[test]
    fn every_animation_behavior_case_has_a_covering_test_or_a_backlog_line() {
        let cases = probe_cases("tools/probes/animated-behavior.json");
        assert_eq!(cases.len(), 26);
        let mut problems = Vec::new();
        for name in &cases {
            match i3::BEHAVIOR.iter().find(|(c, _)| c == name) {
                None => problems.push(format!("{name} belongs to no covering test")),
                Some((_, cover)) if cover.starts_with("backlog: ") => {}
                Some((_, test)) if i3::TESTS.iter().any(|(_, t)| t == test) => {}
                Some((_, test)) => problems.push(format!("{name}: {test} is no test of item 3")),
            }
        }
        for (name, _) in i3::BEHAVIOR {
            if !cases.iter().any(|c| c == name) {
                problems.push(format!("the table lists {name}, which is no case"));
            }
        }
        assert_eq!(i3::BEHAVIOR.len(), cases.len(), "a case is listed twice");
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The 10 groups of `youtube-capture-steps.json` each have a test that runs them: the first
    /// five by their names in the comments test, the other five as an open and a close group in
    /// the interactions test's steps file. The Chromium side of the GUI runs has 10 groups.
    #[test]
    fn the_capture_steps_of_the_page_are_each_run_by_a_test() {
        let groups = |file: &str| -> Vec<String> {
            let parsed: Vec<Value> = serde_json::from_str(&read(file)).unwrap();
            parsed
                .iter()
                .map(|g| g["name"].as_str().unwrap().to_owned())
                .collect()
        };
        let capture = groups("tools/probes/youtube-capture-steps.json");
        let interactions =
            groups("crates/automation/tests/data/youtube-watch-interactions-steps.json");
        let test = read("crates/automation/tests/youtube_watch.rs");
        assert_eq!(capture.len(), 10);
        let mut problems = Vec::new();
        for group in &capture {
            if i4::COMMENTS_GROUPS.contains(&group.as_str()) {
                if !test.contains(&format!("\"{group}\"")) {
                    problems.push(format!("the comments test does not run {group}"));
                }
                if !interactions.contains(group) {
                    problems.push(format!("the interactions test does not run {group}"));
                }
            } else if let Some((_, prefix)) =
                i4::INTERACTION_GROUPS.iter().find(|(g, _)| g == group)
            {
                for half in ["open", "close"] {
                    let name = format!("{prefix} {half}");
                    if !interactions.contains(&name) {
                        problems.push(format!("{group}: the interactions test has no {name}"));
                    }
                }
            } else {
                problems.push(format!("{group} belongs to no test"));
            }
        }
        assert_eq!(
            i4::COMMENTS_GROUPS.len() + i4::INTERACTION_GROUPS.len(),
            capture.len()
        );
        assert_eq!(interactions.len(), 15);
        assert_eq!(
            groups("tools/probes/youtube-gui.json").len(),
            i6::GUI_GROUPS
        );
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The names of the cases of the file `path` whose `@case(` description (the text before the
    /// `def`) contains `needle`.
    fn cases_that_say(path: &str, needle: &str) -> Vec<String> {
        let source = read(path);
        let mut found = Vec::new();
        for block in source.split("\n@case(").skip(1) {
            let Some((head, rest)) = block.split_once("\ndef ") else {
                continue;
            };
            if head.contains(needle)
                && let Some(name) = rest.split('(').next()
            {
                found.push(name.to_owned());
            }
        }
        found
    }

    /// The hostile cases of item 7: the 11 AVIF, 15 animated, 6 `document.all` and 9 line clamp
    /// cases are exactly the ones that the kinds name (a new case needs a kind), each other named
    /// case is defined (see `every_test_of_the_maps_exists`), each kind has cases, and every case
    /// whose description says "M20" in any file of `hostile_cases/` is named by a kind.
    #[test]
    fn the_hostile_cases_are_in_the_set_and_each_has_a_kind() {
        let named = |file: &str| -> Vec<String> {
            let mut names: Vec<String> = i7::KINDS
                .iter()
                .flat_map(|(_, cases)| cases.iter())
                .filter(|(f, _)| *f == file)
                .map(|(_, n)| (*n).to_owned())
                .collect();
            names.sort_unstable();
            names.dedup();
            names
        };
        for (file, prefix, count) in [
            ("tools/swbtools/hostile_cases/avif.py", "avif_", 11),
            ("tools/swbtools/hostile_cases/animated.py", "animated_", 15),
            (
                "tools/swbtools/hostile_cases/document_all.py",
                "document_all_",
                6,
            ),
            // `line_clamp.py` has no helper: every function is a case.
            ("tools/swbtools/hostile_cases/line_clamp.py", "", 9),
        ] {
            let (cases, decorators) = hostile_functions(file, prefix);
            assert_eq!(
                decorators,
                cases.len(),
                "{file}: a case has no decorator or a helper has one"
            );
            assert_eq!(cases.len(), count, "{file}");
            assert_eq!(
                cases,
                named(file),
                "the cases of {file} and the kinds of item 7 differ"
            );
        }
        // The cases that say "M20" in their descriptions, in all files.
        let dir = repo_root().join("tools/swbtools/hostile_cases");
        let mut problems = Vec::new();
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| {
                std::path::Path::new(n)
                    .extension()
                    .is_some_and(|e| e == "py")
            })
            .collect();
        files.sort_unstable();
        let mut total = 0;
        for name in files {
            let path = format!("tools/swbtools/hostile_cases/{name}");
            for case in cases_that_say(&path, "M20") {
                total += 1;
                if !named(&path).contains(&case) {
                    problems.push(format!("{path}: {case} says M20 and belongs to no kind"));
                }
            }
        }
        assert!(total >= 18, "only {total} cases say M20 (step 8a found 18)");
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The JS-off row of the YouTube page in `fixtures/scores.json`: pixels at least 0.995 (works
    /// item 5) and geometry, relative and size 1.0: the ratchet must not be lowered. The tool
    /// prints 0.9951 and stores it rounded down to 4 digits (`floor4` in `compare.py`).
    #[test]
    fn the_javascript_off_row_of_the_page_is_at_least_its_score_of_the_works_list() {
        let scores: Value = serde_json::from_str(&read("fixtures/scores.json")).unwrap();
        let row = &scores["youtube-watch"];
        for (key, least) in [
            ("geometry", 1.0),
            ("pixels", 0.995),
            ("relative", 1.0),
            ("size", 1.0),
        ] {
            let value = row[key]
                .as_f64()
                .unwrap_or_else(|| panic!("{key} of the page's row"));
            assert!(
                value >= least,
                "{key} of the page's row is {value}, below {least}"
            );
        }
    }

    /// The YouTube tests of `youtube_watch.rs` assert that the script heap's peak is under 460
    /// MiB, which is the whole MiB below 90 % of the 512 MiB limit (the allocations of scripts
    /// fail at 90 %, ADR 0028 section 16), and each of the three tests that sample the heap
    /// calls the assertion. The tests skip without the local fixture, so this reads the file.
    #[test]
    fn the_youtube_tests_assert_the_heap_bound_of_item_2() {
        let runtime = read("crates/web/src/runtime.rs");
        assert!(
            runtime.contains("pub const HEAP_LIMIT: usize = 512 << 20;"),
            "the heap limit changed: update the bound and item 2"
        );
        let limit_mib: usize = 512;
        let bound_mib: usize = 460;
        // 90 % of 512 MiB is 460.8 MiB.
        assert!(
            bound_mib * 10 <= limit_mib * 9,
            "the bound is over 90 % of the limit"
        );
        let source = read("crates/automation/tests/youtube_watch.rs");
        assert!(source.contains("const HEAP_BOUND: usize = 460 << 20;"));
        assert!(source.contains("self.0 < HEAP_BOUND"));
        assert!(source.contains("the page's runtime was dropped"));
        for test in [
            "the_comments_load_and_match_chromium_through_the_scroll",
            "the_interactions_match_chromium_and_the_heap_stays_below_its_mark",
            "the_heap_stays_below_its_mark_in_ten_minutes_without_input",
        ] {
            let body = source
                .split(&format!("fn {test}()"))
                .nth(1)
                .and_then(|s| s.split("\n}\n").next())
                .unwrap_or_else(|| panic!("youtube_watch.rs has no test {test}"));
            assert!(
                body.contains("peak.assert_within_bound(&page)"),
                "{test} does not assert the heap bound"
            );
        }
    }
}
