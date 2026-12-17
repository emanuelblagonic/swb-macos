//! The racing game's frames as the GUI runs them (target 12, M18 step 6, ADR 0051 section 15): the
//! fixture `fixtures/js/super-on-and-off-road` with its real `requestAnimationFrame` loop in
//! virtual time. While the game runs, each frame is asked for (`frame_outdated`), lays nothing out
//! (no style, no layout), and equals a full render; at a viewport where the canvas covers less than
//! half of the page the damage is the canvas's box and nothing else. Keys: held keys drive the
//! car (with `repeat` true on the repeats), a lost window focus releases them, and the canvas is
//! scaled with nearest sampling. The tests take about 30 s together. The two generic tests of
//! `repeat` and of `set_window_focus` are in `script_input.rs`.
//!
//! The only change to the page is a `<script>` before the game's own: `performance.now()` adds 1 ms
//! to each call, because in virtual time the clock stands still inside a task and the game's
//! time-sliced loops ("until 3 ms have passed") would never end (the step 5 note; the probe's
//! init script does the same).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use swb_engine::{AgentLimits, ClockMode, Key, Modifiers, Page, PageClock, Pixmap, Size};
use swb_net::{Fetcher, NetError, ReplayFetcher, Request, Response};

mod common;
use common::damage::DamageOracle;
use common::{CLOCK_NOW_MS, new_page, on_page_thread, repo_root, value};

const PAGE: &str = "https://iso3200.net/super-on-and-off-road/";

/// The game's page, with `performance.now()` that advances by 1 ms a call.
struct Game(ReplayFetcher);

impl Fetcher for Game {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let mut response = self.0.fetch(request)?;
        if request.url.as_str().starts_with(PAGE)
            && response
                .headers
                .get("content-type")
                .is_some_and(|t| t.starts_with("text/html"))
        {
            let html = String::from_utf8_lossy(&response.body).replacen(
                "<head>",
                "<head><script>(() => { const now = performance.now.bind(performance); let n = 0; \
                 performance.now = () => now() + (n += 1); })();</script>",
                1,
            );
            response.body = html.into_bytes();
        }
        Ok(response)
    }
}

/// The game with `query`, booted: the title screen (or the race of `?demo`) is up.
fn boot(query: &str, view: Size) -> (Page, Pixmap) {
    let dir = repo_root().join("fixtures/js/super-on-and-off-road");
    let fetcher = Arc::new(Game(ReplayFetcher::load(&dir).expect("a replay store")));
    let mut page = new_page(fetcher, 4, view);
    // The boot of the game has tasks of 3 to 4 s.
    page.set_agent_limits(AgentLimits::for_tests());
    page.set_javascript(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, Some(CLOCK_NOW_MS)));
    page.set_paints_frames(true);
    page.navigate(format!("{PAGE}{query}").parse().expect("a URL"));
    assert!(page.wait_until_loaded(Duration::from_secs(60)));
    let started = Instant::now();
    while value(&mut page, "typeof Game !== 'undefined' && !!Game.screen") != "true" {
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "the game did not boot"
        );
        page.run_event_loop(Duration::from_millis(17), Duration::from_secs(30));
    }
    let (width, height) = swb_engine::device_size(page.viewport(), page.scale()).expect("a size");
    let mut kept = Pixmap::new(width, height).expect("a viewport pixmap");
    page.render(&mut kept);
    (page, kept)
}

fn frames(page: &mut Page, count: usize, mut each: impl FnMut(&mut Page)) {
    for _ in 0..count {
        page.run_event_loop(Duration::from_millis(17), Duration::from_secs(30));
        each(page);
    }
}

/// What the frames of the demo race did.
#[derive(Debug, Default)]
struct DemoCounts {
    asked: u32,
    full: u32,
    region: u32,
    outside: u32,
    layouts: u32,
    styles: u32,
    fallbacks: u32,
}

/// Runs 40 frames of the demo race and counts what each one did. `canvas` is the canvas's box in
/// device px: the damage rectangles of a region frame must lie inside it.
fn demo_run(view: Size) -> (DemoCounts, String) {
    let (mut page, mut kept) = boot("?demo", view);
    let mut oracle = DamageOracle::default();
    let canvas: Vec<f64> = serde_json::from_str(&value(
        &mut page,
        "(() => { const r = document.getElementById('screen').getBoundingClientRect(); \
         return [r.x, r.y, r.width, r.height]; })()",
    ))
    .expect("four numbers");
    // Let the loading screen end and the race start.
    frames(&mut page, 20, |page| {
        page.render_update(&mut kept);
    });
    let before = page.flush_counters();
    let mut run = DemoCounts::default();
    frames(&mut page, 40, |page| {
        if page.frame_outdated() {
            run.asked += 1;
        }
        let damage = oracle_step(&mut oracle, page);
        run.full += u32::from(damage.full);
        run.region += u32::from(!damage.full && !damage.rects.is_empty());
        for r in &damage.rects {
            let inside = f64::from(r.x) >= canvas[0] - 2.0
                && f64::from(r.y) >= canvas[1] - 2.0
                && f64::from(r.x + r.width) <= canvas[0] + canvas[2] + 2.0
                && f64::from(r.y + r.height) <= canvas[1] + canvas[3] + 2.0;
            run.outside += u32::from(!inside);
        }
    });
    let after = page.flush_counters();
    run.layouts = after.layout_runs - before.layout_runs;
    run.styles = after.style_runs - before.style_runs;
    run.fallbacks = after.paint_fallbacks - before.paint_fallbacks;
    (run, oracle.summary())
}

/// One frame through the oracle (the kept pixmap must equal a full render); returns its damage.
fn oracle_step(oracle: &mut DamageOracle, page: &mut Page) -> swb_engine::FrameDamage {
    oracle.step(page, "race frame");
    oracle.last.clone().expect("the damage of the frame")
}

/// M18 works item 5, at 1280 x 800: the canvas (1200 x 750) covers 88 % of the page, so a frame
/// is a full raster by the 50 % rule (ADR 0044 section 18); each frame is still asked for, lays
/// nothing out and restyles nothing, and equals a full render.
#[test]
fn race_frames_at_1280_by_800_are_asked_for_and_lay_nothing_out() {
    let (run, summary) = on_page_thread(|| demo_run(Size::new(1280.0, 800.0)));
    eprintln!("race 1280x800: {run:?}; {summary}");
    assert!(run.asked >= 35, "{run:?}");
    assert_eq!(
        (run.layouts, run.styles, run.fallbacks),
        (0, 0, 0),
        "{run:?}"
    );
    assert!(
        run.full >= 35,
        "the canvas covers most of the page: {run:?}"
    );
}

/// At 2400 x 800 the canvas (1200 x 750) covers 47 % of the page: the damage of a frame is a
/// region inside the canvas's box.
#[test]
fn race_frames_at_a_wide_window_damage_the_canvas_only() {
    let (run, summary) = on_page_thread(|| demo_run(Size::new(2400.0, 800.0)));
    eprintln!("race 2400x800: {run:?}; {summary}");
    assert!(run.asked >= 35, "{run:?}");
    assert_eq!(
        (run.layouts, run.styles, run.fallbacks),
        (0, 0, 0),
        "{run:?}"
    );
    assert!(run.region >= 35 && run.full == 0, "region frames: {run:?}");
    assert_eq!(
        run.outside, 0,
        "the damage lies in the canvas's box: {run:?}"
    );
}

/// Held keys as the GUI delivers them: Enter on the title screen starts a race, a held `ArrowUp`
/// (a first press, then repeats with `repeat` true, as X and Chromium do) makes the car move, and
/// the game sees the repeats as repeats.
#[test]
fn held_keys_drive_the_car_and_repeats_are_marked() {
    let speed = on_page_thread(|| {
        let (mut page, mut kept) = boot("", Size::new(1280.0, 800.0));
        value(
            &mut page,
            "window.__keys = []; addEventListener('keydown', e => __keys.push(e.code + ':' + e.repeat))",
        );
        let none = Modifiers::NONE;
        let mut tick = |page: &mut Page, n: usize| {
            frames(page, n, |page| {
                page.render_update(&mut kept);
            });
        };
        tick(&mut page, 10);
        page.key_down(&Key::Enter, none);
        page.key_up(&Key::Enter, none);
        tick(&mut page, 400); // the countdown
        page.key_down(&Key::ArrowUp, none);
        for _ in 0..30 {
            tick(&mut page, 8);
            page.key_down_repeating(&Key::ArrowUp, none, true);
        }
        let keys = value(&mut page, "__keys.join()");
        assert!(
            keys.starts_with("\"Enter:false,ArrowUp:false,ArrowUp:true"),
            "{keys}"
        );
        assert!(
            !keys[1..keys.len() - 1].contains("ArrowUp:false,ArrowUp:false"),
            "{keys}"
        );
        let held = value(&mut page, "Input.held.has('ArrowUp')");
        assert_eq!(held, "true");
        page.key_up(&Key::ArrowUp, none);
        assert_eq!(value(&mut page, "Input.held.has('ArrowUp')"), "false");
        value(
            &mut page,
            "(() => { const c = Game.screen.race.cars.find(c => c.human); \
             return Math.hypot(c.vx, c.vy); })()",
        )
        .parse::<f64>()
        .expect("a number")
    });
    eprintln!("speed after 4 s of ArrowUp: {speed}");
    assert!(speed > 1.0, "the car moves: {speed}");
}

/// The window (or the address bar) takes the focus away: scripts get `blur`, the game forgets its
/// held keys (it clears them on `blur`), and `focus` comes back with the focus.
#[test]
fn losing_the_window_focus_releases_the_games_held_keys() {
    on_page_thread(|| {
        let (mut page, mut kept) = boot("", Size::new(1280.0, 800.0));
        let none = Modifiers::NONE;
        page.key_down(&Key::ArrowUp, none);
        assert_eq!(value(&mut page, "Input.held.has('ArrowUp')"), "true");
        page.set_window_focus(false);
        frames(&mut page, 2, |page| {
            page.render_update(&mut kept);
        });
        assert_eq!(
            value(&mut page, "Input.held.has('ArrowUp')"),
            "false",
            "the game cleared its held keys on blur"
        );
        // The key's release that the toolbar swallowed changes nothing.
        page.set_window_focus(true);
        page.key_up(&Key::ArrowUp, none);
        assert_eq!(value(&mut page, "Input.held.has('ArrowUp')"), "false");
    });
}

/// The GUI scales the game's canvas (480 x 300 pixels, shown at 1200 x 750) with nearest sampling
/// (`image-rendering: pixelated`): the box of `#screen` in a rendered frame holds only colors that
/// the canvas has. A smooth scale blends neighbours and adds colors. (Remove the canvas's
/// `image-rendering` rules, or set `auto`, and this test fails; see the step 6 fix notes.)
#[test]
fn the_canvas_is_scaled_with_nearest_sampling() {
    let (palette, box_colors, size) = on_page_thread(|| {
        let (mut page, mut kept) = boot("?demo", Size::new(1280.0, 800.0));
        frames(&mut page, 20, |page| {
            page.render_update(&mut kept);
        });
        let rect: Vec<f64> = serde_json::from_str(&value(
            &mut page,
            "(() => { const r = document.getElementById('screen').getBoundingClientRect(); \
             return [r.x, r.y, r.width, r.height]; })()",
        ))
        .expect("four numbers");
        let palette: Vec<u32> = serde_json::from_str(&value(
            &mut page,
            "(() => { const c = document.getElementById('screen'); \
             const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; \
             const s = new Set(); \
             for (let i = 0; i < d.length; i += 4) s.add(d[i] << 16 | d[i + 1] << 8 | d[i + 2]); \
             return [...s]; })()",
        ))
        .expect("colors");
        page.render(&mut kept);
        let (x0, y0) = (rect[0].round() as u32, rect[1].round() as u32);
        let (w, h) = (rect[2].round() as u32, rect[3].round() as u32);
        let mut seen = std::collections::BTreeSet::new();
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                let i = ((y * kept.width() + x) * 4) as usize;
                let p = &kept.data()[i..i + 3];
                seen.insert(u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2]));
            }
        }
        (palette, seen, (w, h))
    });
    eprintln!(
        "canvas palette {}, colors in the box {}",
        palette.len(),
        box_colors.len()
    );
    assert_eq!(size, (1200, 750));
    assert!(box_colors.len() >= 2, "the box shows the picture");
    let own: std::collections::BTreeSet<u32> = palette.into_iter().collect();
    let foreign: Vec<_> = box_colors.difference(&own).take(5).collect();
    assert!(
        foreign.is_empty(),
        "colors in the box that the canvas does not have (a smooth scale?): {foreign:x?}"
    );
}
