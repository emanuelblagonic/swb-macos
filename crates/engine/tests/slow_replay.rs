//! The slow replay in page time (M15 step 6b, ADR 0048 "Implementation
//! notes (M15 step 6b)"): a request that a rule makes late is answered that
//! much later on the page's clock. In virtual time the clock jumps, so a
//! delay of 6 s takes no real time and gives the same page time in every
//! run; the page thread never sleeps. The rules are those of the replay
//! tool's `--slow` (`swb_net::SlowRules`).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use swb_engine::{ClockMode, Page, PageClock, Size, Url};
use swb_net::{Fetcher, Headers, NetError, Request, Response, SlowFetcher, SlowRules};

mod common;
use common::{finish_loading, new_page, on_page_thread, value};

const PAGE: &str = "https://site.test/page.html";

/// Serves `PAGE` with the HTML it was made with, `/s.js` as a script that
/// logs, and any other path as a body of `size` bytes.
struct Site {
    html: String,
    size: usize,
}

impl Fetcher for Site {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let (content_type, body) = match request.url.path() {
            "/page.html" => ("text/html", self.html.as_bytes().to_vec()),
            "/s.js" => (
                "text/javascript",
                b"window.LOG.push('script ' + Math.round(performance.now()));".to_vec(),
            ),
            "/f.html" => ("text/html", b"<!DOCTYPE html><p>frame</p>".to_vec()),
            // A frame document with a script that logs in its parent.
            "/g.html" => (
                "text/html",
                b"<!DOCTYPE html><p>frame</p><script src='/fs.js'></script>".to_vec(),
            ),
            "/fs.js" => (
                "text/javascript",
                b"parent.LOG.push('frame-script ' + Math.round(parent.performance.now()));"
                    .to_vec(),
            ),
            "/b.html" => (
                "text/html",
                b"<!DOCTYPE html><script>window.LOG = [];</script><p>second</p>".to_vec(),
            ),
            _ => ("application/octet-stream", vec![7; self.size]),
        };
        let headers: Headers = [
            ("content-type", content_type),
            ("access-control-allow-origin", "*"),
        ]
        .into_iter()
        .collect();
        Ok(Response {
            url: request.url.clone(),
            status: 200,
            headers,
            body,
            redirected: false,
        })
    }
}

/// A page with a virtual clock and the rules `rules`.
fn open(html: &str, size: usize, rules: &[&str], wait_for_load: bool) -> Page {
    open_with(ClockMode::Virtual, html, size, rules, wait_for_load)
}

fn open_with(
    mode: ClockMode,
    html: &str,
    size: usize,
    rules: &[&str],
    wait_for_load: bool,
) -> Page {
    let site = Site {
        html: html.to_owned(),
        size,
    };
    let fetcher: Arc<dyn Fetcher> = if rules.is_empty() {
        Arc::new(site)
    } else {
        Arc::new(SlowFetcher::new(
            Arc::new(site),
            SlowRules::parse_all(rules).unwrap(),
        ))
    };
    let mut page = new_page(fetcher, 2, Size::new(600.0, 400.0));
    page.set_javascript(true);
    page.set_clock(PageClock::new(mode, Some(1_767_225_600_000.0)));
    page.navigate(Url::parse(PAGE).unwrap());
    if wait_for_load {
        finish_loading(&mut page, Duration::from_secs(20));
    }
    page
}

/// A page that fetches `paths` with `XMLHttpRequest` at its start and logs
/// `PATH TIME` (the page time in ms, rounded) when each one loads.
fn fetching(paths: &[&str]) -> String {
    let list = paths
        .iter()
        .map(|p| format!("'{p}'"))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "<!DOCTYPE html><script>window.LOG = [];
         for (const p of [{list}]) {{
           const x = new XMLHttpRequest();
           x.open('GET', p);
           x.responseType = 'arraybuffer';
           x.onload = () => LOG.push(p + ' ' + Math.round(performance.now()) + ' ' + x.response.byteLength);
           x.onerror = () => LOG.push(p + ' error');
           x.send();
         }}</script>"
    )
}

fn run(page: &mut Page, ms: u64) {
    page.run_event_loop(Duration::from_millis(ms), Duration::from_secs(20));
}

/// The log of the page as `(name, time)` pairs, in order.
fn log(page: &mut Page) -> Vec<(String, u64)> {
    let text = value(page, "LOG.join('|')");
    let text: String = serde_json::from_str(&text).unwrap();
    text.split('|')
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            let mut parts = entry.split(' ');
            let name = parts.next().unwrap().to_owned();
            (name, parts.next().map_or(0, |t| t.parse().unwrap_or(0)))
        })
        .collect()
}

#[test]
fn a_delay_of_6_seconds_is_6_seconds_of_page_time_and_no_real_time() {
    on_page_thread(|| {
        let html = fetching(&["/seg/1.m4s", "/seg/2.m4s"]);
        let mut page = open(&html, 100, &["delay=6000,match=/seg/1"], false);
        let started = Instant::now();
        run(&mut page, 10_000);
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "no real waiting: {:?}",
            started.elapsed()
        );
        let entries = log(&mut page);
        assert_eq!(entries.len(), 2, "{entries:?}");
        // The answer that no rule delays comes first, at the page's start;
        // the late one comes 6000 ms after it started.
        let (first, second) = (&entries[0], &entries[1]);
        assert_eq!(first.0, "/seg/2.m4s");
        assert_eq!(second.0, "/seg/1.m4s");
        assert!(second.1 >= first.1 + 5990, "{entries:?}");
        assert!(second.1 <= first.1 + 6050, "{entries:?}");
    });
}

#[test]
fn the_time_is_the_same_in_every_run() {
    on_page_thread(|| {
        let html = fetching(&["/seg/1.m4s"]);
        let times: Vec<u64> = (0..3)
            .map(|_| {
                let mut page = open(&html, 100, &["delay=2500,match=/seg/1"], false);
                run(&mut page, 5000);
                log(&mut page)[0].1
            })
            .collect();
        assert_eq!(times[0], times[1]);
        assert_eq!(times[1], times[2]);
        assert!((2500..2600).contains(&times[0]), "{times:?}");
    });
}

#[test]
fn the_delay_adds_the_size_over_the_rate() {
    on_page_thread(|| {
        let html = fetching(&["/seg/1.m4s"]);
        // 3000 bytes at 1000 bytes per second: 3 s, and 500 ms.
        let mut page = open(&html, 3000, &["delay=500,rate=1000,match=/seg/1"], false);
        run(&mut page, 10_000);
        let entries = log(&mut page);
        assert!((3500..3600).contains(&entries[0].1), "{entries:?}");
    });
}

#[test]
fn after_and_count_choose_the_late_requests() {
    on_page_thread(|| {
        let html = fetching(&["/a/0", "/a/1", "/a/2", "/a/3"]);
        let mut page = open(&html, 10, &["after=1,count=2,delay=1000,match=/a/"], false);
        run(&mut page, 3000);
        // The network has two threads, so two answers of one delay come in
        // any order.
        let mut entries = log(&mut page);
        entries.sort();
        let late: Vec<&str> = entries
            .iter()
            .filter(|(_, time)| *time >= 900)
            .map(|(name, _)| name.as_str())
            .collect();
        let early: Vec<&str> = entries
            .iter()
            .filter(|(_, time)| *time < 900)
            .map(|(name, _)| name.as_str())
            .collect();
        // The first request is served at once, the next two are late, and
        // the fourth is served at once again.
        assert_eq!(early, ["/a/0", "/a/3"], "{entries:?}");
        assert_eq!(late, ["/a/1", "/a/2"], "{entries:?}");
    });
}

#[test]
fn a_timer_between_the_request_and_the_answer_runs_first() {
    on_page_thread(|| {
        let html = format!(
            "{}<script>setTimeout(() => LOG.push('timer ' + Math.round(performance.now())), 1000);</script>",
            fetching(&["/seg/1.m4s"])
        );
        let mut page = open(&html, 10, &["delay=3000,match=/seg/1"], false);
        run(&mut page, 5000);
        let entries = log(&mut page);
        let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["timer", "/seg/1.m4s"], "{entries:?}");
        assert!(entries[1].1 >= entries[0].1 + 1900, "{entries:?}");
    });
}

#[test]
fn a_stalled_request_never_answers_and_does_not_hang_the_loop() {
    on_page_thread(|| {
        let html = format!(
            "{}<script>setTimeout(() => LOG.push('timer'), 100);</script>",
            fetching(&["/seg/1.m4s", "/seg/2.m4s"])
        );
        let mut page = open(&html, 10, &["stall,match=/seg/1"], false);
        let started = Instant::now();
        run(&mut page, 30_000);
        assert!(started.elapsed() < Duration::from_secs(4));
        let entries = log(&mut page);
        let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
        assert!(
            names.contains(&"/seg/2.m4s") && names.contains(&"timer"),
            "{names:?}"
        );
        assert!(!names.contains(&"/seg/1.m4s"), "{names:?}");
        // The request stays pending, as for a server that never answers: an
        // `XMLHttpRequest` does not make the page busy, and the stall does
        // not make it wait for ever.
        assert!(page.wait_until_idle(Duration::from_millis(30), Duration::from_secs(2)));
    });
}

#[test]
fn a_late_subresource_delays_the_load_event_in_page_time() {
    on_page_thread(|| {
        let html = "<!DOCTYPE html><script>window.LOG = [];
            addEventListener('load', () => LOG.push('load ' + Math.round(performance.now())));</script>
            <script src='/s.js'></script>";
        let mut page = open(html, 10, &["delay=4000,match=/s\\.js"], true);
        run(&mut page, 100);
        let entries = log(&mut page);
        let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["script", "load"], "{entries:?}");
        assert!((4000..4100).contains(&entries[0].1), "{entries:?}");
        assert!(entries[1].1 >= entries[0].1, "{entries:?}");
    });
}

/// In real time (the GUI) the delay is real time, and the loop of the page
/// waits for it without blocking its timers.
#[test]
fn in_real_time_the_answer_comes_after_the_real_delay_and_timers_still_run() {
    on_page_thread(|| {
        let html = format!(
            "{}<script>setTimeout(() => LOG.push('timer ' + Math.round(performance.now())), 100);</script>",
            fetching(&["/seg/1.m4s"])
        );
        let mut page = open_with(
            ClockMode::Real,
            &html,
            10,
            &["delay=600,match=/seg/1"],
            false,
        );
        let started = Instant::now();
        run(&mut page, 400);
        let names: Vec<String> = log(&mut page).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["timer"], "the answer is not due at 400 ms");
        run(&mut page, 600);
        let entries = log(&mut page);
        let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["timer", "/seg/1.m4s"], "{entries:?}");
        assert!(started.elapsed() >= Duration::from_millis(600));
        assert!(entries[1].1 >= 600, "{entries:?}");
    });
}

#[test]
fn without_a_rule_nothing_changes() {
    on_page_thread(|| {
        let html = fetching(&["/seg/1.m4s"]);
        let mut page = open(&html, 10, &[], false);
        run(&mut page, 1000);
        let entries = log(&mut page);
        assert!(entries[0].1 < 100, "{entries:?}");
    });
}

/// The page time now, in ms.
fn now(page: &mut Page) -> f64 {
    value(page, "performance.now()").parse().unwrap()
}

/// A page with a `LOG` that notes its `load` event.
fn logging_load(body: &str) -> String {
    format!(
        "<!DOCTYPE html><script>window.LOG = [];
         addEventListener('load', () => LOG.push('load ' + Math.round(performance.now())));</script>{body}"
    )
}

// ----- A late request of a frame (review finding 1) -----
//
// HTML "the iframe load event steps" and "the load event": the `load` of
// the page waits for the load of its frames, and a frame loads when its
// document and its subresources have. Chromium with the replay tool's
// `--slow` on a frame document gives `load` after the delay. The delay is
// page time, so the virtual clock must jump while a frame waits for a late
// request, as it does for a request of the top document.

#[test]
fn a_late_frame_document_delays_the_load_event_in_page_time() {
    on_page_thread(|| {
        let html = logging_load("<iframe src='/f.html'></iframe>");
        let mut page = open(&html, 10, &["delay=3000,match=/f\\.html"], false);
        let started = Instant::now();
        assert!(page.wait_until_loaded(Duration::from_secs(10)));
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "no real waiting"
        );
        let entries = log(&mut page);
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert!((3000..3100).contains(&entries[0].1), "{entries:?}");
        let text = value(
            &mut page,
            "document.querySelector('iframe').contentDocument.body.textContent",
        );
        assert!(text.contains("frame"), "{text}");
    });
}

#[test]
fn a_late_frame_document_ends_the_event_loop_wait_by_a_jump() {
    on_page_thread(|| {
        let html = logging_load("<iframe src='/f.html'></iframe>");
        let mut page = open(&html, 10, &["delay=3000,match=/f\\.html"], false);
        let started = Instant::now();
        run(&mut page, 4000);
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "no real waiting"
        );
        let entries = log(&mut page);
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert!((3000..3100).contains(&entries[0].1), "{entries:?}");
    });
}

#[test]
fn a_late_subresource_of_a_frame_delays_the_load_event_in_page_time() {
    on_page_thread(|| {
        let html = logging_load("<iframe src='/g.html'></iframe>");
        let mut page = open(&html, 10, &["delay=2000,match=/fs\\.js"], false);
        let started = Instant::now();
        assert!(page.wait_until_loaded(Duration::from_secs(10)));
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "no real waiting"
        );
        let entries = log(&mut page);
        let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["frame-script", "load"], "{entries:?}");
        assert!((2000..2100).contains(&entries[0].1), "{entries:?}");
        assert!(entries[1].1 >= entries[0].1, "{entries:?}");
    });
}

/// Frames and idle periods do not run in `wait_until_loaded`: one that is due must not hold the
/// clock at its time while a late completion waits (the wait ended at its limit).
#[test]
fn due_frames_and_idle_periods_do_not_hold_the_clock_of_the_load() {
    for wait in [
        "requestAnimationFrame(() => {})",
        "requestIdleCallback(() => {})",
    ] {
        on_page_thread(move || {
            let html = logging_load("<img src='/i.png'>") + &format!("<script>{wait}</script>");
            let mut page = open(&html, 10, &["delay=2000,match=/i\\.png"], false);
            assert!(page.wait_until_loaded(Duration::from_secs(10)), "{wait}");
            let entries = log(&mut page);
            assert_eq!(entries.len(), 1, "{wait}: {entries:?}");
            assert!((2000..2100).contains(&entries[0].1), "{wait}: {entries:?}");
        });
    }
}

// ----- A cancelled request is not waited for (review finding 2) -----
//
// Fetch standard "abort the fetch" and HTML "navigate"/"stop document
// loading": a request that the page cancels delivers no response and
// does not delay anything. In Chromium (replay `--slow`) the page is idle
// at about the time of the cancel, not at the delay.

/// A page that starts an `XMLHttpRequest` for `/seg/1.m4s` and runs `then`
/// 100 ms later.
fn request_then(then: &str) -> String {
    format!(
        "<!DOCTYPE html><script>window.LOG = [];
         const x = new XMLHttpRequest();
         x.open('GET', '/seg/1.m4s');
         x.onload = () => LOG.push('loaded ' + Math.round(performance.now()));
         x.send();
         setTimeout(() => {{ {then} }}, 100);</script>"
    )
}

/// Runs the page past the cancel at 100 ms, then to idle, and returns the
/// page time and the log. Without the first run the result depends on the
/// network threads: a request in flight does not make the page busy, so the
/// page can be idle before the answer comes, at 0 ms and without the cancel.
fn idle_time(page: &mut Page) -> (f64, Vec<(String, u64)>) {
    let started = Instant::now();
    run(page, 200);
    assert!(page.wait_until_idle(Duration::from_millis(30), Duration::from_secs(10)));
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "no real waiting"
    );
    let time = now(page);
    (time, log(page))
}

#[test]
fn an_aborted_request_does_not_move_the_clock() {
    on_page_thread(|| {
        let html = request_then("x.abort();");
        let mut page = open(&html, 10, &["delay=6000,match=/seg/1"], false);
        let (time, entries) = idle_time(&mut page);
        assert!(time < 1000.0, "{time}");
        assert!(entries.is_empty(), "{entries:?}");
    });
}

#[test]
fn an_abort_controller_cancels_a_late_fetch() {
    on_page_thread(|| {
        let html = "<!DOCTYPE html><script>window.LOG = [];
            const c = new AbortController();
            fetch('/seg/1.m4s', {signal: c.signal}).then(() => LOG.push('loaded'), () => LOG.push('aborted'));
            setTimeout(() => c.abort(), 100);</script>";
        let mut page = open(html, 10, &["delay=6000,match=/seg/1"], false);
        // A page whose `fetch()` has no answer yet is idle, so `idle_time` alone would
        // depend on which comes first.
        run(&mut page, 200);
        let (time, entries) = idle_time(&mut page);
        assert!(time < 1000.0, "{time}");
        assert_eq!(entries[0].0, "aborted", "{entries:?}");
    });
}

#[test]
fn a_navigation_drops_the_late_completions_of_the_old_document() {
    on_page_thread(|| {
        let html = request_then("location = '/b.html';");
        let mut page = open(&html, 10, &["delay=6000,match=/seg/1"], false);
        let (time, _) = idle_time(&mut page);
        // The new document's clock: it did not jump into the old request's
        // time.
        assert!(time < 1000.0, "{time}");
    });
}

/// `Page::stop` (the stop button; `window.stop()` is not implemented, see
/// the backlog): HTML "stop document loading" cancels the fetches that the
/// document waits for, here a script.
#[test]
fn stopping_the_load_drops_the_late_completions() {
    on_page_thread(|| {
        let html = logging_load("<script src='/s.js'></script>");
        let mut page = open(&html, 10, &["delay=6000,match=/s\\.js"], false);
        run(&mut page, 200);
        assert!(page.is_loading());
        page.stop();
        let (time, entries) = idle_time(&mut page);
        assert!(time < 1000.0, "{time}");
        assert!(
            entries.iter().all(|(name, _)| name != "script"),
            "{entries:?}"
        );
    });
}

/// A request that the rules stall and the page aborts must not keep its
/// response. 12 waves of 6 requests of 4 MiB are 288 MiB, more than the
/// 256 MiB budget of the document's fetches: when the aborted responses stay
/// in the late list, the last request does not start.
#[test]
fn aborted_stalled_requests_release_their_responses() {
    on_page_thread(|| {
        let html = "<!DOCTYPE html><script>window.LOG = [];
            let wave = 0;
            function step() {
              LOG.push('wave' + wave);
              if (wave++ === 12) {
                const x = new XMLHttpRequest();
                x.open('GET', '/ok');
                x.onload = () => LOG.push('ok');
                x.onerror = () => LOG.push('failed');
                try { x.send(); } catch (e) { LOG.push('failed'); }
                return;
              }
              const xs = [];
              for (let i = 0; i < 6; i++) {
                const x = new XMLHttpRequest();
                x.open('GET', '/seg/' + wave + '-' + i);
                x.send();
                xs.push(x);
              }
              setTimeout(() => { xs.forEach(x => x.abort()); step(); }, 50);
            }
            step();</script>";
        let mut page = open(html, 4 << 20, &["stall,match=/seg/"], false);
        // The waves take 12 x 50 ms of page time.
        run(&mut page, 2000);
        let entries = log(&mut page);
        let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names.last(), Some(&"ok"), "{entries:?}");
    });
}
