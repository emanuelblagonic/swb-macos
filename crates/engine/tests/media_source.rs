//! M15 steps 3a and 3b1 (ADR 0048): Media Source Extensions through
//! scripts. With the feature `media`, the cases of
//! `tools/probes/mse-support.json`, `mse-lifecycle.json`,
//! `mse-buffers.json`, `mse-quota.json`, `mse-real.json` and
//! `mse-playback.json` run in the engine in virtual time and every row is
//! compared with Chromium 148's (`tests/data/mse-*.json`: `swbtools probe
//! --json`, three equal runs). Times have the tolerance of
//! `common/media_probe.rs`. The departures are in [`departures`] and
//! [`playback_departures`], each with its reason. Without the feature, the
//! API exists and supports nothing.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

#[cfg(feature = "media")]
use std::time::Duration;

use common::media_probe::evaluate_strict as evaluate;
use common::media_site::MediaSite;
use common::on_page_thread;
use serde_json::json;
#[cfg(feature = "media")]
use swb_engine::Url;
use swb_engine::{Page, Size};

/// The helpers of the pages: `fetchBytes`, `append` (the events of one
/// append, or the exception), `ranges`, `open` (a video with an attached
/// source).
const HELPERS: &str = "<script>
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const R = (x) => Math.round(x * 1000) / 1000;
const ranges = (tr) => { const a = []; for (let i = 0; i < tr.length; i++) a.push([R(tr.start(i)), R(tr.end(i))]); return a; };
const fetchBytes = async (n) => new Uint8Array(await (await fetch(n)).arrayBuffer());
const tryIt = (f) => { try { return f(); } catch (e) { return 'throws ' + e.name; } };
function append(sb, data) {
  return new Promise((res) => {
    const seen = [];
    const types = ['updatestart', 'update', 'error', 'abort', 'updateend'];
    const on = (e) => { seen.push(e.type); if (e.type === 'updateend') { types.forEach((t) => sb.removeEventListener(t, on)); res(seen.join(',')); } };
    types.forEach((t) => sb.addEventListener(t, on));
    try { sb.appendBuffer(data); } catch (e) { types.forEach((t) => sb.removeEventListener(t, on)); res('throws ' + e.name); }
  });
}
async function open() {
  const ms = new MediaSource();
  const v = document.createElement('video');
  document.body.append(v);
  v.src = URL.createObjectURL(ms);
  await new Promise((r) => ms.addEventListener('sourceopen', r, {once: true}));
  return {ms, v};
}
const VT = 'video/mp4; codecs=\"avc1.64001e\"';
const AT = 'audio/mp4; codecs=\"mp4a.40.2\"';
</script>";

/// A page with [`HELPERS`] and the test streams, loaded in virtual time.
fn page() -> Page {
    let mut site = MediaSite::new("case-1", &format!("<!DOCTYPE html>{HELPERS}<body>"));
    for name in [
        "v-init.mp4",
        "v-0.m4s",
        "v-1.m4s",
        "v-2.m4s",
        "a-init.mp4",
        "a-0.m4s",
    ] {
        site.add_file(name, &format!("fixtures/media/mse/{name}"));
    }
    MediaSite::load_virtual(site, Size::new(800.0, 600.0), 20, false).0
}

/// Without the feature `media` the API exists in full and supports
/// nothing (ADR 0048 section 1): `isTypeSupported` is false for every
/// type and `addSourceBuffer` throws `NotSupportedError`; the source still
/// attaches and opens. `textTracks` is there in every build.
#[cfg(not(feature = "media"))]
#[test]
fn without_the_feature_nothing_is_supported() {
    on_page_thread(|| {
        let mut page = page();
        let got = evaluate(
            &mut page,
            "(async () => {
              const {ms, v} = await open();
              return {
                types: [VT, AT, 'video/webm; codecs=\"vp8\"'].map((t) => MediaSource.isTypeSupported(t)),
                add: tryIt(() => ms.addSourceBuffer(VT)),
                state: ms.readyState,
                tt: [typeof v.textTracks, v.textTracks === v.textTracks, 'onchange' in v.textTracks, v.textTracks.length],
              };
            })()",
        );
        assert_eq!(
            got,
            json!({"types": [false, false, false], "add": "throws NotSupportedError", "state": "open", "tt": ["object", true, true, 0]})
        );
    });
}

/// `textTracks`: an empty `TextTrackList`, the same object on every read,
/// with its members (ADR 0048 section 7; hls.js tests `'onchange' in
/// textTracks`).
#[test]
fn text_tracks_is_an_empty_list() {
    on_page_thread(|| {
        let mut page = page();
        let got = evaluate(
            &mut page,
            "(() => {
              const v = document.createElement('video');
              const t = v.textTracks;
              let fired = 0;
              t.addEventListener('change', () => fired++);
              t.dispatchEvent(new Event('change'));
              return [Object.prototype.toString.call(t), t === v.textTracks, t.length, t[0] === undefined,
                      t.getTrackById('x'), 'onaddtrack' in t, 'onremovetrack' in t, fired,
                      t instanceof EventTarget, typeof TextTrack];
            })()",
        );
        assert_eq!(
            got,
            json!([
                "[object TextTrackList]",
                true,
                0,
                true,
                null,
                true,
                true,
                1,
                true,
                "function"
            ])
        );
        // A `track` child: its `TextTrack` is in the list, with the
        // element's attributes and a `mode` that keeps its value.
        let got = evaluate(
            &mut page,
            "(() => {
              const v = document.createElement('video');
              const t = document.createElement('track');
              t.kind = 'metadata'; t.label = 'thumbnails'; t.srclang = 'en'; t.id = 'th';
              v.append(t);
              const tt = t.track;
              const before = tt.mode;
              tt.mode = 'hidden';
              tt.mode = 'bogus';
              return [v.textTracks.length, v.textTracks[0] === tt, tt === t.track,
                      v.textTracks.getTrackById('th') === tt, tt.kind, tt.label, tt.language, tt.id,
                      before, tt.mode, document.createElement('track').track.kind];
            })()",
        );
        assert_eq!(
            got,
            json!([
                1,
                true,
                true,
                true,
                "metadata",
                "thumbnails",
                "en",
                "th",
                "disabled",
                "hidden",
                "subtitles"
            ])
        );
    });
}

#[cfg(feature = "media")]
mod with_media {
    use serde_json::{Value, json};

    use super::common::media_probe::{
        Cases, Departure, answers, fuzzy_runner, load_case, run_named,
    };
    use super::common::on_page_thread;
    use super::common::probe_rows::load_cases;
    use super::{evaluate, page};

    /// In virtual time an append completes at the page time of its call
    /// (ADR 0048 section 4): `updateend` sees the same `performance.now()`.
    /// The events come in Chromium's order, and the element's metadata
    /// after the `updateend` of the init segment (`readyState` 0 in its
    /// listener).
    #[test]
    fn an_append_completes_at_the_time_of_its_call() {
        on_page_thread(|| {
            let mut page = page();
            let got = evaluate(
                &mut page,
                "(async () => {
                  const {ms, v} = await open();
                  const sb = ms.addSourceBuffer(VT);
                  const init = await fetchBytes('v-init.mp4');
                  const seg = await fetchBytes('v-0.m4s');
                  const ev = [];
                  for (const t of ['durationchange', 'resize', 'loadedmetadata', 'progress'])
                    v.addEventListener(t, () => ev.push(t + ' rs=' + v.readyState));
                  const t0 = performance.now();
                  let rsAtEnd = null;
                  sb.addEventListener('updateend', () => { rsAtEnd = v.readyState; }, {once: true});
                  ev.push(await append(sb, init));
                  const t1 = performance.now();
                  await sleep(10);
                  const t2 = performance.now();
                  ev.push(await append(sb, seg));
                  const t3 = performance.now();
                  await sleep(10);
                  return {same: [t1 - t0, t3 - t2], rsAtEnd, ev, b: ranges(sb.buffered), vb: ranges(v.buffered),
                          d: v.duration, wh: [v.videoWidth, v.videoHeight], seekable: ranges(v.seekable)};
                })()",
            );
            assert_eq!(
                got,
                json!({
                    "same": [0, 0],
                    "rsAtEnd": 0,
                    "ev": [
                        "updatestart,update,updateend",
                        "durationchange rs=1",
                        "resize rs=1",
                        "loadedmetadata rs=1",
                        "updatestart,update,updateend",
                        // After `loadeddata`, `canplay` and `canplaythrough`
                        // (M15 step 3b1; row `mux-append-order`).
                        "progress rs=4"
                    ],
                    "b": [[0.08, 1.08]],
                    "vb": [[0.08, 1.08]],
                    "d": null,
                    "wh": [320, 240],
                    "seekable": [[0, 1.08]]
                })
            );
        });
    }

    /// An append that the work budget splits into many tasks (1,000 copies
    /// of an audio segment over the same times: each frame replaces one,
    /// 22 tasks) still completes at the page time of its call, with
    /// the events of one append (ADR 0048 section 4), and buffers what one
    /// copy buffers. The time starts after `appendBuffer()` returns: the
    /// call's own copy of the 8 MB is script work, which moves the virtual
    /// clock (0.3 ms, M19 step 4a); the tasks of the append do not. The
    /// events' listeners do a little work, so the time may cross one step
    /// of `performance.now()` (0.1 ms).
    #[test]
    fn an_append_of_many_tasks_completes_at_the_time_of_its_call() {
        on_page_thread(|| {
            let mut page = page();
            let got = evaluate(
                &mut page,
                "(async () => {
                  const seg = await fetchBytes('a-0.m4s');
                  const big = new Uint8Array(seg.length * 1000);
                  for (let i = 0; i < 1000; i++) big.set(seg, i * seg.length);
                  const out = [];
                  for (const bytes of [seg, big]) {
                    const {ms} = await open();
                    const sb = ms.addSourceBuffer(AT);
                    await append(sb, await fetchBytes('a-init.mp4'));
                    const appended = append(sb, bytes);
                    const t0 = performance.now();
                    const ev = await appended;
                    out.push([ev, performance.now() - t0 <= 0.1, sb.updating, ranges(sb.buffered)]);
                  }
                  return out;
                })()",
            );
            let one = json!(["updatestart,update,updateend", true, false, [[0, 1.003]]]);
            assert_eq!(got, json!([one, one]));
        });
    }

    /// The event handler attributes of the objects work (`onsourceopen`,
    /// `onupdateend`, `onaddsourcebuffer`); an element has no such content
    /// attribute.
    #[test]
    fn event_handler_attributes() {
        on_page_thread(|| {
            let mut page = page();
            let got = evaluate(
                &mut page,
                "(async () => {
                  const log = [];
                  const ms = new MediaSource();
                  ms.onsourceopen = () => log.push('sourceopen');
                  ms.sourceBuffers.onaddsourcebuffer = () => log.push('addsourcebuffer');
                  const v = document.createElement('video');
                  document.body.append(v);
                  v.src = URL.createObjectURL(ms);
                  await sleep(10);
                  const sb = ms.addSourceBuffer(VT);
                  sb.onupdateend = () => log.push('updateend');
                  sb.appendBuffer(await fetchBytes('v-init.mp4'));
                  await sleep(10);
                  const d = document.createElement('div');
                  d.setAttribute('onupdateend', 'x');
                  return [log, typeof ms.onsourceopen, d.onupdateend];
                })()",
            );
            assert_eq!(
                got,
                json!([
                    ["sourceopen", "addsourcebuffer", "updateend"],
                    "function",
                    null
                ])
            );
        });
    }

    /// The appended buffer stays attached (Chromium does not detach it,
    /// measured); a removed buffer throws; `URL.revokeObjectURL` before the
    /// selection makes the element fail with code 4; `fetch()` of a
    /// source's URL is a network error.
    #[test]
    fn object_urls_and_removed_buffers() {
        on_page_thread(|| {
            let mut page = page();
            let got = evaluate(
                &mut page,
                "(async () => {
                  const out = {};
                  const {ms, v} = await open();
                  const sb = ms.addSourceBuffer(VT);
                  const bytes = await fetchBytes('v-init.mp4');
                  const view = new Uint8Array(bytes.buffer, 0, bytes.length);
                  await append(sb, view);
                  out.kept = [bytes.buffer.byteLength, view.byteLength];
                  ms.removeSourceBuffer(sb);
                  out.removed = [tryIt(() => sb.buffered), tryIt(() => sb.appendBuffer(bytes)), sb.updating, ms.sourceBuffers.length];
                  const ms2 = new MediaSource();
                  const url = URL.createObjectURL(ms2);
                  out.fetch = await fetch(url).then(() => 'ok', (e) => e.name);
                  const v2 = document.createElement('video');
                  v2.src = url;
                  URL.revokeObjectURL(url);
                  await new Promise((r) => v2.addEventListener('error', r, {once: true}));
                  out.revoked = [v2.error.code, v2.error.message, ms2.readyState];
                  return out;
                })()",
            );
            assert_eq!(
                got,
                json!({
                    "kept": [742, 742],
                    "removed": ["throws InvalidStateError", "throws InvalidStateError", false, 0],
                    "fetch": "TypeError",
                    "revoked": [4, "MEDIA_ELEMENT_ERROR: Format error", "closed"]
                })
            );
        });
    }

    /// The types that Chromium supports and swb does not: no byte stream
    /// parser for them in M15 (ADR 0048 section 1; backlog).
    const UNSUPPORTED: &[&str] = &[
        "audio/aac",
        "audio/mp4; codecs=\"Opus\"",
        "audio/mp4; codecs=\"flac\"",
        "audio/mp4; codecs=\"opus\"",
        "audio/mpeg",
        "video/mp2t",
        "video/mp2t; codecs=\"avc1.64001e,mp4a.40.2\"",
        "audio/webm; codecs=\"opus\"",
        "audio/webm; codecs=\"vorbis\"",
        "video/mp4; codecs=\"av01.0.05M.08\"",
        "video/mp4; codecs=\"av01.0.08M.08\"",
        "video/mp4; codecs=\"av01.0.12M.10\"",
        "video/mp4; codecs=\"avc1.64001e,opus\"",
        "video/mp4; codecs=\"vp09.00.10.08\"",
        "video/mp4; codecs=\"vp09.00.10.08,opus\"",
        "video/webm; codecs=\"av01.0.05M.08\"",
        "video/webm; codecs=\"opus\"",
        "video/webm; codecs=\"vp09.00.10.08\"",
        "video/webm; codecs=\"vp09.00.10.08,opus\"",
        "video/webm; codecs=\"vp8\"",
        "video/webm; codecs=\"vp8,vorbis\"",
        "video/webm; codecs=\"vp9\"",
        "video/webm; codecs=\"vp9,opus\"",
    ];

    /// What swb answers where it departs from Chromium's row, each with its
    /// reason.
    fn departures() -> Vec<Departure> {
        let mut table: Vec<Departure> = Vec::new();
        let mut add = |case: &'static str, row: usize, pointer: &str, value: Value| {
            table.push(Departure::new(case, row, pointer, value));
        };
        for (index, type_) in UNSUPPORTED.iter().enumerate() {
            let key = format!("/{}", type_.replace('~', "~0").replace('/', "~1"));
            // The first seven are rows of the first case.
            let case = if index < 7 {
                "is-type-supported-h264-aac"
            } else {
                "is-type-supported-other"
            };
            add(case, 0, &key, json!(false));
        }
        // `canPlayType` answers "" for HLS (owner, 2026-11-20).
        add(
            "is-type-supported-h264-aac",
            1,
            "/application~1vnd.apple.mpegurl",
            json!(""),
        );
        // No workers, no `MediaSourceHandle` (ADR 0048 section 1); the
        // element has no `srcObject`, `requestVideoFrameCallback` or
        // `getVideoPlaybackQuality` (not in M15).
        add("api-surface", 0, "/canWorker", json!(false));
        add("api-surface", 0, "/handle", json!("undefined"));
        add("api-surface", 0, "/handleProto", Value::Null);
        add("api-surface", 0, "/rvfc", json!(false));
        add("api-surface", 0, "/srcObject", json!(false));
        add("api-surface", 0, "/vpq", json!(false));
        // The probe loads this case (no files) from a file, so its origin
        // is "null"; the test's site serves every case over HTTP.
        add(
            "initial-state",
            0,
            "/urlShape",
            json!("blob:http://ORIGIN/UUID"),
        );
        // WebM is not supported, so its buffers are not added; and swb's
        // limit is 32 buffers per source (ADR 0048 section 8).
        add(
            "add-source-buffer-errors",
            0,
            "/webm",
            json!("throws NotSupportedError"),
        );
        add("add-source-buffer-errors", 0, "/afterWebm", json!(0));
        add(
            "add-source-buffer-errors",
            0,
            "/secondVideoWebm",
            json!("throws NotSupportedError"),
        );
        add("add-source-buffer-errors", 0, "/afterSecond", json!(0));
        add("add-source-buffer-errors", 0, "/final", json!(1));
        add(
            "add-source-buffer-errors",
            1,
            "/many",
            json!("throws QuotaExceededError"),
        );
        add("add-source-buffer-errors", 1, "/list", json!(32));
        add("change-type", 0, "/webm", json!("throws NotSupportedError"));
        // The evaluation of swb's page is serialized when the page's loop
        // sees the promise settled, after the tasks that the last lines
        // queued (the growth of the duration by `v-2.m4s`, and the last
        // `endOfStream()`); Playwright serializes at the settlement.
        let ended = json!([
            "ms.sourceended",
            "v.durationchange",
            "ms.sourceopen",
            "v.durationchange",
            "ms.sourceended"
        ]);
        add("end-of-stream", 0, "/ev", ended.clone());
        add("end-of-stream", 0, "/evAfter", ended);
        // The gap that joins two ranges: swb's rule is the largest frame
        // duration of the track (40 ms and 21.3 ms frames match Chromium
        // exactly); Mux's video, whose largest frame lasts 74 ms, joins
        // gaps up to 0.1 s in Chromium (not 0.15 s), a rule that is not
        // known (backlog).
        add(
            "mux-merge-mixed-durations",
            0,
            "/0.08",
            json!([[0.043, 4.005], [4.085, 8.089]]),
        );
        add(
            "mux-merge-mixed-durations",
            0,
            "/0.1",
            json!([[0.043, 4.005], [4.105, 8.109]]),
        );
        table.extend(playback_departures());
        table
    }

    /// The departures of playback (M15 step 3b1), as [`departures`].
    fn playback_departures() -> Vec<Departure> {
        let mut table: Vec<Departure> = Vec::new();
        let mut add = |case: &'static str, row: usize, pointer: &str, value: Value| {
            table.push(Departure::new(case, row, pointer, value));
        };
        // In virtual time the pipeline decodes an
        // append before the page's next fetch completes (`Page`'s hold of
        // the completions): the events of the first data follow the first
        // media segment. Chromium's came after the last append and
        // `endOfStream()` here (its muxed preroll took longer than the local
        // fetches; in the other rows they come before the next append).
        add(
            "play-to-end-muxed",
            0,
            "/ev",
            json!([
                "durationchange rs=1 ct=0",
                "resize rs=1 ct=0 320x240",
                "loadedmetadata rs=1 ct=0",
                "loadeddata rs=4 ct=0",
                "canplay rs=4 ct=0",
                "canplaythrough rs=4 ct=0",
                "durationchange rs=4 ct=0",
                "play rs=4 ct=0",
                "playing rs=4 ct=0",
                "pause rs=4 ct=4",
                "ended rs=4 ct=4"
            ]),
        );
        // A seek to the start of the second-to-last frame of the data
        // (2.0 s, data to 2.08 s): FFmpeg's H.264 decoder holds the last two
        // frames of the test stream back without a drain (B-frames), so the
        // frame at 2.0 s is not decoded and the seek waits; Chromium shows
        // it (from 2.01 s on Chromium waits too).
        add("ready-state-near-buffer-end", 0, "/t2", json!([1, true, 2]));
        // `currentTime` 0.6 s after `play()` (floored to 0.01): Chromium's
        // real-time clock gave 0.59 in one of 14 rows; swb's virtual time
        // gives 0.6 in each.
        add(
            "start-gap-threshold",
            0,
            "/off0.7/after",
            json!([4, 0.6, false]),
        );
        table
    }

    /// Runs every case of `probe` against `answers` with the departures.
    fn run(probe: &'static str, data: &'static str, skip: &[&str]) -> Vec<String> {
        run_named(
            probe,
            data,
            &Cases::AllBut(skip),
            departures(),
            fuzzy_runner(probe),
        )
    }

    #[test]
    fn mse_support_matches_chromium() {
        let failures = run(
            "tools/probes/mse-support.json",
            include_str!("data/mse-support.json"),
            // A MediaSource made in a dedicated worker: swb has no workers.
            &["media-source-in-a-dedicated-worker"],
        );
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn mse_lifecycle_matches_chromium() {
        let failures = run(
            "tools/probes/mse-lifecycle.json",
            include_str!("data/mse-lifecycle.json"),
            &[],
        );
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// The quota and eviction rows need the noise streams that
    /// `tools/media/generate.py local/mse-noise-*` makes in
    /// `out/media-local/` (not committed): without them the test says so
    /// and checks nothing.
    #[test]
    fn mse_quota_matches_chromium() {
        let local = super::common::repo_root().join("out/media-local/mse-noise-v-0.m4s");
        if !local.exists() {
            eprintln!("skipped: out/media-local/mse-noise-* is not there (local streams)");
            return;
        }
        let failures = run(
            "tools/probes/mse-quota.json",
            include_str!("data/mse-quota.json"),
            // Nine videos of 150 MiB each in one page: swb's track buffers
            // share the page's media budget of 512 MiB (ADR 0048 section
            // 5), and a removed element keeps its source, so the fourth
            // fill stops early. The rule of the case (whole GOPs before
            // the playhead) is tested in `swb_media::mse` with the same
            // numbers (`eviction_takes_gops_before_the_playhead`).
            &["eviction-after-current-time"],
        );
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// Mux's real segments of videojs.org (local fixtures
    /// `fixtures/js/videojs` and `fixtures/js/videojs-player`, not
    /// committed): without them the test says so and checks nothing.
    #[test]
    fn mse_real_matches_chromium() {
        let root = super::common::repo_root();
        let local = [
            "fixtures/js/videojs/files/164016c218d57ce6.bin",
            "fixtures/js/videojs-player/files/c718c822ba88b7fb.bin",
        ];
        if local.iter().any(|f| !root.join(f).exists()) {
            eprintln!("skipped: the local fixtures of videojs.org are not there");
            return;
        }
        let failures = run(
            "tools/probes/mse-real.json",
            include_str!("data/mse-real.json"),
            &[],
        );
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// Playback from the track buffers (M15 steps 3b1 and 3b2: also a new
    /// initialization segment of another frame size while playing, with and
    /// without `changeType`).
    #[test]
    fn mse_playback_matches_chromium() {
        let failures = run(
            "tools/probes/mse-playback.json",
            include_str!("data/mse-playback.json"),
            // The pixels at paused times: the case waits for
            // `requestVideoFrameCallback`, which swb does not have (backlog);
            // `frames_at_paused_times` below compares the pixels.
            &["frames-at-paused-times"],
        );
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// The case `frames-at-paused-times` without
    /// `requestVideoFrameCallback` (swb has none; the case's timer of 1.5 s
    /// stands in): four videos fed from the track buffers and seeked to 0.5,
    /// 1.5, 2.5 and 3.5 s show Chromium's pixels at the probe's points,
    /// within the 3 levels of ADR 0047 section 9.
    #[test]
    fn frames_at_paused_times() {
        let probe = "tools/probes/mse-playback.json";
        let cases = load_cases(probe, answers(include_str!("data/mse-playback.json")));
        let (case, answer) = cases
            .into_iter()
            .find(|(c, _)| c["name"] == "frames-at-paused-times")
            .unwrap();
        on_page_thread(move || {
            let (mut page, _site) = load_case(probe, case);
            let js = case["measure"][0]["js"].as_str().unwrap().replace(
                "v.requestVideoFrameCallback(() => { clearTimeout(t); res(); });",
                "",
            );
            assert!(!js.contains("requestVideoFrameCallback"));
            let got = evaluate(&mut page, &js);
            assert_eq!(got, answer["results"][0]["value"]);
            let shot = page.screenshot(false).unwrap();
            let mut failures = Vec::new();
            for row in answer["results"].as_array().unwrap().iter().skip(1) {
                let area = &row["area"];
                let (ax, ay) = (area[0].as_f64().unwrap(), area[1].as_f64().unwrap());
                let points = row["points"].as_array().unwrap();
                let pixels = row["pixels"].as_array().unwrap();
                for (point, want) in points.iter().zip(pixels) {
                    let x = (ax + point[0].as_f64().unwrap()) as u32;
                    let y = (ay + point[1].as_f64().unwrap()) as u32;
                    let p = shot.pixel(x, y).unwrap().demultiply();
                    let got = [p.red(), p.green(), p.blue()];
                    let close = got
                        .iter()
                        .zip(want.as_array().unwrap())
                        .all(|(g, w)| (i64::from(*g) - w.as_i64().unwrap()).abs() <= 3);
                    if !close {
                        failures.push(format!(
                            "{} at {point}: {got:?}, Chromium {want}",
                            row["label"]
                        ));
                    }
                }
            }
            assert!(failures.is_empty(), "{}", failures.join("\n"));
        });
    }

    #[test]
    fn mse_buffers_match_chromium() {
        let failures = run(
            "tools/probes/mse-buffers.json",
            include_str!("data/mse-buffers.json"),
            &[],
        );
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// A time that no `i64` of microseconds holds is after every frame, not
    /// 0: `appendWindowStart = 1e13` drops every frame and
    /// `remove(1e13, Infinity)` removes nothing. An append of more bytes
    /// than the audio quota throws `QuotaExceededError`.
    #[test]
    fn times_past_the_range_are_the_end_of_time() {
        on_page_thread(|| {
            let mut page = page();
            let got = evaluate(
                &mut page,
                "(async () => {
                  const {ms, v} = await open();
                  const sb = ms.addSourceBuffer(VT);
                  await append(sb, await fetchBytes('v-init.mp4'));
                  await append(sb, await fetchBytes('v-0.m4s'));
                  const out = {before: ranges(sb.buffered)};
                  ms.duration = Infinity;
                  await new Promise((r) => { sb.addEventListener('updateend', r, {once: true}); sb.remove(1e13, Infinity); });
                  out.removed = ranges(sb.buffered);
                  sb.appendWindowStart = 1e13;
                  out.window = [sb.appendWindowStart, await append(sb, await fetchBytes('v-1.m4s')), ranges(sb.buffered)];
                  const audio = ms.addSourceBuffer(AT);
                  out.big = tryIt(() => audio.appendBuffer(new Uint8Array(12 * 1000 * 1000)));
                  out.updating = audio.updating;
                  return out;
                })()",
            );
            assert_eq!(
                got,
                json!({
                    "before": [[0.08, 1.08]],
                    "removed": [[0.08, 1.08]],
                    "window": [10_000_000_000_000_i64, "updatestart,update,updateend", [[0.08, 1.08]]],
                    "big": "throws QuotaExceededError",
                    "updating": false
                })
            );
        });
    }

    /// `addSourceBuffer` throws `QuotaExceededError` at 4,096 buffers in
    /// the document (32 sources of 32 buffers do not reach it, 129 do).
    #[test]
    fn the_buffers_of_a_document_are_bounded() {
        on_page_thread(|| {
            let mut page = page();
            let got = evaluate(
                &mut page,
                "(async () => {
                  let count = 0;
                  let error = null;
                  for (let s = 0; s < 130 && !error; s++) {
                    const {ms} = await open();
                    for (let i = 0; i < 32 && !error; i++) {
                      error = tryIt(() => { ms.addSourceBuffer(VT); count++; });
                      if (typeof error !== 'string') error = null;
                    }
                  }
                  return [count, error];
                })()",
            );
            assert_eq!(got, json!([4096, "throws QuotaExceededError"]));
        });
    }

    /// Every path that ends the bytes of a buffer early gives its lease
    /// back: the page's budget is where it was after each (ADR 0048
    /// section 5).
    #[test]
    fn the_budget_comes_back_on_every_path() {
        on_page_thread(|| {
            let mut page = page();
            let base = page.media_budget_used();
            let scenarios = [
                // abort() in the middle of an append, then the buffer goes.
                "sb.appendBuffer(seg); sb.abort(); await sleep(10); ms.removeSourceBuffer(sb);",
                // A failed append (noise after the init segment).
                "await append(sb, new Uint8Array(4096).fill(7)); ms.removeSourceBuffer(sb);",
                // removeSourceBuffer during an append.
                "sb.appendBuffer(seg); ms.removeSourceBuffer(sb); await sleep(10);",
                // The buffer with frames in it, then removed.
                "await append(sb, seg); ms.removeSourceBuffer(sb);",
                // The detach by a load of the element.
                "await append(sb, seg); v.removeAttribute('src'); v.load(); await sleep(10);",
                // A moof with its end missing (the parser holds its bytes).
                "await append(sb, seg.subarray(0, 300)); ms.removeSourceBuffer(sb);",
            ];
            for js in scenarios {
                let got = evaluate(
                    &mut page,
                    &format!(
                        "(async () => {{
                          const {{ms, v}} = await open();
                          const sb = ms.addSourceBuffer(VT);
                          await append(sb, await fetchBytes('v-init.mp4'));
                          const seg = await fetchBytes('v-0.m4s');
                          {js}
                          return 'done';
                        }})()"
                    ),
                );
                assert_eq!(got, json!("done"), "{js}");
                // The packet feed may still hold its copy of the GOP that it
                // started (ADR 0048 section 6): its bytes stay charged until
                // it has fed them or its pipeline closed (both on its own
                // thread, so the test waits a little).
                wait_for_budget(&page, base, js);
            }
            // The drop of the document: frames stay in a buffer, then the
            // page navigates.
            let got = evaluate(
                &mut page,
                "(async () => {
                  const {ms} = await open();
                  const sb = ms.addSourceBuffer(VT);
                  await append(sb, await fetchBytes('v-init.mp4'));
                  await append(sb, await fetchBytes('v-0.m4s'));
                  window.keep = ms;
                  return 'done';
                })()",
            );
            assert_eq!(got, json!("done"));
            assert!(page.media_budget_used() > base);
            page.navigate(super::Url::parse(&super::MediaSite::page_url("case-1")).unwrap());
            assert!(page.wait_until_loaded(super::Duration::from_secs(20)));
            wait_for_budget(&page, base, "navigation");
        });
    }

    /// Waits until the page's media budget is at `base` again (at most 10
    /// s of real time).
    fn wait_for_budget(page: &super::Page, base: usize, what: &str) {
        let started = std::time::Instant::now();
        while page.media_budget_used() != base {
            assert!(
                started.elapsed() < super::Duration::from_secs(10),
                "{what}: {} bytes stay charged",
                page.media_budget_used() - base
            );
            std::thread::sleep(super::Duration::from_millis(5));
        }
    }
}
