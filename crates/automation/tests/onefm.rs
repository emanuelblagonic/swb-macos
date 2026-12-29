//! M16 step 3c, works item 1: the 1.fm station page (`https://www.1.fm/station/chilloutlounge`,
//! target 10) with JavaScript on, against Chromium's replay of the same fixture with the stream
//! served as a live stream. The local fixture is `fixtures/js/onefm-chilloutlounge` (git-ignored;
//! the tests skip when it is missing, and in a build without the feature `media`). The fixture has
//! no stream, so a route (`swb --replay-route`, `swbtools replay --live-route`: the requests to
//! `strm*.1.fm` go to a local server) sends the page's `Audio` to a server on 127.0.0.1 that
//! serves the committed test stream `fixtures/media/live-mp3.mp3` as a station does (`HTTP/1.0
//! 200`, no length, the whole file at once, then the close). The page loads at 1280 x 800 with the
//! page clock at the `captured` time and 1.5 s of page time after the load; the groups of
//! `tools/probes/onefm-steps.json` (a click on play, stop, play again, stop again) then run, each
//! step followed by the pause of `swbtools replay` in page time. The pipelines decode in real time.
//!
//! The data (`data/onefm-chromium.json`) come from `tools/onefm_records.py records` (three runs of
//! Chromium 148 with `tools/probes/onefm-states.js` as the init script; the runs agree in the
//! first view and in the order of the events). What the tests check:
//!
//! - [`the_first_view_equals_chromiums`]: the title, the hero's state (the play button), the
//!   landmark rectangles (within [`RECT_TOLERANCE`]; the differences that the page has are
//!   listed in [`RECT_DEPARTURES`]) and 95 pixel points of Chromium's screenshot (a channel may
//!   differ by `PIXEL_TOLERANCE`); no console error.
//! - [`play_stop_and_play_again_go_as_in_chromium`]: a click on play makes an `Audio`, calls
//!   `play()`, shows the spinner (`loadingStation`, a `progressbar`) and then, when `play()`
//!   resolves, the stop button; stop calls `pause()`, sets `src` to `""` and shows the play
//!   button; play again and stop again the same. Every phase has the events of Chromium's runs
//!   in the same order, with the times (ms after the click) in order and none later than
//!   [`LATE_BOUND_MS`] after the greatest time of Chromium's runs (no lower window: the test
//!   must hold under load); the pixels after play (the player bar) equal Chromium's.
//!
//! The page's Socket.IO client opens a `WebSocket` after the click for the "now playing" data.
//! In a replay the socket fails at once (ADR 0072 section 7) and the client does not go on to
//! polling (the engine's `engineio_polling.rs`), as in Chromium's replay. The test does not look
//! at it.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use common::records::paced;
use common::{
    console_errors, fixture, load_at_capture_animated, load_at_capture_real_time, on_page_thread,
    pixel_mismatches, replay_with_init_script, step_groups, value,
};
use serde_json::{Value, json};
use swb_automation::run_steps;
use swb_engine::Page;
use swb_net::{Fetcher, RouteFetcher};

/// Chromium's data.
const CHROMIUM: &str = include_str!("data/onefm-chromium.json");

/// The groups of steps (the file that `swbtools replay --steps` runs).
const STEPS: &str = include_str!("../../../tools/probes/onefm-steps.json");

/// The script that records the hero's states and the media calls (`swbtools replay
/// --init-script`).
const STATES: &str = include_str!("../../../tools/probes/onefm-states.js");

/// The pause after each step, in ms of page time (`swbtools replay`).
const PAUSE_MS: u64 = 300;

/// The largest difference of a coordinate or a size in a landmark rectangle, in CSS px.
const RECT_TOLERANCE: f64 = 0.5;

/// Landmarks whose rectangle differs from Chromium's by more than [`RECT_TOLERANCE`]: the
/// selector and the index, with the cause. A listed landmark that now agrees fails the test.
/// Empty since step 4 (no landmark differs now); the mechanism stays for a later page change.
const RECT_DEPARTURES: &[(&str, u64, &str)] = &[];

/// The most that an event of a phase may come after the greatest time of Chromium's runs, in
/// ms after the click of the phase (page time). Only an upper bound: `just check` runs other
/// test binaries at the same time, and under 20 busy loops the events of swb came 100 ms and
/// more later than idle (a state 116 ms after the click that is 13 ms in Chromium; `playing` at
/// 142 ms against 61), so a window of a few tens of ms around Chromium's times fails under
/// load. The bound is 1.5 s, which is 15 times the delay that was measured under load and
/// equal to the shortest wait after a click in `onefm-steps.json`: an event that comes later
/// (the spinner or `playing` that never comes is missing altogether and fails the order check)
/// is a defect, not a slow machine. The precise times are in the notes of the step and in
/// `tools/onefm_records.py`.
const LATE_BOUND_MS: i64 = 1500;

/// The server of the stream: the committed test stream, as a station sends it. One thread per
/// connection; it stops when dropped.
struct Station {
    url: String,
    stop: Arc<AtomicBool>,
    requests: Arc<std::sync::atomic::AtomicUsize>,
}

impl Station {
    fn start() -> Station {
        let file = std::fs::read(common::repo_root().join("fixtures/media/live-mp3.mp3")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/stream", listener.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (flag, count) = (stop.clone(), requests.clone());
        std::thread::spawn(move || {
            let file = Arc::new(file);
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        count.fetch_add(1, Ordering::Relaxed);
                        let (file, flag) = (file.clone(), flag.clone());
                        std::thread::spawn(move || serve_connection(stream, &file, &flag));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Station {
            url,
            stop,
            requests,
        }
    }
}

/// Answers one connection of the station: reads the request head, sends the head of a
/// station's answer and the whole file, and closes. Ends early when `flag` is set and a write
/// times out.
fn serve_connection(mut stream: TcpStream, file: &[u8], flag: &AtomicBool) {
    stream.set_nonblocking(false).unwrap();
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            _ => return,
        }
    }
    let status = "HTTP/1.0 200 OK\r\nContent-Type: audio/mpeg\r\n\
                  Cache-Control: no-cache\r\nAccept-Ranges: none\r\n\
                  Connection: close\r\n\r\n";
    // A client that stops reading (the page dropped the element) makes the write fail or
    // block; the timeout and the flag end it.
    stream
        .set_write_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    if stream.write_all(status.as_bytes()).is_err() {
        return;
    }
    for part in file.chunks(16 * 1024) {
        while let Err(error) = stream.write_all(part) {
            let timed_out = matches!(
                error.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            );
            if !timed_out || flag.load(Ordering::Relaxed) {
                return;
            }
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

impl Drop for Station {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The page, loaded as `swb --headless --js --now CAPTURED --settle-ms 1500` (with
/// `--virtual-time` unless `real_time`) with the route of the stream to `station` and the init
/// script. `None` (the test skips) without the fixture or without media.
fn station_page(station: &Station, real_time: bool) -> Option<Page> {
    let Some(dir) = fixture("onefm-chilloutlounge") else {
        eprintln!("skipped: fixtures/js/onefm-chilloutlounge is missing");
        return None;
    };
    let route = format!(r"strm\d+\.1\.fm/={}", station.url);
    let routes = RouteFetcher::parse_all(&[route]).unwrap();
    let fetcher: Arc<dyn Fetcher> =
        Arc::new(RouteFetcher::new(replay_with_init_script(&dir, STATES), routes).unwrap());
    let settle = Duration::from_millis(1500);
    let mut page = if real_time {
        load_at_capture_real_time(&dir, settle, fetcher)
    } else {
        load_at_capture_animated(&dir, settle, fetcher, false)
    };
    let media = value(
        &mut page,
        "document.createElement('audio').canPlayType('audio/mpeg')",
    );
    if media == json!("") {
        eprintln!("skipped: this build has no media (the Cargo feature `media`)");
        return None;
    }
    Some(page)
}

/// `window.__ofm.dump()` of the page, parsed.
fn dump(page: &mut Page) -> Value {
    let text = value(page, "window.__ofm.dump()");
    serde_json::from_str(text.as_str().unwrap()).unwrap()
}

/// The pixel points of one group of Chromium's data: the points and the expected colors
/// (`{"x,y": [r, g, b]}`).
fn points(chromium: &Value, group: &str) -> (Vec<common::Point>, Value) {
    let mut points = Vec::new();
    let mut colors = serde_json::Map::new();
    for point in chromium["pixels"][group].as_array().unwrap() {
        let n: Vec<u64> = point
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap())
            .collect();
        let name = format!("{},{}", n[0], n[1]);
        points.push((name.clone(), n[0] as u32, n[1] as u32));
        colors.insert(name, json!([n[2], n[3], n[4]]));
    }
    (points, Value::Object(colors))
}

/// The differences of the rectangles of the first view.
fn rect_problems(want: &Value, got: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    let (want, got) = (want.as_array().unwrap(), got.as_array().unwrap());
    if want.len() != got.len() {
        problems.push(format!(
            "{} rectangles in Chromium, {} in swb",
            want.len(),
            got.len()
        ));
    }
    for (w, g) in want.iter().zip(got) {
        let (selector, index) = (w[0].as_str().unwrap(), w[1].as_u64().unwrap());
        if (g[0].as_str(), g[1].as_u64()) != (Some(selector), Some(index)) {
            problems.push(format!("{selector} {index}: swb has {} {}", g[0], g[1]));
            continue;
        }
        let off = (2..6)
            .any(|i| (w[i].as_f64().unwrap() - g[i].as_f64().unwrap()).abs() > RECT_TOLERANCE);
        let departure = RECT_DEPARTURES
            .iter()
            .find(|(s, i, _)| *s == selector && *i == index);
        match (off, departure) {
            (true, None) => problems.push(format!("{selector} {index}: swb {g}, Chromium {w}")),
            (false, Some((_, _, cause))) => {
                problems.push(format!(
                    "{selector} {index} agrees now ({cause}): remove its departure"
                ));
            }
            _ => {}
        }
    }
    problems
}

#[test]
fn the_first_view_equals_chromiums() {
    on_page_thread(|| {
        let station = Station::start();
        let Some(mut page) = station_page(&station, false) else {
            return;
        };
        let chromium: Value = serde_json::from_str(CHROMIUM).unwrap();
        let view = value(&mut page, "JSON.parse(window.__ofm.view())");
        let want = &chromium["view"];
        assert_eq!(view["title"], want["title"]);
        assert_eq!(view["url"], want["url"]);
        assert_eq!(view["hero"], want["hero"]);
        assert_eq!(
            rect_problems(&want["rects"], &view["rects"]),
            Vec::<String>::new()
        );
        let (points, colors) = points(&chromium, "load");
        let problems = pixel_mismatches(
            "first view",
            &mut page,
            &points,
            &colors,
            common::PIXEL_TOLERANCE,
        );
        assert_eq!(
            problems.iter().map(|(_, m)| m.as_str()).collect::<Vec<_>>(),
            Vec::<&str>::new()
        );
        assert_eq!(console_errors(&page), Vec::<String>::new());
        // The page makes no element before the click: the stream is not requested.
        assert_eq!(station.requests.load(Ordering::Relaxed), 0);
    });
}

#[test]
fn play_stop_and_play_again_go_as_in_chromium() {
    on_page_thread(|| {
        let station = Station::start();
        let Some(mut page) = station_page(&station, true) else {
            return;
        };
        let chromium: Value = serde_json::from_str(CHROMIUM).unwrap();
        let mut problems = Vec::new();
        for (name, steps) in step_groups(STEPS) {
            run_steps(&mut page, &paced(&steps, PAUSE_MS)).unwrap();
            let got = dump(&mut page);
            problems.extend(phase_problems(
                &name,
                &chromium["phases"][&name],
                &got["phases"][&name],
            ));
            if name == "play" {
                // The state after the click on play has the player bar at the bottom.
                let (points, colors) = points(&chromium, "play");
                problems.extend(
                    pixel_mismatches(
                        "after play",
                        &mut page,
                        &points,
                        &colors,
                        common::PIXEL_TOLERANCE,
                    )
                    .into_iter()
                    .map(|(_, m)| m),
                );
            }
        }
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(dump(&mut page)["elements"], chromium["elements"]);
        // The replay refuses the page's socket, and the page and swb say so, as in Chromium:
        // swb's line for the failed socket and the page's Socket.IO line.
        let mut errors = console_errors(&page);
        errors.retain(|line| {
            !line.starts_with("WebSocket connection to 'wss://www.1.fm/socket.io/")
                && !line.starts_with(
                    "%c[Socket.IO] Connection error: color: red [Error: websocket error]",
                )
        });
        assert_eq!(errors, Vec::<String>::new());
        // Each `Audio` of the page asked the station for the stream (the ones that the stop
        // makes load as `auto`, too); a connection that the page dropped is closed by it.
        assert!(station.requests.load(Ordering::Relaxed) >= 3);
    });
}

/// The events of a phase: the same sequence as Chromium's, each within the tolerance.
fn phase_problems(name: &str, want: &Value, got: &Value) -> Vec<String> {
    let want = want.as_array().unwrap();
    let got = got.as_array().unwrap();
    let names = |events: Vec<String>| events.join(" | ");
    let want_names = names(
        want.iter()
            .map(|e| e[0].as_str().unwrap().to_owned())
            .collect(),
    );
    let got_names = names(
        got.iter()
            .map(|e| e["ev"].as_str().unwrap().to_owned())
            .collect(),
    );
    if want_names != got_names {
        return vec![format!(
            "{name}: swb's events\n  {got_names}\nChromium's\n  {want_names}"
        )];
    }
    // The times are ms after the click of the phase. The events come in the order of their
    // times, none before the click, none later than the bound after Chromium's latest.
    let mut problems = Vec::new();
    let mut previous = 0;
    for (w, g) in want.iter().zip(got) {
        let greatest = w[2].as_i64().unwrap();
        let t = g["t"].as_i64().unwrap();
        if t < previous || t > greatest + LATE_BOUND_MS {
            problems.push(format!(
                "{name}: {} at {t} ms (the event before it at {previous} ms), Chromium {} to \
                 {greatest} ms, bound {LATE_BOUND_MS} ms after",
                w[0], w[1]
            ));
        }
        previous = t;
    }
    problems
}
