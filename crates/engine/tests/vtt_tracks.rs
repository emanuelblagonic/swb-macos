//! M15 steps 4a and 4b (ADR 0048 section 9): WebVTT and text tracks through
//! scripts. The cases of `tools/probes/vtt-tracks.json` run in the engine in
//! virtual time and every row is compared with Chromium 148's
//! (`tests/data/vtt-tracks.json`: `swbtools probe --json`, three equal
//! runs). The nine cases of step 4a need no decoder. The four cases of cue
//! times on the media clock (`active-cues-paused`, `cuechange-after-seek`,
//! `cuechange-during-playback`, `cue-modes-and-events`) play an MP4 and need
//! a media build (`just test-media`); so do the cases of
//! `tools/probes/vtt-cues.json` (step 4b: edits of cues while they are
//! current, the order of the events of a seek across two tracks, the order of
//! cues with equal starts, short cues and `pauseOnExit`;
//! `tests/data/vtt-cues.json`, three runs). The departures are in
//! [`departures`], each with its reason.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::fmt::Write as _;
use std::time::Duration;

use common::media_probe::{Cases, Departure, evaluate_strict as evaluate, fuzzy_runner, run_named};
use common::media_site::MediaSite;
use common::on_page_thread;
use serde_json::json;
use swb_engine::{Page, Size};

const PROBE: &str = "tools/probes/vtt-tracks.json";

/// What swb answers where it departs from Chromium's row, each with its
/// reason: none (the serializer of a processing instruction writes `?>`
/// as Chromium does since ADR 0069).
fn departures() -> Vec<Departure> {
    Vec::new()
}

/// Runs the cases named `only` of the probe `PROBE`.
fn run(only: &[&str]) -> Vec<String> {
    run_in(PROBE, include_str!("data/vtt-tracks.json"), only)
}

/// Runs the cases named `only` of the probe file `probe`, against its
/// answers.
fn run_in(probe: &'static str, answers_text: &'static str, only: &[&str]) -> Vec<String> {
    run_named(
        probe,
        answers_text,
        &Cases::Only(only),
        departures(),
        fuzzy_runner(probe),
    )
}

#[test]
fn the_parser_matches_chromium() {
    let failures = run(&[
        "parser-structure",
        "parser-timings",
        "parser-settings",
        "parser-text",
        "parser-cue-html",
        "parser-many-cues",
    ]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn track_loading_matches_chromium() {
    let failures = run(&["track-loading", "track-attributes-and-order"]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn add_text_track_and_vttcue_match_chromium() {
    let failures = run(&["add-text-track-and-vttcue"]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// ----- Cue times on the media clock (step 4b; a media build plays the MP4) -----

/// The probe file of the cases of step 4b.
#[cfg(feature = "media")]
const PROBE_CUES: &str = "tools/probes/vtt-cues.json";

/// Chromium's answers to [`PROBE_CUES`] (`swbtools probe --json`, run
/// three times; `cue-short-and-pause-on-exit` differs between runs in the
/// cues of 1 ms, so a test of its own compares it).
#[cfg(feature = "media")]
const ANSWERS_CUES: &str = include_str!("data/vtt-cues.json");

/// The active cues at paused positions, the events after seeks, during
/// playback and when the mode and the cues change (diagnosis 9.7), against
/// Chromium's rows.
#[cfg(feature = "media")]
#[test]
fn cue_times_on_the_media_clock_match_chromium() {
    let failures = run(&[
        "active-cues-paused",
        "cuechange-after-seek",
        "cuechange-during-playback",
        "cue-modes-and-events",
    ]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Edits of cues while they are current, the events of seeks across two
/// tracks (merged by time), the order of cues with equal starts, the cues
/// at position 0 before and after the first seek or play, short cues (10
/// ms, 1 ms, zero length, end before start) and `pauseOnExit`.
#[cfg(feature = "media")]
#[test]
fn cue_edits_and_the_order_of_events_match_chromium() {
    let failures = run_in(
        PROBE_CUES,
        ANSWERS_CUES,
        &[
            "cue-edits-while-current",
            "cue-seek-order",
            "cue-at-position-zero",
            "cue-order-ties",
            "cue-short-and-pause-on-exit",
        ],
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// ----- Tests of this step that the probe has no case for -----

const OK_VTT: &str = "WEBVTT\n\n00:00.000 --> 00:01.000\nhello\n\n00:01.000 --> 00:02.000\nworld\n";

/// A page of `html` that serves `files`, loaded in virtual time with
/// JavaScript on.
fn page(html: &str, files: Vec<(&str, Vec<u8>)>) -> Page {
    let mut site = MediaSite::new("case-1", html);
    for (name, bytes) in files {
        site.add_bytes(name, bytes);
    }
    MediaSite::load_virtual(site, Size::new(800.0, 600.0), 30, false).0
}

/// A `track` in the markup, with `default`, loads although no script reads
/// its `TextTrack` (the engine tells the runtime about the new child).
#[test]
fn a_default_track_in_the_markup_loads_without_a_script() {
    on_page_thread(|| {
        let html =
            "<!DOCTYPE html><body><video id=v><track kind=metadata default src=ok.vtt></video>";
        let mut page = page(html, vec![("ok.vtt", OK_VTT.as_bytes().to_vec())]);
        page.run_event_loop(Duration::from_millis(100), Duration::from_secs(30));
        let got = evaluate(
            &mut page,
            "(() => { const t = document.querySelector('track'); const v = document.getElementById('v');
              return [t.readyState, t.track.mode, t.track.cues.length, v.textTracks.length, t.track === v.textTracks[0]]; })()",
        );
        assert_eq!(got, json!([2, "hidden", 2, 1, true]));
    });
}

/// A `track` element that moves to another media element: it leaves the
/// first list (`removetrack`) before it joins the second (`addtrack`), its
/// load completes, and its mode's `change` goes to the new list, whichever
/// list a script reads first. Chromium 148's answers (a probe of the review
/// of step 4a, kept in `out/m15-f4a/move-probe.json`).
#[test]
fn a_track_that_moves_to_another_media_element() {
    const START: &str = "const sleep = (ms) => new Promise((r) => setTimeout(r, ms)); const log = [];
      const a = document.getElementById('a'), b = document.getElementById('b'), t = document.getElementById('t');
      const tr = t.track;
      b.textTracks.addEventListener('change', () => log.push('b-change'));
      a.textTracks.addEventListener('change', () => log.push('a-change'));
      a.textTracks.addEventListener('removetrack', () => log.push('a-remove'));
      b.textTracks.addEventListener('addtrack', () => log.push('b-add'));
      tr.mode = 'hidden'; b.append(t);";
    const MIDDLE: &str =
        "await sleep(600); const mid = [t.readyState, tr.cues && tr.cues.length, log.slice()];";
    const END: &str =
        "await sleep(300); return [l, mid, log, t.readyState, tr.cues && tr.cues.length, tr.mode];";
    let cases = [
        (
            "const l = [a.textTracks.length, b.textTracks.length];",
            "tr.mode = 'showing';",
            json!([
                [0, 1],
                [2, 2, ["a-change", "a-remove", "b-add"]],
                ["a-change", "a-remove", "b-add", "b-change"],
                2,
                2,
                "showing"
            ]),
        ),
        (
            "const l = [b.textTracks.length, a.textTracks.length];",
            "tr.mode = 'disabled'; tr.mode = 'showing';",
            json!([
                [1, 0],
                [2, 2, ["a-change", "a-remove", "b-add"]],
                ["a-change", "a-remove", "b-add", "b-change", "b-change"],
                2,
                2,
                "showing"
            ]),
        ),
        (
            "const l = [b.textTracks.length];",
            "tr.mode = 'showing';",
            json!([
                [1],
                [2, 2, ["a-change", "a-remove", "b-add"]],
                ["a-change", "a-remove", "b-add", "b-change"],
                2,
                2,
                "showing"
            ]),
        ),
    ];
    on_page_thread(move || {
        let html = "<!DOCTYPE html><body><video id=a><track id=t kind=metadata src=ok.vtt></video><video id=b></video>";
        for (read, set, want) in cases {
            let mut page = page(html, vec![("ok.vtt", OK_VTT.as_bytes().to_vec())]);
            let got = evaluate(
                &mut page,
                &format!("(async () => {{ {START} {read} {MIDDLE} {set} {END} }})()"),
            );
            assert_eq!(got, want, "{read} {set}");
        }
    });
}

/// The limits of ADR 0048 section 9: 256 tracks, 100,000 cues, a file of at
/// most 4 MiB (the parser's own limits are unit tests in `webvtt.rs`).
#[test]
fn the_limits_of_text_tracks() {
    on_page_thread(|| {
        let big = format!("WEBVTT\n\n{}", "x".repeat(4 << 20));
        let ok_big = format!(
            "WEBVTT\n\n00:00.000 --> 00:01.000\n{}\n",
            "x".repeat((4 << 20) - 100)
        );
        let html = "<!DOCTYPE html><body><video id=v></video>";
        let mut page = page(
            html,
            vec![
                ("big.vtt", big.into_bytes()),
                ("okbig.vtt", ok_big.into_bytes()),
            ],
        );
        let got = evaluate(
            &mut page,
            "(async () => {
              const v = document.getElementById('v');
              let n = 0, err = null;
              try { for (; n < 300; n++) v.addTextTrack('metadata'); } catch (e) { err = e.name; }
              const w = document.createElement('video');
              const t = w.addTextTrack('metadata');
              let cues = 0, cueErr = null;
              try { for (; cues < 100001; cues++) t.addCue(new VTTCue(cues, cues + 1, 'x')); } catch (e) { cueErr = e.name; }
              const load = (src) => new Promise((res) => {
                const x = document.createElement('video'); const k = document.createElement('track');
                k.src = src; x.append(k); k.track.mode = 'hidden';
                k.addEventListener('load', () => res(['load', k.track.cues.length]));
                k.addEventListener('error', () => res(['error', k.readyState]));
              });
              return {tracks: [n, err, v.textTracks.length], cues: [cues, cueErr, t.cues.length],
                      big: await load('big.vtt'), okbig: await load('okbig.vtt')};
            })()",
        );
        assert_eq!(
            got,
            json!({
                "tracks": [256, "QuotaExceededError", 256],
                "cues": [100_000, "QuotaExceededError", 100_000],
                "big": ["error", 3],
                "okbig": ["load", 1]
            })
        );
    });
}

/// Cue and track objects keep their identity and their links across
/// garbage collections (the records are in `Rc` cells that the wrappers and
/// the document trace), and hostile cue text and track churn do not break.
#[test]
fn objects_survive_collection_and_hostile_input() {
    on_page_thread(|| {
        let mut text = String::from("WEBVTT\n\n");
        for i in 0..3000 {
            let (s, e) = (i % 60, i % 60);
            let _ = write!(text, "{i}\n00:{s:02}.000 --> 00:{e:02}.500\ncue {i}\n\n");
        }
        let html =
            "<!DOCTYPE html><body><video id=v><track id=t kind=metadata src=many.vtt></video>";
        let mut page = page(html, vec![("many.vtt", text.into_bytes())]);
        evaluate(
            &mut page,
            "(() => { document.getElementById('t').track.mode = 'hidden'; return 1; })()",
        );
        page.run_event_loop(Duration::from_millis(100), Duration::from_secs(30));
        let got = evaluate(
            &mut page,
            "(() => {
              const t = document.getElementById('t');
              const track = t.track;
              const keep = [track.cues[0], track.cues[1500], track.cues[2999]];
              for (let round = 0; round < 6; round++) { const junk = []; for (let i = 0; i < 200000; i++) junk.push({i, s: 'x' + i}); }
              const again = [track.cues[0], track.cues[1500], track.cues[2999]];
              const deep = new VTTCue(0, 1, '<b>'.repeat(60000) + 'x').getCueAsHTML();
              let churn = 0;
              const v = document.getElementById('v');
              for (let i = 0; i < 1000; i++) { const k = document.createElement('track'); v.append(k); k.track; k.remove(); churn++; }
              return [track.cues.length, keep.every((c, i) => c === again[i]), keep.every((c) => c.track === track),
                      t.track === track, v.textTracks[0] === track, deep.childNodes.length, churn, v.textTracks.length];
            })()",
        );
        assert_eq!(got, json!([3000, true, true, true, true, 1, 1000, 1]));
    });
}

/// A script that flips the mode of a track in a loop (M15 step 7b1, the
/// hostile-page set's `vtt-times-and-modes`): each flip queues one `change`
/// event of the track list, and at most 65,536 wait for their task; the
/// listener sees them and the page keeps running.
#[test]
fn a_flood_of_mode_changes_queues_a_bounded_number_of_change_events() {
    on_page_thread(|| {
        let html = "<!DOCTYPE html><body><video id=v></video>";
        let mut page = page(html, vec![]);
        evaluate(
            &mut page,
            "(() => {
              const v = document.getElementById('v');
              const t = v.addTextTrack('subtitles');
              window.changes = 0;
              v.textTracks.addEventListener('change', () => window.changes++);
              const modes = ['hidden', 'showing', 'disabled'];
              for (let i = 0; i < 300000; i++) t.mode = modes[i % 3];
              return 1;
            })()",
        );
        page.run_event_loop(Duration::from_secs(20), Duration::from_secs(60));
        let got = evaluate(&mut page, "window.changes");
        assert_eq!(got, json!(65_536));
        // The queue is free again: one more flip gives one more event.
        evaluate(
            &mut page,
            "document.getElementById('v').textTracks[0].mode = 'hidden'",
        );
        page.run_event_loop(Duration::from_secs(1), Duration::from_secs(30));
        assert_eq!(evaluate(&mut page, "window.changes"), json!(65_537));
    });
}

/// A script that adds and removes `track` elements in one task (M15 step
/// 7b1, review): each add and each remove queues one `addtrack` or
/// `removetrack` event of the track list, and at most 65,536 of both kinds
/// wait for their task; the listener sees them, the list stays right and the
/// page keeps running.
#[test]
fn a_flood_of_track_elements_queues_a_bounded_number_of_list_events() {
    on_page_thread(|| {
        let html = "<!DOCTYPE html><body><video id=v></video>";
        let mut page = page(html, vec![]);
        evaluate(
            &mut page,
            "(() => {
              const v = document.getElementById('v');
              window.events = 0;
              v.textTracks.addEventListener('addtrack', () => window.events++);
              v.textTracks.addEventListener('removetrack', () => window.events++);
              for (let i = 0; i < 40000; i++) {
                const t = document.createElement('track');
                v.append(t); void v.textTracks.length;
                t.remove(); void v.textTracks.length;
              }
              return 1;
            })()",
        );
        page.run_event_loop(Duration::from_secs(20), Duration::from_secs(60));
        assert_eq!(evaluate(&mut page, "window.events"), json!(65_536));
        // The queue is free again: one more `track` gives one more event.
        let got = evaluate(
            &mut page,
            "(async () => {
              const v = document.getElementById('v');
              v.append(document.createElement('track')); void v.textTracks.length;
              await new Promise((r) => setTimeout(r, 100));
              return [window.events, v.textTracks.length];
            })()",
        );
        assert_eq!(got, json!([65_537, 1]));
    });
}

/// A script that moves the start of an active cue in a loop (M15 step 7b1,
/// review): each move queues one `enter` event, and at most 65,536 plus two
/// per cue (here one cue: 65,538) wait for their task; the listener sees
/// them, `cuechange` still fires, the cue stays active and the page keeps
/// running. (`vtt_cues.rs` `a_hundred_thousand_cues_with_one_start_enter_in_one_update`
/// checks that a legitimate update past 65,536 keeps every event.)
#[cfg(feature = "media")]
#[test]
fn a_flood_of_cue_retimes_queues_a_bounded_number_of_enter_events() {
    on_page_thread(|| {
        let mp4 =
            std::fs::read(std::path::Path::new(&common::repo_root()).join(common::media_site::MP4))
                .unwrap();
        let html =
            "<!DOCTYPE html><body><video id=v src=a.mp4 muted loop width=160 height=90></video>";
        let mut page = page(html, vec![("a.mp4", mp4)]);
        let got = evaluate(
            &mut page,
            "(async () => {
              const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
              const v = document.getElementById('v');
              const t = v.addTextTrack('metadata'); t.mode = 'hidden';
              const cue = new VTTCue(0, 100000, 'x'); t.addCue(cue);
              let enters = 0, changes = 0;
              cue.addEventListener('enter', () => enters++);
              t.addEventListener('cuechange', () => changes++);
              await v.play(); await sleep(500);
              const before = [enters, changes];
              for (let i = 0; i < 100000; i++) cue.startTime = i % 2 ? 0 : 0.0001;
              await sleep(1000);
              return [enters - before[0], changes - before[1] >= 1, t.activeCues.length, v.paused];
            })()",
        );
        assert_eq!(got, json!([65_538, true, 1, false]));
    });
}
