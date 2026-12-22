//! Headless mode: load a page without a window, then save a screenshot or
//! print debugging dumps; or serve the automation protocol.

use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use swb_automation::{HeadlessBrowser, answer_line};
use swb_engine::{ClockMode, JsonForm, Page, PageClock, PageConfig, Size, Url};
use swb_layout::FragmentRef;
use swb_net::Fetcher;
use swb_text::FontContext;

/// An expression for `--eval`, and the frame to evaluate it in.
pub(crate) struct EvalRequest {
    /// The frame path of the last `--eval-frame` before it; `None`: the
    /// top-level document.
    pub(crate) frame: Option<String>,
    pub(crate) expression: String,
}

/// What to produce in headless mode.
pub(crate) struct HeadlessOptions<'a> {
    /// The fetcher of the page (the benchmark fetches the document again).
    pub(crate) fetcher: Arc<dyn Fetcher>,
    pub(crate) url: Url,
    pub(crate) viewport: Size,
    pub(crate) scale: f32,
    pub(crate) timeout: Duration,
    pub(crate) screenshot: Option<&'a Path>,
    pub(crate) full_page: bool,
    pub(crate) with_chrome: bool,
    pub(crate) dump_dom: bool,
    pub(crate) dump_layout: bool,
    pub(crate) dump_boxes: Option<&'a Path>,
    pub(crate) bench: Option<usize>,
    /// The JavaScript setting.
    pub(crate) javascript: bool,
    /// The animation setting (`--animations`).
    pub(crate) animations: bool,
    /// Expressions to evaluate after the load (`--eval`).
    pub(crate) eval: &'a [EvalRequest],
    /// Input steps to send after the load (`--steps`, a JSON list).
    pub(crate) steps: Option<&'a str>,
    /// The mode and the start time of the page clock (`--virtual-time`,
    /// `--now`).
    pub(crate) clock: (ClockMode, Option<f64>),
    /// The page time to run the event loop after the load (`--settle-ms`).
    pub(crate) settle: Duration,
    /// How long to run the window's frame loop after the settle
    /// (`--frame-loop-ms`); zero: not at all.
    pub(crate) frame_loop: Duration,
}

/// Runs a headless page with the automation server until a client sends
/// `browser.close`. Prints the server address on standard output.
#[allow(clippy::too_many_arguments, reason = "the options of the command line")]
pub(crate) fn serve(
    fetcher: Arc<dyn Fetcher>,
    fonts: FontContext,
    viewport: Size,
    scale: f32,
    port: u16,
    url: Option<Url>,
    (javascript, animations): (bool, bool),
    (mode, now): (ClockMode, Option<f64>),
) -> Result<()> {
    // `main` runs this on a page thread (`stack::on_page_thread`).
    let mut browser = HeadlessBrowser::new(fetcher, fonts, viewport, scale, port, true)
        .with_context(|| format!("cannot start the automation server on port {port}"))?;
    crate::webgl::give_host(browser.page());
    browser.page().set_javascript(javascript);
    browser.page().set_animations(animations);
    browser.page().set_clock(PageClock::new(mode, now));
    crate::print_server_address(browser.port())?;
    if let Some(url) = url {
        browser.page().navigate(url);
    }
    browser.run();
    Ok(())
}

/// Loads the page and produces the requested outputs.
pub(crate) fn run(fonts: FontContext, options: &HeadlessOptions<'_>) -> Result<()> {
    let config = PageConfig {
        fetcher: Arc::clone(&options.fetcher),
        notify: Arc::new(|| {}),
        network_threads: PageConfig::DEFAULT_NETWORK_THREADS,
        // `main` runs this on a page thread (`stack::on_page_thread`).
        scripts_allowed: true,
    };
    let mut page = Page::new(config, fonts, options.viewport, options.scale);
    crate::webgl::give_host(&mut page);
    page.set_javascript(options.javascript);
    page.set_animations(options.animations);
    page.set_clock(PageClock::new(options.clock.0, options.clock.1));
    page.navigate(options.url.clone());
    if !page.wait_until_loaded(options.timeout) {
        log::warn!("timed out waiting for the page to load");
    }
    if !options.settle.is_zero() {
        page.run_event_loop(options.settle, options.timeout);
    }
    if !options.frame_loop.is_zero() {
        frame_loop(&mut page, options.frame_loop);
    }
    if let Some(error) = page.error() {
        // The `--eval` contract: a page that does not load prints no
        // lines, and swb exits with an error.
        if !options.eval.is_empty() {
            anyhow::bail!("the page did not load: {error}");
        }
        log::warn!("{error}");
    }
    let mut steps_error = None;
    if let Some(steps) = options.steps {
        let steps: Vec<serde_json::Value> =
            serde_json::from_str(steps).context("--steps is not a JSON list")?;
        // A failed step is reported after the `--eval` lines, so that a
        // probe still gets the values the page had when the step failed.
        steps_error = swb_automation::run_steps(&mut page, &steps).err();
    }
    evaluate(&mut page, options.eval, options.timeout)?;
    if let Some(error) = steps_error {
        anyhow::bail!("{error}");
    }
    page.update_layout();

    if options.dump_dom {
        let doc = page.document().context("no document")?;
        print!("{}", swb_dom::dump_tree(doc));
    }
    if options.dump_layout {
        print!("{}", dump_layout(&page));
    }
    if let Some(runs) = options.bench {
        crate::bench::run(&mut page, &options.fetcher, &options.url, runs)?;
    }
    if let Some(path) = options.dump_boxes {
        let dump = swb_automation::box_dump(&page, options.url.as_str());
        let json = serde_json::to_string_pretty(&dump).context("cannot serialize the boxes")?;
        std::fs::write(path, json + "\n")
            .with_context(|| format!("cannot write {}", path.display()))?;
    }
    if let Some(path) = options.screenshot.filter(|_| options.with_chrome) {
        swb_engine::device_size(options.viewport, options.scale)?;
        let pixmap = crate::gui::render_window(&mut page, options.viewport, options.scale)?;
        pixmap
            .save_png(path)
            .with_context(|| format!("cannot write {}", path.display()))?;
        return Ok(());
    }
    if let Some(path) = options.screenshot {
        let pixmap = page.screenshot(options.full_page)?;
        pixmap
            .save_png(path)
            .with_context(|| format!("cannot write {}", path.display()))?;
        log::info!("saved {}", path.display());
    }
    Ok(())
}

/// The slowest frame decision that the frame loop accepts (`frame_loop`).
const SLOWEST_DECISION: Duration = Duration::from_millis(50);

/// The window's frame loop without a window (`--frame-loop-ms`; M14 feature
/// 7b), in real time with painted frames: each turn pumps the page, takes the
/// frame decision (`Page::frame_outdated`, timed), renders the damage if the
/// frame is outdated, and waits for the next due time (at most 5 ms: nothing
/// wakes this loop on a network completion); every 100 ms the page scrolls
/// 240 px down, back to the top at the end. Prints a warning with the counts:
/// `frame loop ok` if no decision took more than [`SLOWEST_DECISION`].
fn frame_loop(page: &mut Page, duration: Duration) {
    page.set_paints_frames(true);
    let Ok((width, height)) = swb_engine::device_size(page.viewport(), page.scale()) else {
        return;
    };
    let Some(mut pixmap) = swb_engine::Pixmap::new(width, height) else {
        return;
    };
    page.render(&mut pixmap);
    let started = std::time::Instant::now();
    let mut next_scroll = started + Duration::from_millis(100);
    let (mut frames, mut decisions, mut slowest) = (0u32, 0u32, Duration::ZERO);
    let mut top = 0.0f32;
    while started.elapsed() < duration {
        let now = std::time::Instant::now();
        if now >= next_scroll {
            next_scroll += Duration::from_millis(100);
            let reach = (page.content_size().height - page.viewport().height).max(0.0);
            top = if top + 240.0 > reach {
                0.0
            } else {
                top + 240.0
            };
            page.scroll_to(swb_engine::Point::new(0.0, top));
        }
        page.process_network();
        page.pump();
        let asked = std::time::Instant::now();
        let outdated = page.frame_outdated();
        slowest = slowest.max(asked.elapsed());
        decisions += 1;
        if outdated {
            page.render_update(&mut pixmap);
            frames += 1;
        }
        let now = std::time::Instant::now();
        let until = page
            .next_task_instant()
            .map_or(next_scroll, |t| t.min(next_scroll))
            .min(now + Duration::from_millis(5));
        std::thread::sleep(until.saturating_duration_since(now));
    }
    let verdict = if slowest <= SLOWEST_DECISION {
        "ok"
    } else {
        "slow"
    };
    log::warn!(
        "frame loop {verdict}: {frames} frames, {decisions} decisions, slowest decision {:.2} ms, \
         {} frames converted",
        slowest.as_secs_f64() * 1000.0,
        page.media_counters().converted
    );
}

/// Evaluates each expression in order and prints one line per expression
/// (docs/testing.md, "The `--eval` contract"): `{"value": V}` with V in
/// the probe's JSON form (`NaN`, `Infinity`, `-0.0` allowed), or
/// `{"error": "Name: message"}`. A promise is awaited through the event
/// loop for at most `timeout`.
fn evaluate(page: &mut Page, requests: &[EvalRequest], timeout: Duration) -> Result<()> {
    let mut out = std::io::stdout().lock();
    for request in requests {
        let line = match &request.frame {
            None => answer_line(page.evaluate_with_timeout(
                &request.expression,
                JsonForm::Probe,
                timeout,
            )),
            Some(path) => frame_answer_line(page, path, &request.expression, timeout),
        };
        writeln!(out, "{line}").context("cannot write to standard output")?;
        // The tasks that are due now run between two expressions, as they
        // do in Chromium between two calls of the probe (the notification
        // of a promise that an expression rejected).
        page.run_event_loop(Duration::from_micros(1), Duration::from_secs(5));
    }
    out.flush().context("cannot write to standard output")
}

/// The answer line for an expression in the frame of `path`, in the runtime of
/// its origin: an error line for a path that finds no frame, and for a frame that
/// cannot have a realm (past the budgets of ADR 0031 section 11).
fn frame_answer_line(page: &mut Page, path: &str, expression: &str, timeout: Duration) -> String {
    let message = match swb_automation::resolve_frame(page, path) {
        Err(error) => format!("FrameError: {error}"),
        Ok(frame) => match page.evaluate_in_frame(frame, expression, JsonForm::Probe, timeout) {
            Some(evaluation) => return answer_line(Some(evaluation)),
            None => "FrameError: the frame has no script runtime".to_owned(),
        },
    };
    serde_json::json!({ "error": message }).to_string()
}

/// One line per box fragment: depth, element, and absolute border box.
fn dump_layout(page: &Page) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let (Some(doc), Some(tree)) = (page.document(), page.fragments()) else {
        return out;
    };
    tree.walk(|fragment, origin| match fragment {
        FragmentRef::Box(b) => {
            let r = b.border_rect.translate(origin);
            let name = b
                .node
                .and_then(|n| doc.element(n))
                .map_or_else(|| "(anonymous)".to_owned(), |e| e.local_name().to_string());
            let pseudo = b.pseudo.map_or(String::new(), |p| format!("::{p:?}"));
            let _ = writeln!(
                out,
                "{name}{pseudo} {:.2},{:.2} {:.2}x{:.2}",
                r.x, r.y, r.width, r.height
            );
        }
        FragmentRef::Text(t) => {
            let r = t.rect.translate(origin);
            let _ = writeln!(
                out,
                "  text {:.2},{:.2} {:.2}x{:.2} {:?}",
                r.x, r.y, r.width, r.height, t.text
            );
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use swb_engine::Evaluation;

    use super::*;

    #[test]
    fn answer_lines_follow_the_eval_contract() {
        let value = Evaluation::Value("[NaN,-0.0,\"a\"]".to_owned());
        assert_eq!(answer_line(Some(value)), "{\"value\": [NaN,-0.0,\"a\"]}");
        let error = Evaluation::Error("TypeError: \"x\" is not a function".to_owned());
        assert_eq!(
            answer_line(Some(error)),
            "{\"error\": \"TypeError: \\\"x\\\" is not a function\"}"
        );
        let off: serde_json::Value = serde_json::from_str(&answer_line(None)).unwrap();
        assert!(off["error"].is_string());
    }
}
