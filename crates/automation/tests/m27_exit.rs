//! M27 step 7, the exit test: each of the 7 works items of M27 (`docs/milestone-records.md`,
//! "M27", "M27 plan", and the sections "M27 step N: results") against its tests, one module
//! per item, with the verdict of the item. A module starts with the map: the tests, the probe
//! files and cases with the answer files, the tool runs (with the step that ran them and the
//! numbers), the hostile cases, the departures with their backlog lines, and what no test checks.
//! The pattern is `m26_exit.rs`; the helpers of the guards are in
//! `crates/engine/tests/common/exit_guards.rs` (`check_probe`, `Files`, `backlog_items`, ...).
//!
//! This file reads the repository's files only: it needs no Chromium, no network, no local
//! fixture, no GPU and no display, so it runs in every build. The guards check that a named
//! function is a `#[test]` (or a `family!` test, or a Python `def`) in its file (the source), not
//! that it runs in this build.
//!
//! The tool runs are those of the steps that the maps name: steps 1 to 6 (the probes in Chromium
//! 148, three equal runs each for the editing files and the socket files, and the hostile cases)
//! and the exit measurements at `f8377da9`, the commit of step 6 (`out/m27/exit/`, local; the base
//! is the M26 exit, `out/m26/exit/`). This step ran no tool run of its own.
//!
//! # Verdicts
//!
//! | Item | Verdict |
//! |------|---------|
//! | 1. The probe tool's sockets | met: step 1; `tools/swbtools/probe_socket.py` (RFC 6455 on the Python standard library) and its 69 tests in `tools/tests/test_probe_socket.py`; the three socket probe files (`websocket.json` 31 cases, `event-source.json` 18, `broadcast-channel.json` 19), three equal runs in Chromium 148 |
//! | 2. `WebSocket` | met with departures: step 2 (ADR 0072); `websocket_probe.rs` (31 cases), `crates/engine/tests/sockets.rs`, the unit tests of `swb-net`'s `websocket`; three departures (`permessage-deflate`, a host with a space, the close frame for the codes 1005 and 999); eight hostile cases |
//! | 3. `EventSource` and `BroadcastChannel` | met with departures: step 3 (ADR 0072 sections 8 to 10); `event_source_probe.rs` (18 cases), `broadcast_probe.rs` (19 cases); three departures (an `error` at the object of a removed frame, the geometry interfaces in the clone, a lone surrogate in a name) and the charset rule; six hostile cases; a closed stream that keeps its connection until the server sends is a backlog item |
//! | 4. Editable content, the core | met with departures: step 4 (ADR 0073); `crates/engine/tests/editing.rs` with the probe files `editing-typing.json` (664 cases), `-hosts` (45), `-events` (18), `-focus` (10), `-design` (5); 69 departures with reasons; `caret-color` is not done (backlog); five hostile cases |
//! | 5. `execCommand` | met with departures: step 5 (ADR 0073 sections 7 to 9); `editing-commands.json` (644 cases), `-queries` (129), `-format-events` (29), `-html` (37); 105 departure rows (67 of the commands, 8 of `insertHTML`, 30 of the queries); eight hostile cases |
//! | 6. Motion, the clipboard and compositions | met with departures: step 6 (ADR 0073 sections 10 to 13); `editing-motion.json` (137 cases), `-clipboard` (118), `-compose` (46); 55 departures; the input method of the window has no window test (no input method on Xvfb); seven hostile cases |
//! | 7. Exit | met: measured at `f8377da9` (`out/m27/exit/`): page fixtures 14 of 14 equal to the M26 exit; JavaScript fixtures 17 rows, equal or higher but for two that vary from run to run at the base too; hostile set: default build 979 cases, 935 ok, the known failure `nest-div-100000`, 43 skipped; media build 42 of 42; WebGL build 10 of 10 |
//!
//! # The tests of this file
//!
//! - [`guards::every_test_of_the_map_exists`]: each test that a map or a probe part names is a
//!   `#[test]` (Rust; also a `family!` test), or a `def` (Python), in its file; each named file
//!   exists.
//! - [`guards::every_probe_case_has_its_answer_and_a_test`]: every case of the 15 probe files
//!   that M27 added (`git diff --name-status 4ca064b1 HEAD -- tools/probes`: 1,950 cases in all)
//!   is claimed by one part of its map, has its answer (Chromium 148) with rows, and has a test
//!   that names the probe file and the answer file; each answer file holds exactly the cases that
//!   the maps give it (a list file: one row for each case). No other probe file about sockets or
//!   editing exists.
//! - [`guards::the_departure_tables_have_the_sizes_of_the_maps`]: the rows of the `DEPARTURES`
//!   tables of the three socket probe tests and of the four JSON departure files of the editing
//!   tests (the 136 rows of `departures.json` split into 69 of the typing cases and 67 of the
//!   commands).
//! - [`guards::the_backlog_lines_of_the_maps_exist`]: each departure that a map gives to the
//!   backlog has its item in the backlog of `docs/roadmap.md`.
//! - [`guards::the_hostile_cases_are_exactly_the_named_ones`]: the 34 cases of the 5 hostile files
//!   of M27.
//! - [`guards::the_scores_of_the_fixtures_are_at_least_the_ones_of_item_7`]: the 14 rows of
//!   `fixtures/scores.json`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]
// The module docs name `WebSocket`, `EventSource`, `DataTransfer` and others as the text of the
// maps.
#![allow(clippy::doc_markdown)]

mod common;

use common::exit_guards::Named;

// The test files that many parts name.
const WS_PROBE: &str = "crates/automation/tests/websocket_probe.rs";
const ES_PROBE: &str = "crates/automation/tests/event_source_probe.rs";
const BC_PROBE: &str = "crates/automation/tests/broadcast_probe.rs";
const SOCKETS: &str = "crates/engine/tests/sockets.rs";
const NET_TESTS: &str = "crates/net/src/websocket/tests.rs";
const EDITING: &str = "crates/engine/tests/editing.rs";
const EDITING_INPUT: &str = "crates/engine/tests/editing_input.rs";
const AUTOMATION_INPUT: &str = "crates/automation/tests/editing_input.rs";

// The hostile files of M27 (each one is checked by `the_hostile_cases_are_exactly_the_named_ones`).
const SOCKETS_PY: &str = "tools/swbtools/hostile_cases/sockets.py";
const EVENT_STREAMS_PY: &str = "tools/swbtools/hostile_cases/event_streams.py";
const EDITING_PY: &str = "tools/swbtools/hostile_cases/editing.py";
const COMMANDS_PY: &str = "tools/swbtools/hostile_cases/editing_commands.py";
const CLIPBOARD_PY: &str = "tools/swbtools/hostile_cases/editing_clipboard.py";

// The departure files of the editing tests.
const DEPARTURES_JSON: &str = "crates/engine/tests/editing/departures.json";
const HTML_DEPARTURES_JSON: &str = "crates/engine/tests/editing/html_departures.json";
const QUERY_DEPARTURES_JSON: &str = "crates/engine/tests/editing/query_departures.json";
const INPUT_DEPARTURES_JSON: &str = "crates/automation/tests/data/editing-input-departures.json";

// ----- Item 1: the probe tool's sockets -----

mod item1_probe_sockets {
    //! Works item 1: the case server of the probe tool answers WebSocket handshakes on both
    //! origins, with the framing of RFC 6455 on the Python standard library: a script for each
    //! socket resource (accept, with a subprotocol, or refuse with a status; messages, fragments,
    //! pings, echo, waits, close frames, the end of TCP, invalid frames, raw bytes, no answer); a
    //! resource that gives a different answer to each request (`answers`) and keeps a body open
    //! (`hold_ms`); a log with the request headers of the handshake, the frames that the server
    //! received and `Last-Event-ID`. Verdict: **met** (step 1).
    //!
    //! The tests: `tools/tests/test_probe_socket.py` (69 tests with their parameters: the
    //! framing against the RFC, the handshake, the scripts and their errors, the caps, the close,
    //! the answers by request, the held streams) and the committed probe files that parse. The
    //! probe files of this item are the three of the socket tool: their cases are mapped to the
    //! tests of items 2 and 3, which run them in swb.
    //!
    //! The tool run: step 1 (`websocket.json`, `event-source.json`, `broadcast-channel.json` in
    //! Chromium 148, three equal runs; no value differs from the fork's Chrome 159 values). Hostile:
    //! none (a tool of the test setup).
    //!
    //! Departures: none (a tool). Not measurable with it: `ws:` from an `https:` page (the case
    //! server has no TLS), `BroadcastChannel` between tabs, `messageerror` (backlog line of item
    //! 2). What no test checks: the numbers of the Chromium runs (a tool run).

    use super::Named;

    const TOOL_TESTS: &str = "tools/tests/test_probe_socket.py";

    pub(super) const TESTS: &[Named] = &[
        (TOOL_TESTS, "test_accept_key_is_the_example_of_the_rfc"),
        (TOOL_TESTS, "test_masked_frames_decode_as_in_the_rfc"),
        (TOOL_TESTS, "test_frame_sizes_round_trip_in_pieces"),
        (TOOL_TESTS, "test_every_invalid_frame_kind_is_bytes"),
        (
            TOOL_TESTS,
            "test_handshake_answers_with_the_accept_key_and_logs_the_request",
        ),
        (TOOL_TESTS, "test_the_script_sends_messages_in_order"),
        (TOOL_TESTS, "test_echo_and_wait_run_until_the_messages_came"),
        (TOOL_TESTS, "test_close_ends_every_connection_and_thread"),
        (
            TOOL_TESTS,
            "test_answers_go_by_request_and_the_last_repeats",
        ),
        (
            TOOL_TESTS,
            "test_a_held_stream_stays_open_until_the_client_leaves",
        ),
        (TOOL_TESTS, "test_a_socket_and_an_event_stream_in_chromium"),
        (TOOL_TESTS, "test_the_committed_probe_files_parse"),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/swbtools/probe_socket.py",
        "tools/tests/test_probe_socket.py",
        "tools/probes/websocket.json",
        "tools/probes/event-source.json",
        "tools/probes/broadcast-channel.json",
        "docs/adr/0072-websocket-event-source-broadcast-channel.md",
    ];
}

// ----- Item 2: WebSocket -----

mod item2_websocket {
    //! Works item 2: `WebSocket` and `CloseEvent` in windows and dedicated workers (ADR 0072): the
    //! handshake in `swb-net` on a connection of its own, with the TLS settings, the proxy
    //! (`CONNECT`) and the cookie rules of the HTTP client and `Origin`; the frames of
    //! `tungstenite`; dials on short-lived threads and one pump thread with `poll()`; `binaryType`,
    //! `bufferedAmount`, `protocol`, `extensions` (always empty), the bad ports of Fetch, a
    //! `SyntaxError` for a URL with a fragment, a `SecurityError` for `ws:` in an `https:` page
    //! except on loopback addresses; the limits of the fork restated for Linux (64 sockets for a
    //! page with its workers, 128 for the process, 6 handshakes at a time, 64 MiB for a message,
    //! 4 MiB that wait for the page); the collector frees a socket only when no listener can hear
    //! it; the sockets of a document that goes end with 1001; a page without a live network gets
    //! `error` and `close` with 1006. Verdict: **met with departures** (step 2).
    //!
    //! The probe: `websocket.json` (31 cases; answers `crates/engine/tests/data/websocket.json`,
    //! Chromium 148, two runs equal apart from ports and the case folder; step 1). `websocket_probe.rs`
    //! runs each case in swb against the simulated probe server (`tests/common/probe_site.rs`)
    //! and the Rust version of the socket server (`tests/common/probe_socket.rs`) and compares
    //! each query with Chromium's value; its `family!` tests split the cases by their names. Real
    //! network path: `sockets.rs` (a server on `127.0.0.1`): a talk, a worker, the end with the
    //! document and the collector, a page that does not read, a replay, the virtual clock, the
    //! limits, and `ws:` from an `https:` page (not measurable in Chromium: no TLS case server).
    //! Unit tests: `swb-net` `websocket/` (frames, large messages, pings, the budgets, the limits,
    //! slow heads, refused handshakes, the proxy tunnel, TLS with a test certificate, cookies and
    //! `SameSite`, the ends that a server can give) and `web_socket.rs` (the protocol tokens).
    //!
    //! The tool run: step 2 (the 31 cases against Chromium 148's values). Hostile: `sockets.py`,
    //! 8 cases: 10,000 constructors in a page and in a worker, 1 GiB of `send()`, a flood that
    //! nobody reads and one that the page keeps, 100 handshakes that never answer, two storms of
    //! open and close.
    //!
    //! Departures: the 11 rows of `DEPARTURES` of `websocket_probe.rs` (the guard
    //! `the_departure_tables_have_the_sizes_of_the_maps` counts them), three kinds: swb offers no `permessage-deflate`
    //! (a server that answers with it fails the connection); a host with a space (the URL parser
    //! rejects it, Chromium escapes it); the close frame for the codes 1005 and 999 and for bad
    //! UTF-8 in a close frame (`tungstenite` answers first). Backlog line: "`WebSocket` (M27
    //! step 2, ADR 0072) leftovers". Changed from the fork after measuring: no `Accept-Language`
    //! in the handshake, a connecting socket ends within 30 ms of `close()`, Chromium's reasons
    //! in the 1002 close frame for broken frames.
    //!
    //! What no test checks: `wss:` handshakes against a server of Chromium's (no TLS case server);
    //! `ws:` from an `https:` page in Chromium 148 (measured by hand in Chrome 159); the resolver
    //! look-up that cannot be stopped (ADR 0072); real sites other than the 1.fm replay.

    use super::{NET_TESTS, Named, SOCKETS, SOCKETS_PY, WS_PROBE};

    pub(super) const TESTS: &[Named] = &[
        (WS_PROBE, "talk"),
        (WS_PROBE, "closing"),
        (WS_PROBE, "handshakes"),
        (WS_PROBE, "ends"),
        (WS_PROBE, "messages"),
        (WS_PROBE, "api"),
        (WS_PROBE, "lives"),
        (WS_PROBE, "every_case_has_chromium_values"),
        (SOCKETS, "a_page_talks_with_a_server"),
        (SOCKETS, "a_worker_has_the_same_interfaces"),
        (
            SOCKETS,
            "sockets_end_with_their_document_and_with_the_collector",
        ),
        (SOCKETS, "a_page_that_does_not_read_holds_the_server_back"),
        (SOCKETS, "a_replay_gets_a_failed_connection_at_once"),
        (
            SOCKETS,
            "an_open_connection_does_not_stop_the_virtual_clock",
        ),
        (SOCKETS, "many_connections_stop_at_the_limits"),
        (SOCKETS, "a_secure_page_opens_no_insecure_socket"),
        (NET_TESTS, "messages_go_both_ways_and_the_close_is_clean"),
        (NET_TESTS, "a_large_message_goes_both_ways"),
        (
            NET_TESTS,
            "the_handshake_carries_the_jar_and_stores_its_cookies",
        ),
        (NET_TESTS, "a_cross_site_socket_sends_no_strict_cookies"),
        (NET_TESTS, "refused_handshakes_fail"),
        (NET_TESTS, "the_ends_that_a_server_can_give"),
        (NET_TESTS, "a_message_in_parts_with_a_ping_between_them"),
        (NET_TESTS, "a_page_that_does_not_read_stops_the_server"),
        (NET_TESTS, "a_page_that_sends_too_much_is_refused"),
        (NET_TESTS, "the_sockets_of_a_page_are_limited"),
        (NET_TESTS, "a_close_while_it_connects_fails"),
        (NET_TESTS, "slow_heads_do_not_hold_the_threads"),
        (NET_TESTS, "many_pings_are_no_message_and_get_their_answers"),
        (NET_TESTS, "a_page_that_goes_sends_what_waits_and_says_so"),
        (
            "crates/net/src/websocket/head.rs",
            "the_request_has_the_origin_the_cookies_and_the_protocols",
        ),
        (
            "crates/net/src/websocket/head.rs",
            "the_response_is_checked",
        ),
        ("crates/net/src/websocket/dial.rs", "bad_ports_are_blocked"),
        (
            "crates/net/src/websocket/shared.rs",
            "what_does_not_fit_in_the_budgets_is_refused",
        ),
        (
            "crates/net/src/websocket/shared.rs",
            "a_page_that_left_hears_nothing",
        ),
        (
            "crates/web/src/web_socket.rs",
            "protocols_are_tokens_and_unique",
        ),
    ];

    /// Hostile: `sockets.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (SOCKETS_PY, "sockets_ten_thousand_constructors"),
        (SOCKETS_PY, "sockets_worker_constructors"),
        (SOCKETS_PY, "sockets_send_a_gigabyte"),
        (SOCKETS_PY, "sockets_flood_ignored"),
        (SOCKETS_PY, "sockets_flood_kept"),
        (SOCKETS_PY, "sockets_handshakes_never_answer"),
        (SOCKETS_PY, "sockets_open_close_storm"),
        (SOCKETS_PY, "sockets_server_close_storm"),
    ];

    pub(super) const FILES: &[&str] = &[
        "docs/adr/0072-websocket-event-source-broadcast-channel.md",
        "crates/net/src/websocket/mod.rs",
        "crates/web/src/web_socket.rs",
        "crates/web/src/live_table.rs",
        "crates/automation/tests/common/probe_socket.rs",
    ];
}

// ----- Item 3: EventSource and BroadcastChannel -----

mod item3_event_streams {
    //! Works item 3: `EventSource` in windows and workers (ADR 0072 section 8): the stream is the
    //! body of a `fetch()` in parts (ADR 0058 section 5); the parser of HTML section 9.2,
    //! reconnection, `retry` (100 ms to a day), `Last-Event-ID` without a preflight,
    //! `withCredentials` and CORS, the end on another status, type or charset; limits of 256
    //! objects, 32 streams of a page and 64 MiB for an event. `BroadcastChannel` (sections 9 and
    //! 10): an entry of the port hub by storage key and name, between the documents, frames and
    //! workers of a page, with structured clone, `close()`; a broadcast reaches all receivers or
    //! none when the budget cannot hold a copy for each. Verdict: **met with departures**
    //! (step 3).
    //!
    //! The probes: `event-source.json` (18 cases) and `broadcast-channel.json` (19 cases), with
    //! the answers `crates/engine/tests/data/event-source.json` and `broadcast-channel.json`
    //! (Chromium 148, step 1); `event_source_probe.rs` and `broadcast_probe.rs` run each case
    //! in swb and compare each query with Chromium's value; their `family!` tests split the cases
    //! by name. Real network path: `sockets.rs` (reconnection, a failed stream, the collector,
    //! the end with the document, a worker, the limit, channels between documents and workers,
    //! channels of another page, a channel that nobody keeps, a window without a document).
    //! Unit tests: the parser and the limits of `web/src/event_source.rs`.
    //!
    //! The tool run: step 3. Hostile: `event_streams.py`, 6 cases: 1,000 constructors,
    //! reconnection with `retry` 100 ms, short events after a long ID, an endless line, 100,000
    //! channels, a storm of messages between workers.
    //!
    //! Departures: `DEPARTURES` of `event_source_probe.rs`, 1 row (an `error` at the `EventSource` of a
    //! removed frame: Chromium fires one, swb ends the object) and of `broadcast_probe.rs`, 4 rows (the
    //! geometry interfaces `DOMRect`, `DOMPoint` and `DOMMatrix` are not in the clone; a lone
    //! surrogate in a name becomes U+FFFD). Measured and not in the fork: a charset other than
    //! UTF-8 ends the stream. Backlog line: "`EventSource` and `BroadcastChannel` (M27 step 3,
    //! ADR 0072 sections 8 to 10) leftovers" (also the closed stream that keeps its connection
    //! until the server sends or closes, and the limit of 32 streams).
    //!
    //! What no test checks: `BroadcastChannel` between tabs and `messageerror` (not measurable);
    //! charsets other than `iso-8859-1`; HTTP/2 streams.

    use super::{BC_PROBE, ES_PROBE, EVENT_STREAMS_PY, Named, SOCKETS};

    pub(super) const TESTS: &[Named] = &[
        (ES_PROBE, "parsing"),
        (ES_PROBE, "reconnecting"),
        (ES_PROBE, "requests"),
        (ES_PROBE, "objects"),
        (ES_PROBE, "every_case_has_chromium_values"),
        (BC_PROBE, "basics"),
        (BC_PROBE, "closing"),
        (BC_PROBE, "clone"),
        (BC_PROBE, "frames"),
        (BC_PROBE, "workers"),
        (BC_PROBE, "every_case_has_chromium_values"),
        (SOCKETS, "an_event_source_reads_and_connects_again"),
        (SOCKETS, "an_event_source_that_fails_stays_closed"),
        (
            SOCKETS,
            "the_collector_keeps_an_event_source_with_a_listener",
        ),
        (SOCKETS, "the_streams_of_a_document_end_with_it"),
        (SOCKETS, "an_event_source_in_a_worker"),
        (SOCKETS, "many_streams_stop_at_the_limit"),
        (
            SOCKETS,
            "a_channel_reaches_the_documents_and_workers_of_the_page",
        ),
        (SOCKETS, "a_channel_of_another_page_is_not_reached"),
        (SOCKETS, "a_channel_that_nobody_keeps_goes"),
        (SOCKETS, "a_window_without_a_document_gets_nothing"),
        (
            "crates/web/src/event_source.rs",
            "lines_and_fields_of_the_standard",
        ),
        ("crates/web/src/event_source.rs", "types_and_ids"),
        (
            "crates/web/src/event_source.rs",
            "many_events_share_a_long_id",
        ),
        ("crates/web/src/event_source.rs", "an_event_has_a_limit"),
    ];

    /// Hostile: `event_streams.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (EVENT_STREAMS_PY, "event_streams_thousand_constructors"),
        (EVENT_STREAMS_PY, "event_streams_reconnect_storm"),
        (
            EVENT_STREAMS_PY,
            "event_streams_short_events_after_a_long_id",
        ),
        (EVENT_STREAMS_PY, "event_streams_endless_line"),
        (EVENT_STREAMS_PY, "event_streams_hundred_thousand_channels"),
        (EVENT_STREAMS_PY, "event_streams_message_storm"),
    ];

    pub(super) const FILES: &[&str] = &[
        "docs/adr/0072-websocket-event-source-broadcast-channel.md",
        "crates/web/src/event_source.rs",
        "crates/web/src/broadcast_channel.rs",
        "crates/web/src/message_port/hub.rs",
    ];
}

// ----- Item 4: editable content, the core -----

mod item4_editing_core {
    //! Works item 4: editable content (ADR 0073): `contenteditable` (`true`, `false`,
    //! `plaintext-only`) and `designMode`; the editing host with focus; the caret, painted at the
    //! selection and scrolled into view; typing, Enter, Shift+Enter, Backspace, Delete, deletion
    //! by words, the replacement of a selection, Enter in lists, headings, quotes and `pre`;
    //! white space as Chromium writes it; undo and redo by keys with limits on the history, also
    //! in text controls; `beforeinput` (with `getTargetRanges()`), `textInput`, `input`, the
    //! mutation records and `selectionchange` in Chromium 148's order; the edits go through the
    //! functions that scripts use; the keys are those of Linux. Verdict: **met with departures**
    //! (step 4; undo came in the same step).
    //!
    //! The probes (Chromium 148 on Linux, three equal runs, step 4): `editing-typing.json` (664
    //! cases; answers `crates/engine/tests/editing/cases.json`), `editing-hosts.json` (45;
    //! `hosts.json`), `editing-events.json` (18; `events.json`), `editing-focus.json` (10; the
    //! values are the table of `focus_and_the_selection`), `editing-design.json` (5; `design.json`).
    //! `editing.rs` runs each case with the keys and commands of the case in a page of its own
    //! (the page of the probe files, `editing/page.html`) and compares the markup with the
    //! caret and the log of the events. Four typing cases differ from the fork's Chrome 159 values.
    //! Unit tests: `engine/src/editing/` (`flow.rs`: the paragraphs of a tree, a deep tree;
    //! `cx.rs`: the display of spaces; `undo.rs`: joins and the memory bound).
    //!
    //! The tool run: step 4. Hostile: `editing.py`, 5 cases: typing in 100,000 elements, Enter and
    //! Backspace in a deep tree, listeners that change the document, `designMode` toggled while
    //! typing, the limits of the history.
    //!
    //! Departures: the 69 rows of `departures.json` that belong to the typing cases (the rows of
    //! the commands are item 5; the guard splits the file), each with its reason (ADR 0073
    //! "Departures from Chromium"): no trees that HTML does not allow (an item that leaves a nested
    //! list goes into the outer list), typing in an empty block, a deletion that starts after a line
    //! break, a deletion that takes exactly the selection where an end is between two blocks with
    //! `contenteditable="false"`, Backspace after a table, text nodes of plain text hosts, the
    //! empty `<span>` and some `font-family` values. Backlog line: "Editing (M27 step 4)":
    //! `caret-color` has no computed value (the caret has the text color), the caret does not
    //! blink.
    //!
    //! What no test checks: the blink of the caret; the handles of tables and images and drag and
    //! drop (not in M27); `editing-focus.json` has no answer file (the 10 values are the table of
    //! the test, which does not name the cases).

    use super::{EDITING, EDITING_PY, Named};

    pub(super) const TESTS: &[Named] = &[
        (EDITING, "measured_cases"),
        (EDITING, "hosts_of_plain_text"),
        (EDITING, "deletions_keep_the_other_content"),
        (EDITING, "the_order_of_events"),
        (EDITING, "focus_and_the_selection"),
        (EDITING, "design_mode_states"),
        (EDITING, "design_mode"),
        (EDITING, "undo_and_redo"),
        (EDITING, "listeners_take_over"),
        (EDITING, "hostile_listeners"),
        (EDITING, "commands_on_odd_documents"),
        (EDITING, "the_caret_is_painted"),
        (EDITING, "the_caret_scrolls_into_view"),
        (EDITING, "keys_in_large_documents"),
        (
            "crates/engine/src/editing/flow.rs",
            "paragraphs_of_blocks_and_breaks",
        ),
        ("crates/engine/src/editing/flow.rs", "a_deep_tree_is_read"),
        (
            "crates/engine/src/editing/cx.rs",
            "spaces_show_as_in_chrome",
        ),
        (
            "crates/engine/src/editing/undo.rs",
            "typing_joins_and_the_memory_is_bounded",
        ),
    ];

    /// Hostile: `editing.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (EDITING_PY, "editing_typing_in_100000_elements_js_on"),
        (
            EDITING_PY,
            "editing_enter_and_backspace_in_a_deep_tree_js_on",
        ),
        (
            EDITING_PY,
            "editing_listeners_that_change_the_document_js_on",
        ),
        (EDITING_PY, "editing_design_mode_toggled_while_typing_js_on"),
        (EDITING_PY, "editing_history_limits_js_on"),
    ];

    pub(super) const FILES: &[&str] = &[
        "docs/adr/0073-editable-content.md",
        "crates/engine/src/editing/mod.rs",
        "crates/engine/src/page/editing.rs",
        "crates/engine/tests/editing/page.html",
    ];
}

// ----- Item 5: execCommand -----

mod item5_exec_command {
    //! Works item 5: `document.execCommand()` (ADR 0073 sections 7 to 9): the formatting commands
    //! (also with `styleWithCSS`), lists, `indent` and `outdent`, the `justify` commands,
    //! `formatBlock`, `createLink` and `unlink`, the insert commands (`insertText`, `insertHTML`,
    //! `insertImage`, `insertParagraph`, `insertLineBreak`, `insertHorizontalRule`), `delete`
    //! and `forwardDelete`, `selectAll` and `unselect`, `removeFormat`, `undo` and `redo`,
    //! `defaultParagraphSeparator`; the five `queryCommand*` methods; Ctrl+B, Ctrl+I and Ctrl+U.
    //! A command fires only `input`, at once; the cost of a command is linear and the time limit
    //! stops a loop. Verdict: **met with departures** (step 5; `copy` and `cut` came with step 6).
    //!
    //! The probes (Chromium 148, step 5): `editing-commands.json` (644 cases; the fork's 204 have
    //! the same value as in Chrome 159; answers `editing/commands.json`), `editing-queries.json`
    //! (129; `queries.json`), `editing-format-events.json` (29; `format_events.json`),
    //! `editing-html.json` (37; `html.json`). `measured_cases` runs the commands with the typing
    //! cases of item 4, `query_commands` the queries, `the_order_of_events` the shortcut cases,
    //! `insert_html_with_scripts` the markup cases (a script in the markup does not run).
    //! Measured and different from the fork: a command that changes nothing still fires `input`;
    //! a mixed selection is indeterminate and toggling it applies the style; `insertHTML` drops
    //! `style`, `link`, `meta`, `title` and `base`. Unit tests: `engine/src/editing/commands.rs`
    //! and `web/src/editing/commands.rs`.
    //!
    //! The tool run: step 5. Hostile: `editing_commands.py`, 8 cases: every command on 20,000
    //! elements, `insertHTML` of 10 MB and of 50,000 nested elements, 10,000 `indent` calls,
    //! `formatBlock` in a deep tree, a command from an `input` listener, `queryCommandState` in a
    //! loop, 100,000 rules and images, an endless `indent` loop in a deep tree.
    //!
    //! Departures: 105 rows: 67 rows of `departures.json` (the commands; where an inserted block
    //! joins the text around it, the caret after a list command or an inserted object, the
    //! elements of formatting that Chromium leaves around a removed style), 8 of
    //! `html_departures.json` and 30 of `query_departures.json` (each with its reason; the
    //! `align=right` value of `getComputedStyle` is `query-066`). Backlog lines: "Editing (M27
    //! step 5)": `findString`, `print`, `transpose` and `pasteAndMatchStyle` are not supported;
    //! `insertHTML` does not take the content of a lone nested block into the paragraph; the caret
    //! after a list command; `selectAll` does not give the focus to the host; and the line of
    //! `align=right`.
    //!
    //! What no test checks: the commands `findString`, `print`, `transpose` and
    //! `pasteAndMatchStyle`; `execCommand("paste")` (not in M27).

    use super::{COMMANDS_PY, EDITING, Named};

    pub(super) const TESTS: &[Named] = &[
        (EDITING, "measured_cases"),
        (EDITING, "commands_on_large_selections"),
        (EDITING, "insert_html_with_scripts"),
        (EDITING, "query_commands"),
        (EDITING, "commands_give_back_their_fragments"),
        (EDITING, "the_order_of_events"),
        ("crates/engine/src/editing/commands.rs", "legacy_font_sizes"),
        ("crates/web/src/editing/commands.rs", "names_in_any_case"),
    ];

    /// Hostile: `editing_commands.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (COMMANDS_PY, "editing_every_command_on_20000_elements_js_on"),
        (
            COMMANDS_PY,
            "editing_insert_html_of_10_mb_and_50000_nested_js_on",
        ),
        (COMMANDS_PY, "editing_indent_10000_times_js_on"),
        (COMMANDS_PY, "editing_format_block_in_a_deep_tree_js_on"),
        (COMMANDS_PY, "editing_command_from_an_input_listener_js_on"),
        (COMMANDS_PY, "editing_query_command_state_in_a_loop_js_on"),
        (COMMANDS_PY, "editing_rule_and_image_100000_times_js_on"),
        (
            COMMANDS_PY,
            "editing_endless_indent_loop_in_a_deep_tree_js_on",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "docs/adr/0073-editable-content.md",
        "crates/engine/src/editing/commands.rs",
        "crates/engine/src/editing/style.rs",
        "crates/engine/src/editing/html.rs",
        "crates/web/src/editing/commands.rs",
    ];
}

// ----- Item 6: motion, the clipboard and compositions -----

mod item6_motion_clipboard_compositions {
    //! Works item 6: `Selection.modify()` and the caret keys of Linux in editable content (the
    //! arrows, Ctrl with the arrows, Home, End, Ctrl+Home, Ctrl+End, Shift to extend; presses
    //! that put the caret); `copy`, `cut` and `paste` as `ClipboardEvent` with a `DataTransfer`
    //! (`getData()`, `setData()`, `clearData()`, `types`) in editable content and text controls;
    //! a paste of markup keeps what the lists allow (elements, attributes, URL schemes, `style`
    //! properties); the page has its own clipboard (in memory in tests and headless runs, the
    //! system's in the window); compositions: `CompositionEvent`, the steps of a composition in
    //! the engine, the automation step `ime` and winit's `Ime` events in the window (ADR 0073
    //! sections 10 to 13). Verdict: **met with departures** (step 6).
    //!
    //! The probes (Chromium 148, step 6): `editing-motion.json` (137 cases), `editing-clipboard.json`
    //! (118), `editing-compose.json` (46); answers `crates/automation/tests/data/editing-motion.json`,
    //! `-clipboard.json` and `-compose.json` (keyed by the case name). `editing_input.rs` of the
    //! automation crate runs the cases with the steps of the probe tool (`swb_automation::run_steps`)
    //! and compares the queries; `tests/data/editing-input-departures.json` lists the rows that
    //! differ. Measured: Chromium moves from the focus of the selection; Ctrl+Up and Ctrl+Down step
    //! by paragraphs on Linux; a paste keeps `id` and `text-shadow` and drops
    //! `contenteditable=true`. The engine's `editing_input.rs`: hostile pastes, the clipboard
    //! without scripts, the composition in a text field, the area of the caret at a scroll offset.
    //! Unit tests: the keys and the memory clipboard of `engine/src/page/editing.rs`, the lists
    //! of `engine/src/editing/clean.rs`.
    //!
    //! The tool run: step 6. Hostile: `editing_clipboard.py`, 7 cases: `Selection.modify()`
    //! 100,000 times in 100,000 elements, 20,000 times in a paragraph of 1 MB, a `DataTransfer`
    //! with 100,000 types, a paste of 10 MB of markup and of 50,000 nested elements, copy
    //! listeners that set 100 MB, a composition with 100,000 updates.
    //!
    //! Departures: the 55 rows of `editing-input-departures.json` (case, query, swb's value,
    //! reason; ADR 0073 "Departures from Chromium", step 6): the end of a line that wraps and some
    //! places in front of objects; `documentboundary` from outside a host; a double click in one
    //! inline element; the markup of a copy has no computed styles; a paste is cleaned by the
    //! lists; a pasted tab; `DataTransfer.items` is an empty array; text controls get only the
    //! result of a composition. Backlog line: "Editing (M27 step 6)".
    //!
    //! What no test checks: the input method of the window (winit's `Ime` events; no input method
    //! on Xvfb: the engine's composition steps are tested, the window path is not); the system
    //! clipboard in the window; `PageUp` and `PageDown` (not done).

    use super::{AUTOMATION_INPUT, CLIPBOARD_PY, EDITING_INPUT, Named};

    pub(super) const TESTS: &[Named] = &[
        (AUTOMATION_INPUT, "motion"),
        (AUTOMATION_INPUT, "clipboard"),
        (AUTOMATION_INPUT, "compositions"),
        (AUTOMATION_INPUT, "repeat_belongs_to_ime"),
        (EDITING_INPUT, "hostile_pastes"),
        (EDITING_INPUT, "the_clipboard_without_scripts"),
        (EDITING_INPUT, "a_text_field_shows_a_composition"),
        (EDITING_INPUT, "a_composition_ends_with_its_text"),
        (EDITING_INPUT, "the_caret_area_follows_the_scroll_offset"),
        (
            "crates/engine/src/page/editing.rs",
            "the_caret_keys_of_linux",
        ),
        (
            "crates/engine/src/page/editing.rs",
            "the_shortcuts_of_the_clipboard",
        ),
        (
            "crates/engine/src/page/editing.rs",
            "the_memory_clipboard_keeps_what_it_got",
        ),
        ("crates/engine/src/editing/clean.rs", "urls"),
        ("crates/engine/src/editing/clean.rs", "styles"),
        ("crates/engine/src/editing/clean.rs", "kept_as_in_chromium"),
        ("crates/engine/src/editing/clean.rs", "lists_are_safe"),
    ];

    /// Hostile: `editing_clipboard.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (
            CLIPBOARD_PY,
            "editing_modify_100000_times_in_100000_elements_js_on",
        ),
        (
            CLIPBOARD_PY,
            "editing_modify_20000_times_in_one_paragraph_of_1_mb_js_on",
        ),
        (CLIPBOARD_PY, "editing_data_transfer_100000_types_js_on"),
        (CLIPBOARD_PY, "editing_paste_10_mb_of_markup_js_on"),
        (CLIPBOARD_PY, "editing_paste_50000_nested_elements_js_on"),
        (CLIPBOARD_PY, "editing_copy_listeners_set_100_mb_js_on"),
        (
            CLIPBOARD_PY,
            "editing_composition_with_100000_updates_js_on",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "docs/adr/0073-editable-content.md",
        "crates/engine/src/editing/motion.rs",
        "crates/engine/src/editing/clean.rs",
        "crates/web/src/editing/data_transfer.rs",
        "crates/swb/src/gui/mod.rs",
    ];
}

// ----- Item 7: exit -----

mod item7_exit {
    //! Works item 7: the exit of M27: the exit-test helpers in the shared guards, the scores
    //! against the base, the hostile set (also the media and WebGL builds), this file, the
    //! maintenance. Verdict: **met**. The measurements of `f8377da9` (the commit of step 6;
    //! `out/m27/exit/`, local; the base is the M26 exit, `out/m26/exit/`):
    //!
    //! - page fixtures (`just compare`): 14 of 14 equal to the M26 exit (the base);
    //! - JavaScript fixtures (`compare --js --all`): 17 rows; equal or higher but for two that vary
    //!   from run to run at the base too: `js-senko-rts` is bimodal (pixels about 0.75 or about
    //!   0.998: 6 of 9 runs low at the final code, 4 of 6 low at the base 4ca064b1, measured with
    //!   the base's binary; the single run of the M26 exit was high) and
    //!   `js-super-on-and-off-road` 0.9853 to 0.9858 (its known spread 0.9852 to 0.9868, M25);
    //!   `js-ars-technica` pixels 0.9980 to 0.9990 (extra 1 to 0); `git-kernel-org-challenge` and
    //!   `sunvale` have no JavaScript reference (as at the base). Backlog line: "`compare --js
    //!   senko-rts` is bimodal" (area "Flaky tests"; cause not looked for);
    //! - hostile set: default build 979 cases (the 945 of M26 and the 34 of M27), 935 ok, the known
    //!   failure `nest-div-100000`, 43 skipped (33 need media, 10 need WebGL); media build 42 of
    //!   42; WebGL build 10 of 10;
    //! - the checks of each step's commit (the load-sensitive failures and their reruns are in the
    //!   commit messages and the backlog item "Load-sensitive tests"); the maintenance commit's
    //!   checks.
    //!
    //! The guard of this file reads `fixtures/scores.json` (the file did not change in M27): its
    //! 14 rows are at least the values of `SCORES`. The JavaScript rows are a verdict here, not a
    //! guard. What no test checks: any of the numbers above (tool runs on the local fixtures,
    //! Chromium and the machine).

    pub(super) const TESTS: &[super::Named] = &[];

    pub(super) const FILES: &[&str] = &["fixtures/scores.json"];

    /// The 14 page fixtures: the geometry and pixel scores that `fixtures/scores.json` has at
    /// least (the values at the M27 base, unchanged since M23 step 1, 6f183877).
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
    use super::{AUTOMATION_INPUT, BC_PROBE, EDITING, ES_PROBE, WS_PROBE};
    use crate::common::exit_guards::{
        Answer,
        How::{Family, Tests},
        Part, Probe,
    };

    /// The files of M27 (`git diff --name-status 4ca064b1 HEAD -- tools/probes`, added files).
    pub(super) const FILES: &[&str] = &[
        "tools/probes/broadcast-channel.json",
        "tools/probes/editing-clipboard.json",
        "tools/probes/editing-commands.json",
        "tools/probes/editing-compose.json",
        "tools/probes/editing-design.json",
        "tools/probes/editing-events.json",
        "tools/probes/editing-focus.json",
        "tools/probes/editing-format-events.json",
        "tools/probes/editing-hosts.json",
        "tools/probes/editing-html.json",
        "tools/probes/editing-motion.json",
        "tools/probes/editing-queries.json",
        "tools/probes/editing-typing.json",
        "tools/probes/event-source.json",
        "tools/probes/websocket.json",
    ];

    /// Item 2: `WebSocket` (step 1 measured, step 2 runs); the `family!` tests of the file name
    /// every case by a prefix.
    const WEBSOCKET: Probe = Probe {
        file: "tools/probes/websocket.json",
        answers: "crates/engine/tests/data/websocket.json",
        count: 31,
        parts: &[Part {
            cases: "*",
            count: 31,
            answer: Answer::Probe,
            how: Family(WS_PROBE, "PROBE"),
        }],
    };

    /// Item 3: `EventSource`.
    const EVENT_SOURCE: Probe = Probe {
        file: "tools/probes/event-source.json",
        answers: "crates/engine/tests/data/event-source.json",
        count: 18,
        parts: &[Part {
            cases: "*",
            count: 18,
            answer: Answer::Probe,
            how: Family(ES_PROBE, "PROBE"),
        }],
    };

    /// Item 3: `BroadcastChannel`.
    const BROADCAST_CHANNEL: Probe = Probe {
        file: "tools/probes/broadcast-channel.json",
        answers: "crates/engine/tests/data/broadcast-channel.json",
        count: 19,
        parts: &[Part {
            cases: "*",
            count: 19,
            answer: Answer::Probe,
            how: Family(BC_PROBE, "PROBE"),
        }],
    };

    /// Item 4: typing, deletion, lists, undo (step 4); one test runs every case.
    const TYPING: Probe = Probe {
        file: "tools/probes/editing-typing.json",
        answers: "",
        count: 664,
        parts: &[Part {
            cases: "*",
            count: 664,
            answer: Answer::List("crates/engine/tests/editing/cases.json"),
            how: Tests(&[(EDITING, "measured_cases")]),
        }],
    };

    /// Item 4: hosts of plain text.
    const HOSTS: Probe = Probe {
        file: "tools/probes/editing-hosts.json",
        answers: "",
        count: 45,
        parts: &[Part {
            cases: "*",
            count: 45,
            answer: Answer::List("crates/engine/tests/editing/hosts.json"),
            how: Tests(&[(EDITING, "hosts_of_plain_text")]),
        }],
    };

    /// Item 4: the order of events.
    const EVENTS: Probe = Probe {
        file: "tools/probes/editing-events.json",
        answers: "",
        count: 18,
        parts: &[Part {
            cases: "*",
            count: 18,
            answer: Answer::List("crates/engine/tests/editing/events.json"),
            how: Tests(&[(EDITING, "the_order_of_events")]),
        }],
    };

    /// Item 4: focus and the selection; the values are the table of the test.
    const FOCUS: Probe = Probe {
        file: "tools/probes/editing-focus.json",
        answers: "",
        count: 10,
        parts: &[Part {
            cases: "*",
            count: 10,
            answer: Answer::Probe,
            how: Tests(&[(EDITING, "focus_and_the_selection")]),
        }],
    };

    /// Item 4: `designMode`; the answers are keyed by the case name.
    const DESIGN: Probe = Probe {
        file: "tools/probes/editing-design.json",
        answers: "",
        count: 5,
        parts: &[Part {
            cases: "*",
            count: 5,
            answer: Answer::Keyed("crates/engine/tests/editing/design.json"),
            how: Tests(&[(EDITING, "design_mode_states")]),
        }],
    };

    /// Item 5: the commands (step 5), run by the same test as the typing cases.
    const COMMANDS: Probe = Probe {
        file: "tools/probes/editing-commands.json",
        answers: "",
        count: 644,
        parts: &[Part {
            cases: "*",
            count: 644,
            answer: Answer::List("crates/engine/tests/editing/commands.json"),
            how: Tests(&[(EDITING, "measured_cases")]),
        }],
    };

    /// Item 5: the `queryCommand*` methods.
    const QUERIES: Probe = Probe {
        file: "tools/probes/editing-queries.json",
        answers: "",
        count: 129,
        parts: &[Part {
            cases: "*",
            count: 129,
            answer: Answer::List("crates/engine/tests/editing/queries.json"),
            how: Tests(&[(EDITING, "query_commands")]),
        }],
    };

    /// Item 5: the events of Ctrl+B, Ctrl+I and Ctrl+U and of the commands.
    const FORMAT_EVENTS: Probe = Probe {
        file: "tools/probes/editing-format-events.json",
        answers: "",
        count: 29,
        parts: &[Part {
            cases: "*",
            count: 29,
            answer: Answer::List("crates/engine/tests/editing/format_events.json"),
            how: Tests(&[(EDITING, "the_order_of_events")]),
        }],
    };

    /// Item 5: `insertHTML`.
    const HTML: Probe = Probe {
        file: "tools/probes/editing-html.json",
        answers: "",
        count: 37,
        parts: &[Part {
            cases: "*",
            count: 37,
            answer: Answer::List("crates/engine/tests/editing/html.json"),
            how: Tests(&[(EDITING, "insert_html_with_scripts")]),
        }],
    };

    /// Item 6: `Selection.modify()`, the caret keys and presses (step 6).
    const MOTION: Probe = Probe {
        file: "tools/probes/editing-motion.json",
        answers: "",
        count: 137,
        parts: &[Part {
            cases: "*",
            count: 137,
            answer: Answer::Keyed("crates/automation/tests/data/editing-motion.json"),
            how: Tests(&[(AUTOMATION_INPUT, "motion")]),
        }],
    };

    /// Item 6: `copy`, `cut` and `paste`.
    const CLIPBOARD: Probe = Probe {
        file: "tools/probes/editing-clipboard.json",
        answers: "",
        count: 118,
        parts: &[Part {
            cases: "*",
            count: 118,
            answer: Answer::Keyed("crates/automation/tests/data/editing-clipboard.json"),
            how: Tests(&[(AUTOMATION_INPUT, "clipboard")]),
        }],
    };

    /// Item 6: compositions.
    const COMPOSE: Probe = Probe {
        file: "tools/probes/editing-compose.json",
        answers: "",
        count: 46,
        parts: &[Part {
            cases: "*",
            count: 46,
            answer: Answer::Keyed("crates/automation/tests/data/editing-compose.json"),
            how: Tests(&[(AUTOMATION_INPUT, "compositions")]),
        }],
    };

    /// The probe files of M27 with the item that runs them.
    pub(super) const ALL: &[(&str, &Probe)] = &[
        ("item 2", &WEBSOCKET),
        ("item 3", &EVENT_SOURCE),
        ("item 3", &BROADCAST_CHANNEL),
        ("item 4", &TYPING),
        ("item 4", &HOSTS),
        ("item 4", &EVENTS),
        ("item 4", &FOCUS),
        ("item 4", &DESIGN),
        ("item 5", &COMMANDS),
        ("item 5", &QUERIES),
        ("item 5", &FORMAT_EVENTS),
        ("item 5", &HTML),
        ("item 6", &MOTION),
        ("item 6", &CLIPBOARD),
        ("item 6", &COMPOSE),
    ];
}

/// The backlog items that the maps name: the item, a phrase that its text starts with (the text of
/// `docs/roadmap.md` under "## Backlog", white space collapsed, after `- `) and a phrase that its
/// text contains (`""`: none).
const BACKLOG: &[(&str, &str, &str)] = &[
    (
        "item 2",
        "`WebSocket` (M27 step 2, ADR 0072) leftovers",
        "`permessage-deflate`",
    ),
    (
        "item 3",
        "`EventSource` and `BroadcastChannel` (M27 step 3, ADR 0072 sections 8 to 10) leftovers",
        "ends its TCP connection only when its server sends or closes",
    ),
    // The start of the item changed in M28 step 5 (ADR 0077): `caret-color` has a value now.
    (
        "item 4",
        "Editing (M27 step 4): the caret does not blink",
        "",
    ),
    (
        "item 5",
        "Editing (M27 step 5): `findString`, `print`, `transpose`",
        "`query_departures.json`",
    ),
    (
        "item 5",
        "`align=right` on a block computes `text-align: right`",
        "`query-066`",
    ),
    (
        "item 6",
        "Editing (M27 step 6): a press on a button",
        "`DataTransfer.items` is an empty array",
    ),
    (
        "item 7",
        "`compare --js senko-rts` is bimodal",
        "(M27 exit)",
    ),
    ("item 7", "Load-sensitive tests", "M27 step 6"),
];

// ----- The guards -----

mod guards {
    //! The guards of the file (the module docs of the file).

    use std::collections::BTreeSet;

    use serde_json::Value;

    use super::{
        BACKLOG, Named, item1_probe_sockets as i1, item2_websocket as i2,
        item3_event_streams as i3, item4_editing_core as i4, item5_exec_command as i5,
        item6_motion_clipboard_compositions as i6, item7_exit as i7, probes,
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
        ]
    }

    /// The hostile cases that the maps name, by item.
    fn hostile() -> Vec<(&'static str, &'static [Named])> {
        vec![
            ("item 2", i2::HOSTILE),
            ("item 3", i3::HOSTILE),
            ("item 4", i4::HOSTILE),
            ("item 5", i5::HOSTILE),
            ("item 6", i6::HOSTILE),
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

    /// Every case of the M27 probe files has the count of its map, Chromium's answer, and a test,
    /// the probe files of the maps are the M27 ones, and no other probe file is about sockets or
    /// editing.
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
        assert_eq!(total, 1950, "the cases of the 15 probe files of M27");
        let expected: BTreeSet<&str> = probes::FILES.iter().copied().collect();
        for file in expected.difference(&mapped) {
            problems.push(format!("{file} belongs to no item"));
        }
        for file in mapped.difference(&expected) {
            problems.push(format!("{file} is no M27 probe file"));
        }
        // No other probe file is about sockets or editing: a new one needs a map.
        for entry in std::fs::read_dir(repo_root().join("tools/probes")).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            let path = format!("tools/probes/{name}");
            let mine = name.starts_with("editing-")
                || name.starts_with("websocket")
                || name.starts_with("event-source")
                || name.starts_with("broadcast-channel");
            if mine && !expected.contains(path.as_str()) {
                problems.push(format!(
                    "{path} is a socket or editing probe file with no map"
                ));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The rows of a JSON file that is a list.
    fn rows(file: &str) -> Vec<Value> {
        let value: Value = serde_json::from_str(&read(file)).expect("a departure file is JSON");
        value
            .as_array()
            .expect("a departure file is a list")
            .clone()
    }

    /// The tables of departures have the sizes that the maps give: a new departure needs an entry
    /// in the map (the reason and its backlog line).
    #[test]
    fn the_departure_tables_have_the_sizes_of_the_maps() {
        // The three `DEPARTURES` tables of the socket probe tests: each row is a case, a query,
        // swb's value and the reason.
        for (file, name, count) in [
            (super::WS_PROBE, "DEPARTURES", 11),
            (super::ES_PROBE, "DEPARTURES", 1),
            (super::BC_PROBE, "DEPARTURES", 4),
        ] {
            assert_eq!(table_entries(file, name), count, "{file}: {name}");
        }
        // `departures.json` holds the rows of the typing cases (item 4) and of the commands
        // (item 5): a row belongs to the file whose case has its markup and steps.
        let keys = |file: &str| -> BTreeSet<(String, String)> {
            rows(file)
                .iter()
                .map(|r| (r[0].to_string(), r[1].to_string()))
                .collect()
        };
        let typing = keys("crates/engine/tests/editing/cases.json");
        let commands = keys("crates/engine/tests/editing/commands.json");
        let departures = rows(super::DEPARTURES_JSON);
        let of_typing = departures
            .iter()
            .filter(|r| typing.contains(&(r[0].to_string(), r[1].to_string())))
            .count();
        let of_commands = departures
            .iter()
            .filter(|r| commands.contains(&(r[0].to_string(), r[1].to_string())))
            .count();
        assert_eq!(departures.len(), 136, "departures.json");
        // Each row belongs to one of the two tables: none to both, none to neither.
        let in_both = departures
            .iter()
            .filter(|r| {
                let key = (r[0].to_string(), r[1].to_string());
                typing.contains(&key) && commands.contains(&key)
            })
            .count();
        assert_eq!(in_both, 0, "rows of departures.json in both tables");
        assert_eq!(
            of_typing + of_commands,
            departures.len(),
            "every row of departures.json is a typing or a command row"
        );
        assert_eq!(of_typing, 69, "the typing rows of departures.json (item 4)");
        assert_eq!(
            of_commands, 67,
            "the command rows of departures.json (item 5)"
        );
        for (file, count) in [
            (super::HTML_DEPARTURES_JSON, 8),
            (super::QUERY_DEPARTURES_JSON, 30),
            (super::INPUT_DEPARTURES_JSON, 55),
        ] {
            assert_eq!(rows(file).len(), count, "{file}");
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

    /// The cases of each Python file of M27 are exactly the named ones, and the files have the
    /// counts of the maps (no helper has a decorator, every case has one).
    #[test]
    fn the_hostile_cases_are_exactly_the_named_ones() {
        let named: Vec<&Named> = hostile().into_iter().flat_map(|(_, c)| c.iter()).collect();
        // The helpers (`page`, `serve_socket`, `paste_page`, ...) do not share the prefix of the
        // cases.
        let files: &[(&str, &str, usize)] = &[
            (super::SOCKETS_PY, "sockets_", 8),
            (super::EVENT_STREAMS_PY, "event_streams_", 6),
            (super::EDITING_PY, "editing_", 5),
            (super::COMMANDS_PY, "editing_", 8),
            (super::CLIPBOARD_PY, "editing_", 7),
        ];
        let total = check_hostile_files(files, &named);
        assert_eq!(total, 34, "the hostile cases of M27");
    }

    /// The rows of `fixtures/scores.json` are at least the values of item 7.
    #[test]
    fn the_scores_of_the_fixtures_are_at_least_the_ones_of_item_7() {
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
