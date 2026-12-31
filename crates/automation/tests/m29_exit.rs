//! M29 step 4, the exit test: each of the 7 works items of M29 (`docs/roadmap.md`, "M29:
//! multi-column layout"; ADR 0079; the devlog entries "M29 step 1" to "M29 step 3") against its
//! tests, one module per item, with the verdict of the item. A module starts with the map: the
//! tests, the probe cases, the hostile cases, the departures with their backlog lines, and what no
//! test checks. The pattern is `m28_exit.rs`; the helpers of the guards are in
//! `crates/engine/tests/common/exit_guards.rs`.
//!
//! This file reads the repository's files only: it needs no Chromium, no network, no local
//! fixture, no GPU and no display. The guards check that a named function is a `#[test]` (or a
//! Python `def`) in its file (the source), not that it runs in this build.
//!
//! The tool runs are those of the steps (the probes in Chromium 148, three equal runs each, and
//! the hostile cases) and the exit measurements at `f2e53fd0`, the commit of step 3
//! (`out/m29/exit/`, local).
//!
//! # Verdicts
//!
//! | Item | Verdict |
//! |------|---------|
//! | 1. Properties | met with departures: step 1 (ADR 0079 decision 11); 10 cases of `multi-column-swb.json`; 7 departure rows |
//! | 2. Layout | met with departures: step 1 (ADR 0079 decisions 1 to 9); `multi-column.json` (406 pages, 398 equal) and 131 cases of `multi-column-swb.json` |
//! | 3. Bounds | met: steps 1 to 3 (ADR 0079 "Limits"); unit tests of the limits; 12 hostile cases |
//! | 4. Paint | met with departures: step 2 (ADR 0079 "Paint"); 73 cases of `multi-column-paint.json`; 8 departure cases; three hostile cases |
//! | 5. The readers of the layout | met with departures: step 2 (ADR 0079 "The readers"); 39 cases of `multi-column-paint.json`; 1 departure case. The item names find in page: swb has none (backlog), so nothing was adapted |
//! | 6. Accuracy | met with departures: step 3; `multi-column-pages.json` (260 pages, 197 equal; of the 130 as on real sites 127); the 3 real pages that are left need a second layout (ADR 0079, "The next design step"); 316 cases of `multi-column-swb.json` |
//! | 7. Exit | met with a departure: the scores equal the base, the hostile sets pass; Wikipedia has 0.996 to 0.998 at the target's widths; at a zoom below 100 % the rounding of margins (backlog since M24) keeps the score at 0.70 to 0.77, with every reference in its column |
//!
//! # The tests of this file
//!
//! - [`guards::every_test_of_the_map_exists`]: each test and hostile case that a map names is a
//!   `#[test]` (Rust) or a `def` (Python) in its file; each named file exists.
//! - [`guards::every_probe_case_has_its_answer_and_a_test`]: every case of the 4 probe files that
//!   M29 added (`git diff --name-status 36308c8e -- tools/probes`: 1,243 cases) is claimed by one
//!   part, has its answer (Chromium 148) with rows, and its test names the probe and answer file.
//! - [`guards::the_departure_tables_have_the_sizes_of_the_maps`]: the tables of the two probe
//!   tests and swb's answers of the paint departures.
//! - [`guards::the_backlog_lines_of_the_maps_exist`].
//! - [`guards::the_hostile_cases_are_exactly_the_named_ones`]: the 15 cases of `multi_column.py`.
//! - [`guards::the_scores_of_the_fixtures_are_at_least_the_ones_of_the_base`]: the 14 rows of
//!   `fixtures/scores.json` at 36308c8e (M29 did not change the file).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]
// The module docs name `getClientRects()` and others as the text of the maps.
#![allow(clippy::doc_markdown)]

mod common;

use common::exit_guards::Named;

const LAYOUT: &str = "crates/engine/tests/multi_column.rs";
const PAINT: &str = "crates/engine/tests/multi_column_paint.rs";
const UNIT: &str = "crates/layout/src/columns/tests.rs";
const HOSTILE_PY: &str = "tools/swbtools/hostile_cases/multi_column.py";
const PAINT_SWB: &str = "crates/engine/tests/data/multi-column-paint-swb.json";
const ADR: &str = "docs/adr/0079-multi-column-layout.md";

mod item1_properties {
    //! Works item 1: values for `column-fill`, `column-rule` and its longhands and `column-span`,
    //! the `-webkit-column-*` names, the texts of `getComputedStyle`, the interpolation. Verdict:
    //! **met with departures** (step 1).
    //!
    //! Cases: 10 of `multi-column-swb.json` (`computed-initial`, `grammar-*`,
    //! `declared-shorthands`, `interpolation`, `webkit-names`). The keyword tables of M26 and M28
    //! lost their rows for `column-rule-*` (`computed_set_keywords.rs`,
    //! `css_small_features.rs`).
    //!
    //! Departures: 7 rows of `DEPARTURES` of `multi_column.rs` (6 of `grammar-columns`, 1 of
    //! `declared-shorthands`). Backlog lines: `column-height` and `column-wrap` (4 rows drop the
    //! height, 1 keeps `/ auto`), and "Declared text of multi-column properties" (the integer
    //! above the limit, the shorthand with one part `initial`).

    use super::{LAYOUT, Named};

    pub(super) const TESTS: &[Named] = &[
        (LAYOUT, "the_pages_of_swb_match_chromium"),
        (
            "crates/engine/tests/computed_set_keywords.rs",
            "shorthands_and_prefixed_names",
        ),
        (
            "crates/engine/tests/css_small_features.rs",
            "small_feature_probe_cases_match_chromium",
        ),
    ];
}

mod item2_layout {
    //! Works item 2: the strip and the cuts: breaks, balancing, `column-fill: auto`, overflow,
    //! `column-span: all`, positioned boxes, columns in columns, content sizes. Verdict: **met
    //! with departures** (step 1).
    //!
    //! Cases: `multi-column.json` (406 pages of the fork, 398 equal) and 131 cases of
    //! `multi-column-swb.json`. Unit tests: `balance.rs` (the search for the height) and
    //! `columns/tests.rs`.
    //!
    //! Departures (`DEPARTURES` of `multi_column.rs`; 34 rows with those of items 1 and 6): the
    //! pages of the fork `gap-too-large`, `rtl-overflow` (`scrollWidth`), `cell-strut`,
    //! `span-relative-parent`, `span-inline-parent`, `transform-rotate`, `transform-scale`,
    //! `float-in-lines`, and `nested-containers` of swb. Backlog lines: the two `scrollWidth`
    //! items, the "breaks that differ" item, the paint and readers item (rotated and scaled
    //! boxes), and two differences without columns (`-webkit-box`, `width: max-content`).
    //!
    //! What no test checks: nothing more than the cases; a page that no case has can differ.

    use super::{LAYOUT, Named, UNIT};

    const BALANCE: &str = "crates/layout/src/columns/balance.rs";

    pub(super) const TESTS: &[Named] = &[
        (LAYOUT, "the_pages_of_the_fork_match_chromium"),
        (LAYOUT, "the_pages_of_swb_match_chromium"),
        (LAYOUT, "each_departure_names_a_row"),
        (BALANCE, "finds_the_first_good_height"),
        (BALANCE, "many_small_steps_end_in_a_bisection"),
        (BALANCE, "the_highest_value_needs_no_walk"),
        (UNIT, "layout_units_round_to_a_64th_of_a_device_px"),
    ];
}

mod item3_bounds {
    //! Works item 3: limits for the columns, the fragments, the work of balancing and the
    //! containers in each other (ADR 0079 "Limits"). Verdict: **met**.
    //!
    //! The unit tests count fragments and steps, without times. Hostile: 12 of the 15 cases of
    //! `multi_column.py` (the other 3 are of item 4). The last case has three pages that hang
    //! Chromium 148 (`multi_column_hangs.json`: never open them there).
    //!
    //! What no test checks: the times of the hostile cases are a tool run (`just hostile`); the
    //! cost of a page without columns (`just perf`: none, step 1).

    use super::{HOSTILE_PY, Named, UNIT};

    pub(super) const TESTS: &[Named] = &[
        (UNIT, "column_sizes_are_bounded"),
        (UNIT, "the_number_of_fragments_is_bounded"),
        (UNIT, "the_steps_are_bounded"),
        (UNIT, "a_box_does_not_go_through_all_columns"),
        (UNIT, "positioned_boxes_in_nested_columns_are_bounded"),
    ];

    pub(super) const HOSTILE: &[Named] = &[
        (HOSTILE_PY, "multi_column_nested"),
        (HOSTILE_PY, "multi_column_1px_high"),
        (HOSTILE_PY, "multi_column_collapsed_table"),
        (HOSTILE_PY, "multi_column_spanners"),
        (HOSTILE_PY, "multi_column_positioned_and_breaks"),
        (HOSTILE_PY, "multi_column_flex_row_of_40000_items"),
        (HOSTILE_PY, "multi_column_grid_of_40000_items"),
        (HOSTILE_PY, "multi_column_row_of_40000_cells"),
        (HOSTILE_PY, "multi_column_items_across_rows"),
        (HOSTILE_PY, "multi_column_extreme_sizes"),
        (HOSTILE_PY, "multi_column_pages_that_hang_chromium"),
        (HOSTILE_PY, "multi_column_floats_and_inline_positioned"),
    ];
}

mod item4_paint {
    //! Works item 4: column rules, boxes in several columns, groups; exact damage and scroll.
    //! Chromium 148 paints most decorations for each piece, not the whole box cut (ADR 0079).
    //! Verdict: **met with departures** (step 2).
    //!
    //! Cases: 73 of `multi-column-paint.json` (all but the prefixes of item 5), pixel rows.
    //! Sessions with columns in the damage, scroll, paint-only and restyle oracles. Hostile: 3
    //! cases.
    //!
    //! Departures: 8 of the 9 cases of `DEPARTURES` of `multi_column_paint.rs` (swb's answers in
    //! `multi-column-paint-swb.json`), and the two pairs of `DARK_SHADES`. Backlog lines: the
    //! paint and readers item (mask, opacity), "Also without columns" (3D sides, fieldset
    //! legend, `overflow-clip-margin`), and the dash and dot patterns.
    //!
    //! What no test checks: the colors between the measured points; the GUI compositor.

    use super::{HOSTILE_PY, Named, PAINT, UNIT};

    pub(super) const TESTS: &[Named] = &[
        (PAINT, "cases_as_in_chromium"),
        ("crates/engine/tests/damage_oracle.rs", "changes_in_columns"),
        (
            "crates/engine/tests/scroll_oracle.rs",
            "script_scrolls_of_columns",
        ),
        ("crates/engine/tests/paint_only.rs", "boxes_in_columns"),
        (
            "crates/engine/tests/restyle_oracle.rs",
            "script_changes_in_columns_equal_full_restyles",
        ),
        (UNIT, "pieces_keep_their_place_in_the_box"),
        (UNIT, "collapsed_borders_are_cut_with_the_rows"),
    ];

    pub(super) const HOSTILE: &[Named] = &[
        (HOSTILE_PY, "multi_column_painted_box"),
        (HOSTILE_PY, "multi_column_grouped_pieces"),
        (HOSTILE_PY, "multi_column_100000_shadows"),
    ];
}

mod item5_readers {
    //! Works item 5: `getClientRects()`, the bounding box, the offset, client and scroll members,
    //! `elementFromPoint()`, the observers, `scrollIntoView()`, the selection, the caret keys,
    //! find in page. **swb has no find in page** (backlog), so that part of the item does not
    //! apply. Verdict: **met with departures** (step 2).
    //!
    //! Cases: 39 of `multi-column-paint.json` (`js-*`; `u-*`, `one-*`, `many-*` with input
    //! steps; `observer-*`).
    //!
    //! Departures: `js-sticky-split` of `DEPARTURES` of `multi_column_paint.rs`. Backlog lines:
    //! the paint and readers item, "Find in page", and two differences without columns (`Range`
    //! rectangles of line breaks, `Selection.toString()`).
    //!
    //! What no test checks: the caret keys and the selection in the GUI with a real keyboard and
    //! pointer.

    use super::{Named, PAINT};

    pub(super) const TESTS: &[Named] = &[(PAINT, "cases_as_in_chromium")];
}

mod item6_accuracy {
    //! Works item 6: new pages, as on real sites and hard ones, against Chromium 148; the
    //! departures that a real page can show are fixed. Verdict: **met with departures** (step 3):
    //! 127 of the 130 pages as on real sites match. The 3 that are left (`real-floats-28`, `-46`,
    //! `-112`) have lines beside a float that a break moves: they need a second layout (ADR
    //! 0079, "The next design step"), which is not built.
    //!
    //! Cases: `multi-column-pages.json` (260 pages: 197 equal) and 316 cases of
    //! `multi-column-swb.json` with the prefixes of the rules of step 3, of its review and of its
    //! second fix round (`atomic-*`, `float-negative-*`; some cases of `abs-*`, `inline-*` and
    //! `float-*` are from step 1).
    //!
    //! Departures: `PAGE_DEPARTURES` of `multi_column.rs` (63 pages: 24 rows of items, 16
    //! balanced heights, 9 `direction: rtl`, 7 floats, 4 `min-height` margins, 3 forced breaks
    //! in items; the `rtl` and `min-height` pages differ without columns too) and the rows of
    //! `DEPARTURES` for `stretched-*` and `float-top-bal`. Backlog lines: "breaks that differ",
    //! `direction: rtl`, `min-height`. The "breaks that differ" item also has two differences
    //! that the review of step 3 found and no probe case has: a positioned inline box directly
    //! in the column container, and `align-items: baseline`.
    //!
    //! What no test checks: which rows of a departure page differ, and swb's values there (the
    //! test pins only their number for each page).

    use super::{LAYOUT, Named, UNIT};

    pub(super) const TESTS: &[Named] = &[
        (LAYOUT, "the_new_pages_match_chromium"),
        (LAYOUT, "the_pages_of_swb_match_chromium"),
        (
            UNIT,
            "pieces_of_a_positioned_box_are_in_its_containing_block",
        ),
        (
            UNIT,
            "floats_keep_their_top_margin_and_their_order_in_the_next_column",
        ),
        (UNIT, "a_stretched_flex_container_fills_the_column"),
    ];
}

mod item7_exit {
    //! Works item 7: the exit, as for M25 to M29, and Wikipedia at the target's widths has the
    //! geometry score of 1280 px. Verdict: **met with a departure**. The measurements of
    //! `f2e53fd0` (`out/m29/exit/`, local; the base is the M28 exit):
    //!
    //! - page fixtures (`just compare`): 14 of 14 equal to the base;
    //! - JavaScript fixtures (`compare --js --all`): 15 of 17 equal; `js-ars-technica` (pixels
    //!   0.9980 or 0.9990) and `js-senko-rts` (a random map) vary from run to run at the base too;
    //! - Wikipedia at the CSS widths of the zoom levels 50, 67, 75, 80, 90 and 125 %
    //!   (`compare --scale Z --width-only`): geometry 0.9964 to 0.9978 (0.41 before M29, 0.998 at
    //!   1280 px). At the zoom itself (`--scale Z`): 0.9978 at 125 %, 0.70 to 0.77 below 100 %. All
    //!   48 references are in the same column as in Chromium, at most 0.41 px off in their list;
    //!   the boxes of the page drift by at most 4.7 px over 9,600 px, as Chromium truncates
    //!   margins and paddings to 1/64 device px (M24 step 4d, rule B; backlog);
    //! - hostile sets: default build 1,037 cases, 993 ok, the known failure `nest-div-100000`, 43
    //!   skipped (media, WebGL); media build 42 of 42; WebGL build 10 of 10.
    //!
    //! Tests: Wikipedia's references at eight container widths (`multicol-refs-w*`, the 8 cases
    //! that M24 measured). The score rows of the base are in [`SCORES`].
    //!
    //! What no test checks: the whole Wikipedia page at other widths than 1280 px (a tool run on
    //! a local fixture). Open: `wikipedia_web_browser.rs` still leaves out the records below
    //! the references while these have two columns (backlog).

    use super::{LAYOUT, Named};

    pub(super) const TESTS: &[Named] = &[(LAYOUT, "wikipedias_references_are_cases")];

    /// (fixture, geometry, pixels) of `fixtures/scores.json` at 36308c8e.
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

/// The backlog items of the maps: (item, how the item starts, what it contains).
const BACKLOG: &[(&str, &str, &str)] = &[
    (
        "item 1",
        "Declared text of multi-column properties",
        "`column-count: 99999999999`",
    ),
    (
        "item 1",
        "Multi-column layout: `column-height`",
        "`columns: 2 / auto`",
    ),
    (
        "item 2",
        "Multi-column layout: `scrollWidth` leaves out",
        "`rtl-overflow`",
    ),
    (
        "item 2",
        "Multi-column layout: `scrollWidth` of a container",
        "`overflow: visible`",
    ),
    ("item 2", "A horizontal `-webkit-box`", "M29 step 1"),
    (
        "item 2",
        "A block in normal flow with `width: max-content`",
        "M29 step 1",
    ),
    (
        "item 2",
        "Multi-column layout: the pseudo-element `::column`",
        "M29 step 1",
    ),
    ("item 2", "`box-decoration-break: clone`", "M29 step 1"),
    (
        "item 4",
        "Multi-column paint and readers",
        "a mask on a box",
    ),
    ("item 4", "Also without columns", "`overflow-clip-margin`"),
    (
        "item 4",
        "Dashes of `dashed` and `dotted` borders",
        "outline-radius.json",
    ),
    (
        "item 5",
        "Multi-column paint and readers",
        "a cut sticky box",
    ),
    ("item 5", "Also without columns", "`Selection.toString()`"),
    ("item 5", "Find in page: swb has none", "M29 step 2"),
    (
        "item 6",
        "Multi-column layout, breaks that differ",
        "second layout",
    ),
    (
        "item 6",
        "Multi-column layout, breaks that differ",
        "positioned inline box",
    ),
    (
        "item 6",
        "Multi-column layout, breaks that differ",
        "`align-items: baseline`",
    ),
    (
        "item 6",
        "`direction: rtl` does not change the place",
        "M29 step 3",
    ),
    (
        "item 6",
        "The bottom margin of the last child",
        "`min-height`",
    ),
    (
        "item 7",
        "`wikipedia_web_browser.rs`: Chromium's records",
        "record them again",
    ),
];

/// The probe files of M29 with their parts.
mod probes {
    use super::{LAYOUT, PAINT};
    use crate::common::exit_guards::{Answer, How, Part, Probe};

    const PAGES_OF_THE_FORK: How = How::Tests(&[(LAYOUT, "the_pages_of_the_fork_match_chromium")]);
    const SWB: How = How::Tests(&[(LAYOUT, "the_pages_of_swb_match_chromium")]);
    const NEW: How = How::Tests(&[(LAYOUT, "the_new_pages_match_chromium")]);
    const PAINTED: How = How::Tests(&[(PAINT, "cases_as_in_chromium")]);

    const fn part(cases: &'static str, count: usize, how: How) -> Part {
        Part {
            cases,
            count,
            answer: Answer::Probe,
            how,
        }
    }

    pub(super) const ALL: &[(&str, Probe)] = &[
        (
            "item 2",
            Probe {
                file: "tools/probes/multi-column.json",
                answers: "crates/engine/tests/data/multi-column.json",
                count: 406,
                parts: &[part("*", 406, PAGES_OF_THE_FORK)],
            },
        ),
        (
            "items 1, 2, 6 and 7",
            Probe {
                file: "tools/probes/multi-column-swb.json",
                answers: "crates/engine/tests/data/multi-column-swb.json",
                count: 465,
                parts: &[
                    // Item 1.
                    part("computed-initial", 1, SWB),
                    part("grammar-", 6, SWB),
                    part("declared-shorthands", 1, SWB),
                    part("interpolation", 1, SWB),
                    part("webkit-names", 1, SWB),
                    // Item 7.
                    part("multicol-", 8, SWB),
                    // Item 6.
                    part("row-", 11, SWB),
                    part("cell-", 3, SWB),
                    part("abs-", 33, SWB),
                    part("float-", 88, SWB),
                    part("atomic-", 19, SWB),
                    part("items-", 50, SWB),
                    part("tall-", 7, SWB),
                    part("taller-", 2, SWB),
                    part("height-", 6, SWB),
                    part("edge-", 6, SWB),
                    part("inner-", 10, SWB),
                    part("review-", 35, SWB),
                    part("inline-", 20, SWB),
                    part("stretched-", 26, SWB),
                    // Item 2: the rest.
                    part("*", 131, SWB),
                ],
            },
        ),
        (
            "item 6",
            Probe {
                file: "tools/probes/multi-column-pages.json",
                answers: "crates/engine/tests/data/multi-column-pages.json",
                count: 260,
                parts: &[part("real-", 130, NEW), part("hard-", 130, NEW)],
            },
        ),
        (
            "items 4 and 5",
            Probe {
                file: "tools/probes/multi-column-paint.json",
                answers: "crates/engine/tests/data/multi-column-paint.json",
                count: 112,
                parts: &[
                    // Item 5.
                    part("js-", 10, PAINTED),
                    part("u-", 14, PAINTED),
                    part("one-", 5, PAINTED),
                    part("many-", 5, PAINTED),
                    part("observer-", 5, PAINTED),
                    // Item 4: the rest.
                    part("*", 73, PAINTED),
                ],
            },
        ),
    ];
}

mod guards {
    //! The guards of the file (the module docs of the file).

    use std::collections::BTreeSet;

    use serde_json::Value;

    use super::{
        ADR, BACKLOG, HOSTILE_PY, LAYOUT, Named, PAINT, PAINT_SWB, item1_properties as i1,
        item2_layout as i2, item3_bounds as i3, item4_paint as i4, item5_readers as i5,
        item6_accuracy as i6, item7_exit as i7, probes,
    };
    use crate::common::exit_guards::{
        Files, backlog_items, check_hostile_files, check_probe, read, table_entries, test_problem,
    };
    use crate::common::repo_root;

    fn hostile() -> Vec<&'static Named> {
        i3::HOSTILE.iter().chain(i4::HOSTILE).collect()
    }

    #[test]
    fn every_test_of_the_map_exists() {
        let tests = [
            ("item 1", i1::TESTS),
            ("item 2", i2::TESTS),
            ("item 3", i3::TESTS),
            ("item 3", i3::HOSTILE),
            ("item 4", i4::TESTS),
            ("item 4", i4::HOSTILE),
            ("item 5", i5::TESTS),
            ("item 6", i6::TESTS),
            ("item 7", i7::TESTS),
        ];
        let mut problems = Vec::new();
        for (item, tests) in tests {
            for (file, name) in tests {
                test_problem(item, file, name, false, &mut problems);
            }
        }
        // The probe parts name tests too; the cover check reads only their files.
        for (item, probe) in probes::ALL {
            for part in probe.parts {
                if let crate::common::exit_guards::How::Tests(tests) = part.how {
                    for (file, name) in tests {
                        test_problem(item, file, name, false, &mut problems);
                    }
                }
            }
        }
        for file in [
            ADR,
            PAINT_SWB,
            "tools/swbtools/hostile_cases/multi_column_hangs.json",
        ] {
            assert!(repo_root().join(file).is_file(), "{file} is missing");
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn every_probe_case_has_its_answer_and_a_test() {
        let mut problems = Vec::new();
        let mut files = Files::default();
        let mut total = 0;
        for (item, probe) in probes::ALL {
            total += probe.count;
            check_probe(item, probe, &mut problems, &mut files);
        }
        assert_eq!(total, 1243, "the cases of the 4 probe files of M29");
        // A new probe file about columns needs a map.
        let mapped: BTreeSet<&str> = probes::ALL.iter().map(|(_, p)| p.file).collect();
        for entry in std::fs::read_dir(repo_root().join("tools/probes")).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            let path = format!("tools/probes/{name}");
            if name.starts_with("multi-column") && !mapped.contains(path.as_str()) {
                problems.push(format!("{path} is an M29 probe file with no map"));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// A new departure needs an entry in the map of its item (the reason and its backlog line).
    #[test]
    fn the_departure_tables_have_the_sizes_of_the_maps() {
        for (file, table, count) in [
            // Items 1, 2 and 6.
            (LAYOUT, "DEPARTURES", 34),
            // Item 6.
            (LAYOUT, "PAGE_DEPARTURES", 63),
            // Items 4 (8) and 5 (1).
            (PAINT, "DEPARTURES", 9),
            (PAINT, "DARK_SHADES", 2),
        ] {
            assert_eq!(table_entries(file, table), count, "{file}: {table}");
        }
        let answers: Value = serde_json::from_str(&read(PAINT_SWB)).unwrap();
        assert_eq!(answers.as_object().map(serde_json::Map::len), Some(9));
        // Item 6: 127 of the 130 pages as on real sites match.
        assert_eq!(read(LAYOUT).matches("    (\"real-").count(), 3);
    }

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

    #[test]
    fn the_hostile_cases_are_exactly_the_named_ones() {
        let total = check_hostile_files(&[(HOSTILE_PY, "", 15)], &hostile());
        assert_eq!(total, 15);
    }

    #[test]
    fn the_scores_of_the_fixtures_are_at_least_the_ones_of_the_base() {
        let scores: Value = serde_json::from_str(&read("fixtures/scores.json")).unwrap();
        assert_eq!(
            scores.as_object().map(serde_json::Map::len),
            Some(i7::SCORES.len()),
            "fixtures/scores.json has other rows: update item 7"
        );
        let mut problems = Vec::new();
        for (name, geometry, pixels) in i7::SCORES {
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
