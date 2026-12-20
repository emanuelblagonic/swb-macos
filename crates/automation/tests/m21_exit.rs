//! M21 step 2, the exit test: the 4 works items of M21 (`docs/milestone-records.md`, "M21 plan":
//! the fullscreen fix of the YouTube watch page, target 14,
//! `https://www.youtube.com/watch?v=9RKrSF9d2SE`) against their tests, with the verdict of each
//! item. M21 is only the fix of fullscreen during playback (owner decision, 2026-12-16): playback
//! itself worked in the owner's try after M20 and has no fixture and no test (a faithful recording
//! of YouTube's video traffic is hard to make). The pattern is `m20_exit.rs`.
//!
//! This file reads the repository's files only: it needs no Chromium, no network and no local
//! fixture. The fixture test of item 2 (`youtube_watch.rs`) skips without the local fixture
//! `fixtures/js/youtube-watch`.
//!
//! # Verdicts
//!
//! | Item | Verdict |
//! |------|---------|
//! | 1. Fullscreen during playback on the live page | met: the owner's try (2026-12-16, media build of f4a39da5): the player's button and `f` show the video and the controls in fullscreen; Esc and the button return to the page |
//! | 2. A test of the cause, against Chromium | met: the probe case `root-fullscreen`, the style unit test of the root, the fixture test of the player's button |
//! | 3. The other targets and the hostile set | met: the snapshot of all fixtures and layout tests equals 461a4335's; the whole hostile set with the media build of f4a39da5: 778 cases, 777 ok and the known failure `nest-div-100000`; the media cases (`--media`): 40 of 41 ok, `media-range-lie-start` was inactive once and passed 13 of 13 alone (roadmap, "Load-sensitive tests") |
//! | 4. The owner's try | met (2026-12-16) |
//!
//! # The tests of this file
//!
//! - [`guards::every_test_of_the_map_exists`]: each test that [`TESTS`] names is a `#[test]` that
//!   runs, and each hostile case of [`HOSTILE`] is defined.
//! - [`guards::the_probe_case_of_the_root_has_chromiums_answer`]: the case `root-fullscreen` is in
//!   the probe file, has rows in Chromium's answer file and is run by `fullscreen_api.rs`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]
// The module docs name `YouTube` as the text of the maps.
#![allow(clippy::doc_markdown)]

mod common;

/// A test (or a hostile case) that a map names: the file and the function.
type Named = (&'static str, &'static str);

/// Item 2. The cause (M21 step 1, ADR 0037 "Update: fullscreen"): `YouTube`'s player requests
/// fullscreen for the root element, and swb made the root an absolute box of width 0 with
/// `overflow: hidden`, so the page was empty. Chromium 148 keeps the root's box and draws no
/// backdrop for it.
///
/// - `fullscreen_api.rs`: the probe case `root-fullscreen` (a page like `YouTube`'s: the root's
///   and the body's style, the backdrop, the rects and 8 pixels) against Chromium's answer
///   (three equal runs).
/// - `cascade/fullscreen_tests.rs`: the root as the fullscreen element computes `position:
///   static`, its own `overflow`, `overlay: auto`, and gets no backdrop.
/// - `youtube_watch.rs`: on the local fixture, "Reject all" and a click on the player's
///   fullscreen button: the fullscreen element is `HTML`, the boxes of the player chain equal
///   Chromium's (1280 x 800 at the origin), and a pixel of the player is not the white canvas.
///
/// Each fails without the fix (step 1's mutation checks).
const TESTS: &[Named] = &[
    (
        "crates/engine/tests/fullscreen_api.rs",
        "the_root_as_the_fullscreen_element_keeps_its_box_as_in_chromium",
    ),
    (
        "crates/style/src/cascade/fullscreen_tests.rs",
        "the_root_does_not_get_the_box_rules_and_its_overflow_is_hidden",
    ),
    (
        "crates/automation/tests/youtube_watch.rs",
        "the_player_goes_fullscreen_with_the_root_and_the_page_is_not_empty",
    ),
];

/// Item 3. The hostile cases of fullscreen and of the top layer that step 1 and its review ran;
/// step 2 ran the whole set (see the verdict).
const HOSTILE: &[Named] = &[
    (
        "tools/swbtools/hostile_cases/fullscreen.py",
        "fullscreen_request_loop",
    ),
    (
        "tools/swbtools/hostile_cases/fullscreen.py",
        "fullscreen_nested_frames",
    ),
    (
        "tools/swbtools/hostile_cases/fullscreen.py",
        "fullscreen_removed_in_handler",
    ),
    (
        "tools/swbtools/hostile_cases/top_layer.py",
        "popover_manual_10000_open",
    ),
    (
        "tools/swbtools/hostile_cases/top_layer.py",
        "popover_attribute_flip_100000",
    ),
    (
        "tools/swbtools/hostile_cases/top_layer.py",
        "dialog_showmodal_1000_stacked",
    ),
];

mod guards {
    use super::{HOSTILE, TESTS};
    use crate::common::exit_guards::{defines, probe_cases, read};

    #[test]
    fn every_test_of_the_map_exists() {
        let mut problems = Vec::new();
        for (file, name) in TESTS.iter().chain(HOSTILE) {
            match std::fs::read_to_string(crate::common::repo_root().join(file)) {
                Ok(source) if defines(file, &source, name, false) => {}
                Ok(_) => problems.push(format!("{file} has no test or case {name}")),
                Err(e) => problems.push(format!("{file}: {e}")),
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn the_probe_case_of_the_root_has_chromiums_answer() {
        const CASE: &str = "root-fullscreen";
        assert!(
            probe_cases("tools/probes/fullscreen-api.json")
                .iter()
                .any(|c| c == CASE),
            "the probe file lost the case {CASE}"
        );
        let answers: serde_json::Value =
            serde_json::from_str(&read("crates/engine/tests/data/fullscreen-api.json")).unwrap();
        let rows = answers["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == CASE)
            .and_then(|c| c["results"].as_array())
            .map_or(0, Vec::len);
        assert!(rows > 0, "Chromium's answer has no rows for {CASE}");
        assert!(
            read("crates/engine/tests/fullscreen_api.rs").contains(&format!("\"{CASE}\"")),
            "fullscreen_api.rs does not run {CASE}"
        );
    }
}
