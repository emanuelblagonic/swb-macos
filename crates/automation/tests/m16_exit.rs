//! M16 step 4b, the exit test (ADR 0047 "Implementation notes (M16 step 4b)"): each of the 9
//! works items of M16 (`docs/milestone-records.md`, "M16") against its tests, one module
//! per item. A module starts with the map: the tests, the probe cases and answer files, the tool
//! runs (with the step that ran them and the numbers) and the hostile cases that check the item,
//! what each compares with Chromium, and what no test checks. The pattern is
//! `crates/automation/tests/m15_exit.rs` (M15).
//!
//! The exit test lives in `swb-automation` because the tests of the station page (`onefm.rs`,
//! item 1) do, and because the file needs only the repository's files: it reads the sources, the
//! probe files and the answers and runs in every build, with and without the feature `media`
//! (`cargo test -p swb-automation --test m16_exit`, and with media `cargo test -p swb-automation
//! --features swb/media -p swb --test m16_exit`). It plays no
//! audio and opens no socket. Items 2, 3 and 5 are real-time runs of the release binary with
//! sound on the private PipeWire daemon (minutes to half an hour), so their modules name the
//! runs and the numbers, not tests.
//!
//! The tests of this file close three gaps that the maps found:
//!
//! - [`guards::every_test_of_the_maps_exists`]: each test, tool test and file that a map names
//!   exists (a renamed test would leave a map that points at nothing).
//! - [`guards::every_probe_case_of_m16_has_an_answer_and_an_item`]: the 23 cases of
//!   `tools/probes/live-audio.json` and the 38 of `live-forms.json` each have Chromium's answer
//!   in the committed file, are run by `swbtools live-cases`, and belong to at least one works
//!   item (the lists in the modules). The comparison itself is the tool's (real time, 6 minutes
//!   with 6 jobs; there is no Rust test that plays a live stream against Chromium's numbers
//!   because the cases need the real clock).
//! - [`guards::the_hostile_live_cases_are_in_the_set`]: the eight hostile live cases of item 8
//!   are in `hostile_cases/media.py`, and no live case is outside the list.
//!
//! The scores of the other targets (item 9) and the hostile sets are run by the tools; the
//! numbers are in the ADR notes of step 4b.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

/// A test (or a tool test) that a map names: the file and the function.
type Named = (&'static str, &'static str);

// ----- Item 1: the station page -----

mod item1_station_page {
    //! Works item 1: the 1.fm station page with JavaScript on (the fixture
    //! `fixtures/js/onefm-chilloutlounge` and a recorded stretch of the stream served as a live
    //! stream): the first view equals Chromium's, a click on play shows the spinner and then
    //! the stop button, stop and play again work, as in Chromium.
    //!
    //! The map: `onefm.rs` `the_first_view_equals_chromiums` (title, the hero's state, 18
    //! rectangles within 0.5 px, 95 pixel points, no console error) and
    //! `play_stop_and_play_again_go_as_in_chromium` (four phases: the events and states in
    //! Chromium's order, the times in order and none more than 1.5 s later than Chromium's
    //! latest, 15 pixel points after play, no console error). Both skip without the fixture
    //! and without media. Chromium's data: `data/onefm-chromium.json`, three runs
    //! (`tools/onefm_records.py`). The route that sends the stream to a local server is
    //! `swb-net` `route.rs` (its unit tests). Step 3c's runs: `swbtools --js-route ... compare
    //! --js onefm-chilloutlounge` gives geometry 0.9978 and pixels 0.9993 (before the fix of
    //! `width: fit-content` 0.9911); a click on play to `playing` and the end of the spinner
    //! 273 to 277 ms in Chromium and 260 ms in swb; the layout fix has the layout test
    //! `tests/layout/block-width-keywords.html`. The scores of now are in the notes of step 4b.
    //!
    //! What no test checks: the times of the phases against Chromium's (only an upper bound:
    //! a window of a few tens of ms failed under load), a recorded stretch of the real
    //! station at its real length (the test serves the committed 60 s stream; the recording
    //! `fixtures/js/onefm-live` is local) and the page's "now playing" data (item 9).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/automation/tests/onefm.rs",
            "the_first_view_equals_chromiums",
        ),
        (
            "crates/automation/tests/onefm.rs",
            "play_stop_and_play_again_go_as_in_chromium",
        ),
        (
            "crates/net/src/route.rs",
            "a_routed_request_goes_to_the_local_server_and_keeps_its_url",
        ),
        ("crates/net/src/route.rs", "only_the_loopback_is_a_target"),
        (
            "crates/net/src/route.rs",
            "a_redirect_to_another_host_does_not_reach_the_network",
        ),
        (
            "tools/tests/test_replay_offline.py",
            "test_a_websocket_of_a_replayed_page_does_not_leave_the_machine",
        ),
        (
            "tools/tests/test_onefm_records.py",
            "test_the_runs_give_the_least_and_the_greatest_time_of_each_event",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tests/layout/block-width-keywords.html",
        "crates/automation/tests/data/onefm-chromium.json",
        "tools/probes/onefm-steps.json",
        "tools/probes/onefm-states.js",
    ];

    pub(super) const CASES: &[&str] = &[];
}

// ----- Item 2: no stutter -----

mod item2_no_stutter {
    //! Works item 2: no stutter. In the GUI (release build, private PipeWire daemon, no audible
    //! sound) 10 minutes of the live replay play without a gap (no underrun in the record, no
    //! jump); the same without the burst and through a network pause of 5 s; on the committed
    //! test streams of 96 and 64 kbit/s without a burst no more stalls than Chromium has.
    //!
    //! The map: not a test of this file (it needs a display, the private daemon and 10
    //! minutes). `swbtools media-gui live:playing:full:600 --audio pw-private --live-dir
    //! fixtures/js/onefm-live` (step 4a: burst, `--no-burst`, `--pause 60:5`): record clean in
    //! all three, 0 silent runs, 0 jumps, no stall, media-time rate 1.0, CPU 0.35 to 0.37 %;
    //! the 30-minute run of item 5 had 0 silent runs and 0 jumps too (and the `--bare` run of
    //! step 4a2 as well). The gap finder (`swbtools audio-gaps`) is tested by
    //! `tools/tests/test_audio_gaps.py` on synthetic records with an underrun, a dropout, a
    //! skip and a repeat. The cause's fix has `crates/media/tests/live_backlog.rs` (fails
    //! without the fix of step 2a) and the backlog's unit test; the 64 KiB blocks' fix
    //! (step 2c) has the net test of the partial block. The test streams without a burst:
    //! the probe cases `no-burst` (MP3, 96 kbit/s), `no-burst-aac` (64 kbit/s) and
    //! `no-burst-lead-2s`, run by `swbtools live-cases` (swb 0 stalls where Chromium has 1 on
    //! the MP3 case and 2 `waiting` on the AAC case; step 4a). Departure: on `slow-link` (a link
    //! at half the bit rate) swb has 12 stalls against Chromium's 5 (step 3a's list, `slow-link`
    //! in `live_compare.DEPARTURES`): a link slower than the media is not "no stutter".
    //!
    //! What no test checks: the sound of a real station at 256 kbit/s over a real network
    //! (the owner listens at the end), a Bluetooth sink's large cycle (the tool can fix the
    //! cycle: `--quantum`, a run of step 1a), and a GUI run in the tests.

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/media/tests/live_backlog.rs",
            "the_ring_is_refilled_from_the_backlog_while_the_stream_has_no_data",
        ),
        (
            "crates/media/tests/live_backlog.rs",
            "the_backlog_is_decoded_before_a_read_that_would_wait",
        ),
        (
            "crates/media/src/pipeline/backlog.rs",
            "the_media_time_bounds_the_level",
        ),
        (
            "crates/net/src/media/tests.rs",
            "a_stream_gives_its_bytes_before_the_block_is_full",
        ),
        (
            "tools/tests/test_audio_gaps.py",
            "test_an_underrun_is_a_silent_run_where_the_content_goes_on",
        ),
        (
            "tools/tests/test_audio_gaps.py",
            "test_a_stuttering_record_is_a_series_of_underruns",
        ),
    ];

    pub(super) const FILES: &[&str] = &["docs/live-audio-diagnosis.md"];

    pub(super) const CASES: &[&str] = &[
        "no-burst",
        "no-burst-aac",
        "no-burst-lead-2s",
        "pause-5-shift",
        "pause-5-catchup",
        "slow-link",
    ];
}

// ----- Item 3: the time to `playing` -----

mod item3_time_to_playing {
    //! Works item 3: from the click to `playing` at most 315 ms with the burst (Chromium 260 to
    //! 267 ms on the recording) and at most 1,920 ms without it (Chromium 1,555 ms).
    //!
    //! The map: not a test of this file (real-time runs of the release binary). `swbtools
    //! live-headless fixtures/js/onefm-live --seconds 40` (step 4a, three runs each; the
    //! times are the `playing` event's, `first_event_ms`): with the burst 238, 239, 238 ms,
    //! without it (`--no-burst`) 1,024 ms three times. The GUI (`media-gui live:playing:full:600
    //! --audio pw-private`): 242 ms with the burst, 1,025 ms without, 239 ms after the pause
    //! of 5 s. The probe cases compare the times of every event with Chromium's within 50 ms
    //! (`swbtools live-cases`, the answer files `live-audio-chromium.json`: `burst`,
    //! `burst-aac`, `no-burst`, `no-burst-aac`, `no-burst-lead-2s`; step 3c: 61 of 61 cases).
    //! The page's own times (click to `playing` and the end of the spinner) are in item 1
    //! (260 ms against Chromium's 273 to 277).
    //!
    //! What no test checks: a bound in a Rust test (the times depend on the load; the
    //! station-page test only bounds them at Chromium's latest plus 1.5 s). The 1,024 ms
    //! without a burst are earlier than Chromium's 1,555 ms on purpose (swb starts at the first
    //! data that fills the window; the lead of the resume is item 4).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/net/src/media/tests.rs",
            "a_live_stream_is_read_a_window_ahead_and_the_rate_sets_the_window",
        ),
        (
            "crates/media/src/pipeline/rate.rs",
            "a_steady_stream_gives_its_rate",
        ),
        (
            "tools/tests/test_live_audio.py",
            "test_a_steady_run_has_no_stall",
        ),
    ];

    pub(super) const FILES: &[&str] = &["tools/probes/live-audio-chromium.json"];

    pub(super) const CASES: &[&str] = &[
        "burst",
        "burst-aac",
        "no-burst",
        "no-burst-aac",
        "no-burst-lead-2s",
    ];
}

// ----- Item 4: a network pause, the end, a lost connection -----

mod item4_pauses_and_ends {
    //! Works item 4: a network pause longer than the buffered audio gives `waiting`, `stalled`
    //! about 1.1 s later, no `error`, and playback again where it stopped; the end of the
    //! stream by close gives `durationchange` and `ended`; a lost connection is a wait, never
    //! `ended`.
    //!
    //! The map: `crates/engine/tests/media_live.rs`
    //! `a_pause_longer_than_the_buffer_is_a_wait_and_playback_goes_on` (40 s pause: no
    //! `error`, `waiting`, `stalled` once, playback on), `a_stream_with_no_byte_after_the_head_is_no_error_and_can_be_freed`,
    //! `a_stream_that_the_server_closes_ends_with_its_duration`,
    //! `a_stream_that_the_connection_loses_is_a_wait_not_the_end`,
    //! `a_stream_that_trickles_underruns_but_is_not_stalled`; at the pipeline
    //! (`pipeline_threads.rs`, `live_end.rs`, `live_backlog.rs`) a source that waits is not a
    //! hang, the end reports the duration, the resume lead grows at each underrun from the
    //! network; in `swb-net` a reset is a lost connection, not an end (`network/lost.rs`, the
    //! media cache's tests). The probe cases `pause-5-shift`, `pause-5-catchup`,
    //! `pause-40-shift`, `pause-40-catchup`, `silent-after-head`, `end-by-close`,
    //! `close-early`, `lost-connection` and `slow-link` against Chromium's answers
    //! (`swbtools live-cases`: events and their order, times within 50 ms, states, `buffered`,
    //! the server's view). Departures (the list `live_compare.DEPARTURES`, step 3a to 3b1):
    //! `waiting` 2.2 s later at the long pause (swb plays the partial block), `durationchange`
    //! 0.5 to 0.7 s early at the end, Chromium drops the partial 32 KiB block at a reset
    //! (`waiting` 1.46 s earlier in Chromium) and reconnects, and `canplay` and `playing` after
    //! `pause-40-catchup` have `readyState` 3 in 1 of 3 runs (backlog, step 3a).
    //!
    //! What no test checks: a reconnect after a lost connection (swb does not make one: the
    //! station answers from its live edge and Chromium's position does not move; backlog), and
    //! a TLS station that closes without `close_notify` (it waits; Chromium not measured).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/media_live.rs",
            "a_pause_longer_than_the_buffer_is_a_wait_and_playback_goes_on",
        ),
        (
            "crates/engine/tests/media_live.rs",
            "a_stream_with_no_byte_after_the_head_is_no_error_and_can_be_freed",
        ),
        (
            "crates/engine/tests/media_live.rs",
            "a_stream_that_the_server_closes_ends_with_its_duration",
        ),
        (
            "crates/engine/tests/media_live.rs",
            "a_stream_that_the_connection_loses_is_a_wait_not_the_end",
        ),
        (
            "crates/engine/tests/media_live.rs",
            "a_stream_that_trickles_underruns_but_is_not_stalled",
        ),
        (
            "crates/media/tests/pipeline_threads.rs",
            "a_source_that_waits_for_data_is_not_a_hang",
        ),
        (
            "crates/media/tests/pipeline_threads.rs",
            "a_source_that_waits_gives_an_underrun_and_no_error_in_real_time",
        ),
        (
            "crates/media/tests/live_end.rs",
            "a_stream_that_closes_reports_its_duration_and_then_ends",
        ),
        (
            "crates/media/tests/live_backlog.rs",
            "an_underrun_that_the_network_caused_raises_the_resume_lead",
        ),
        (
            "crates/net/src/network/lost.rs",
            "a_reset_ends_a_streamed_body_without_a_length_with_an_error",
        ),
        (
            "crates/net/src/media/tests.rs",
            "a_reset_of_a_body_without_a_length_is_a_wait_not_the_end",
        ),
        (
            "crates/net/src/media/tests.rs",
            "a_lost_connection_of_a_stream_is_a_wait_that_a_cancel_ends",
        ),
    ];

    pub(super) const FILES: &[&str] = &["tools/probes/live-audio-chromium.json"];

    pub(super) const CASES: &[&str] = &[
        "pause-5-shift",
        "pause-5-catchup",
        "pause-40-shift",
        "pause-40-catchup",
        "slow-link",
        "end-by-close",
        "close-early",
        "lost-connection",
        "silent-after-head",
        "chunked-mp3-end",
        "chunked-mp3-lost",
    ];
}

// ----- Item 5: 30 minutes: memory, cache, CPU -----

mod item5_thirty_minutes {
    //! Works item 5: 30 minutes of playback: memory minus the byte source's cache the same at
    //! 10 and 30 minutes (within a few MiB), the cache within its cap (64 MiB per element),
    //! memory at most about 120 MiB above the page, the CPU within swb's own measurement plus
    //! 25 % and never above Chromium's process tree, `currentTime` following the audio (rate at
    //! least 0.999).
    //!
    //! The map: not a test of this file (30 minutes of real time with sound). Step 4a
    //! (`media-gui live:playing:full:1800 --audio pw-private --loop`, 1,797 s): record clean (0
    //! silent runs, 0 jumps), 0 stalls, `ct_rate` 1.0, CPU 0.33 % of a core (Chromium's tree,
    //! `live-chromium --loop --seconds 1800`: 1.28 %), the cache 55.9 MiB at 1,800 s (the
    //! server sent 58,669,094 bytes; the cap 64 MiB is reached at about 34 minutes). Step
    //! 4a saw the memory minus the cache grow 10.8 MiB between 10 and 30 minutes; step 4a2
    //! found the growth in the tool's page (a page that reads `buffered` every second and
    //! handles `timeupdate` makes engine garbage that rises in steps and falls back; a
    //! headless page with only the element grew 0.9 MiB in 14 minutes). The verdict run is
    //! `--bare` (no listener, no sampler): PSS minus the cache 98.1 MiB at 10 minutes and 99.4
    //! MiB at 29 minutes (+1.3 MiB), the page before the click 75.2 MiB PSS, so at 29 minutes
    //! 81 MiB above the page with a cache of 54.6 MiB (the run did not reach the cap of 64
    //! MiB; with the full cache it would be about 91 MiB, an extrapolation, under the 120).
    //! This verdict is for the media path. With `--lean` (the page reads the element every
    //! second) the rise between 10 and 29 minutes was 9.3 MiB, more than a few MiB: a page
    //! with media listeners is in the backlog (below). The cache's bounds have `crates/net/src/media/tests.rs` (below); the process
    //! sampler (`Pss`, CPU per interval, the memory at 600 and 1,800 s) has
    //! `tools/tests/test_procsample.py`, the 4a2 page options and the cache line's parser
    //! `test_live_audio.py`.
    //!
    //! What no test checks: any of the numbers (no Rust test runs 30 minutes), a leak in the
    //! engine's heap pacing with a page that handles media events (the 0.4 MiB a minute in
    //! steps, backlog from step 4a2) and the transient of 12.5 MiB that two runs of the
    //! FFmpeg side showed at about 16 minutes (not found; backlog).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/net/src/media/tests.rs",
            "eviction_while_a_block_is_filled_keeps_the_data_and_the_limit",
        ),
        (
            "crates/net/src/media/tests.rs",
            "received_bytes_grow_while_the_cache_stands_at_its_cap",
        ),
        (
            "crates/net/src/media/tests.rs",
            "lost_stream_connections_do_not_hold_pool_places",
        ),
        (
            "tools/tests/test_procsample.py",
            "test_the_summary_has_the_pss_the_interval_cpu_and_the_memory_at_times",
        ),
        (
            "tools/tests/test_live_audio.py",
            "test_the_bare_page_has_no_listener_and_no_sampler",
        ),
        (
            "tools/tests/test_live_audio.py",
            "test_the_cache_lines_of_the_log_give_the_series",
        ),
    ];

    pub(super) const FILES: &[&str] = &["docs/live-audio-diagnosis.md"];

    pub(super) const CASES: &[&str] = &[];
}

// ----- Item 6: the element on a live stream -----

mod item6_element {
    //! Works item 6: the element on a live stream behaves like Chromium's on the probe cases of
    //! step 1: `duration`, `seekable`, `buffered`, `currentTime`, `readyState`, the events
    //! (`progress`, `suspend`, `stalled`, `waiting`, `playing`), a seek, `volume` and `muted`.
    //!
    //! The map: the 23 cases of `tools/probes/live-audio.json` against Chromium's committed
    //! answers (`live-audio-chromium.json`, the median of three runs), run by `swbtools
    //! live-cases` in real time (swb 23 of 23 in steps 3a to 4; the checks of
    //! `live_compare.compare_case`: events, event times within 50 ms, states, the structure of
    //! `buffered`, its lead, `progress` and `suspend`, the end state, the media-time rate, the
    //! server's view; the departures with their reasons are `DEPARTURES`, tested by
    //! `tools/tests/test_live_compare.py`). The engine's tests in `media_live.rs` (a live
    //! stream is at future data until the byte source stops reading; an element that is not
    //! played reads a window and suspends; a seek inside `buffered` plays and a seek past it
    //! waits; a seek before the cached start; `src = ""` after `pause()`),
    //! `media_element.rs` `a_missing_preload_reads_ahead_as_metadata_does`,
    //! `media_audio_output.rs` `volume_and_muted_change_the_gain`. Departures (step 3a): `buffered`
    //! up to 0.8 s further ahead (the backlog and the ring count as buffered), `networkState`
    //! 1 where Chromium has 2 after a seek, the stream opens at 30,000 bytes (Chromium 32 KiB).
    //!
    //! What no test checks: `playbackRate` other than 1 (backlog of M14), the page's own use
    //! of `volume` (a slider; the first view test of item 1 does not move it), and the races
    //! that the probe cases only sample (the flaky `a_missing_preload_reads_ahead_as_metadata_does`
    //! is a roadmap backlog line, "Flaky tests").

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/media_live.rs",
            "a_live_stream_is_at_future_data_until_the_byte_source_stops_reading",
        ),
        (
            "crates/engine/tests/media_live.rs",
            "an_element_that_is_not_played_reads_a_window_of_a_live_stream_and_suspends",
        ),
        (
            "crates/engine/tests/media_live.rs",
            "a_seek_on_a_live_stream_plays_inside_buffered_and_waits_past_it",
        ),
        (
            "crates/engine/tests/media_live.rs",
            "a_seek_before_the_cached_start_of_a_live_stream_goes_to_the_start_of_buffered",
        ),
        (
            "crates/engine/tests/media_live.rs",
            "an_audio_element_on_a_live_stream_with_video_seeks_inside_buffered",
        ),
        (
            "crates/engine/tests/media_live.rs",
            "a_seek_after_the_end_by_close_goes_to_the_start",
        ),
        (
            "crates/engine/tests/media_live.rs",
            "src_empty_after_pause_ends_the_load_and_closes_the_connection",
        ),
        (
            "crates/engine/tests/media_element.rs",
            "a_missing_preload_reads_ahead_as_metadata_does",
        ),
        (
            "crates/engine/tests/media_audio_output.rs",
            "volume_and_muted_change_the_gain",
        ),
        (
            "tools/tests/test_live_compare.py",
            "test_the_structure_of_buffered_has_no_departure",
        ),
        (
            "tools/tests/test_live_compare.py",
            "test_the_real_departures_have_no_wildcard",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/live-audio.json",
        "tools/probes/live-audio-chromium.json",
        "tools/probes/live-audio.js",
    ];

    pub(super) const CASES: &[&str] = &[
        "burst",
        "burst-aac",
        "loadedmetadata-threshold",
        "seek",
        "stop-and-play-again",
        "volume-muted",
        "preload-none",
        "preload-metadata",
        "preload-auto-before-click",
        "read-ahead",
        "read-ahead-fast",
    ];
}

// ----- Item 7: the stream forms -----

mod item7_forms {
    //! Works item 7: live MP3 and AAC (ADTS) streams in the forms that Icecast and Shoutcast
    //! servers send play as in item 2.
    //!
    //! The map: the 38 cases of `tools/probes/live-forms.json` against Chromium's answers
    //! (`live-forms-chromium.json`, three runs), run by `swbtools live-cases` (step 3b2: 61
    //! of 61 with the 23 of item 6): the status line `ICY 200 OK` (with `\r\n` and `\n`),
    //! HTTP/1.0 and 1.1 close-delimited and chunked, the `icy-*` and Icecast headers, eight
    //! content types, 301 and 302 to the same and another origin, a `Content-Length` that is a
    //! lie, a claim of ranges that the server does not honour. `swb-net` `network/icy.rs` (the
    //! status line rewrite for any cut and buffer size; a page keeps ureq's error) and the net
    //! cache's tests for a redirect to another origin and for a server that ignores `Range`;
    //! the forms' generators `tools/tests/test_live_stream.py`. Departures (backlog and the
    //! `DEPARTURES` list): a `Content-Length` that is a lie makes Chromium give a finite
    //! `duration` and swb `Infinity`, the two cases with a length and claimed ranges open
    //! 2.0 s after the click (Chromium 40 ms), HE-AAC streams and a chunked body that ends
    //! by a close without its last chunk are not made.
    //!
    //! What no test checks: a real Icecast or Shoutcast server (no network), Ogg and other
    //! live containers beyond the hostile case of a jump of the timestamps, and ICY metadata in
    //! the stream (not in M16).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/net/src/network/icy.rs",
            "the_status_line_is_rewritten_for_any_cut_and_buffer_size",
        ),
        (
            "crates/net/src/network/icy.rs",
            "a_shoutcast_stream_opens_as_a_media_resource",
        ),
        (
            "crates/net/src/network/icy.rs",
            "a_page_does_not_accept_an_icy_status_line",
        ),
        (
            "crates/net/src/media/tests.rs",
            "a_listen_url_that_redirects_to_a_stream_on_another_origin_plays_the_stream",
        ),
        (
            "crates/net/src/media/tests.rs",
            "a_far_seek_on_a_paced_server_that_ignores_range_fails_and_the_reads_go_on",
        ),
        (
            "tools/tests/test_live_stream.py",
            "test_the_shoutcast_form_has_an_icy_status_line_and_bare_colons",
        ),
        (
            "tools/tests/test_live_stream.py",
            "test_a_chunked_stream_frames_each_send_and_ends_with_the_last_chunk",
        ),
        (
            "tools/tests/test_probe_live.py",
            "test_the_committed_forms_file_parses_and_covers_every_form",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/live-forms.json",
        "tools/probes/live-forms-chromium.json",
    ];

    /// The 38 cases of `live-forms.json`.
    pub(super) const CASES: &[&str] = &[
        "icy-mp3",
        "icy-aac",
        "icy-lf-mp3",
        "icy-mp3-no-burst",
        "icecast2-mp3",
        "icecast2-aac",
        "chunked-mp3",
        "chunked-aac",
        "chunked-mp3-no-burst",
        "close11-mp3",
        "close11-aac",
        "type-audio-mp3",
        "type-octet-mp3",
        "type-none-mp3",
        "type-html-mp3",
        "type-aacp-aac",
        "type-x-aac-aac",
        "type-octet-aac",
        "type-none-aac",
        "type-html-aac",
        "type-mpeg-aac",
        "type-aac-mp3",
        "redirect-302-same",
        "redirect-301-same",
        "redirect-302-other",
        "redirect-301-other",
        "length-int-max-mp3",
        "length-54m-mp3",
        "length-int-max-aac",
        "length-54m-aac",
        "length-54m-mp3-end",
        "length-54m-ranges-mp3",
        "ranges-claimed-mp3",
        "ranges-claimed-aac",
        "ranges-claimed-length-mp3",
        "ranges-claimed-seek",
    ];
}

// ----- Item 8: hostile live streams -----

mod item8_hostile {
    //! Works item 8: hostile live streams (faster than real time without an end, a stop after
    //! the head, garbage between frames, many streams at once) do not crash or hang swb, and
    //! memory stays bounded.
    //!
    //! The map: the eight hostile cases of step 3b1 in `tools/swbtools/hostile_cases/media.py`
    //! ([`HOSTILE`]; `just hostile-media`, all media only, with a peak-memory bound of 130 to
    //! 400 MiB each: the runner's peak was 93 to 105 MiB in step 3b1, 86 to 97 MiB in step
    //! 4b, and 277 MiB for the 40 streams in step 4b): a
    //! stream faster than real time, a stop after the head, garbage between the frames of an
    //! MP3 and of an ADTS stream, 40 streams with 12 silent servers, ADTS at 5.8 Mbit/s, an Ogg
    //! stream with a jump of the timestamps, a reset. The pipeline's unit tests of the rate
    //! estimate (`a_hostile_packet_cannot_overflow`) and the engine's, net's and media's tests
    //! of item 4 and 5 (a silent server, the pool's places, the cache's cap). The probe cases
    //! `read-ahead`, `read-ahead-fast` and `silent-after-head` run the same behaviours against
    //! Chromium. What each compares with Chromium: nothing in the hostile cases (they check
    //! that swb does not crash, hang or grow; Chromium is not measured on the garbage
    //! streams: backlog), the probe cases compare events and reading ahead.
    //!
    //! What no test checks: the default hostile set's eight cases are media only, so
    //! `just hostile` (the default build) skips them (`skipped (needs a media build)`); an
    //! open-ended fuzz of the stream (not in the rules).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/media/src/pipeline/rate.rs",
            "a_hostile_packet_cannot_overflow",
        ),
        (
            "tools/tests/test_hostile_live.py",
            "test_the_live_cases_are_in_the_set_with_a_memory_bound",
        ),
        (
            "tools/tests/test_hostile_live.py",
            "test_garbage_goes_between_frames_and_is_the_same_every_time",
        ),
        (
            "tools/tests/test_hostile_live.py",
            "test_the_stations_answer_as_a_station_does",
        ),
        (
            "tools/tests/test_hostile_live.py",
            "test_a_jump_of_the_granule_positions_keeps_valid_pages",
        ),
        (
            "crates/net/src/media/tests.rs",
            "the_cached_ranges_are_the_runs_of_bytes_in_the_cache",
        ),
        (
            "crates/engine/tests/media_live.rs",
            "a_stream_with_no_byte_after_the_head_is_no_error_and_can_be_freed",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/swbtools/hostile_cases/media.py",
        "tools/swbtools/hostile_live.py",
    ];

    /// The hostile live cases (the functions in `hostile_cases/media.py`).
    pub(super) const HOSTILE: &[&str] = &[
        "media_live_stream_faster_than_real_time",
        "media_live_stream_stops_after_the_head",
        "media_live_mp3_with_garbage_between_frames",
        "media_live_aac_with_garbage_between_frames",
        "media_40_live_streams_at_once",
        "media_live_aac_at_a_huge_bit_rate",
        "media_live_ogg_with_a_jump_of_the_timestamps",
        "media_live_stream_that_ends_with_a_reset",
    ];

    pub(super) const CASES: &[&str] = &["read-ahead", "read-ahead-fast", "silent-after-head"];
}

// ----- Item 9: no script error, the other targets, the build without media -----

mod item9_errors_targets_no_media {
    //! Works item 9: no script error that Chromium does not have (the known miss: the page's
    //! Socket.IO client opens a `WebSocket` after the click, swb has none, and it logs
    //! `[Socket.IO] Connection error: timeout` about every 21 s; the audio does not depend on
    //! it; owner, 2026-12-03: `WebSocket` for pages is in the backlog and the message is a known
    //! miss of M16); the other targets keep their scores with JavaScript on and off; without the
    //! feature `media` swb builds and passes its tests.
    //!
    //! The map: `onefm.rs` (both tests assert no console error; the page's timeout message
    //! comes after 20 s, later than the tests run), `engineio_polling.rs` (step 2d: a local
    //! Engine.IO server; polling works in swb, `without_websocket_the_pages_client_never_polls`
    //! shows that the page's client never tries it, so only `WebSocket` fixes the message).
    //! The other targets: `just compare` (JavaScript off, `fixtures/scores.json` and
    //! `crates/engine/tests/fixture_scores.rs`) and `swbtools compare --js --all` (JavaScript
    //! on) against the M15 end (`299bacc`); the numbers of step 4b are in the notes of the ADR
    //! (no target's score went down). The build without media: `just check` builds and tests
    //! the default build; this file runs there as well as with media (the orchestrator's run of
    //! `just check`); the engine's `media_without_feature.rs`
    //! `play_rejects_and_autoplay_does_nothing_without_the_feature` is the page-level check that
    //! an `Audio` on a live stream fails without a request.
    //!
    //! What no test checks: the 1.fm page in the default build (without media the click on
    //! play only fails; Chromium has no such build), the "now playing" data (`WebSocket`), and
    //! the Chromium console's `websocket error` lines (the replay's offline switches refuse the
    //! socket in Chromium; swb has none).

    use super::Named;

    pub(super) const TESTS: &[Named] = &[
        (
            "crates/engine/tests/engineio_polling.rs",
            "the_pages_socket_io_client_connects_with_polling",
        ),
        (
            "crates/engine/tests/engineio_polling.rs",
            "without_websocket_the_pages_client_never_polls",
        ),
        (
            "crates/engine/tests/media_without_feature.rs",
            "play_rejects_and_autoplay_does_nothing_without_the_feature",
        ),
        (
            "crates/engine/tests/media_without_feature.rs",
            "a_src_fails_with_code_4_and_no_request",
        ),
        (
            "crates/engine/tests/fixture_scores.rs",
            "fixture_geometry_scores_do_not_regress",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "fixtures/scores.json",
        "crates/engine/tests/fixture_scores.rs",
    ];

    pub(super) const CASES: &[&str] = &[];
}

// ----- The guards -----

mod guards {
    //! The three guards of the file (the module docs of the file).

    use std::collections::{BTreeSet, HashMap};

    use serde_json::Value;

    use super::{
        Named, item1_station_page as i1, item2_no_stutter as i2, item3_time_to_playing as i3,
        item4_pauses_and_ends as i4, item5_thirty_minutes as i5, item6_element as i6,
        item7_forms as i7, item8_hostile as i8, item9_errors_targets_no_media as i9,
    };
    use crate::common::exit_guards::{defines, probe_cases, read};
    use crate::common::repo_root;

    /// The answers of an answers file by case name. Python writes `NaN` and `Infinity`; they
    /// become `null` (only the structure is read).
    fn answers(path: &str) -> HashMap<String, Value> {
        let text = read(path)
            .replace("-Infinity", "null")
            .replace("Infinity", "null")
            .replace("NaN", "null");
        let parsed: Value = serde_json::from_str(&text).unwrap();
        parsed["cases"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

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

    /// The probe cases of M16 that the modules assign to an item. A case that two modules list
    /// (11 of the 72 entries repeat: one case checks several items) is one entry here, so a
    /// case that is removed from one of the two lists is not caught.
    fn assigned() -> BTreeSet<&'static str> {
        [
            i1::CASES,
            i2::CASES,
            i3::CASES,
            i4::CASES,
            i5::CASES,
            i6::CASES,
            i7::CASES,
            i8::CASES,
            i9::CASES,
        ]
        .into_iter()
        .flatten()
        .copied()
        .collect()
    }

    /// Every case of the two probe files has Chromium's answer (with events), is run by `swbtools
    /// live-cases`, and belongs to a works item; every answer and every assigned case is a case
    /// of a file; the cases' stream files exist.
    #[test]
    fn every_probe_case_of_m16_has_an_answer_and_an_item() {
        let pairs = [
            (
                "tools/probes/live-audio.json",
                "tools/probes/live-audio-chromium.json",
                23,
            ),
            (
                "tools/probes/live-forms.json",
                "tools/probes/live-forms-chromium.json",
                38,
            ),
        ];
        let runner = read("tools/swbtools/live_cases.py");
        let compare = read("tools/swbtools/live_compare.py");
        let assigned = assigned();
        let mut problems = Vec::new();
        let mut all_cases = BTreeSet::new();
        for (probe, answer_file, count) in pairs {
            let cases = probe_cases(probe);
            if cases.len() != count {
                problems.push(format!(
                    "{probe} has {} cases, the exit test expects {count}: update it",
                    cases.len()
                ));
            }
            for (file, source) in [(probe, &runner), (answer_file, &compare)] {
                let base = file.rsplit('/').next().unwrap();
                if !source.contains(base) {
                    problems.push(format!("the tool does not name {base}"));
                }
            }
            let answers = answers(answer_file);
            let parsed: Value = serde_json::from_str(&read(probe)).unwrap();
            for case in parsed["cases"].as_array().unwrap() {
                let name = case["name"].as_str().unwrap();
                all_cases.insert(name.to_owned());
                match answers.get(name) {
                    None => problems.push(format!("{probe}: {name} has no answer")),
                    // A case has events, or values of its own (`loadedmetadata-threshold`
                    // measures five streams and compares `extra`).
                    Some(a)
                        if a["events"].as_array().is_none_or(Vec::is_empty)
                            && a["extra"].is_null() =>
                    {
                        problems.push(format!("{answer_file}: {name} has no events or values"));
                    }
                    Some(_) => {}
                }
                if !assigned.contains(name) {
                    problems.push(format!("{probe}: {name} belongs to no works item"));
                }
                for route in case["live"]
                    .as_object()
                    .into_iter()
                    .flat_map(|m| m.values())
                {
                    let stream = route["file"].as_str().unwrap();
                    if !repo_root().join(stream).is_file() {
                        problems.push(format!("{probe}: {name}: the stream {stream} is missing"));
                    }
                }
            }
            for name in answers.keys() {
                if !cases.contains(name) {
                    problems.push(format!("{answer_file}: {name} is not a case of {probe}"));
                }
            }
        }
        for name in &assigned {
            if !all_cases.contains(*name) {
                problems.push(format!("a module lists {name}, which is no probe case"));
            }
        }
        let expected: usize = pairs.iter().map(|(_, _, count)| count).sum();
        assert_eq!(all_cases.len(), expected, "the cases of M16 changed");
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The eight hostile live cases of item 8 are the cases of the M16 block of
    /// `hostile_cases/media.py` (from the comment `# --- M16 step 3b1` to the next `# ---`
    /// comment or the end; a name that starts with `_` is a helper), no more and no fewer, and
    /// each of them is media only (the `media_only=True` of its decorator).
    #[test]
    fn the_hostile_live_cases_are_in_the_set() {
        let source = read("tools/swbtools/hostile_cases/media.py");
        let block = source
            .split("# --- M16 step 3b1")
            .nth(1)
            .expect("media.py has the block of M16 step 3b1");
        let block = block.split("\n# --- ").next().unwrap_or(block);
        let mut cases: Vec<&str> = block
            .lines()
            .filter_map(|l| l.strip_prefix("def "))
            .filter_map(|l| l.split('(').next())
            .filter(|n| !n.starts_with('_'))
            .collect();
        cases.sort_unstable();
        let mut expected = i8::HOSTILE.to_vec();
        expected.sort_unstable();
        assert_eq!(
            cases, expected,
            "the live cases of media.py and of item 8 differ"
        );
        let flags = block.matches("media_only=True").count();
        assert_eq!(
            flags,
            cases.len(),
            "a live case of media.py is not media only"
        );
    }
}
