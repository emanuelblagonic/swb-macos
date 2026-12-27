//! M25 step 6, the exit test: each of the 8 works items of M25 (`docs/milestone-records.md`, "M25",
//! "M25 plan", and the sections "M25 step N: results") against its tests,
//! one module per item, with the verdict of the item. A module starts with the map: the tests, the
//! probe files and cases with the answer files, the tool runs (with the step that ran them and the
//! numbers), the hostile cases, the departures with their backlog lines, and what no test checks.
//! The pattern is `m24_exit.rs`.
//!
//! This file reads the repository's files only: it needs no Chromium, no network, no local
//! fixture, no GPU and no display, so it runs in every build. The tests that it names and that
//! need a build feature (`swb-media` with FFmpeg) or a local fixture count as tests: the guards
//! check that the named function is a `#[test]` (or a `family!` test of the probe tests, or a
//! Python `def`) in its file (the source), not that it runs in this build.
//!
//! The tool runs are those of the steps that the maps name: step 1 to 5 (the probes in Chromium
//! 148, the hostile cases, `vm_bench`, `just snapshot`, the raster timings) and the exit
//! measurements at `0774ce63` (`out/m25/exit/`, local). This step ran no tool run of its own.
//!
//! # Verdicts
//!
//! | Item | Verdict |
//! |------|---------|
//! | 1. Network | met with departures: step 1; `referrer_probe.rs` (239 cases of `referrer.json`, 14 families), `page_refresh.rs`; the rows of `ENTRY_DEPARTURES` (19), `IGNORED_ENTRIES` (4) and `SKIPPED` (2); the certificate store of the first request has no test of its own |
//! | 2. Fetch and Blob | met with departures: step 2; `blob_sync_probe.rs` (22 cases of `sync-xhr.json` and `blob-urls.json`; two departures); media and frames of Blob URLs are not in the scope (backlog) |
//! | 3. Script interfaces | met with departures: steps 3a and 3b; `script_interfaces.rs`, `streams.rs`, `resource_timing_probe.rs` and the departures of their tables (5, none, 10) |
//! | 4. The JavaScript fast path | met: step 3a; `fast_paths.rs`, `fast_paths_hostile.rs`; `vm_bench` at a load of 3 to 8: typed array read-modify-write 458 to 363 ms and 461 to 381 ms, 4 x 4 matrix products 552 to 463 ms, array read-modify-write 277 to 241 ms, plain array reads 35.8 to 36.8 ms |
//! | 5. Style and images | met with departures: step 4; the six probe files and their tests; rule lookup 1.27 s to 7 ms; the two measure-first items are on for all platforms; the initial-value table accepted at the M25 review, with the set values in M26 step 1 |
//! | 6. Raster | met: step 5; the pixels of one thread; the snapshots byte equal; at the exit, quiet machine: the scaled canvas 10.0 to 10.5 ms on one core, 2.7 to 3.1 ms on all; image bands off on all platforms (ADR 0068) |
//! | 7. Media | met: step 5; `crates/media/tests/pipeline.rs`, the test of a video that becomes painted before its frame is taken |
//! | 8. Exit | met: measured at `0774ce63` (`out/m25/exit/`): page fixtures 14 of 14 at least the base, github-swb pixels 0.9992 to 0.9994 (the `<img>` clip); JavaScript fixtures: js-senko-rts pixels 0.7505 to 0.9981, js-github-swb 0.9988 to 0.9991, js-ars-technica 0.9980 in the first run and 0.9990 (the base) in three reruns, js-super-on-and-off-road within its spread (base 0.9854 to 0.9868, mean 0.9861, 8 runs; final code 0.9852 to 0.9862, mean 0.9857, 10 runs; the differences only in the animated scene), git-kernel-org-challenge and sunvale without a JavaScript reference (as at the base); hostile set: default build 888 cases, 844 ok, the known failure `nest-div-100000`, 43 skipped (33 need media, 10 need WebGL), media build 42 of 42, WebGL build 10 of 10; the checks of each step's commit and of the maintenance commit |
//!
//! # The tests of this file
//!
//! - [`guards::every_test_of_the_map_exists`]: each test that a map or a probe part names is a
//!   `#[test]` (Rust; also a `family!` test), or a `def` (Python), in its file; each named file
//!   exists.
//! - [`guards::every_probe_case_has_its_answer_and_a_test`]: every case of the 12 probe files
//!   that M25 added (`git diff --name-status f8b88997 HEAD -- tools/probes`: `referrer.json` 239,
//!   `sync-xhr.json` 9, `blob-urls.json` 13, `script-interfaces.json` 3,
//!   `streams-compression.json` 7, `resource-timing.json` 53, `computed-initial.json` 1,
//!   `exif-orientation.json` 7, `css-conic-gradient.json` 4, `css-conic-gradient-style.json` 1,
//!   `img-radius-clip.json` 1 and `static-position-align.json` 18, 356 in all) is claimed by one
//!   part of its map, has its answer (Chromium 148) with rows, and has a test that names the
//!   probe file and the answer file, a `family!` call whose prefix fits it, or a reason
//!   (`backlog:`); each answer file holds exactly the cases of its probe file.
//! - [`guards::the_departure_tables_have_the_sizes_of_the_maps`]: the rows of the departure
//!   tables of the probe tests.
//! - [`guards::the_backlog_lines_of_the_maps_exist`]: each departure that a map gives to the
//!   backlog has its item in the backlog of `docs/roadmap.md`.
//! - [`guards::the_hostile_cases_are_exactly_the_named_ones`]: the 29 cases of the 6 hostile
//!   files of M25.
//! - [`guards::the_benchmark_rows_of_item_4_exist`]: the five rows that step 3a added to
//!   `vm_bench`.
//! - [`guards::the_scores_of_the_fixtures_are_at_least_the_ones_of_item_8`]: the 14 rows of
//!   `fixtures/scores.json`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]
// The module docs name `ResizeObserver`, `XMLHttpRequest` and others as the text of the maps.
#![allow(clippy::doc_markdown)]

mod common;

/// A test that a map names: the file and the function.
type Named = (&'static str, &'static str);

/// What runs the cases of a part.
#[derive(Clone, Copy)]
enum How {
    /// The `family!` calls of this test file on the probe constant of this name: every case of the
    /// part must start with a prefix of one of them.
    Family(&'static str, &'static str),
    /// These tests (each file names the probe file and the answer file).
    Tests(&'static [Named]),
    /// No test; the reason, which starts with `backlog:` or `tool:`.
    Gap(&'static str),
}

/// The cases of a probe file that one cover serves: a name, a prefix that ends with `-`, or `*`
/// for all that no earlier part claims. The first part that fits claims a case.
struct Part {
    cases: &'static str,
    count: usize,
    how: How,
}

/// A probe file that an item owns: Chromium's answer file, the number of its distinct cases and
/// its parts.
struct Probe {
    file: &'static str,
    answers: &'static str,
    count: usize,
    parts: &'static [Part],
}

// The test files that many parts name.
const REFERRER: &str = "crates/automation/tests/referrer_probe.rs";
const REFRESH: &str = "crates/engine/tests/page_refresh.rs";
const BLOB_SYNC: &str = "crates/automation/tests/blob_sync_probe.rs";
const TIMING: &str = "crates/automation/tests/resource_timing_probe.rs";
const SCRIPT_IFACES: &str = "crates/web/tests/script_interfaces.rs";
const ENGINE_STREAMS: &str = "crates/engine/tests/streams.rs";
const WEB_STREAMS: &str = "crates/web/tests/streams.rs";
const FAST: &str = "crates/js/tests/fast_paths.rs";
const FAST_HOSTILE: &str = "crates/js/tests/fast_paths_hostile.rs";
const MEDIA_PIPELINE: &str = "crates/media/tests/pipeline.rs";
const IMAGE_FAST: &str = "crates/paint/src/raster/tests/image_fast.rs";
const COMPOSITE: &str = "crates/paint/src/raster/composite.rs";
const PARALLEL: &str = "crates/paint/src/raster/parallel.rs";
const REGION_CULL: &str = "crates/paint/src/raster/tests/region_cull.rs";

// The hostile files of M25 (each one is checked by `check_hostile_files`).
const REFERRER_PY: &str = "tools/swbtools/hostile_cases/referrer.py";
const BLOB_SYNC_PY: &str = "tools/swbtools/hostile_cases/blob_sync.py";
const COMPRESSION_PY: &str = "tools/swbtools/hostile_cases/compression.py";
const TIMING_PY: &str = "tools/swbtools/hostile_cases/resource_timing.py";
const RULES_PY: &str = "tools/swbtools/hostile_cases/rules_exif_conic.py";
const RASTER_PY: &str = "tools/swbtools/hostile_cases/raster_threads.py";

// ----- Item 1: network -----

mod item1_network {
    //! Works item 1: the `Referer` header with `Referrer-Policy` (documents, subresources,
    //! `fetch()`, frames, workers), the Fetch Metadata headers and `Upgrade-Insecure-Requests`, the
    //! refresh of top-level documents (`<meta http-equiv=refresh>` and the `Refresh` header), the
    //! certificate store that loads at the first request. All on all platforms (ADR 0064).
    //! Verdict: **met with departures**.
    //!
    //! The probe: `referrer.json` (239 cases, answers
    //! `crates/engine/tests/data/referrer.json`: Chromium 148, three equal runs apart from ports;
    //! step 1). `referrer_probe.rs` runs each case with its steps against a simulated probe server
    //! that logs the request headers, in 14 `family!` tests, and every value of every query is
    //! Chromium's but the departures. The families: the eight policies by `<meta>`, the default
    //! policy, the header of a document, the attributes (`referrerpolicy`, `rel=noreferrer`),
    //! style sheets and their requests, navigations (links, forms, reload, history), redirects (a
    //! redirect reduces the referrer once and never extends it), the `fetch()` options and XHR,
    //! workers and modules, frames, the Fetch Metadata of subresources and redirects and of
    //! navigations and frames, refresh by `<meta>` and by header and in frames. `page_refresh.rs`
    //! checks the refresh limit (64 in 10 s of page time), two pages that refresh each other, the
    //! referrer of a refresh, a refresh within the activation of a click (no `Sec-Fetch-User`: the
    //! review fix) and the user's navigation that ends a refresh. Unit tests: the policies and the
    //! reduction of a referrer (`swb-net`), the Fetch Metadata headers, the referrer of sheets,
    //! links and the last hop (`engine/src/referrer.rs`).
    //!
    //! The tool runs: step 1 (the probe in Chromium 148 and in swb: no query value differs; the
    //! full tests of `swb-net`, `swb-web`, `swb-engine` and `swb-automation`); the hostile cases of
    //! `referrer.py` (7 `refresh_*` cases: loops to itself and between two pages by header, meta
    //! and in virtual time, header values in frames and at the top; 2 `referrer_*` cases: 1,000s
    //! of subresources under a header policy, a referrer longer than 4,096 bytes).
    //!
    //! Departures, with their backlog line ("`net`/`engine` (M25 step 1, ADR 0064)"):
    //! `ENTRY_DEPARTURES` in `referrer_probe.rs` has 19 rows (a `crossorigin` request of an `img`,
    //! `link` or classic `script` has the mode `no-cors` in swb; `object` and `embed` load
    //! nothing; the track of a `preload=none` video is not requested; a static `import` names the
    //! page's URL, not the importing module's; a `<meta name=referrer>` in the middle of a parsed
    //! document counts for the whole parse step), `IGNORED_ENTRIES` has 4 (`@import` sheets are not
    //! loaded) and `SKIPPED` has 2 (`referrer-nav-area*`: swb has no image maps).
    //!
    //! What no test checks: the wire of the certificate store (it loads at the first HTTPS request;
    //! no test of its own), `Sec-Fetch-User` of a navigation without activation against Chromium
    //! (the probe tool's `evaluate` gives the page an activation; unit tests only).

    use super::{Named, REFERRER, REFERRER_PY, REFRESH};

    pub(super) const TESTS: &[Named] = &[
        (REFERRER, "the_eight_policies_by_meta"),
        (REFERRER, "the_default_policy"),
        (REFERRER, "the_header_of_a_document"),
        (REFERRER, "attributes_set_the_policy"),
        (REFERRER, "style_sheets_and_their_requests"),
        (REFERRER, "navigations_carry_the_referrer"),
        (REFERRER, "redirects_keep_the_first_reduction"),
        (REFERRER, "fetch_options"),
        (REFERRER, "workers_and_modules"),
        (REFERRER, "frames"),
        (REFERRER, "fetch_metadata_of_subresources"),
        (REFERRER, "fetch_metadata_of_navigations"),
        (REFERRER, "refresh_by_meta"),
        (REFERRER, "refresh_by_header_and_in_frames"),
        (REFERRER, "every_case_has_chromium_values"),
        (
            REFRESH,
            "a_page_that_refreshes_itself_without_a_delay_stops_after_the_limit",
        ),
        (
            REFRESH,
            "two_pages_that_refresh_each_other_stop_after_the_limit",
        ),
        (
            REFRESH,
            "a_refresh_carries_the_referrer_of_the_page_and_the_wait_for_load_does_not_wait",
        ),
        (REFRESH, "a_refresh_after_a_click_is_not_a_user_navigation"),
        (REFRESH, "a_user_navigation_ends_the_refresh"),
        ("crates/net/src/referrer.rs", "the_policies"),
        (
            "crates/net/src/referrer.rs",
            "sources_without_a_referrer_and_long_ones",
        ),
        (
            "crates/net/src/fetch_metadata.rs",
            "the_headers_name_the_source_and_the_use",
        ),
        (
            "crates/net/src/fetch_metadata.rs",
            "a_redirect_through_another_site_stays_cross_site",
        ),
        (
            "crates/engine/src/referrer.rs",
            "the_last_hop_decides_the_referrer_of_the_document",
        ),
        (
            "crates/engine/src/referrer.rs",
            "a_sheet_names_the_urls_of_its_requests",
        ),
        (
            "crates/engine/src/referrer.rs",
            "the_urls_of_a_hostile_sheet_are_limited",
        ),
        (
            "crates/engine/src/referrer.rs",
            "links_and_elements_set_the_policy_of_their_requests",
        ),
    ];

    /// Hostile: the refresh and referrer cases of `referrer.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (REFERRER_PY, "refresh_zero_to_itself_header"),
        (REFERRER_PY, "refresh_zero_to_itself_virtual"),
        (REFERRER_PY, "refresh_zero_to_itself_meta"),
        (REFERRER_PY, "refresh_two_pages_header"),
        (REFERRER_PY, "refresh_two_pages_meta"),
        (REFERRER_PY, "refresh_header_values_in_frames"),
        (REFERRER_PY, "refresh_header_values_at_the_top"),
        (
            REFERRER_PY,
            "referrer_policy_header_and_thousands_of_subresources",
        ),
        (REFERRER_PY, "referrer_longer_than_4096_bytes"),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/referrer.json",
        "crates/engine/tests/data/referrer.json",
        "docs/adr/0064-referrer-and-fetch-metadata.md",
        "crates/net/src/fetch_metadata.rs",
    ];
}

// ----- Item 2: fetch and Blob -----

mod item2_blob {
    //! Works item 2: synchronous `XMLHttpRequest` in a window (bounded by the task's time limit);
    //! `blob:` URLs for images, classic scripts, modules, `import()`, style sheets and fonts; the
    //! images of revoked Blob URLs that nothing shows any more are freed (ADR 0065). Verdict:
    //! **met with departures**.
    //!
    //! The probes: `sync-xhr.json` (9 cases, 43 queries) and `blob-urls.json` (13 cases, 26
    //! queries), answers `crates/engine/tests/data/sync-xhr.json` and `blob-urls.json` (Chromium
    //! 148, three equal runs apart from ports, case folders and UUIDs; step 2). `blob_sync_probe.rs`
    //! runs them in 10 tests (the 9 `family!` tests and `every_case_has_chromium_values`): the
    //! events, states and errors of a synchronous request, the restrictions on `timeout` and
    //! `responseType` in both orders, timers that wait for `send()`, redirects, the headers of the
    //! request, `data:`, `blob:` and `about:`, an XML document; Blob images by type and revoke
    //! time, classic scripts, modules and their graph, sheets and their requests, a font, and the
    //! origins of frames. Unit tests: `urls.rs` (the revoked entries of a task and their bounds),
    //! `blob_images.rs` (unused images go; detached ones are packed above the pixel budget and
    //! come back), `document/tests.rs` (a synchronous request does not wait behind queued calls
    //! and ends at its limit), `workers/network.rs` (a synchronous request of a blob URL counts its
    //! bytes; 128 workers with synchronous requests do not stop the page) and the Blob row of
    //! `probe_net.rs`.
    //!
    //! The tool runs: step 2 (the probes; the hostile cases below). Hostile: `blob_sync.py`, 5
    //! cases: a loop of 1,000 synchronous requests to a server that never answers, 400 requests to
    //! a slow server, 2,000 Blob URLs used by images and sheets while they are revoked, a churn of
    //! 300 blob images of 1 MiB, a loop that makes and revokes tiny blobs (the review fix: the
    //! count bound of the revoked entries).
    //!
    //! Departures: two rows in `DEPARTURES` of `blob_sync_probe.rs`: a style sheet is applied
    //! whatever its type (`sheet-types`), and a blob image takes its content after the microtasks
    //! of the task and an element that sets a revoked URL gets the shared image (`img-revoke`);
    //! backlog "`web`/`engine`: a style sheet is applied whatever its type". Not in the scope, in
    //! the backlog: media from `blob:` URLs of a `Blob` ("`blob:` URLs of a `Blob` fail to load as
    //! media") and frames and `window.open()` of Blob URLs (the item that names
    //! `iframe.src = URL.createObjectURL`).
    //!
    //! What no test checks: the in-flight bound of 256 MiB for the top level and for the frames
    //! (the hostile case `blob_urls_revoked_during_loads_js_on` acts on it and gives its warning;
    //! no unit test: `add` is private to `swb-web`), the copy of multi-part blobs (a documented
    //! cost, ADR 0065).

    use super::{BLOB_SYNC, BLOB_SYNC_PY, Named};

    pub(super) const TESTS: &[Named] = &[
        (BLOB_SYNC, "sync_events_and_states"),
        (BLOB_SYNC, "sync_errors_and_redirects"),
        (BLOB_SYNC, "sync_restrictions"),
        (BLOB_SYNC, "sync_timing"),
        (BLOB_SYNC, "sync_requests_and_schemes"),
        (BLOB_SYNC, "blob_images"),
        (BLOB_SYNC, "blob_scripts"),
        (BLOB_SYNC, "blob_sheets_and_fonts"),
        (BLOB_SYNC, "blob_frames"),
        (BLOB_SYNC, "every_case_has_chromium_values"),
        (
            "crates/web/src/file_api/urls.rs",
            "a_style_sheet_finds_the_urls_that_the_task_revoked",
        ),
        (
            "crates/web/src/file_api/urls.rs",
            "the_revoked_urls_of_a_task_have_a_bound",
        ),
        (
            "crates/web/src/file_api/urls.rs",
            "a_handle_sees_the_urls_of_its_origin",
        ),
        (
            "crates/web/src/file_api/urls.rs",
            "a_full_store_takes_no_url_and_counts_the_sources",
        ),
        (
            "crates/engine/src/blob_images.rs",
            "unused_images_go_and_detached_ones_are_packed",
        ),
        (
            "crates/engine/src/blob_images.rs",
            "a_packed_image_waits_for_room",
        ),
        (
            "crates/engine/src/document/tests.rs",
            "a_synchronous_request_does_not_wait_behind_the_queued_calls",
        ),
        (
            "crates/engine/src/document/tests.rs",
            "a_synchronous_request_ends_at_its_limit",
        ),
        (
            "crates/engine/tests/workers/network.rs",
            "a_synchronous_request_of_a_blob_url_counts_its_bytes",
        ),
        (
            "crates/engine/tests/workers/network.rs",
            "synchronous_requests_of_128_workers_do_not_stop_the_page",
        ),
        (
            "crates/engine/tests/probe_net.rs",
            "blob_probe_cases_match_chromium",
        ),
        (
            "crates/engine/tests/probe_net.rs",
            "xhr_probe_cases_match_chromium",
        ),
    ];

    /// Hostile: `blob_sync.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (BLOB_SYNC_PY, "sync_xhr_hung_loop_js_on"),
        (BLOB_SYNC_PY, "sync_xhr_slow_server_js_on"),
        (BLOB_SYNC_PY, "blob_urls_revoked_during_loads_js_on"),
        (BLOB_SYNC_PY, "blob_images_churn_js_on"),
        (BLOB_SYNC_PY, "blob_urls_tiny_revoke_loop_js_on"),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/sync-xhr.json",
        "tools/probes/blob-urls.json",
        "crates/engine/tests/data/sync-xhr.json",
        "crates/engine/tests/data/blob-urls.json",
        "docs/adr/0065-sync-xhr-blob-urls-blob-images.md",
    ];
}

// ----- Item 3: script interfaces -----

mod item3_interfaces {
    //! Works item 3: all methods of `console`; `CompressionStream` and `DecompressionStream`;
    //! `navigator.getGamepads()`; Resource Timing (entries of type `resource`, also for `fetch()`,
    //! and `PerformanceObserver`) and the `stack` of a `DOMException`; `ResizeObserver` and
    //! `IntersectionObserver` with elements of other documents (ADR 0066, ADR 0058 for the
    //! streams). Verdict: **met with departures**.
    //!
    //! The probes (Chromium 148, three equal runs each): `script-interfaces.json` (3 cases:
    //! `console-shape` 5 queries, `console-calls` 13, `gamepads` 10; answers
    //! `crates/web/tests/data/script-interfaces.json`; `script_interfaces.rs`, with and without the
    //! GC stress mode), `streams-compression.json` (7 cases; answers
    //! `crates/engine/tests/data/streams-compression.json`; `streams.rs` of the engine compares with
    //! Chromium; `streams.rs` of the web crate runs the cases but the two of megabytes and a worker
    //! in the GC stress mode against the normal run) and `resource-timing.json` (53
    //! cases: entries of elements, scripts, which requests make entries, cross-origin entries,
    //! attributes, the buffer of 250, observers, frames, workers, `Server-Timing`, the `stack` of
    //! a `DOMException`, observers of elements of other documents; answers
    //! `crates/engine/tests/data/resource-timing.json`; `resource_timing_probe.rs`, 12 `family!`
    //! tests and `every_case_has_chromium_values`). Unit tests: `console_limits.rs` (1,000 labels,
    //! 20 indents, large and cyclic values), the `CONSOLE` cases of `vm.rs`, `deflate.rs` (the
    //! frames of zlib, the chunk sizes, a bomb comes one chunk at a time), `resource_timing.rs` of
    //! the web crate (the entry of the loader, the buffer, an observer that adds more does not
    //! loop), `timing.rs` of `swb-net` (the Timing-Allow-Origin check, `Server-Timing`, an error
    //! body).
    //!
    //! The tool runs: step 3a (the probes; a decompression bomb of 8 MiB to 1.3 GiB stays at 92 MiB
    //! unread and 153 MiB read to the end) and step 3b (53 cases). Hostile: `compression.py`, 5
    //! cases (bombs read and unread, endless input, unread writes, the state of `console`);
    //! `resource_timing.py`, 4 cases (entries over the life of a page, a handler that raises the
    //! limit, an observer callback that loops, bodies that nobody reads: the review fix).
    //!
    //! Departures. `script_interfaces.rs` has 5 rows: `console.context`, `createTask` and
    //! `memory` (backlog "`console`: Chromium's `context()`"), and the interfaces and window
    //! handlers of gamepads (backlog "The interfaces of gamepads"). `streams.rs` has no row for
    //! the compression probe (the codecs' two differences are hidden in the probe itself: zlib's
    //! reason texts and the compressed bytes of data that is not trivial; backlog
    //! "`DecompressionStream`: the reason of an error"). `resource_timing_probe.rs` has 10 rows:
    //! `stack` is a data property (backlog "`web`: the `stack` of a `DOMException`"), no entry for
    //! a worker's script in its owner's timeline, `supportedEntryTypes`, no intersection entries
    //! for a frame's element and a `Document` of a frame as the `root` (backlog "Nodes across
    //! documents"), a hidden frame, the content type of a web font, no preload, prefetch,
    //! `input type=image` or `object` loads (backlog "GitHub, missing APIs", which names Resource
    //! Timing).
    //!
    //! What no test checks: the text that `console` prints (the probe tool cannot see it),
    //! `getGamepads()` in a non-secure context (the probe server has secure origins only).

    use super::{
        COMPRESSION_PY, ENGINE_STREAMS, Named, SCRIPT_IFACES, TIMING, TIMING_PY, WEB_STREAMS,
    };

    pub(super) const TESTS: &[Named] = &[
        (SCRIPT_IFACES, "probe_cases_match_chromium"),
        (SCRIPT_IFACES, "the_departures_name_queries"),
        (ENGINE_STREAMS, "the_probe_cases_match_chromium"),
        (ENGINE_STREAMS, "the_departures_name_cases"),
        (
            WEB_STREAMS,
            "the_probe_cases_give_the_same_answers_in_the_gc_stress_mode",
        ),
        (WEB_STREAMS, "a_decompression_stream_waits_for_its_reader"),
        (WEB_STREAMS, "compression_streams_survive_collections"),
        (
            "crates/web/src/streams/deflate.rs",
            "the_chunks_of_the_output_have_the_sizes_of_chromium",
        ),
        (
            "crates/web/src/streams/deflate.rs",
            "a_bomb_comes_one_chunk_at_a_time",
        ),
        (
            "crates/web/src/streams/deflate.rs",
            "the_frames_are_those_of_zlib",
        ),
        (
            "crates/web/src/streams/deflate.rs",
            "gzip_headers_with_every_field",
        ),
        (
            "crates/js/tests/console_limits.rs",
            "counters_are_limited_in_number_and_length",
        ),
        (
            "crates/js/tests/console_limits.rs",
            "timers_are_limited_in_number_and_length",
        ),
        (
            "crates/js/tests/console_limits.rs",
            "indentation_of_groups_is_limited",
        ),
        (
            "crates/js/tests/console_limits.rs",
            "large_and_cyclic_values_print_in_bounded_text",
        ),
        ("crates/js/tests/vm.rs", "console"),
        (TIMING, "entries_of_elements"),
        (TIMING, "entries_of_scripts"),
        (TIMING, "which_requests_make_entries"),
        (TIMING, "cross_origin_entries"),
        (TIMING, "entry_attributes"),
        (TIMING, "the_buffer"),
        (TIMING, "performance_observer"),
        (TIMING, "frame_entries"),
        (TIMING, "worker_entries"),
        (TIMING, "server_timing"),
        (TIMING, "exception_stacks"),
        (TIMING, "observers_of_other_documents"),
        (TIMING, "every_case_has_chromium_values"),
        (
            "crates/web/tests/resource_timing.rs",
            "an_entry_has_what_the_loader_knew",
        ),
        (
            "crates/web/tests/resource_timing.rs",
            "the_buffer_holds_250_entries_and_the_page_makes_room_in_the_event",
        ),
        (
            "crates/web/tests/resource_timing.rs",
            "a_huge_number_of_entries_keeps_a_bounded_buffer_and_queue",
        ),
        (
            "crates/web/tests/resource_timing.rs",
            "an_observer_gets_each_entry_once_and_a_callback_that_adds_more_does_not_loop",
        ),
        ("crates/net/src/timing.rs", "the_tao_check"),
        ("crates/net/src/timing.rs", "at_most_256_metrics_are_kept"),
        (
            "crates/net/src/timing.rs",
            "an_error_response_of_a_script_has_no_sizes",
        ),
    ];

    /// Hostile: `compression.py` and `resource_timing.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (COMPRESSION_PY, "streams_decompression_bomb_unread"),
        (COMPRESSION_PY, "streams_decompression_bomb_read"),
        (COMPRESSION_PY, "streams_compression_endless_input"),
        (COMPRESSION_PY, "streams_compression_unread_writes"),
        (COMPRESSION_PY, "streams_console_state_and_large_values"),
        (
            TIMING_PY,
            "resource_timing_entries_over_the_life_of_the_page",
        ),
        (TIMING_PY, "resource_timing_handler_raises_the_limit"),
        (TIMING_PY, "resource_timing_observer_callback_loops"),
        (TIMING_PY, "resource_timing_bodies_nobody_reads"),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/script-interfaces.json",
        "tools/probes/streams-compression.json",
        "tools/probes/resource-timing.json",
        "crates/web/tests/data/script-interfaces.json",
        "crates/engine/tests/data/streams-compression.json",
        "crates/engine/tests/data/resource-timing.json",
        "docs/adr/0066-resource-timing-and-exception-stacks.md",
    ];
}

// ----- Item 4: the JavaScript fast path -----

mod item4_fast_path {
    //! Works item 4: a short path in the interpreter for the element reads and writes of arrays
    //! and typed arrays, with the same results in less time (ADR 0026 section 16). Verdict:
    //! **met**.
    //!
    //! The tests: `fast_paths.rs` (7: element reads in range, at holes and past the end, with
    //! getters, proxies, typed arrays and String objects on the chain; the element writes of
    //! arrays; the reads and writes of typed arrays; `split`; the plain-array methods; function
    //! shapes; every case also in the GC stress mode, with expected output from Node.js 22 as a
    //! black box) and `fast_paths_hostile.rs` (5: the cache of `split`, bounds, and read and write
    //! loops that end at the deadline).
    //!
    //! The tool run: step 3a, `vm_bench --only ROW`, release build, A B A B A B, best of the runs,
    //! at a load of 3 to 8 from other work (the two sides moved less than 1.5 % between rounds):
    //! typed array read-modify-write 458 to 363 ms (Uint8Array) and 461 to 381 ms (Float64Array),
    //! 4 x 4 matrix products in Float32Arrays 552 to 463 ms, array read-modify-write 277 to 241
    //! ms, the same in an array with `a[0] = v` 27.6 to 20.8 ms, typed `fill` 28.6 to 24.2 ms,
    //! plain array reads 35.8 to 36.8 ms (+3 %: the cost of the change). The five new rows are in
    //! `crates/js/examples/vm_bench.rs`; the guard of this file reads their names.
    //!
    //! No departure and no probe file. What no test checks: a time (no timing test: a time depends
    //! on the machine; CLAUDE.md), `just jsbench` against Node.js as a whole (step 3a ran only the
    //! rows that it changed).

    use super::{FAST, FAST_HOSTILE, Named};

    pub(super) const TESTS: &[Named] = &[
        (FAST, "element_reads"),
        (FAST, "element_reads_on_other_chains"),
        (FAST, "element_writes"),
        (FAST, "typed_array_elements"),
        (FAST, "split_paths"),
        (FAST, "plain_array_methods"),
        (FAST_HOSTILE, "element_read_loops_end_at_the_deadline"),
        (FAST_HOSTILE, "element_write_loops_end_at_the_deadline"),
        (FAST_HOSTILE, "split_bounds"),
    ];

    pub(super) const FILES: &[&str] = &["crates/js/examples/vm_bench.rs"];

    /// The rows that step 3a added to `vm_bench` (the start of the label).
    pub(super) const BENCH_ROWS: &[&str] = &[
        "array: a[i] = a[i] + 1 over 1M elements",
        "Float64Array: a[i] = a[i] * 1.5 over 1M elements",
        "Uint8Array: a[i] = a[i] + 1 over 1M elements",
        "4 x 4 matrix products in Float32Arrays",
        "4 x 4 matrix products in an array",
    ];
}

// ----- Item 5: style and images -----

mod item5_style_images {
    //! Works item 5: a rule with several classes is filed under its rarest class; `getComputedStyle`
    //! gives the initial value of the properties that swb does not support; images turn as their
    //! Exif orientation says; `conic-gradient()` and `repeating-conic-gradient()` paint, and radial
    //! and conic gradients work as masks; measured first and then on for all platforms: rounded
    //! corners clip the content of `<img>`, and `text-align` moves the static position of an
    //! absolutely positioned box (ADR 0067). Verdict: **met with departures**.
    //!
    //! The probes (Chromium 148, three equal runs each): `computed-initial.json` (1 case, 176
    //! property names; `computed_initial.rs`: 103 properties with Chromium's value, and the 45
    //! prefixes of `NO_VALUE` for the rest), `exif-orientation.json` (7 cases; `exif_orientation.rs`
    //! and the unit tests of `paint/src/image.rs`: JPEG and PNG turn, also APNG frames, WebP does
    //! not), `css-conic-gradient.json` (4 cases: angles, positions, stops, repeating gradients,
    //! tiles, rounded boxes and masks with the composite operators, one point every 7 px) and
    //! `css-conic-gradient-style.json` (25 forms of the computed `background-image`;
    //! `css_conic_gradient.rs`), `img-radius-clip.json` (17 images, one point every 6 px;
    //! `img_radius_clip.rs`) and `static-position-align.json` (18 cases;
    //! `static_position_align.rs` and the unit test of the layout crate). Rule lookup:
    //! `rule_lookup.rs` (the cascade does not depend on the bucket, quirks mode, a later sheet, the
    //! right styles for a class on every element and rule) and the unit test of `stylist.rs`
    //! (bucket sizes).
    //!
    //! The tool runs: step 4. Rule lookup: 20,000 rules `.dir.xN` on 2,000 elements, 1.27 s with
    //! one bucket and 7.2 ms with the threshold 16. Measure first: Chromium 148 clips the content
    //! of `<img>` to the rounded edge (16 of 17 rows differed before; all 17 equal now but at most
    //! 12 anti-aliased points per row); Chromium 148 moves the static position with `text-align`,
    //! `text-indent` and floats (16 of 18 cases equal). Both are on for all platforms. Snapshots
    //! (`just snapshot`): the `<img>` clip changes `github-swb` (round avatars), `videojs`,
    //! `ars-technica` and `senko-net`; the layout dumps of three pages lose an anonymous block
    //! box; nothing else moves. The review fix: a transition hint computed its curve per pixel
    //! (173 to 38 ms for 1600 x 1000 px). Hostile: `rules_exif_conic.py`, 3 cases (20,000 rules of
    //! one class, hostile Exif segments, a conic gradient of 10,000 stops).
    //!
    //! Departures, with their backlog lines. `exif_orientation.rs` has 3 rows: two Exif segments
    //! (Chromium takes the first, swb the last; backlog "Exif (M25 step 4, ADR 0067)") and
    //! `image-orientation: none` (computed `from-image` in swb). `css_conic_gradient.rs` has 8 rows
    //! of pixels (a pixel center exactly on the start-angle line or a hard stop there; tiles of
    //! 33.3 px; anti-aliasing at curves; backlog "Conic gradients (M25 step 4, ADR 0067)") and 2 style
    //! forms (`in oklab`; `currentcolor`; backlog "Gradients: the linear gradient ignores transition
    //! hints"). `static_position_align.rs` has 2 rows (a float of the same inline formatting
    //! context; `direction: rtl`; backlog "Static positions (M25 step 4, ADR 0067)"). `computed-initial`:
    //! 45 prefixes of properties that swb leaves without a value on purpose. The owner's open
    //! decision: a page that sets a property of the initial-value table (for example
    //! `scroll-behavior: smooth`) reads its initial value, not `""` as before and not the set value
    //! as in Chromium (backlog "Initial values (M25 step 4, ADR 0067)").
    //!
    //! What no test checks: AVIF `irot` and `imir` (not measured), `createImageBitmap` after an Exif
    //! turn (swb has none), a time (rule lookup has a test of the buckets, not of the milliseconds).

    use super::{Named, RULES_PY};

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/style/tests/rule_lookup.rs",
            "the_cascade_does_not_depend_on_the_bucket",
        ),
        (
            "crates/style/tests/rule_lookup.rs",
            "quirks_mode_matches_classes_without_case",
        ),
        (
            "crates/style/tests/rule_lookup.rs",
            "rules_of_a_later_sheet_find_the_same_elements",
        ),
        (
            "crates/style/tests/rule_lookup.rs",
            "a_class_on_every_element_and_rule_gives_the_right_styles",
        ),
        (
            "crates/style/src/stylist.rs",
            "a_class_of_all_selectors_does_not_hold_all_rules",
        ),
        (
            "crates/engine/tests/computed_initial.rs",
            "unsupported_properties_have_chromiums_initial_values",
        ),
        (
            "crates/engine/tests/computed_initial.rs",
            "detection_still_says_that_the_property_is_unknown",
        ),
        (
            "crates/style/src/cssom/resolved/initial.rs",
            "the_table_is_sorted_and_has_no_supported_property",
        ),
        (
            "crates/engine/tests/exif_orientation.rs",
            "exif_orientation_probe_cases_match_chromium",
        ),
        (
            "crates/paint/src/image.rs",
            "the_exif_orientation_turns_and_mirrors_the_pixels",
        ),
        ("crates/paint/src/image.rs", "a_webp_file_is_not_turned"),
        ("crates/paint/src/image.rs", "hostile_exif_data_is_bounded"),
        (
            "crates/engine/tests/css_conic_gradient.rs",
            "conic_gradient_and_mask_pages_match_chromium",
        ),
        (
            "crates/engine/tests/css_conic_gradient.rs",
            "computed_conic_gradients_match_chromium",
        ),
        (
            "crates/engine/tests/css_conic_gradient.rs",
            "specified_gradients_parse_again",
        ),
        (
            "crates/paint/src/raster/conic.rs",
            "angles_go_clockwise_from_the_top",
        ),
        (
            "crates/engine/tests/img_radius_clip.rs",
            "rounded_corners_clip_the_content_of_an_image",
        ),
        (
            "crates/engine/tests/static_position_align.rs",
            "static_positions_follow_text_align_like_chromium",
        ),
        (
            "crates/layout/src/static_position_tests.rs",
            "text_align_moves_static_positions",
        ),
    ];

    /// Hostile: `rules_exif_conic.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (RULES_PY, "rules_one_class_20000"),
        (RULES_PY, "exif_hostile_images"),
        (RULES_PY, "conic_gradients_10000_stops"),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/computed-initial.json",
        "tools/probes/exif-orientation.json",
        "tools/probes/css-conic-gradient.json",
        "tools/probes/css-conic-gradient-style.json",
        "tools/probes/img-radius-clip.json",
        "tools/probes/static-position-align.json",
        "tools/make_exif_cases.py",
        "docs/adr/0067-rule-lookup-exif-conic-gradients-initial-values.md",
    ];
}

// ----- Item 6: raster -----

mod item6_raster {
    //! Works item 6: layers from 192 Ki pixels composite on up to 6 threads; the fast paths of
    //! images at whole pixels use the threads too; image fills in bands are measured for speed and
    //! pixel differences, and one value holds for all platforms (ADR 0044 section 23, ADR 0068).
    //! Verdict: **met**.
    //!
    //! The tests (the pixels are those of one thread): `composite.rs` (`threads_give_the_bytes_of_one_thread`
    //! with a hook that forces 4 threads, so that the comparison also runs on one core),
    //! `parallel.rs` (every row is visited once; bands equal one fill), `image_fast.rs` (random
    //! images, images on large targets, extreme scales and video frames equal the general path)
    //! and `region_cull.rs` (a large image in parts equals the full raster, with the bands too:
    //! `a_large_image_in_parts_equals_the_full_raster_with_bands`, the test switch).
    //!
    //! The tool runs: step 5 and the exit. `just snapshot` base against the threads: 418 files
    //! byte equal. Image bands: 3.5 to 4.3 times faster for a full-window image (9.8 to 2.8 ms at
    //! scale 1, 39.8 to 9.3 ms at scale 2) but one level different in `page-bbc` (7,123 and 884
    //! px) with the same score; so bands are off on all platforms (ADR 0068), and a backlog item
    //! asks for bands with the pixels of one pass. Timing of `time_of_a_scaled_canvas` (a canvas
    //! of 1024 x 1024 scaled to 2560 x 1636): in step 5 under load 10.4 to 11.0 ms on one core and
    //! 3.1 ms on the threads; at the exit, quiet machine: 10.0 to 10.5 ms on one core and 2.7 to
    //! 3.1 ms on all. Hostile: `raster_threads.py`, the cases `many_large_layers_on_threads` and
    //! `huge_image_pixel_for_pixel` (item 7 has the third case).
    //!
    //! Departure: none in pixels. Backlog "Image bands that give the bytes of one pass (M25 step 5,
    //! ADR 0068)". What no test checks: the timings (the ignored tests `time_of_a_scaled_canvas`
    //! and `time_of_bands` print them; a time depends on the machine), the other cores of a
    //! machine (the hook forces 4 threads on one core).

    use super::{COMPOSITE, IMAGE_FAST, Named, PARALLEL, RASTER_PY, REGION_CULL};

    pub(super) const TESTS: &[Named] = &[
        (COMPOSITE, "threads_give_the_bytes_of_one_thread"),
        (COMPOSITE, "blend_equals_draw_pixmap"),
        (PARALLEL, "every_row_is_visited_once"),
        (PARALLEL, "bands_equal_one_fill"),
        (IMAGE_FAST, "random_images_equal_the_general_path"),
        (IMAGE_FAST, "images_on_large_targets_equal_the_general_path"),
        (IMAGE_FAST, "extreme_scales_equal_the_general_path"),
        (IMAGE_FAST, "video_frames_equal_the_general_path"),
        (REGION_CULL, "a_large_image_in_parts_equals_the_full_raster"),
        (
            REGION_CULL,
            "a_large_image_in_parts_equals_the_full_raster_with_bands",
        ),
    ];

    /// Hostile: two of the three cases of `raster_threads.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (RASTER_PY, "many_large_layers_on_threads"),
        (RASTER_PY, "huge_image_pixel_for_pixel"),
    ];

    pub(super) const FILES: &[&str] = &["docs/adr/0068-the-raster-on-threads.md"];
}

// ----- Item 7: media -----

mod item7_media {
    //! Works item 7: a paused video that becomes visible between the decode of a frame and the
    //! update that would show it gets its pixels (ADR 0047). Verdict: **met**.
    //!
    //! The test: `crates/media/tests/pipeline.rs`,
    //! `a_video_that_becomes_painted_before_its_frame_is_taken_gets_the_pixels` (with the feature
    //! `media` and FFmpeg; `just check-media`). The tool run: step 5 (`just lint-media`, the media
    //! tests, the hostile case below on the default and the media build; it needs real time,
    //! virtual time never reached the decode). Hostile: `paused_video_shown_and_hidden_in_a_loop`
    //! of `raster_threads.py` (skipped in a build without media).
    //!
    //! No probe file and no departure. What no test checks: the case in a real window (the
    //! hostile case and the media test use the pipeline and the engine).

    use super::{MEDIA_PIPELINE, Named, RASTER_PY};

    pub(super) const TESTS: &[Named] = &[(
        MEDIA_PIPELINE,
        "a_video_that_becomes_painted_before_its_frame_is_taken_gets_the_pixels",
    )];

    /// Hostile: the third case of `raster_threads.py`.
    pub(super) const HOSTILE: &[Named] = &[(RASTER_PY, "paused_video_shown_and_hidden_in_a_loop")];

    pub(super) const FILES: &[&str] = &["docs/adr/0047-media-playback.md"];
}

// ----- Item 8: exit -----

mod item8_exit {
    //! Works item 8: the exit of M25: the scores against the base, the hostile set (also the media
    //! and WebGL builds), this file, the maintenance. It has no code of its own. Verdict:
    //! **met**. The measurements of `0774ce63` (M25 step 5; `out/m25/exit/`, local; the base
    //! `f8b88997`, `out/m25/scores-base.json`, `js-scores-base.json`):
    //!
    //! - page fixtures (`just compare`): 14 of 14 at least the base; `github-swb` pixels 0.9992 to
    //!   0.9994 (the `<img>` clip);
    //! - JavaScript fixtures (`compare --js --all`): `js-senko-rts` pixels 0.7505 to 0.9981,
    //!   `js-github-swb` 0.9988 to 0.9991; `js-ars-technica` 0.9980 in the first run, 0.9990 (the
    //!   base) in three reruns; `js-super-on-and-off-road` within its spread: the base 0.9854 to
    //!   0.9868 (mean 0.9861, 8 runs), the final code 0.9852 to 0.9862 (mean 0.9857, 10 runs), the
    //!   differences only in the animated scene (two base runs differ there as much);
    //!   `git-kernel-org-challenge` and `sunvale` have no JavaScript reference (as at the base);
    //! - hostile set: default build 888 cases, 844 ok, the known failure `nest-div-100000`, 43
    //!   skipped (33 need media, 10 need WebGL); media build 42 of 42; WebGL build 10 of 10;
    //! - the checks of each step's commit: `just check` for every step (the failures that the
    //!   roadmap item "Load-sensitive tests" lists, each shown to be older than its step or not
    //!   reproduced), `just check-media` for step 5; the maintenance commit passed `just check`,
    //!   `just check-media` and `just lint-webgl`.
    //!
    //! The guard of this file reads `fixtures/scores.json` (the file did not change in M25): its 14
    //! rows are at least the values of `SCORES`. What no test checks: any of the numbers above
    //! (tool runs on the local fixtures, Chromium and the machine).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[];

    pub(super) const FILES: &[&str] = &["fixtures/scores.json"];

    /// The 14 page fixtures: the geometry and pixel scores that `fixtures/scores.json` has at
    /// least (the values at the M25 base, unchanged).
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
    use super::{
        BLOB_SYNC, ENGINE_STREAMS,
        How::{Family, Gap, Tests},
        Part, Probe, REFERRER, SCRIPT_IFACES, TIMING,
    };

    /// The files of M25 (`git diff --name-status f8b88997 HEAD -- tools/probes`, added files).
    pub(super) const FILES: &[&str] = &[
        "tools/probes/referrer.json",
        "tools/probes/sync-xhr.json",
        "tools/probes/blob-urls.json",
        "tools/probes/script-interfaces.json",
        "tools/probes/streams-compression.json",
        "tools/probes/resource-timing.json",
        "tools/probes/computed-initial.json",
        "tools/probes/exif-orientation.json",
        "tools/probes/css-conic-gradient.json",
        "tools/probes/css-conic-gradient-style.json",
        "tools/probes/img-radius-clip.json",
        "tools/probes/static-position-align.json",
    ];

    const REFERRER_DATA: &str = "crates/engine/tests/data/referrer.json";

    /// Item 1: the referrer, Fetch Metadata and the refresh (step 1).
    const REFERRER_PROBE: Probe = Probe {
        file: "tools/probes/referrer.json",
        answers: REFERRER_DATA,
        count: 239,
        parts: &[
            Part {
                cases: "referrer-nav-area-noreferrer",
                count: 1,
                how: Gap(
                    "backlog: swb has no image maps: a click on an `area` does nothing (`SKIPPED` of `referrer_probe.rs`)",
                ),
            },
            Part {
                cases: "referrer-nav-area",
                count: 1,
                how: Gap(
                    "backlog: swb has no image maps: a click on an `area` does nothing (`SKIPPED` of `referrer_probe.rs`)",
                ),
            },
            Part {
                cases: "*",
                count: 237,
                how: Family(REFERRER, "PROBE"),
            },
        ],
    };

    /// Item 2: synchronous XHR (step 2).
    const SYNC_XHR: Probe = Probe {
        file: "tools/probes/sync-xhr.json",
        answers: "crates/engine/tests/data/sync-xhr.json",
        count: 9,
        parts: &[Part {
            cases: "*",
            count: 9,
            how: Family(BLOB_SYNC, "SYNC"),
        }],
    };

    /// Item 2: Blob URLs of subresources (step 2). `frame-origins` is the origins of frames that
    /// load no Blob URL (swb loads no frame from a Blob URL: backlog).
    const BLOB_URLS: Probe = Probe {
        file: "tools/probes/blob-urls.json",
        answers: "crates/engine/tests/data/blob-urls.json",
        count: 13,
        parts: &[Part {
            cases: "*",
            count: 13,
            how: Family(BLOB_SYNC, "BLOB"),
        }],
    };

    /// Item 3: `console` and `getGamepads` (step 3a).
    const SCRIPT_INTERFACES: Probe = Probe {
        file: "tools/probes/script-interfaces.json",
        answers: "crates/web/tests/data/script-interfaces.json",
        count: 3,
        parts: &[Part {
            cases: "*",
            count: 3,
            how: Tests(&[(SCRIPT_IFACES, "probe_cases_match_chromium")]),
        }],
    };

    /// Item 3: compression streams (step 3a). The engine's test compares each case with
    /// Chromium's answers; the web crate's test (`WEB_STREAMS`, item 3) runs the cases but the two
    /// of megabytes and a worker in the GC stress mode and compares them with the normal run.
    const STREAMS_COMPRESSION: Probe = Probe {
        file: "tools/probes/streams-compression.json",
        answers: "crates/engine/tests/data/streams-compression.json",
        count: 7,
        parts: &[Part {
            cases: "*",
            count: 7,
            how: Tests(&[(ENGINE_STREAMS, "the_probe_cases_match_chromium")]),
        }],
    };

    /// Item 3: Resource Timing, the `stack` of a `DOMException`, observers of other documents
    /// (step 3b).
    const RESOURCE_TIMING: Probe = Probe {
        file: "tools/probes/resource-timing.json",
        answers: "crates/engine/tests/data/resource-timing.json",
        count: 53,
        parts: &[Part {
            cases: "*",
            count: 53,
            how: Family(TIMING, "PROBE"),
        }],
    };

    /// Item 5: initial values (step 4).
    const COMPUTED_INITIAL: Probe = Probe {
        file: "tools/probes/computed-initial.json",
        answers: "crates/engine/tests/data/computed-initial.json",
        count: 1,
        parts: &[Part {
            cases: "*",
            count: 1,
            how: Tests(&[(
                "crates/engine/tests/computed_initial.rs",
                "unsupported_properties_have_chromiums_initial_values",
            )]),
        }],
    };

    /// Item 5: Exif orientation (step 4).
    const EXIF: Probe = Probe {
        file: "tools/probes/exif-orientation.json",
        answers: "crates/engine/tests/data/exif-orientation.json",
        count: 7,
        parts: &[Part {
            cases: "*",
            count: 7,
            how: Tests(&[(
                "crates/engine/tests/exif_orientation.rs",
                "exif_orientation_probe_cases_match_chromium",
            )]),
        }],
    };

    /// Item 5: conic gradients and masks (step 4).
    const CONIC: Probe = Probe {
        file: "tools/probes/css-conic-gradient.json",
        answers: "crates/engine/tests/data/css-conic-gradient.json",
        count: 4,
        parts: &[Part {
            cases: "*",
            count: 4,
            how: Tests(&[(
                "crates/engine/tests/css_conic_gradient.rs",
                "conic_gradient_and_mask_pages_match_chromium",
            )]),
        }],
    };

    /// Item 5: the computed value of conic gradients (step 4).
    const CONIC_STYLE: Probe = Probe {
        file: "tools/probes/css-conic-gradient-style.json",
        answers: "crates/engine/tests/data/css-conic-gradient-style.json",
        count: 1,
        parts: &[Part {
            cases: "*",
            count: 1,
            how: Tests(&[(
                "crates/engine/tests/css_conic_gradient.rs",
                "computed_conic_gradients_match_chromium",
            )]),
        }],
    };

    /// Item 5: the clip of `<img>` (step 4).
    const IMG_RADIUS: Probe = Probe {
        file: "tools/probes/img-radius-clip.json",
        answers: "crates/engine/tests/data/img-radius-clip.json",
        count: 1,
        parts: &[Part {
            cases: "*",
            count: 1,
            how: Tests(&[(
                "crates/engine/tests/img_radius_clip.rs",
                "rounded_corners_clip_the_content_of_an_image",
            )]),
        }],
    };

    /// Item 5: static positions with `text-align` (step 4).
    const STATIC_ALIGN: Probe = Probe {
        file: "tools/probes/static-position-align.json",
        answers: "crates/engine/tests/data/static-position-align.json",
        count: 18,
        parts: &[Part {
            cases: "*",
            count: 18,
            how: Tests(&[(
                "crates/engine/tests/static_position_align.rs",
                "static_positions_follow_text_align_like_chromium",
            )]),
        }],
    };

    /// The probe files of M25 with the item that runs them.
    pub(super) const ALL: &[(&str, &Probe)] = &[
        ("item 1", &REFERRER_PROBE),
        ("item 2", &SYNC_XHR),
        ("item 2", &BLOB_URLS),
        ("item 3", &SCRIPT_INTERFACES),
        ("item 3", &STREAMS_COMPRESSION),
        ("item 3", &RESOURCE_TIMING),
        ("item 5", &COMPUTED_INITIAL),
        ("item 5", &EXIF),
        ("item 5", &CONIC),
        ("item 5", &CONIC_STYLE),
        ("item 5", &IMG_RADIUS),
        ("item 5", &STATIC_ALIGN),
    ];
}

/// The backlog items that the maps name: the item, a phrase that its text starts with (the text of
/// `docs/roadmap.md` under "## Backlog", white space collapsed, after `- `) and a phrase that its
/// text contains (`""`: none).
const BACKLOG: &[(&str, &str, &str)] = &[
    (
        "item 1",
        "`net`/`engine` (M25 step 1, ADR 0064)",
        "referrer_probe.rs",
    ),
    (
        "item 2",
        "`web`/`engine`: a style sheet is applied whatever its type",
        "Blob URL",
    ),
    (
        "item 2",
        "`blob:` URLs of a `Blob` fail to load as media",
        "M25 step 2",
    ),
    (
        "item 2",
        "`web`/`engine`: more than one `progress` event",
        "iframe.src = URL.createObjectURL",
    ),
    ("item 3", "`console`: Chromium's `context()`", ""),
    ("item 3", "The interfaces of gamepads", ""),
    (
        "item 3",
        "`DecompressionStream`: the reason of an error",
        "",
    ),
    (
        "item 3",
        "`web`: the `stack` of a `DOMException`",
        "M25 step 3b",
    ),
    ("item 3", "Nodes across documents", "M25 step 3b, ADR 0066"),
    (
        "item 3",
        "GitHub, missing APIs",
        "Resource Timing (M25 step 3b, ADR 0066)",
    ),
    ("item 5", "Static positions (M25 step 4, ADR 0067)", ""),
    ("item 5", "Initial values (M25 step 4, ADR 0067)", ""),
    ("item 5", "Exif (M25 step 4, ADR 0067)", ""),
    ("item 5", "Conic gradients (M25 step 4, ADR 0067)", ""),
    (
        "item 5",
        "Gradients: the linear gradient ignores transition hints",
        "currentcolor",
    ),
    (
        "item 6",
        "Image bands that give the bytes of one pass (M25 step 5, ADR 0068)",
        "",
    ),
];

// ----- The guards -----

mod guards {
    //! The guards of the file (the module docs of the file).

    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::Value;

    use super::{
        BACKLOG, How, Named, Part, Probe, item1_network as i1, item2_blob as i2,
        item3_interfaces as i3, item4_fast_path as i4, item5_style_images as i5,
        item6_raster as i6, item7_media as i7, item8_exit as i8, probes,
    };
    use crate::common::exit_guards::{
        check_hostile_files, defines, hostile_functions, read, table_entries,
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

    /// The hostile cases that the maps name, by item.
    fn hostile() -> Vec<(&'static str, &'static [Named])> {
        vec![
            ("item 1", i1::HOSTILE),
            ("item 2", i2::HOSTILE),
            ("item 3", i3::HOSTILE),
            ("item 5", i5::HOSTILE),
            ("item 6", i6::HOSTILE),
            ("item 7", i7::HOSTILE),
        ]
    }

    /// The `family!` calls of a test file: (the probe constant, the prefixes) of each, and the
    /// names of the tests. The probe tests of the automation crate make their tests with the macro
    /// `family!(name, PROBE, check, "prefix", ...)`.
    fn families(source: &str) -> Vec<(String, String, Vec<String>)> {
        let squashed: String = source.split_whitespace().collect();
        let mut out = Vec::new();
        for call in squashed.split("family!(").skip(1) {
            let body = call.split(");").next().unwrap_or_default();
            let args: Vec<&str> = body.split(',').collect();
            let [name, probe, _check, prefixes @ ..] = args.as_slice() else {
                continue;
            };
            let prefixes = prefixes
                .iter()
                .map(|p| p.trim_matches('"').to_owned())
                .filter(|p| !p.is_empty())
                .collect();
            out.push(((*name).to_owned(), (*probe).to_owned(), prefixes));
        }
        out
    }

    /// Whether `file` defines the test `name`: a `#[test]` function, a `def`, or a test that a
    /// macro of the probe tests makes (`family!(name, ...)`, `every_case_has_chromium_values!`).
    fn test_problem(item: &str, file: &str, name: &str, out: &mut Vec<String>) {
        match std::fs::read_to_string(repo_root().join(file)) {
            Ok(source) => {
                let by_macro = families(&source).iter().any(|(n, ..)| n == name)
                    || (name == "every_case_has_chromium_values"
                        && source.contains("every_case_has_chromium_values!("));
                if !defines(file, &source, name, false) && !by_macro {
                    out.push(format!("{item}: {file} has no test or case {name}"));
                }
            }
            Err(e) => out.push(format!("{item}: {file}: {e}")),
        }
    }

    /// Each test that a map or a probe part names is defined in its file as a test, and each file
    /// exists.
    #[test]
    fn every_test_of_the_map_exists() {
        let mut problems = Vec::new();
        for (item, tests, files) in all() {
            for (file, name) in tests {
                test_problem(item, file, name, &mut problems);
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
                        test_problem(item, file, name, &mut problems);
                    }
                }
            }
        }
        for (item, cases) in hostile() {
            for (file, _) in cases {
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

    /// The problems of the cover of the case `name` by `part`.
    fn cover_problems(label: &str, probe: &Probe, name: &str, part: &Part, out: &mut Vec<String>) {
        let short = probe.file.trim_start_matches("tools/probes/");
        let data = format!(
            "data/{}",
            probe.answers.rsplit('/').next().unwrap_or(probe.answers)
        );
        match part.how {
            How::Gap(reason) => {
                if !reason.starts_with("backlog:") && !reason.starts_with("tool:") {
                    out.push(format!("{label}: {name}: the reason has no kind: {reason}"));
                }
            }
            How::Tests(tests) => {
                assert!(!tests.is_empty(), "{name}");
                for (test, _) in tests {
                    let source = read(test);
                    if !source.contains(probe.file) && !source.contains(short) {
                        out.push(format!("{label}: {test} does not name the file"));
                    }
                    if !source.contains(&data) && !source.contains(probe.answers) {
                        out.push(format!("{label}: {test} does not read {data}"));
                    }
                }
            }
            How::Family(test, ident) => {
                let source = read(test);
                if !source.contains(probe.file) {
                    out.push(format!("{label}: {test} does not name the file"));
                }
                if !source.contains(probe.answers) {
                    out.push(format!("{label}: {test} does not name {}", probe.answers));
                }
                let fits = families(&source).iter().any(|(_, p, prefixes)| {
                    p == ident && prefixes.iter().any(|x| name.starts_with(x))
                });
                if !fits {
                    out.push(format!(
                        "{label}: {name} fits no prefix of a `family!` on {ident} in {test}"
                    ));
                }
            }
        }
    }

    /// Checks one probe: the count, the claim of every case by one part, the counts of the parts,
    /// the answers, the cover, and that the answer file holds exactly the cases of the probe.
    fn check_probe(label: &str, probe: &Probe, problems: &mut Vec<String>, files: &mut Files) {
        let probe_file: Value = serde_json::from_str(&read(probe.file)).expect("a probe is JSON");
        let mut names: Vec<String> = probe_file["cases"]
            .as_array()
            .expect("a probe file has cases")
            .iter()
            .map(|c| c["name"].as_str().expect("a case has a name").to_owned())
            .collect();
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
        let answers = files.get(probe.answers)["cases"]
            .as_array()
            .expect("answers have cases")
            .clone();
        let mut claimed: BTreeMap<&str, usize> = BTreeMap::new();
        for name in &names {
            let Some(part) = probe.parts.iter().find(|p| claims(p.cases, name)) else {
                problems.push(format!("{label}: {name} belongs to no part"));
                continue;
            };
            *claimed.entry(part.cases).or_default() += 1;
            match answers.iter().find(|a| a["name"] == name.as_str()) {
                None => problems.push(format!("{label}: {name} has no answer")),
                Some(a) if a["results"].as_array().is_none_or(Vec::is_empty) => {
                    problems.push(format!("{label}: {name}: the answer has no rows"));
                }
                Some(_) => {}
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
        let in_file: BTreeSet<String> = answers
            .iter()
            .map(|a| a["name"].as_str().unwrap_or_default().to_owned())
            .collect();
        let mine: BTreeSet<String> = names.iter().cloned().collect();
        if in_file != mine {
            problems.push(format!(
                "{label}: {} and the probe differ: {:?}",
                probe.answers,
                in_file.symmetric_difference(&mine).collect::<Vec<_>>()
            ));
        }
    }

    /// Every case of the M25 probe files has the count of its map, Chromium's answer, and a test
    /// (or a reason), and the probe files of the maps are the M25 ones.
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
        assert_eq!(total, 356, "the cases of the 12 probe files of M25");
        let expected: BTreeSet<&str> = probes::FILES.iter().copied().collect();
        for file in expected.difference(&mapped) {
            problems.push(format!("{file} belongs to no item"));
        }
        for file in mapped.difference(&expected) {
            problems.push(format!("{file} is no M25 probe file"));
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The tables of departures have the sizes that the maps give: a new departure needs an entry
    /// in the map (the reason and its backlog line).
    #[test]
    fn the_departure_tables_have_the_sizes_of_the_maps() {
        let tables: &[(&str, &str, usize)] = &[
            (super::REFERRER, "ENTRY_DEPARTURES", 19),
            (super::REFERRER, "IGNORED_ENTRIES", 4),
            (super::REFERRER, "SKIPPED", 2),
            (super::BLOB_SYNC, "DEPARTURES", 2),
            (super::SCRIPT_IFACES, "DEPARTURES", 5),
            (super::TIMING, "DEPARTURES", 10),
            // M26 step 1: `image-orientation: none` reads its set value, as in Chromium 148 (the
            // row of `exif-css` img[3] went).
            ("crates/engine/tests/exif_orientation.rs", "DEPARTURES", 2),
            ("crates/engine/tests/css_conic_gradient.rs", "DEPARTURES", 8),
            (
                "crates/engine/tests/css_conic_gradient.rs",
                "STYLE_DEPARTURES",
                2,
            ),
            (
                "crates/engine/tests/static_position_align.rs",
                "DEPARTURES",
                2,
            ),
            ("crates/engine/tests/computed_initial.rs", "NO_VALUE", 45),
        ];
        for (file, name, rows) in tables {
            assert_eq!(table_entries(file, name), *rows, "{file}: {name}");
        }
        // The compression probe has no row in the departures of `streams.rs`.
        let streams = read(super::ENGINE_STREAMS);
        let table = streams
            .split("const DEPARTURES:")
            .nth(1)
            .and_then(|t| t.split("\n];").next())
            .expect("streams.rs has DEPARTURES");
        assert!(
            !table.lines().any(|l| l.trim() == "\"compression\","),
            "item 3: streams.rs has a departure for the compression probe: add it to the map"
        );
        // `img_radius_clip.rs` has one tolerance for the points on the curve, no table.
        let radius = read("crates/engine/tests/img_radius_clip.rs");
        assert!(
            radius.contains("const CURVE_POINTS: usize = 12;") && !radius.contains("DEPARTURES"),
            "item 5: img_radius_clip.rs changed"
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

    /// The cases of each Python file of M25 are exactly the named ones, and the files have the
    /// counts of the maps (no helper has a decorator, every case has one).
    #[test]
    fn the_hostile_cases_are_exactly_the_named_ones() {
        let named: Vec<&Named> = hostile().into_iter().flat_map(|(_, c)| c.iter()).collect();
        // A file whose helpers do not share a prefix with the cases: `""` takes every function
        // (no helper), `re` takes `refresh_*` and `referrer_*` (helpers: `serve_refresh`, `go`).
        let files: &[(&str, &str, usize)] = &[
            (super::REFERRER_PY, "re", 9),
            (super::BLOB_SYNC_PY, "", 5),
            (super::COMPRESSION_PY, "streams_", 5),
            (super::TIMING_PY, "resource_timing_", 4),
            (super::RASTER_PY, "", 3),
        ];
        let mut total = check_hostile_files(files, &named);
        // `rules_exif_conic.py` has helpers (`base_jpeg`, `app1`, `hostile_exif`, `stops`) and
        // three cases with three prefixes.
        let (mut cases, mut decorators) = (Vec::new(), 0);
        for prefix in ["rules_", "exif_", "conic_"] {
            let (found, count) = hostile_functions(super::RULES_PY, prefix);
            cases.extend(found);
            decorators = count;
        }
        cases.sort_unstable();
        assert_eq!(decorators, cases.len(), "rules_exif_conic.py: decorators");
        let mut mine: Vec<String> = named
            .iter()
            .filter(|(f, _)| *f == super::RULES_PY)
            .map(|(_, n)| (*n).to_owned())
            .collect();
        mine.sort_unstable();
        assert_eq!(
            cases, mine,
            "the cases of rules_exif_conic.py and the maps differ"
        );
        total += cases.len();
        assert_eq!(total, 29, "the hostile cases of M25");
    }

    /// The five rows that step 3a added to `vm_bench` exist.
    #[test]
    fn the_benchmark_rows_of_item_4_exist() {
        let bench = read("crates/js/examples/vm_bench.rs");
        for row in i4::BENCH_ROWS {
            assert!(
                bench.contains(&format!("\"{row}")),
                "vm_bench has no row {row}"
            );
        }
    }

    /// The rows of `fixtures/scores.json` are at least the values of item 8.
    #[test]
    fn the_scores_of_the_fixtures_are_at_least_the_ones_of_item_8() {
        let scores: Value = serde_json::from_str(&read("fixtures/scores.json")).unwrap();
        assert_eq!(
            scores.as_object().map(serde_json::Map::len),
            Some(i8::SCORES.len()),
            "fixtures/scores.json has other rows: update item 8"
        );
        let mut problems = Vec::new();
        for (name, geometry, pixels) in i8::SCORES {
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
