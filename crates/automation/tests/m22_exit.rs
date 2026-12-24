//! M22 step 7.3, the exit test: each of the 9 works items of M22 (`docs/milestone-records.md`,
//! "M22 plan": dedicated workers, `crypto.subtle` and streams; target 15, `https://git.kernel.org/`
//! behind its Anubis challenge) against its tests, one module per item, with the verdict of the
//! item. A module starts with the map: the tests, the probe files and cases with the answer
//! files, the tool runs (with the step that ran them and the numbers), the hostile cases, the
//! departures with their backlog lines, and what no test checks. The pattern is `m20_exit.rs`
//! and `m21_exit.rs`.
//!
//! This file reads the repository's files only: it needs no Chromium, no network and no local
//! fixture, so it runs in every build. The tests that it names that need the local fixtures
//! (`fixtures/js/git-kernel-org*`, the targets) skip without them; the guards of this file do not.
//!
//! The tool runs are those of the steps that the maps name, and the two comparisons of step 7.3
//! (item 7): `just compare` and `swbtools compare --js --all` in the release build of 96fe4c66
//! and in the one of 00fe611c, the end of M21, each tree with its own target directory, on a
//! machine with other programs running (load average 8 to 16).
//!
//! # Verdicts
//!
//! | Item | Verdict |
//! |------|---------|
//! | 1. git.kernel.org in the GUI | met: the live run of step 7.2 (the window on Xvfb): the list after 2.75 s, a reload and a click on a repository without a new challenge; the challenge takes 1.9 s on average at difficulty 5 (the goal: below 30 s); two transient HTTP 502 of the server; the owner's own try is item 9 |
//! | 2. Dedicated workers | met with departures: 76 probe cases, the 36 of the three planned probe files and 40 of four files of steps 3.1 to 3.6; the 70 cases of the six files that `workers.rs` runs equal Chromium 148 in real and in virtual time except 50 listed departures in 13 cases (data: workers have an opaque origin, no JSON modules, depth 16; 51 in 14 cases before ADR 0183 gave workers `requestAnimationFrame`) |
//! | 3. Time limits, limits of number and memory, the end of a thread | met: no limit of 5 s for a worker's task, 128 threads, 1,024 waiting, 512 MiB of heap, 32,768 `Worker` objects; `terminate()`, the end of a document and of the page stop the thread in each state; 29 hostile cases |
//! | 4. `isSecureContext` and `crypto.subtle` | met with departures: 232 queries of 8 probe cases equal Chromium except 13 listed departures (no key generation, export, JWK, PBKDF2, HKDF, AES-KW, Ed25519); the published test vectors pass; `isSecureContext` equals Chromium in 14 kinds of document and worker at 3 origins; wpt `crypto` 1,572 of 3,022 (Chromium 1,606) |
//! | 5. Streams and bodies | met with departures: 47 probe cases with 21 listed departures (no byte streams, no request streams, the order of the dictionary members); the ratchet of the web platform tests is 4,634 (437 before; Chromium 4,607): `streams` 1,712 (Chromium 1,638), `bodies` 1,247 (1,245), `crypto` 1,572, `workers` 103 |
//! | 6. `fetch()` streams | met with departures: the first part is read before the end, `cancel()` and an abort stop the download, a lost connection fails the body, a slow reader holds the sender back; the 6 probe cases equal Chromium; in virtual time a body arrives whole and a connection that breaks fails `fetch()`; 5 hostile cases |
//! | 7. The other targets | met: JavaScript off, the 13 fixtures equal 00fe611c's to 4 digits (and `fixtures/scores.json` is unchanged by `--update-scores`); JavaScript on, 17 fixtures equal except `ars-technica`, `senko-rts` and `super-on-and-off-road`, which vary from run to run in the same way in both trees (7 runs each); the interaction tests of the targets run in `just check` |
//! | 8. The hostile set | met: the whole set at 96fe4c66 (step 7.3): 845 cases, 811 ok, the 1 known failure (`nest-div-100000`), 33 skipped (they need a media build); the 68 cases of M22 are ok |
//! | 9. The owner's try | met: the owner tried git.kernel.org, YouTube playback and videojs.org live in the GUI (the media build of 6de3661d) and accepted target 15 (2026-12-20) |
//!
//! # The tests of this file
//!
//! - [`guards::every_test_of_the_map_exists`]: each test that a map names is a `#[test]` that
//!   runs (the ignored ones as `#[ignore]` tests, each with its reason), each named file exists,
//!   and each hostile case is defined in its Python file.
//! - [`guards::every_probe_case_has_its_answer_and_a_test`]: every case of the M22 probe files
//!   has the count of its map, Chromium's answer where a test reads it, and a test that names it
//!   or runs its whole file, or is listed with the reason and its covering test or backlog line;
//!   the files of the maps are exactly the probe files that M22 added or changed (`git diff
//!   --name-status 00fe611c 96fe4c66 -- tools/probes`) and the three planned ones.
//! - [`guards::the_departure_tables_have_the_sizes_of_the_maps`]: the tables of departures of
//!   `workers.rs`, `streams.rs` and `crypto_subtle.rs` have the sizes that the maps give.
//! - [`guards::the_hostile_cases_are_exactly_the_named_ones`]: the 67 hostile cases of the five
//!   Python files are exactly the named ones (68 with the case of `osm_gaps.py` that item 3 names).
//! - [`guards::the_wpt_ratchet_is_at_least_the_numbers_of_96fe4c66`]: the file
//!   `tools/wpt/scores.json` has at least the numbers of item 5.
//! - [`guards::the_scores_of_the_fixtures_are_at_least_the_ones_of_the_end_of_m21`]: the rows of
//!   `fixtures/scores.json` that item 7 names.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]
// The module docs name `YouTube`, `ReadableStream` and others as the text of the maps.
#![allow(clippy::doc_markdown)]

mod common;

/// A test (or a hostile case) that a map names: the file and the function.
type Named = (&'static str, &'static str);

/// How the Chromium answers of a probe file are kept.
enum Answers {
    /// `{"cases": [{"name": ..., "results": [rows]}]}` in this file: each case has rows.
    Rows(&'static str),
    /// The case names appear in this source file as `name: r"NAME"` (a generated table of cases).
    Table(&'static str),
    /// No committed answer that a test reads: the tool compares the file, or the file is a probe
    /// of screenshots; the reason.
    Tool(&'static str),
}

/// What runs the cases of a probe file.
enum Cover {
    /// These test files run the whole probe file (their source names its path).
    Whole(&'static [&'static str]),
    /// Each case has its tests, or the reason that it has none.
    Each(&'static [(&'static str, Via)]),
}

/// The way a probe case is covered.
enum Via {
    /// These tests.
    Tests(&'static [Named]),
    /// No test; the reason, which starts with `backlog:` or `tool:`.
    Gap(&'static str),
}

/// A probe file (or the files of one group that share an answer file) that an item owns: the
/// number of its distinct cases, where Chromium's answers are, and what runs the cases.
struct Probe {
    files: &'static [&'static str],
    count: usize,
    answers: Answers,
    cover: Cover,
}

// ----- Item 1: git.kernel.org in the GUI -----

mod item1_git_kernel_org {
    //! Works item 1: https://git.kernel.org/ in the GUI with JavaScript on: the challenge shows its
    //! progress, solves itself, and the list of repositories shows; a reload and a click on a
    //! repository show no new challenge while the cookie is valid; the mean time is below 30 s at
    //! difficulty 5. Verdict: **met** (the owner's own try is item 9).
    //!
    //! The live run of step 7.2 (2026-12-19, e9ef4872, the release build with media, the window on
    //! Xvfb `:77`): the challenge shows after 0.2 s with "Calculating..." and the progress bar (the
    //! speed stays "0kH/s": the page writes it after 1 s of hashing); the list (758 rows) shows after
    //! 2.75 s; a reload shows the list at once and a click on `bluez.git` opens its page, both
    //! without a new challenge; the cookies `techaro.lol-anubis-*` are `Secure` and
    //! `SameSite=None`; the console is empty. Headless: 5 of 7 first loads showed the list within
    //! 2.7 to 18 s; two loads got HTTP 502 from the server (one first load, one reload) at a time
    //! when it was slow, and 20 loads in a row afterwards (10 reloads in swb, 10 requests from
    //! Python with the same cookies) all gave the list in about 0.35 s. The cause of the 502 is not
    //! known; Chromium cannot be compared, because the site answers headless Chromium with 403.
    //!
    //! The time (step 4, ADR 0059): a mean of 1.9 s at difficulty 5 (447 kH/s per worker, 10
    //! challenges), against 105 s with SHA-256 in JavaScript (step 1); the goal is below 30 s. The
    //! two tests that measure it are ignored (they take real time and a quiet machine) and run by
    //! hand: [`IGNORED`].
    //!
    //! The tests ([`TESTS`]): `anubis_flow.rs` runs the whole flow in virtual time against a
    //! server that checks the proof of work, the challenge `id` and the cookie (the challenge solves
    //! itself with the page's own two workers, the answer goes to `pass-challenge`, the cookie lets
    //! the list through; a wrong answer is refused). It runs at difficulty 3 so that it takes
    //! seconds, and skips without the local fixtures; the two ignored tests run difficulty 5;
    //! `workers::threads::the_workers_of_the_challenge_page_post_their_progress` (both workers hash
    //! and post their progress in real time) and `workers::turns::the_challenge_page_in_virtual_time`
    //! (the page sends its answer after 6 ms of page time, 205,090 hashes, two runs equal); the
    //! outline of the progress bar follows its `border-radius` (step 7.1: 608 pixels differ from
    //! Chromium before, 119 after; a border of the same geometry: 121), tested by the display list
    //! of `outline_radii_grow_by_the_spread` and `the_outline_follows_the_border_radius`. The probe
    //! file of the outline is `outline-radius.json` (87 cases: 78 outline cases and 9
    //! baselines; shots of Chromium, no answer file; the rule is fitted to the shots, the solid
    //! cases within 0.5 px).
    //! Hostile: `outline_radius_huge_values`, `outline_radius_negative_offsets` and
    //! `outline_radius_10000_dashed_dotted` ([`HOSTILE`]).
    //!
    //! Departures: the list's rows are 0.01 px higher in swb, because Chromium rounds the padding
    //! down to 1/64 px (geometry 0.2455 of `compare --js js-git-kernel-org`, nothing visible;
    //! backlog of step 1). The outline's solid cases are within 0.5 px of Chromium's shots; the
    //! other styles differ as the same border does (four older differences of borders and
    //! outlines, in the backlog of step 7.1).
    //!
    //! What no test checks: the live server (the cookie's validity there, the two HTTP 502), the
    //! window (the run of step 7.2 was by hand), the challenge page in Chromium (the site refuses
    //! it), difficulty 5 in a test that runs by default (the default tests use 3; the ignored ones, 5), a
    //! reload and a click without a new challenge (by hand only), and the page after the cookie
    //! expires.

    use super::{Answers, Cover, Named, Probe};

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/anubis_flow.rs",
            "the_challenge_solves_itself_and_the_list_shows",
        ),
        (
            "crates/engine/tests/anubis_flow.rs",
            "the_site_refuses_a_wrong_answer",
        ),
        (
            "crates/engine/tests/workers/threads.rs",
            "the_workers_of_the_challenge_page_post_their_progress",
        ),
        (
            "crates/engine/tests/workers/turns.rs",
            "the_challenge_page_in_virtual_time",
        ),
        (
            "crates/engine/tests/page.rs",
            "the_outline_follows_the_border_radius",
        ),
        (
            "crates/paint/src/display_list/tests.rs",
            "outline_radii_grow_by_the_spread",
        ),
    ];

    /// The tests that measure the time in real time, by hand.
    pub(super) const IGNORED: &[(Named, &str)] = &[
        (
            (
                "crates/engine/tests/anubis_flow.rs",
                "the_challenge_at_difficulty_5_in_real_time",
            ),
            "real time: the proof of work of difficulty 5 on the machine's threads",
        ),
        (
            (
                "crates/engine/tests/anubis_flow.rs",
                "ten_challenges_at_difficulty_5_in_real_time",
            ),
            "real time: ten challenges for the mean of step 4 (1.9 s)",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/outline-radius.json",
        "docs/adr/0057-dedicated-workers.md",
        "docs/adr/0059-web-crypto.md",
    ];

    pub(super) use super::hostile::OUTLINE as HOSTILE;

    /// `outline-radius.json` is a probe of screenshots (`--shots-dir`): it has no answer file.
    pub(super) const PROBES: &[Probe] = &[Probe {
        files: &["tools/probes/outline-radius.json"],
        count: 87,
        answers: Answers::Tool(
            "Chromium's screenshots of `swbtools probe --shots-dir`, which the rule of the radii was fitted to; no `--with-swb` comparison of shots",
        ),
        cover: Cover::Whole(&["crates/paint/src/display_list/tests.rs"]),
    }];
}

// ----- Item 2: dedicated workers -----

mod item2_workers {
    //! Works item 2: dedicated workers behave as in Chromium on the probe cases except for listed
    //! departures: classic and module scripts; file, Blob and `data:` URLs; `importScripts`;
    //! messages with transfer; errors; `close` and `terminate`; nested workers; timers, `fetch`,
    //! `XMLHttpRequest` and Blob URLs in a worker. Verdict: **met with departures**.
    //!
    //! The files. The works list names `web-workers.json` (16 cases), `workers-modules.json` (5)
    //! and `workers-hls.json` (15), 36 cases as planned; they exist and are compared. Steps 3.1 to
    //! 3.6 made four more: `worker-global.json` (6 cases: the global's own properties, the
    //! members of the interfaces, the prototypes, behaviour, errors, the order of `close`),
    //! `workers-thread.json` (12: messages, errors, `terminate`, script responses, `data:` and Blob
    //! workers, ports), `workers-network.json` (9: `importScripts`, `fetch` and synchronous
    //! `XMLHttpRequest` in workers, redirects and cookies) and `workers-graphs.json` (13: module
    //! graphs, `import()`, nested workers). Together 76 cases; and `web-module-graph.json` got
    //! `import-call-base-cors-absolute` (94 cases). Chromium's answers: `workers.json` for the six
    //! files that `workers.rs` runs (70 cases) and `worker-global.json` for the global (12 cases,
    //! of which `worker-global-members`, `worker-own-property-names`, `worker-timers-and-microtasks`
    //! and `worker-global-scope` come from the three planned files); the module-graph case has
    //! Chromium's values in the generated `probe_net/module_graph.rs`.
    //!
    //! The tests. `workers.rs` runs the 70 cases on real threads, in real time and in virtual time
    //! (step 3.4; two runs equal), with the listed departures; a case that differs once runs again
    //! with longer sleeps. `worker_global.rs` compares the global with Chromium 148 (step 3.1:
    //! 115 of the 334 own names, equal flags, no name that Chromium lacks). The tests of the
    //! threads in `workers/threads.rs`, of the module graphs in `workers/modules.rs`, and of the
    //! network in `workers/network.rs` check what the probe cannot (ports in waiting messages, the
    //! console lines of a worker, the Blob URLs of a worker, requests that say who asks).
    //!
    //! Tool runs: step 3.3: the probe cases match with 12 listed departures; step 3.4: the probe
    //! cases in virtual time give Chromium's values with one listed departure
    //! (`worker-time-origin`), two runs are equal, and 50 runs of a page with four workers have the
    //! same log, also on a busy machine; step 3.5: 40 runs with random delays of the server give the
    //! same log; step 3.6: 30 runs of module graphs with children give equal logs. `just wpt`:
    //! `workers` 103 of Chromium's 118 (14 of the 15 are the opaque origin of `data:` workers, one
    //! is `SharedWorker`).
    //!
    //! Departures: `DEPARTURES` in `workers.rs` (50 entries in 13 cases), `VIRTUAL_DEPARTURES` (1)
    //! and the lists of `worker_global.rs`. The reasons: no WebAssembly in a worker (at the exit
    //! also no `requestAnimationFrame` and no `OffscreenCanvas`, which ADR 0167 and ADR 0183
    //! added); `terminate()` also drops the errors that wait; the errors of
    //! scripts of other origins are not muted and their rejections fire `unhandledrejection`
    //! (backlog of step 3.5); a `data:` worker has an opaque origin where Chromium gives it the
    //! owner's (backlog of steps 3.3, 3.5 and 3.6; 14 web platform tests); no JSON modules, as on
    //! pages; a depth of 16; `DOMMatrix` and `DOMRect` cannot be cloned in a message (backlog of
    //! step 3.1). Five cases wait in a loop that reads the clock and do not run in virtual time
    //! (`BUSY_WAITS`; backlog of step 3.4).
    //!
    //! What no test checks: `SharedWorker`, service workers and worklets (not in M22), a thread
    //! that the system refuses to start (backlog of step 3.3), and the order of a message from
    //! another thread against a timer that came due during a long task of the page (backlog of
    //! step 3.3).

    use super::{Answers, Cover, Named, Probe, Via};

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/workers.rs",
            "the_probe_cases_match_chromium",
        ),
        (
            "crates/engine/tests/workers.rs",
            "the_probe_cases_match_chromium_in_virtual_time",
        ),
        ("crates/engine/tests/workers.rs", "the_lists_name_cases"),
        (
            "crates/engine/tests/worker_global.rs",
            "the_own_properties_of_the_global",
        ),
        (
            "crates/engine/tests/worker_global.rs",
            "the_members_of_the_prototypes",
        ),
        (
            "crates/engine/tests/worker_global.rs",
            "the_members_of_the_interfaces",
        ),
        (
            "crates/engine/tests/worker_global.rs",
            "the_members_of_the_global_in_the_survey",
        ),
        (
            "crates/engine/tests/worker_global.rs",
            "the_behaviour_of_the_global",
        ),
        (
            "crates/engine/tests/worker_global.rs",
            "uncaught_errors_and_rejections",
        ),
        (
            "crates/engine/tests/worker_global.rs",
            "close_ends_the_tasks",
        ),
        (
            "crates/engine/tests/worker_global.rs",
            "messages_in_both_directions",
        ),
        (
            "crates/engine/tests/worker_global.rs",
            "the_owner_sees_the_end_of_a_worker",
        ),
        (
            "crates/engine/tests/worker_global.rs",
            "a_script_that_does_not_compile_gives_an_error",
        ),
        (
            "crates/engine/tests/workers/threads.rs",
            "the_console_lines_of_a_worker",
        ),
        (
            "crates/engine/tests/workers/threads.rs",
            "the_ports_in_waiting_messages_close_with_the_worker",
        ),
        (
            "crates/engine/tests/workers/threads.rs",
            "ports_travel_between_workers_while_the_page_sweeps",
        ),
        (
            "crates/engine/tests/workers/threads.rs",
            "the_blob_urls_of_a_worker_go_with_it",
        ),
        (
            "crates/engine/tests/workers/threads.rs",
            "the_request_of_a_script",
        ),
        (
            "crates/engine/tests/workers/network.rs",
            "the_requests_say_who_asks",
        ),
        (
            "crates/engine/tests/workers/network.rs",
            "the_answers_come_in_the_order_of_the_calls",
        ),
        (
            "crates/engine/tests/workers/modules.rs",
            "the_network_does_not_decide_the_order_of_modules",
        ),
        (
            "crates/engine/tests/workers/modules.rs",
            "the_requests_of_modules_say_who_asks",
        ),
        (
            "crates/engine/tests/workers/turns.rs",
            "fifty_runs_of_four_workers_give_the_same_log",
        ),
        (
            "crates/engine/tests/workers/turns.rs",
            "the_order_of_the_constructors_decides",
        ),
        (
            "crates/engine/tests/probe_net.rs",
            "module_graph_probe_cases_match_chromium",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "crates/engine/tests/data/workers.json",
        "crates/engine/tests/data/worker-global.json",
        "docs/adr/0057-dedicated-workers.md",
    ];

    pub(super) const PROBES: &[Probe] = &[
        Probe {
            files: &[
                "tools/probes/web-workers.json",
                "tools/probes/workers-modules.json",
                "tools/probes/workers-hls.json",
            ],
            count: 36,
            answers: Answers::Rows("crates/engine/tests/data/workers.json"),
            cover: Cover::Whole(&["crates/engine/tests/workers.rs"]),
        },
        Probe {
            files: &["tools/probes/workers-thread.json"],
            count: 12,
            answers: Answers::Rows("crates/engine/tests/data/workers.json"),
            cover: Cover::Whole(&["crates/engine/tests/workers.rs"]),
        },
        Probe {
            files: &["tools/probes/workers-network.json"],
            count: 9,
            answers: Answers::Rows("crates/engine/tests/data/workers.json"),
            cover: Cover::Whole(&["crates/engine/tests/workers.rs"]),
        },
        Probe {
            files: &["tools/probes/workers-graphs.json"],
            count: 13,
            answers: Answers::Rows("crates/engine/tests/data/workers.json"),
            cover: Cover::Whole(&["crates/engine/tests/workers.rs"]),
        },
        Probe {
            files: &["tools/probes/worker-global.json"],
            count: 6,
            answers: Answers::Rows("crates/engine/tests/data/worker-global.json"),
            cover: Cover::Whole(&["crates/engine/tests/worker_global.rs"]),
        },
    ];

    /// `web-module-graph.json` has 94 cases; M22 added one, for the base URL of `import()` in a
    /// classic script of another origin (step 3.6). The file is item 2's only in this case.
    pub(super) const MODULE_GRAPH_CASE: &str = "import-call-base-cors-absolute";

    /// The cases of `web-module-graph.json` that M22 added: they have no `Answers::Rows` file; the
    /// generated table of the module-graph cases has Chromium's values.
    pub(super) const MODULE_GRAPH: Probe = Probe {
        files: &[],
        count: 1,
        answers: Answers::Table("crates/engine/tests/probe_net/module_graph.rs"),
        cover: Cover::Each(&[(
            MODULE_GRAPH_CASE,
            Via::Tests(&[(
                "crates/engine/tests/probe_net.rs",
                "module_graph_probe_cases_match_chromium",
            )]),
        )]),
    };
}

// ----- Item 3: limits and turns -----

mod item3_limits {
    //! Works item 3: workers have their own time limits: a long task of a worker does not end at 5 s
    //! and does not stop the page, which stays responsive; `terminate()`, a navigation and the end
    //! of the page stop the thread; the number of workers and their memory are limited. Verdict:
    //! **met**.
    //!
    //! The tests ([`TESTS`]) are in `crates/engine/tests/workers/*.rs`:
    //!
    //! - `threads.rs`: `a_task_of_a_worker_has_no_time_limit`; `an_endless_worker_ends_with_terminate`,
    //!   `no_script_survives_terminate`, `terminate_while_the_script_loads`, `close_ends_the_thread_after_the_task`;
    //!   the end of a document and of the page (`the_end_of_a_document_ends_its_workers`,
    //!   `the_end_of_the_scripts_of_a_page_ends_its_workers`, `no_thread_is_left_after_the_end_of_a_page`); the page is idle
    //!   when its workers are; a worker without an object ends when it is idle.
    //! - `limits.rs` (the numbers of ADR 0057 section 9): 128 threads and 1,024 waiting, the page
    //!   answers input while 128 workers run, a loop of start and terminate stays within the limit, a
    //!   worker at the heap limit ends alone, the timers of all workers share a limit, workers do
    //!   not take the places of the page at the network, the scripts of waiting workers have a
    //!   budget, at most 32,768 `Worker` objects, and the script of a worker counts in the share of
    //!   the heaps.
    //! - `turns.rs` (virtual time, step 3.4): each state of `terminate`, the end of a document and
    //!   of the page, the limits that end workers, endless workers beside the page, a silent
    //!   server that stops the clock and not the page.
    //! - `network.rs` (step 3.5): `terminate` in each state of a request, 128 workers in
    //!   synchronous requests do not stop the page, an endless worker does not stop the answers,
    //!   huge answers fail, imported scripts have limits.
    //! - `modules.rs` (step 3.6): `terminate` of the root of a tree in each state of its loads, the
    //!   depth limit, a worker that starts itself without end stops, a tree past the threads
    //!   waits and ends with its root.
    //!
    //! Tool runs: step 3.3: 128 endless workers do not slow the page's timers; step 3.4: 50 runs of
    //! a page with four workers have the same log. The 29 hostile cases of [`HOSTILE`] check the
    //! limits in real time and in virtual time: 128 endless workers, 2,000 made and never or at
    //! once terminated, message floods, large messages at the same time, 64 workers that fill
    //! their heaps, large scripts of one Blob, ports in a circle, timer floods, workers that resist
    //! `terminate()`, a frame whose workers wait for a silent server, 100,000 `fetch()` calls in
    //! one worker, workers that import themselves, huge answers, module chains and fans of 10,000,
    //! redirect chains, trees past the limits, workers that start themselves without end, and the
    //! `osm_gaps.py` case of 10,000 `new Worker` objects. The set runs the limits in real time, so
    //! it needs a quiet machine: cases of 4 to 5 s are `inactive` beside another program with 8 or
    //! more busy cores (backlog of step 3.5).
    //!
    //! Departures: the heap share (ADR 0057 section 9): a large worker heap near the end of the
    //! shared 512 MiB can end a small worker at its next collection, and what a worker adds in an
    //! endless task counts only after the task, so 128 workers that start one after the other can
    //! pass the total (at most about 2.8 GiB by calculation; backlog of step 3.3).
    //!
    //! What no test checks: the 2.8 GiB case by calculation, a thread that the system refuses to
    //! start, and Chromium's own limits (the limits are swb's, ADR 0057 section 9).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/workers/threads.rs",
            "a_task_of_a_worker_has_no_time_limit",
        ),
        (
            "crates/engine/tests/workers/threads.rs",
            "an_endless_worker_ends_with_terminate",
        ),
        (
            "crates/engine/tests/workers/threads.rs",
            "no_script_survives_terminate",
        ),
        (
            "crates/engine/tests/workers/threads.rs",
            "terminate_while_the_script_loads",
        ),
        (
            "crates/engine/tests/workers/threads.rs",
            "close_ends_the_thread_after_the_task",
        ),
        (
            "crates/engine/tests/workers/threads.rs",
            "the_end_of_a_document_ends_its_workers",
        ),
        (
            "crates/engine/tests/workers/threads.rs",
            "the_end_of_the_scripts_of_a_page_ends_its_workers",
        ),
        (
            "crates/engine/tests/workers/threads.rs",
            "no_thread_is_left_after_the_end_of_a_page",
        ),
        (
            "crates/engine/tests/workers/threads.rs",
            "the_page_is_idle_when_its_workers_are",
        ),
        (
            "crates/engine/tests/workers/threads.rs",
            "a_worker_without_an_object_ends_when_it_is_idle",
        ),
        (
            "crates/engine/tests/workers/limits.rs",
            "the_threads_and_the_queue_have_limits",
        ),
        (
            "crates/engine/tests/workers/limits.rs",
            "the_page_answers_input_while_128_workers_run",
        ),
        (
            "crates/engine/tests/workers/limits.rs",
            "a_loop_of_start_and_terminate_stays_within_the_limit",
        ),
        (
            "crates/engine/tests/workers/limits.rs",
            "a_worker_at_the_heap_limit_ends_alone",
        ),
        (
            "crates/engine/tests/workers/limits.rs",
            "the_timers_of_all_workers_share_a_limit",
        ),
        (
            "crates/engine/tests/workers/limits.rs",
            "workers_do_not_take_the_places_of_the_page_at_the_network",
        ),
        (
            "crates/engine/tests/workers/limits.rs",
            "the_scripts_of_waiting_workers_have_a_budget",
        ),
        (
            "crates/engine/tests/workers/limits.rs",
            "a_page_has_at_most_32768_worker_objects",
        ),
        (
            "crates/engine/tests/workers/limits.rs",
            "the_script_of_a_worker_counts_in_the_share_of_the_heaps",
        ),
        (
            "crates/engine/tests/workers/turns.rs",
            "terminate_in_each_state",
        ),
        (
            "crates/engine/tests/workers/turns.rs",
            "the_end_of_a_document_and_of_the_page_in_each_state",
        ),
        (
            "crates/engine/tests/workers/turns.rs",
            "the_limits_end_workers",
        ),
        (
            "crates/engine/tests/workers/turns.rs",
            "the_page_goes_on_beside_endless_workers",
        ),
        (
            "crates/engine/tests/workers/turns.rs",
            "a_silent_server_stops_the_clock_and_not_the_page",
        ),
        (
            "crates/engine/tests/workers/network.rs",
            "terminate_in_each_state_of_a_request",
        ),
        (
            "crates/engine/tests/workers/network.rs",
            "synchronous_requests_of_128_workers_do_not_stop_the_page",
        ),
        (
            "crates/engine/tests/workers/network.rs",
            "an_endless_worker_does_not_stop_the_answers",
        ),
        (
            "crates/engine/tests/workers/network.rs",
            "a_huge_answer_fails",
        ),
        (
            "crates/engine/tests/workers/network.rs",
            "imported_scripts_have_limits",
        ),
        (
            "crates/engine/tests/workers/modules.rs",
            "terminate_the_root_of_a_tree_in_each_state_of_its_loads",
        ),
        (
            "crates/engine/tests/workers/modules.rs",
            "workers_in_workers_have_a_depth_limit",
        ),
        (
            "crates/engine/tests/workers/modules.rs",
            "a_worker_that_starts_itself_without_end_stops",
        ),
        (
            "crates/engine/tests/workers/modules.rs",
            "a_tree_past_the_threads_waits_and_ends_with_its_root",
        ),
    ];

    pub(super) const FILES: &[&str] = &["docs/adr/0057-dedicated-workers.md"];

    pub(super) use super::hostile::WORKERS as HOSTILE;
}

// ----- Item 4: isSecureContext and crypto.subtle -----

mod item4_crypto {
    //! Works item 4: `isSecureContext` in pages and workers, and `crypto.subtle` with the calls that
    //! the pages in the tests use: `digest` (SHA-1, SHA-256, SHA-384, SHA-512); `importKey('raw')`
    //! for HMAC, AES-CTR and AES-CBC; HMAC `sign` and `verify`; AES-CTR and AES-CBC `encrypt` and
    //! `decrypt`; also AES-GCM (the owner, 2026-12-16); the published test vectors pass. RSA
    //! `verify` was not needed (BBC makes no call). Verdict: **met with departures**.
    //!
    //! The probe files. `web-crypto-subtle.json` (8 cases: `shape`, `digest`, `import`,
    //! `sign-verify`, `aes`, `order`, `big`, `departures`; 232 queries, three equal runs in Chromium
    //! 148): Chromium's values are the generated table `crypto_subtle/cases.rs`, and
    //! `crypto_subtle.rs` runs it with and without the GC stress mode. `web-secure-context.json`
    //! (1 case, `secure-context-localhost`, three equal runs; `swbtools probe --with-swb` agrees):
    //! the tool compares it; the test `secure_context.rs` covers the same ground with Chromium's
    //! `R` of three replayed sites (`data/secure-context.json`, `data/secure-context-sites.json`):
    //! 14 kinds of document and worker (a child of each scheme and a grandchild, `about:blank`,
    //! `data:`, `srcdoc`, `blob:`, a sandboxed `https:` frame, workers from a Blob, a `data:` URL and
    //! a file, a worker that makes a worker) at `http://insecure.test/`, `https://secure.test/`
    //! and `http://localhost:8000/`.
    //!
    //! The test vectors ([`TESTS`], the unit tests of `crates/web/src/subtle/primitives.rs`):
    //! the SHA examples of FIPS 180-4, the HMAC test cases of RFC 4231, AES-CBC of NIST SP 800-38A
    //! F.2, AES-CTR of F.5, AES-GCM of the GCM specification; and Chromium's answers for the inputs
    //! of `subtle/vectors.rs` (made with the probe case `vectors`; the digests and the HMACs
    //! agree with Python's `hashlib` and `hmac`) at the block edges, for each hash and key length,
    //! counters that wrap and each IV and tag length of GCM. Limits: `crypto_subtle_limits.rs`
    //! (a loop of digests of big buffers ends at the time limit; a result that cannot fit the heap
    //! fails before the work; calls that nobody keeps are collected). Hostile: 8 cases of
    //! [`HOSTILE`] (the largest buffers in a loop, an encryption too big for the heap, 100,000
    //! digests kept, 100,000 `importKey` calls, endless calls that never yield, a worker that
    //! hashes without end, `terminate()` in a digest of 256 MiB, huge parameters of GCM).
    //!
    //! Tool runs: step 4: `just wpt crypto` 1,572 of 3,022 tests pass (0 before; Chromium
    //! 1,606); the challenge of git.kernel.org takes 1.9 s on average at difficulty 5 (item 1);
    //! Ars Technica's AWS WAF script uses `importKey` and `encrypt` of AES-GCM (its interaction
    //! test passes).
    //!
    //! Departures: 13 listed (`SWB_VALUES` in `crypto_subtle.rs`): no `generateKey`, `exportKey`,
    //! JWK, PBKDF2, HKDF, AES-KW or Ed25519 keys (the backlog of step 4: each of `generateKey` and
    //! `exportKey` for AES and HMAC is small); a key of a kind that swb lacks does not match.
    //! Chromium settles the promises of `crypto.subtle` when the call returns, also for 64 MiB, and
    //! swb does the same (not a departure; the standard says a task). The 1,606 of Chromium against
    //! swb's 1,572 are the tests of keys that swb lacks. Not in M22: RSA, elliptic curves, key
    //! derivation.
    //!
    //! What no test checks: hls.js with an encrypted stream (it takes the `crypto.subtle` path
    //! since step 4; no fixture covers it), a window that a navigation reuses (it keeps its flag;
    //! backlog of step 4), a frame from a `blob:` URL (swb loads none), mixed content (an `http:`
    //! frame in an `https:` page loads in swb, Chromium blocks it), and the clipboard (no
    //! `ClipboardItem`).

    use super::{Answers, Cover, Named, Probe, Via};

    pub(super) const TESTS: &[Named] = &[
        ("crates/web/tests/crypto_subtle.rs", "probe_cases"),
        (
            "crates/web/tests/crypto_subtle_limits.rs",
            "a_loop_of_digests_of_big_buffers_ends_at_the_time_limit",
        ),
        (
            "crates/web/tests/crypto_subtle_limits.rs",
            "a_result_that_cannot_fit_the_heap_fails_before_the_work",
        ),
        (
            "crates/web/tests/crypto_subtle_limits.rs",
            "calls_that_nobody_keeps_are_collected",
        ),
        ("crates/web/tests/crypto_encoding.rs", "probe_cases"),
        (
            "crates/web/src/subtle/primitives.rs",
            "sha_of_the_examples_of_fips_180_4",
        ),
        (
            "crates/web/src/subtle/primitives.rs",
            "digests_match_chromium_at_the_block_edges",
        ),
        (
            "crates/web/src/subtle/primitives.rs",
            "hmac_of_the_test_cases_of_rfc_4231",
        ),
        (
            "crates/web/src/subtle/primitives.rs",
            "hmac_matches_chromium_for_each_hash_and_key_length",
        ),
        (
            "crates/web/src/subtle/primitives.rs",
            "aes_cbc_of_sp_800_38a_f_2",
        ),
        (
            "crates/web/src/subtle/primitives.rs",
            "aes_cbc_matches_chromium_and_rejects_bad_padding",
        ),
        (
            "crates/web/src/subtle/primitives.rs",
            "aes_ctr_of_sp_800_38a_f_5",
        ),
        (
            "crates/web/src/subtle/primitives.rs",
            "aes_ctr_matches_chromium_with_counters_that_wrap",
        ),
        (
            "crates/web/src/subtle/primitives.rs",
            "aes_ctr_refuses_more_blocks_than_the_counter_has",
        ),
        (
            "crates/web/src/subtle/primitives.rs",
            "aes_gcm_of_the_gcm_specification",
        ),
        (
            "crates/web/src/subtle/primitives.rs",
            "aes_gcm_matches_chromium_for_each_iv_and_tag_length",
        ),
        (
            "crates/web/src/subtle/primitives.rs",
            "aes_gcm_refuses_a_changed_message_a_changed_tag_and_short_data",
        ),
        (
            "crates/web/src/subtle/primitives.rs",
            "big_inputs_cross_the_slices",
        ),
        (
            "crates/engine/tests/secure_context.rs",
            "frames_and_workers_have_chromiums_secure_context",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "crates/web/tests/crypto_subtle/cases.rs",
        "crates/web/src/subtle/vectors.rs",
        "crates/engine/tests/data/secure-context.json",
        "crates/engine/tests/data/secure-context-sites.json",
        "docs/adr/0059-web-crypto.md",
    ];

    pub(super) const PROBES: &[Probe] = &[
        Probe {
            files: &["tools/probes/web-crypto-subtle.json"],
            count: 8,
            answers: Answers::Table("crates/web/tests/crypto_subtle/cases.rs"),
            cover: Cover::Whole(&["crates/web/tests/crypto_subtle.rs"]),
        },
        Probe {
            files: &["tools/probes/web-secure-context.json"],
            count: 1,
            answers: Answers::Tool(
                "three equal runs in Chromium 148; `probe --with-swb` agrees; the committed answers of the test are Chromium's `R` of the three replayed sites",
            ),
            cover: Cover::Each(&[(
                "secure-context-localhost",
                Via::Tests(&[(
                    "crates/engine/tests/secure_context.rs",
                    "frames_and_workers_have_chromiums_secure_context",
                )]),
            )]),
        },
    ];

    pub(super) use super::hostile::CRYPTO as HOSTILE;
}

// ----- Item 5: streams and bodies -----

mod item5_streams {
    //! Works item 5: `ReadableStream`, `WritableStream`, `TransformStream`, `pipeTo`, `pipeThrough`,
    //! `tee`, async iteration, the queuing strategies, `TextDecoderStream` and `TextEncoderStream`;
    //! `body` of `Request` and `Response`, and `Blob.stream()`; the chosen subset of the web
    //! platform tests has a score that must not drop. Verdict: **met with departures**.
    //!
    //! The probe files (Chromium 148, three equal runs; the answers are
    //! `crates/engine/tests/data/streams-*.json`): `streams-readable.json` (10 cases: shapes, errors,
    //! the order of reads, cancels, tees and iteration against microtasks, timers and messages,
    //! thenables, strategies, a reader in a worker), `streams-writable.json` (19: the writer, the
    //! transforms, the pipes and their order of jobs, signals, the text streams, a pipe in a
    //! worker) and `streams-bodies.json` (18: the chunks of a `Response` and of a Blob, which
    //! bodies are `null`, `bodyUsed` and `locked`, `clone()`, the order of a read against other
    //! tasks, requests with a stream as their body). `engine/tests/streams.rs` compares all 47
    //! cases in virtual time; `web/tests/streams.rs` runs them again in the GC stress mode and
    //! checks what the collector must keep (a pending read, a pending pipe, a text read) and
    //! what it must free (dropped streams, writables, transforms, pipes and bodies).
    //!
    //! The ratchet of the web platform tests, `tools/wpt/scores.json` (`just wpt`; the subset is
    //! `tools/wpt/subset.json`; each `.any.js` file runs in a page and in a worker): 4,634 tests
    //! pass at 96fe4c66 (437 at the start of M22; Chromium 4,607). Per set: `streams` 1,712
    //! (Chromium 1,638; 54 files), `bodies` 1,247 (Chromium 1,245; `FileAPI/blob` 546,
    //! `fetch/api/response` 419, `encoding/streams` 228, `fetch/api/body` 54), `crypto` 1,572
    //! (Chromium 1,606) and `workers` 103 (Chromium 118). The guard
    //! [`super::guards::the_wpt_ratchet_is_at_least_the_numbers_of_96fe4c66`] reads the file.
    //!
    //! Hostile: 23 cases of [`HOSTILE`] (endless queues and pulls, 10,000 nested tees, a `size`
    //! that enqueues, an endless iteration stopped, 100,000 dropped streams, pipes into a stalled
    //! sink, a transform piped into itself, 10,000 chained `pipeThrough` and signals, the text
    //! streams fed without end, `text()` of an endless stream and of a long queue, 20,000 bodies
    //! that nobody reads, a body cloned in a loop, the largest Blob as a stream).
    //!
    //! Departures: the table `DEPARTURES` in `streams.rs` has 21 entries (steps 5.1 to 5.3): no
    //! byte streams (the BYOB reader, the byte stream controller; the pages that ask for `byob`
    //! take the normal reader), no `CompressionStream`, a `ReadableStream` as the body of a
    //! `Request` or of `fetch()` is a `TypeError` (ADR 0058 section 1; axios tests for it inside
    //! `try`), the order in which the members of `QueuingStrategy`, `UnderlyingSink` and
    //! `Transformer` are read, `type` is an enumeration, and a transformer has no `cancel` (as in
    //! Chromium 148). Backlog: `Blob.text()` and its siblings settle at once, Chromium takes two
    //! tasks; each clone of a body counts the whole shared vector in the heap; the null body
    //! statuses give an empty body with a stream, as Chromium 148 (the standard says `null`).
    //!
    //! What no test checks: the `SharedArrayBuffer` tests of `encoding/streams/decode-utf8.any.js`
    //! (swb has none), `ReadableStream.from` and transferable streams (not in the subset;
    //! Chromium 148 has no `from`), streams in `postMessage`, and the BYOB readers and
    //! `Blob-constructor` that the remaining gaps of `bodies` are.

    use super::{Answers, Cover, Named, Probe};

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/streams.rs",
            "the_probe_cases_match_chromium",
        ),
        (
            "crates/engine/tests/streams.rs",
            "the_departures_name_cases",
        ),
        (
            "crates/web/tests/streams.rs",
            "the_probe_cases_give_the_same_answers_in_the_gc_stress_mode",
        ),
        (
            "crates/web/tests/streams.rs",
            "dropped_streams_are_collected",
        ),
        (
            "crates/web/tests/streams.rs",
            "a_pending_read_keeps_what_it_needs",
        ),
        (
            "crates/web/tests/streams.rs",
            "a_call_after_a_close_with_a_pending_next_ends_the_iteration",
        ),
        (
            "crates/web/tests/streams.rs",
            "a_queue_counts_in_the_heap_as_it_grows",
        ),
        (
            "crates/web/tests/streams.rs",
            "nested_tees_do_not_grow_the_stack",
        ),
        (
            "crates/web/tests/streams.rs",
            "dropped_writables_transforms_and_pipes_are_collected",
        ),
        (
            "crates/web/tests/streams.rs",
            "a_pending_pipe_keeps_both_streams",
        ),
        (
            "crates/web/tests/streams.rs",
            "a_pipe_finalizes_after_its_action_when_a_chunk_waits",
        ),
        (
            "crates/web/tests/streams.rs",
            "a_transform_queue_counts_in_the_heap_as_it_grows",
        ),
        (
            "crates/web/tests/streams.rs",
            "pipe_chains_do_not_grow_the_stack",
        ),
        (
            "crates/web/tests/streams.rs",
            "a_text_read_keeps_what_it_needs",
        ),
        (
            "crates/web/tests/streams.rs",
            "dropped_bodies_are_collected",
        ),
        (
            "crates/web/tests/streams.rs",
            "page_callbacks_during_a_read",
        ),
        (
            "crates/web/tests/streams.rs",
            "a_detached_chunk_fails_the_read",
        ),
        (
            "crates/web/tests/streams.rs",
            "a_chunk_that_cannot_be_cloned_errors_both_branches_of_a_clone",
        ),
        (
            "crates/web/tests/documents.rs",
            "a_retired_document_drops_the_bodies_that_it_shows",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/wpt/scores.json",
        "tools/wpt/subset.json",
        "crates/engine/tests/data/streams-readable.json",
        "crates/engine/tests/data/streams-writable.json",
        "crates/engine/tests/data/streams-bodies.json",
        "docs/adr/0058-streams-and-bodies.md",
    ];

    pub(super) const PROBES: &[Probe] = &[
        Probe {
            files: &["tools/probes/streams-readable.json"],
            count: 10,
            answers: Answers::Rows("crates/engine/tests/data/streams-readable.json"),
            cover: Cover::Whole(&[
                "crates/engine/tests/streams.rs",
                "crates/web/tests/streams.rs",
            ]),
        },
        Probe {
            files: &["tools/probes/streams-writable.json"],
            count: 19,
            answers: Answers::Rows("crates/engine/tests/data/streams-writable.json"),
            cover: Cover::Whole(&[
                "crates/engine/tests/streams.rs",
                "crates/web/tests/streams.rs",
            ]),
        },
        Probe {
            files: &["tools/probes/streams-bodies.json"],
            count: 18,
            answers: Answers::Rows("crates/engine/tests/data/streams-bodies.json"),
            cover: Cover::Whole(&[
                "crates/engine/tests/streams.rs",
                "crates/web/tests/streams.rs",
            ]),
        },
    ];

    pub(super) use super::hostile::STREAMS as HOSTILE;

    /// The numbers of the ratchet at 96fe4c66 (read from `tools/wpt/scores.json`, step 7.3):
    /// the sum of the `window` and `worker` scores of the files under each prefix, and the total.
    pub(super) const RATCHET: &[(&str, usize)] = &[
        ("streams/", 1712),
        ("WebCryptoAPI/", 1572),
        ("encoding/", 228),
        ("FileAPI/", 546),
        ("fetch/api/body/", 54),
        ("fetch/api/response/", 419),
        ("workers/", 103),
    ];
    /// The sum of all files.
    pub(super) const RATCHET_TOTAL: usize = 4634;
}

// ----- Item 6: fetch streams -----

mod item6_fetch {
    //! Works item 6: `fetch()` streams: a page reads the first part of a response before its end;
    //! `cancel()` and an abort stop the download; a lost connection fails the stream; a page that
    //! reads slowly does not fill the memory. Verdict: **met with departures**.
    //!
    //! The probe file `fetch-bodies.json` (6 cases, three equal runs in Chromium 148:
    //! `network-steps`, `broken-body`, `abort-states`, `null-body-statuses`, `text-without-response`,
    //! `empty-coded-body`) needs a server that sends a body in steps and breaks connections; its
    //! answers are in `crates/engine/tests/data/fetch-bodies.json` (21 values). No test reads them:
    //! the virtual-time runner cannot send a body in steps, so `swbtools probe --with-swb` compares
    //! the file (the same 21 values), and `fetch_network.rs` checks the values by hand against a
    //! local server (`swb_net::test_server`) in real time. The covering tests are in the table of
    //! the probe: three cases have a network test, `empty-coded-body` the unit test of the decoder,
    //! and the two that have only the tool say so.
    //!
    //! The tests ([`TESTS`]): `fetch_network.rs` (12): the first part is read before the end (a
    //! server that stalls after 64 KiB; also in a dedicated worker); `cancel()`, an abort of an
    //! unread body, an abort during a read and the collection of a dropped response close the
    //! connection (the server's count of live connections); a lost connection errors the stream
    //! (`TypeError: network error`; `text()`: `Failed to fetch`); back pressure (a page that does
    //! not read holds the sender back); 40 endless bodies in stream mode do not keep a small
    //! `fetch()` from its answer; `text()` of an endless body stops at the budget; unread bodies
    //! of 10 MiB do not fill the budget; trickling streams do not hold the places and give them
    //! back when cancelled; one reused `AbortSignal` keeps no response alive; an abort still errors
    //! the bodies that the page holds. The unit tests of `crates/net/src/incoming.rs` (7: readers
    //! with their own positions, the budget, one wake-up, the wait for room, a cancel during the
    //! wait, a staged body, the stream hook) and of `loader.rs` (stream mode frees the place of the
    //! worker; past 32 a body stays in collect mode; a panic in a read fails the body; every cancel
    //! call is counted), `decode.rs` (an empty body with a coding is a clean end), and
    //! `documents.rs` (a retired document drops the bodies that it shows; item 5's list).
    //!
    //! Tool runs: step 6: 1,000 small `fetch()` and `text()` calls take 15 % less time, the first
    //! byte of a 32 MiB body comes after 0.5 ms instead of 25 ms, and the peak memory of that run is
    //! 97 MiB instead of 185 MiB; `just wpt` is unchanged (4,634). Hostile: 5 cases of
    //! [`HOSTILE`] (an endless body that nobody reads, 100 endless bodies read slowly, 3,000 unread
    //! bodies kept, an endless body cloned 10,000 times while it arrives, `text()` of an endless
    //! body).
    //!
    //! Departures (backlog of step 6): in virtual time a body arrives whole and shows 64 KiB per
    //! task, and a response whose connection breaks in the body fails `fetch()` (Chromium resolves
    //! it and fails the body); a body from the network has no idle time limit, so a server that
    //! stalls holds one of the 8 places of the API pool for an unread body; the memory of the decoders
    //! and of the threads of streaming bodies is outside the document's budget (`fetch-endless-slow-readers`
    //! reaches about 1 GB resident for a budget of 256 MiB); the stream of a body whose
    //! `Response` the page dropped errors at its next read, not at the abort; `stream_decoder` is made
    //! for an opaque response too.
    //!
    //! What no test checks: Chromium's rows of `null-body-statuses` and `text-without-response`
    //! (the tool only), an idle limit of the transport, and a response whose `Content-Length`
    //! lies in virtual time.

    use super::{Answers, Cover, Named, Probe, Via};

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/fetch_network.rs",
            "the_first_part_is_read_before_the_end",
        ),
        (
            "crates/engine/tests/fetch_network.rs",
            "a_cancel_and_an_abort_stop_the_download",
        ),
        (
            "crates/engine/tests/fetch_network.rs",
            "a_lost_connection_fails_the_body",
        ),
        (
            "crates/engine/tests/fetch_network.rs",
            "a_page_that_does_not_read_holds_the_sender_back",
        ),
        (
            "crates/engine/tests/fetch_network.rs",
            "bodies_past_the_limits_do_not_hold_the_places",
        ),
        (
            "crates/engine/tests/fetch_network.rs",
            "an_endless_body_read_by_text_stops_at_the_budget",
        ),
        (
            "crates/engine/tests/fetch_network.rs",
            "a_full_budget_collects_the_bodies_that_no_script_reaches",
        ),
        (
            "crates/engine/tests/fetch_network.rs",
            "a_part_that_does_not_fit_asks_for_a_collection",
        ),
        (
            "crates/engine/tests/fetch_network.rs",
            "trickling_streams_do_not_hold_the_places",
        ),
        (
            "crates/engine/tests/fetch_network.rs",
            "cancelled_trickling_streams_give_back_their_places",
        ),
        (
            "crates/engine/tests/fetch_network.rs",
            "a_shared_signal_keeps_no_response_alive",
        ),
        (
            "crates/engine/tests/fetch_network.rs",
            "an_abort_still_errors_the_bodies_that_the_page_holds",
        ),
        (
            "crates/net/src/incoming.rs",
            "readers_have_their_own_positions_and_parts_go_when_all_passed",
        ),
        (
            "crates/net/src/incoming.rs",
            "a_part_past_the_budget_fails_the_body_and_frees_its_bytes",
        ),
        (
            "crates/net/src/incoming.rs",
            "one_wake_up_until_the_runtime_looks",
        ),
        (
            "crates/net/src/incoming.rs",
            "the_thread_waits_in_stream_mode_until_half_was_taken",
        ),
        (
            "crates/net/src/incoming.rs",
            "a_cancel_wakes_the_thread_and_runs_the_hook_once",
        ),
        (
            "crates/net/src/incoming.rs",
            "stream_mode_runs_the_stream_hook_and_a_refusal_pins_the_body",
        ),
        (
            "crates/net/src/incoming.rs",
            "a_staged_body_shows_its_parts_one_by_one",
        ),
        (
            "crates/net/src/loader/tests.rs",
            "stream_mode_frees_the_place_while_the_worker_blocks",
        ),
        (
            "crates/net/src/loader/tests.rs",
            "past_the_limit_a_body_stays_in_collect_mode",
        ),
        (
            "crates/net/src/loader/tests.rs",
            "a_panic_in_a_body_read_fails_the_body",
        ),
        (
            "crates/net/src/loader/tests.rs",
            "every_cancel_call_is_counted",
        ),
        (
            "crates/net/src/network/decode.rs",
            "an_empty_streamed_body_is_a_clean_end_for_every_coding",
        ),
    ];

    pub(super) const FILES: &[&str] = &["crates/engine/tests/data/fetch-bodies.json"];

    pub(super) const PROBES: &[Probe] = &[Probe {
        files: &["tools/probes/fetch-bodies.json"],
        count: 6,
        answers: Answers::Rows("crates/engine/tests/data/fetch-bodies.json"),
        cover: Cover::Each(&[
            (
                "network-steps",
                Via::Tests(&[(
                    "crates/engine/tests/fetch_network.rs",
                    "the_first_part_is_read_before_the_end",
                )]),
            ),
            (
                "broken-body",
                Via::Tests(&[(
                    "crates/engine/tests/fetch_network.rs",
                    "a_lost_connection_fails_the_body",
                )]),
            ),
            (
                "abort-states",
                Via::Tests(&[
                    (
                        "crates/engine/tests/fetch_network.rs",
                        "a_cancel_and_an_abort_stop_the_download",
                    ),
                    (
                        "crates/engine/tests/fetch_network.rs",
                        "an_abort_still_errors_the_bodies_that_the_page_holds",
                    ),
                ]),
            ),
            (
                "null-body-statuses",
                Via::Gap(
                    "tool: `probe --with-swb` compares it; the null body statuses are the unit test `reason_phrases_and_null_body_statuses` and the `null-bodies` case of `streams-bodies.json`",
                ),
            ),
            (
                "text-without-response",
                Via::Gap("tool: `probe --with-swb` compares it; no network test"),
            ),
            (
                "empty-coded-body",
                Via::Tests(&[(
                    "crates/net/src/network/decode.rs",
                    "an_empty_streamed_body_is_a_clean_end_for_every_coding",
                )]),
            ),
        ]),
    }];

    pub(super) use super::hostile::BODIES as HOSTILE;
}

// ----- Item 7: the other targets -----

mod item7_targets {
    //! Works item 7: the other targets keep their scores with JavaScript on and off, and their
    //! interaction tests pass with the new APIs present. Verdict: **met**.
    //!
    //! The runs of step 7.3 (release builds, each tree with its own target directory; `just
    //! compare` for JavaScript off, `swbtools compare --js --all` for JavaScript on; the second
    //! run measures the end of M21, 00fe611c, in a second tree):
    //!
    //! - JavaScript off (`just compare`, 13 fixtures; geometry, size, relative, pixels, missing,
    //!   extra): every fixture equals 00fe611c's in all values. Pixels: `ars-technica` 0.9992,
    //!   `bbc` 0.9987, `craigslist-posting` 0.9995, `github-swb` 0.9992, `hacker-news` 0.9988,
    //!   `osm-zagreb` 0.9993, `senko-clock` 0.9999, `senko-net` 0.9990, `senko-rts` 0.9997,
    //!   `super-on-and-off-road` 1.0000, `videojs` 0.9999, `wikipedia-web-browser` 0.9949 (geometry
    //!   0.9978), `youtube-watch` 0.9951; the others have geometry 1.0000, no box missing or extra.
    //!   `fixtures/scores.json` does not change: `compare --all --update-scores` writes the same
    //!   file, so none is committed. No difference, so none to explain.
    //! - JavaScript on (`swbtools compare --js --all`, 17 fixtures with a Chromium reference in
    //!   `out/js-reference`; `git-kernel-org-challenge` has none, the site refuses headless
    //!   Chromium): 14 fixtures equal 00fe611c's in all values. `js-git-kernel-org` (the list)
    //!   is geometry 0.2455, size 0.9994, relative 0.9413, pixels 0.9824 at both commits: the
    //!   rounding of the table rows' padding (backlog of step 1). `js-videojs` and
    //!   `js-videojs-player` (no media in this build) 0.9300 and 0.8847 / 0.9322 at both;
    //!   `js-craigslist-search` (four scripts that its fixture lacks), `js-youtube-watch` (the
    //!   player, M21) and `js-onefm-chilloutlounge` equal too.
    //! - Three fixtures differ between the two full runs and are known noise (backlog of step 3.4
    //!   for the order of tasks under load; the A/B `uid` of Ars Technica). Each ran 7 times at
    //!   each commit (the full run, three reruns, three quiet reruns) and shows the same spread at
    //!   both: `js-ars-technica` pixels 0.9980 or 0.9990 and one extra element or none; `js-senko-rts`
    //!   pixels 0.9966 to 0.9991, or 0.75 (00fe611c: 0.7498, 0.7503, 0.7529, 0.7552 and 0.9971 to
    //!   0.9990; 96fe4c66: 0.7563 and 0.9966 to 0.9991); `js-super-on-and-off-road` pixels 0.9845
    //!   to 0.9862 at 00fe611c and 0.9851 to 0.9868 at 96fe4c66. Three more runs of 96fe4c66, not
    //!   among the 7, ran while a compile used all cores and were lower (rts 0.8727 with geometry
    //!   0.72, the road game 0.2141 and 0.5145); the ranges above leave them out. No regression.
    //!
    //! The interaction tests of the targets run in `just check` and are in [`FILES`]: `ars_technica.rs`,
    //! `bbc.rs`, `craigslist_posting.rs`, `github_swb.rs`, `hacker_news.rs`, `osm_gaps.rs`,
    //! `osm_zagreb.rs`, `race_game.rs`, `rts_game.rs`, `videojs.rs`, `videojs_player.rs`,
    //! `wikipedia_web_browser.rs`, `youtube_watch.rs` (these two need the local fixtures and skip
    //! without them) and `onefm.rs`; the ratchet of the JavaScript-off rows is
    //! `fixture_scores.rs` in `swb-engine` (`fixture_geometry_scores_do_not_regress`), and
    //! [`super::guards::the_scores_of_the_fixtures_are_at_least_the_ones_of_the_end_of_m21`] reads
    //! `fixtures/scores.json`. The search dialog of videojs.org, whose module extends
    //! `TransformStream`, opens as in Chromium (step 5.2): `the_search_dialog_opens_as_in_chromium`
    //! (`data/videojs-search-*.json`). Steps 3.5 and 3.6 moved the retries of the game tests and
    //! the animation tests to virtual time.
    //!
    //! The live pages of step 7.2: YouTube plays from a MediaSource at 1 s per second and moves
    //! from 480p to 720p (one console error, the `KeyframeEffect` constructor, which was missing
    //! then); videojs.org's hero plays after a click (540p then 720p), no console error; BBC and
    //! Ars Technica as with the M21 binary (BBC: 3 runs each, one run of M22 had an ad script's
    //! "NGAS load timeout"; Ars Technica fires no `load` within 60 s live with either binary).
    //!
    //! What no test checks: the live pages (the run of step 7.2 was by hand), and the fixtures that
    //! have no Chromium reference with JavaScript on (`git-kernel-org-challenge`, `onefm-live`,
    //! `media`, `youtube-watch` replays in the GUI).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/automation/tests/videojs.rs",
            "the_search_dialog_opens_as_in_chromium",
        ),
        (
            "crates/engine/tests/fixture_scores.rs",
            "fixture_geometry_scores_do_not_regress",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "crates/automation/tests/ars_technica.rs",
        "crates/automation/tests/bbc.rs",
        "crates/automation/tests/craigslist_posting.rs",
        "crates/automation/tests/github_swb.rs",
        "crates/automation/tests/hacker_news.rs",
        "crates/automation/tests/osm_gaps.rs",
        "crates/automation/tests/osm_zagreb.rs",
        "crates/automation/tests/race_game.rs",
        "crates/automation/tests/rts_game.rs",
        "crates/automation/tests/videojs.rs",
        "crates/automation/tests/videojs_player.rs",
        "crates/automation/tests/wikipedia_web_browser.rs",
        "crates/automation/tests/youtube_watch.rs",
        "crates/automation/tests/onefm.rs",
        "crates/automation/tests/data/videojs-search-dialog.json",
        "crates/automation/tests/data/videojs-search-steps.json",
        "fixtures/scores.json",
    ];

    /// The rows of `fixtures/scores.json` at 00fe611c (the end of M21): the fixture, geometry,
    /// pixels. A row must not fall below them.
    pub(super) const SCORES: &[(&str, f64, f64)] = &[
        ("ars-technica", 1.0000, 0.9991),
        ("bbc", 1.0000, 0.9987),
        ("craigslist-posting", 1.0000, 0.9994),
        ("github-swb", 1.0000, 0.9992),
        ("hacker-news", 1.0000, 0.9988),
        ("osm-zagreb", 1.0000, 0.9993),
        ("senko-clock", 1.0000, 0.9998),
        ("senko-net", 1.0000, 0.9989),
        ("senko-rts", 1.0000, 0.9996),
        ("super-on-and-off-road", 1.0000, 1.0000),
        ("videojs", 1.0000, 0.9999),
        ("wikipedia-web-browser", 0.9977, 0.9948),
        ("youtube-watch", 1.0000, 0.9950),
    ];
}

// ----- Item 8: the hostile set -----

mod item8_hostile {
    //! Works item 8: the hostile set passes, with new cases: many workers, endless worker loops,
    //! message floods between threads, endless streams and endless responses. Verdict: **met**.
    //!
    //! The run of the whole set (`just hostile`, the release build of 96fe4c66 without media, on
    //! a quiet machine, 2026-12-19): 845 cases in 1,339 s, 811 ok, the 1 known failure
    //! (`nest-div-100000`) and 33 skipped (the media cases, which `just hostile-media` runs).
    //! The 68 cases of M22 are ok.
    //!
    //! The map: M22 has 68 hostile cases (67 in five files of `tools/swbtools/hostile_cases/`,
    //! and one in `osm_gaps.py`), each run by its step and by the review of the step:
    //! `workers.py` (28 cases; the 29th, the 10,000 `new Worker` objects, is in `osm_gaps.py`,
    //! reworded in step 3.3 for the end of the stand-in): item 3; `streams.py` (23; step 5.2
    //! added 8 for writes, transforms and pipes): item 5; `fetch_bodies.py` (5): item 6;
    //! `crypto_subtle.py` (8): item 4; `outline_radius.py` (3): item 1.
    //! [`super::guards::the_hostile_cases_are_exactly_the_named_ones`] checks that each file has
    //! exactly the cases that the maps name, so a new case needs an entry.
    //!
    //! What no test checks: the result of the run (it is a timing run of the release binary).

    use super::Named;

    /// Every M22 hostile case that the maps name, by file: the case count of the file.
    pub(super) const FILES: &[(&str, &str, usize)] = &[
        ("tools/swbtools/hostile_cases/workers.py", "workers_", 28),
        ("tools/swbtools/hostile_cases/streams.py", "streams_", 23),
        ("tools/swbtools/hostile_cases/fetch_bodies.py", "fetch_", 5),
        (
            "tools/swbtools/hostile_cases/crypto_subtle.py",
            "crypto_subtle_",
            8,
        ),
        (
            "tools/swbtools/hostile_cases/outline_radius.py",
            "outline_radius_",
            3,
        ),
    ];

    pub(super) const TESTS: &[Named] = &[];
}

// ----- Item 9: the owner's try -----

mod item9_owner {
    //! Works item 9: the owner's try in the GUI: git.kernel.org, and again YouTube playback and
    //! videojs.org on the live pages, whose scripts take new paths. Verdict: **met**: the owner
    //! tried the three pages in the window with the media build of 6de3661d (after the
    //! maintenance) and accepted target 15 on 2026-12-20. The orchestrator's run of step 7.2
    //! (item 1 and item 7) is not the owner's try. Missing APIs that the owner finds on pages with
    //! Cloudflare or reCAPTCHA challenges go to the backlog; the result does not decide about M22.
}

/// The hostile cases that the maps name, by item: the function names of the Python files.
mod hostile {
    use super::Named;

    pub(super) const WORKERS: &[Named] = &[
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_128_endless",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_2000_never_terminated",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_2000_terminated_at_once",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_message_floods",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_large_messages_at_the_same_time",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_fill_their_heaps",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_large_scripts",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_ports_in_a_circle",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_timer_floods",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_that_resist_terminate",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_blocked_when_the_page_goes",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_128_synchronous_requests",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_one_with_100000_fetches",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_import_themselves",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_huge_answers",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_virtual_128_endless",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_virtual_endless_posts",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_virtual_2000_terminated_at_once",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_virtual_message_floods",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_virtual_that_resist_terminate",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_virtual_many_fetches",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_virtual_nested_and_errors",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_module_chain_10000",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_module_fan_out_10000",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_module_imports_itself",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_redirect_chains",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_tree_past_the_limits",
        ),
        (
            "tools/swbtools/hostile_cases/workers.py",
            "workers_start_themselves_without_end",
        ),
        (
            "tools/swbtools/hostile_cases/osm_gaps.py",
            "workers_10000_with_large_messages",
        ),
    ];

    pub(super) const STREAMS: &[Named] = &[
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_enqueue_without_end",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_enqueue_numbers_without_end",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_pull_without_end",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_pull_that_never_returns",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_10000_nested_tees",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_10000_tees_cancelled",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_pull_enqueues_synchronously",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_size_that_enqueues",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_endless_iteration_stopped",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_dropped_in_a_loop",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_pipe_into_stalled_sink",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_write_without_end",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_transform_enqueues_without_end",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_pipe_into_itself",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_10000_chained_pipe_through",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_text_decoder_fed_without_end",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_text_decoder_endless_pipe",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_10000_chained_signals",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_text_of_endless_stream",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_text_of_a_long_queue",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_bodies_nobody_reads",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_body_cloned_in_a_loop",
        ),
        (
            "tools/swbtools/hostile_cases/streams.py",
            "streams_blob_stream_large",
        ),
    ];

    pub(super) const BODIES: &[Named] = &[
        (
            "tools/swbtools/hostile_cases/fetch_bodies.py",
            "fetch_endless_unread",
        ),
        (
            "tools/swbtools/hostile_cases/fetch_bodies.py",
            "fetch_endless_slow_readers",
        ),
        (
            "tools/swbtools/hostile_cases/fetch_bodies.py",
            "fetch_many_unread_bodies",
        ),
        (
            "tools/swbtools/hostile_cases/fetch_bodies.py",
            "fetch_clone_loop_arriving",
        ),
        (
            "tools/swbtools/hostile_cases/fetch_bodies.py",
            "fetch_text_of_endless",
        ),
    ];

    pub(super) const CRYPTO: &[Named] = &[
        (
            "tools/swbtools/hostile_cases/crypto_subtle.py",
            "crypto_subtle_largest_buffers_in_a_loop",
        ),
        (
            "tools/swbtools/hostile_cases/crypto_subtle.py",
            "crypto_subtle_encrypt_too_big_for_the_heap",
        ),
        (
            "tools/swbtools/hostile_cases/crypto_subtle.py",
            "crypto_subtle_100000_digests_kept",
        ),
        (
            "tools/swbtools/hostile_cases/crypto_subtle.py",
            "crypto_subtle_import_key_in_a_loop",
        ),
        (
            "tools/swbtools/hostile_cases/crypto_subtle.py",
            "crypto_subtle_endless_calls_that_never_yield",
        ),
        (
            "tools/swbtools/hostile_cases/crypto_subtle.py",
            "crypto_subtle_worker_hashes_without_end",
        ),
        (
            "tools/swbtools/hostile_cases/crypto_subtle.py",
            "crypto_subtle_terminate_a_worker_in_a_big_digest",
        ),
        (
            "tools/swbtools/hostile_cases/crypto_subtle.py",
            "crypto_subtle_large_parameters",
        ),
    ];

    pub(super) const OUTLINE: &[Named] = &[
        (
            "tools/swbtools/hostile_cases/outline_radius.py",
            "outline_radius_huge_values",
        ),
        (
            "tools/swbtools/hostile_cases/outline_radius.py",
            "outline_radius_negative_offsets",
        ),
        (
            "tools/swbtools/hostile_cases/outline_radius.py",
            "outline_radius_10000_dashed_dotted",
        ),
    ];
}

mod guards {
    //! The guards of the file (the module docs of the file).

    use std::collections::BTreeSet;

    use serde_json::Value;

    use super::{
        Answers, Cover, Named, Probe, Via, item1_git_kernel_org as i1, item2_workers as i2,
        item3_limits as i3, item4_crypto as i4, item5_streams as i5, item6_fetch as i6,
        item7_targets as i7, item8_hostile as i8,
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
            ("item 8", i8::TESTS, &[]),
        ]
    }

    /// The hostile cases that the maps name.
    fn hostile() -> Vec<(&'static str, &'static [Named])> {
        vec![
            ("item 1", i1::HOSTILE),
            ("item 3", i3::HOSTILE),
            ("item 4", i4::HOSTILE),
            ("item 5", i5::HOSTILE),
            ("item 6", i6::HOSTILE),
        ]
    }

    /// The probe files of every item.
    fn probes() -> Vec<(&'static str, &'static [Probe])> {
        vec![
            ("item 1", i1::PROBES),
            ("item 2", i2::PROBES),
            ("item 4", i4::PROBES),
            ("item 5", i5::PROBES),
            ("item 6", i6::PROBES),
        ]
    }

    /// The defined test `name` of `file`, as a problem text if it is not.
    fn test_problem(item: &str, file: &str, name: &str, ignored: bool, out: &mut Vec<String>) {
        match std::fs::read_to_string(repo_root().join(file)) {
            Ok(source) if defines(file, &source, name, ignored) => {}
            Ok(_) => out.push(format!("{item}: {file} has no test or case {name}")),
            Err(e) => out.push(format!("{item}: {file}: {e}")),
        }
    }

    /// Each test that a map names is defined in its file as a test that runs (the ignored tests
    /// as tests with `#[ignore]`, each with its reason), each file exists, and each hostile case
    /// is defined in its Python file.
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
        for ((file, name), reason) in i1::IGNORED {
            assert_ne!(*reason, "");
            test_problem("item 1", file, name, true, &mut problems);
        }
        for (item, cases) in hostile() {
            assert!(!cases.is_empty(), "{item} names no hostile case");
            for (file, name) in cases {
                test_problem(item, file, name, false, &mut problems);
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The sorted distinct case names of the probe files of `files`.
    fn case_names(files: &[&str]) -> Vec<String> {
        let mut names: Vec<String> = files.iter().flat_map(|f| probe_cases(f)).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// The probe cases that M22 added or changed, as `git diff --name-status 00fe611c 96fe4c66
    /// -- tools/probes` lists the files (`api-trace.js` is a helper), and the three planned files.
    const M22_PROBE_FILES: &[&str] = &[
        "tools/probes/fetch-bodies.json",
        "tools/probes/outline-radius.json",
        "tools/probes/streams-bodies.json",
        "tools/probes/streams-readable.json",
        "tools/probes/streams-writable.json",
        "tools/probes/web-crypto-subtle.json",
        "tools/probes/web-secure-context.json",
        "tools/probes/worker-global.json",
        "tools/probes/workers-graphs.json",
        "tools/probes/workers-network.json",
        "tools/probes/workers-thread.json",
        // Planned by the works list.
        "tools/probes/web-workers.json",
        "tools/probes/workers-modules.json",
        "tools/probes/workers-hls.json",
    ];

    /// Each of `names` has rows in the answer file `file` (`{"cases": [{"name", "results"}]}`).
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
    }

    /// Checks one probe: the count, the answers, and the cover. `names` are the cases.
    fn check_probe(item: &str, probe: &Probe, names: &[String], problems: &mut Vec<String>) {
        let label = if probe.files.is_empty() {
            "the module-graph case".to_owned()
        } else {
            probe.files.join(" + ")
        };
        if names.len() != probe.count {
            problems.push(format!(
                "{item}: {label} has {} cases, the exit test expects {}: update it",
                names.len(),
                probe.count
            ));
        }
        match &probe.answers {
            Answers::Rows(file) => rows_problems(item, names, file, problems),
            Answers::Table(file) => {
                let source = read(file);
                for name in names {
                    if !source.contains(&format!("name: r\"{name}\"")) {
                        problems.push(format!("{item}: {name} is not a case of {file}"));
                    }
                }
            }
            Answers::Tool(reason) => assert_ne!(*reason, "", "{label}"),
        }
        match &probe.cover {
            Cover::Whole(tests) => {
                for test in *tests {
                    let source = read(test);
                    for file in probe.files {
                        // The source names the path of the file (`include_str!`, or the docs of
                        // the test that read it).
                        let short = file.trim_start_matches("tools/probes/");
                        if !source.contains(file) && !source.contains(short) {
                            problems.push(format!("{item}: {test} does not name {file}"));
                        }
                    }
                }
            }
            Cover::Each(each) => cover_problems(item, names, each, problems),
        }
    }

    /// Each case has a covering test that exists, or a reason that says `backlog:` or `tool:`.
    fn cover_problems(
        item: &str,
        names: &[String],
        each: &[(&str, Via)],
        problems: &mut Vec<String>,
    ) {
        for name in names {
            match each.iter().find(|(c, _)| c == name) {
                None => problems.push(format!("{item}: {name} has no test and no reason")),
                Some((_, Via::Gap(reason))) => {
                    if !(reason.starts_with("backlog:") || reason.starts_with("tool:")) {
                        problems.push(format!("{item}: {name}: the reason has no kind: {reason}"));
                    }
                }
                Some((_, Via::Tests(tests))) => {
                    assert!(!tests.is_empty(), "{name}");
                    for (file, test) in *tests {
                        test_problem(item, file, test, false, problems);
                    }
                }
            }
        }
        for (name, _) in each {
            if !names.iter().any(|n| n == name) {
                problems.push(format!("{item}: the cover lists {name}, which is no case"));
            }
        }
    }

    /// Every case of the M22 probe files has the count of its map, Chromium's answer where a
    /// test reads it, and a test (or a reason), and the probe files of the maps are the M22 ones.
    #[test]
    fn every_probe_case_has_its_answer_and_a_test() {
        let mut problems = Vec::new();
        let mut mapped: BTreeSet<&str> = BTreeSet::new();
        for (item, list) in probes() {
            for probe in list {
                mapped.extend(probe.files.iter().copied());
                check_probe(item, probe, &case_names(probe.files), &mut problems);
            }
        }
        // The one case that M22 added to `web-module-graph.json`.
        let graph = probe_cases("tools/probes/web-module-graph.json");
        assert_eq!(
            graph.len(),
            94,
            "web-module-graph.json changed: update item 2"
        );
        assert!(
            graph.iter().any(|c| c == i2::MODULE_GRAPH_CASE),
            "web-module-graph.json lost {}",
            i2::MODULE_GRAPH_CASE
        );
        check_probe(
            "item 2",
            &i2::MODULE_GRAPH,
            &[i2::MODULE_GRAPH_CASE.to_owned()],
            &mut problems,
        );
        let expected: BTreeSet<&str> = M22_PROBE_FILES.iter().copied().collect();
        for file in expected.difference(&mapped) {
            problems.push(format!("{file} belongs to no item"));
        }
        for file in mapped.difference(&expected) {
            problems.push(format!("{file} is no M22 probe file"));
        }
        // The cases of the three planned files and the four new ones of the workers: 36 and 40.
        assert_eq!(
            case_names(&[
                "tools/probes/web-workers.json",
                "tools/probes/workers-modules.json",
                "tools/probes/workers-hls.json",
            ])
            .len(),
            36
        );
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The number of entries of the table `name` (a `const NAME: ... = &[` up to its first
    /// `];`) in the source `file`, as rustfmt writes it: a table of one tuple opens with
    /// `= &[(`; in a longer table, each entry opens a line with four spaces and `(`.
    fn table_entries(file: &str, name: &str) -> usize {
        let source = read(file);
        let start = source
            .find(&format!("const {name}:"))
            .unwrap_or_else(|| panic!("{file} has no table {name}"));
        let table = source[start..]
            .split("];")
            .next()
            .expect("a table ends with `];`");
        let mut lines = table.lines();
        if lines.next().is_some_and(|l| l.ends_with("= &[(")) {
            return 1;
        }
        lines.filter(|l| l.starts_with("    (")).count()
    }

    /// The tables of departures have the sizes that the maps give: a new departure needs an
    /// entry in the map (the reason and its backlog line).
    #[test]
    fn the_departure_tables_have_the_sizes_of_the_maps() {
        assert_eq!(
            table_entries("crates/engine/tests/workers.rs", "DEPARTURES"),
            50,
            "item 2: DEPARTURES of workers.rs"
        );
        assert_eq!(
            table_entries("crates/engine/tests/workers.rs", "VIRTUAL_DEPARTURES"),
            1,
            "item 2: VIRTUAL_DEPARTURES of workers.rs (worker-time-origin)"
        );
        assert_eq!(
            table_entries("crates/engine/tests/streams.rs", "DEPARTURES"),
            21,
            "item 5: DEPARTURES of streams.rs"
        );
        assert_eq!(
            table_entries("crates/web/tests/crypto_subtle.rs", "SWB_VALUES"),
            13,
            "item 4: SWB_VALUES of crypto_subtle.rs"
        );
    }

    /// The cases of each Python file of M22 are exactly the named ones, and the files have the
    /// counts of the maps (no helper has a decorator, every case has one).
    #[test]
    fn the_hostile_cases_are_exactly_the_named_ones() {
        let named: Vec<&Named> = hostile().into_iter().flat_map(|(_, c)| c.iter()).collect();
        let mut total = 0;
        for (file, prefix, count) in i8::FILES {
            let (cases, decorators) = hostile_functions(file, prefix);
            // A helper whose name starts with the prefix would have no decorator.
            assert_eq!(
                decorators,
                cases.len(),
                "{file}: a case has no decorator or a helper has one"
            );
            assert_eq!(cases.len(), *count, "{file}");
            let mut mine: Vec<String> = named
                .iter()
                .filter(|(f, _)| f == file)
                .map(|(_, n)| (*n).to_owned())
                .collect();
            mine.sort_unstable();
            mine.dedup();
            assert_eq!(cases, mine, "the cases of {file} and the maps differ");
            total += cases.len();
        }
        assert_eq!(total, 67);
        // The case of `osm_gaps.py` that item 3 names.
        assert!(
            named
                .iter()
                .any(|(f, n)| *f == "tools/swbtools/hostile_cases/osm_gaps.py"
                    && *n == "workers_10000_with_large_messages")
        );
    }

    /// The ratchet of the web platform tests (`tools/wpt/scores.json`) has at least the numbers
    /// of 96fe4c66 for the sets of item 5 and its total; `just wpt` ends with status 1 on fewer
    /// and `--update` writes a higher file, so this guard stops a lower one in a commit.
    #[test]
    fn the_wpt_ratchet_is_at_least_the_numbers_of_96fe4c66() {
        let scores: Value = serde_json::from_str(&read("tools/wpt/scores.json")).unwrap();
        let files = scores.as_object().expect("the ratchet is an object");
        let score = |value: &Value| {
            ["window", "worker"]
                .iter()
                .map(|scope| usize::try_from(value[*scope].as_u64().unwrap_or(0)).unwrap_or(0))
                .sum::<usize>()
        };
        for (prefix, least) in i5::RATCHET {
            let sum: usize = files
                .iter()
                .filter(|(name, _)| name.starts_with(prefix))
                .map(|(_, v)| score(v))
                .sum();
            assert!(
                sum >= *least,
                "{prefix}: {sum} tests pass, at least {least}"
            );
        }
        let total: usize = files.values().map(score).sum();
        assert!(
            total >= i5::RATCHET_TOTAL,
            "{total} tests pass, at least {}",
            i5::RATCHET_TOTAL
        );
    }

    /// The rows of `fixtures/scores.json` that item 7 names are at least the ones of 00fe611c.
    #[test]
    fn the_scores_of_the_fixtures_are_at_least_the_ones_of_the_end_of_m21() {
        let scores: Value = serde_json::from_str(&read("fixtures/scores.json")).unwrap();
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
