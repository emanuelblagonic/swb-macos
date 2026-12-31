//! Shared code for the engine tests: directories with test pages, page
//! setup, element lookup, and comparisons of swb's layout with stored
//! Chromium geometry (the scoring rules follow docs/testing.md, "Scores").

#![allow(dead_code)] // Each test binary uses a different subset.

pub(crate) mod animation_pages;
pub(crate) mod damage;
pub(crate) mod exit_guards;
pub(crate) mod frame_loop;
pub(crate) mod live_site;
pub(crate) mod media_probe;
pub(crate) mod media_site;
pub(crate) mod probe_rows;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use swb_engine::{
    AgentLimits, ElementBox, Evaluation, FontContext, JsonForm, Key, Modifiers, NodeId, Page,
    PageConfig, Pixmap, Rect, Size, Url,
};
use swb_net::{
    Fetcher, Headers, Method, NetError, NetworkFetcher, ReplayFetcher, Request, Response,
};
use swb_paint::{DisplayList, ImageRef, ImageSizes, NoHighlights, Scrolling};

/// Runs `f` while a thread per core keeps the machine busy.
pub(crate) fn with_busy_threads<T>(f: impl FnOnce() -> T) -> T {
    use std::sync::atomic::{AtomicBool, Ordering};

    let stop = Arc::new(AtomicBool::new(false));
    let cores = std::thread::available_parallelism().map_or(4, usize::from);
    let busy: Vec<_> = (0..cores)
        .map(|_| {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let mut x = 1u64;
                while !stop.load(Ordering::Relaxed) {
                    x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                    std::hint::black_box(x);
                }
            })
        })
        .collect();
    let out = f();
    stop.store(true, Ordering::Relaxed);
    for thread in busy {
        thread.join().expect("a busy thread does not panic");
    }
    out
}

/// A directory with test pages, removed at the end of the test.
pub(crate) struct Site {
    dir: PathBuf,
}

impl Site {
    pub(crate) fn new(test: &str) -> Site {
        let dir = std::env::temp_dir().join(format!("swb-page-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("cannot create the test directory");
        Site { dir }
    }

    /// Writes a file and returns its URL.
    pub(crate) fn file(&self, name: &str, content: &[u8]) -> Url {
        let path = self.dir.join(name);
        std::fs::write(&path, content).expect("cannot write a test file");
        Url::from_file_path(path).expect("an absolute path")
    }

    pub(crate) fn page(&self, name: &str, html: &str) -> Url {
        self.file(name, html.as_bytes())
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The response of `status` with `body` for `request`, as `text/html`.
pub(crate) fn html_response(request: &Request, status: u16, body: Vec<u8>) -> Response {
    let headers: Headers = [("content-type", "text/html")].into_iter().collect();
    Response {
        url: request.url.clone(),
        status,
        headers,
        body,
        redirected: false,
    }
}

/// A `image/png` response for `url` with the body of [`tiny_png`].
pub(crate) fn png_response(url: &Url, redirected: bool) -> Response {
    let headers: Headers = [("content-type", "image/png")].into_iter().collect();
    Response {
        url: url.clone(),
        status: 200,
        headers,
        body: tiny_png(),
        redirected,
    }
}

/// The answer of a [`LoggedSite`] for a URL other than its page: `None` is a 404.
type Serve = Box<dyn Fn(&Request) -> Option<Response> + Send + Sync>;

/// A fetcher for a page at `http://a.test/page.html` that logs the URL of every request.
/// `serve` answers the other URLs (`None`: a 404); a `data:` or `blob:` URL goes to the real
/// fetcher.
pub(crate) struct LoggedSite {
    /// The URLs requested so far, in order.
    pub(crate) requests: Mutex<Vec<String>>,
    page: String,
    serve: Serve,
}

impl Fetcher for LoggedSite {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let url = request.url.as_str();
        self.requests
            .lock()
            .expect("the log is not poisoned")
            .push(url.to_owned());
        if matches!(request.url.scheme(), "data" | "blob") {
            return NetworkFetcher::new().fetch(request);
        }
        if url == "http://a.test/page.html" {
            return Ok(html_response(request, 200, self.page.as_bytes().to_vec()));
        }
        Ok((self.serve)(request)
            .unwrap_or_else(|| html_response(request, 404, b"not found".to_vec())))
    }
}

/// Opens `page_html` at `http://a.test/page.html` with script and a virtual clock, served by
/// `serve` (see [`LoggedSite`]), and waits for the load.
pub(crate) fn open_site(
    page_html: &str,
    serve: impl Fn(&Request) -> Option<Response> + Send + Sync + 'static,
) -> (Page, Arc<LoggedSite>) {
    let site = Arc::new(LoggedSite {
        requests: Mutex::new(Vec::new()),
        page: page_html.to_owned(),
        serve: Box::new(serve),
    });
    let mut page = new_page(site.clone(), 2, Size::new(800.0, 600.0));
    page.set_javascript(true);
    page.set_clock(swb_engine::PageClock::new(
        swb_engine::ClockMode::Virtual,
        None,
    ));
    page.navigate(Url::parse("http://a.test/page.html").expect("a valid URL"));
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    (page, site)
}

/// The URL of the page that [`OnePage`] serves.
pub(crate) const CASE_PAGE: &str = "file:///case.html";

/// The time of the replays of the clock page (`senko-clock`), in ms since
/// the Unix epoch (`--now` of the frame-loop measurements): 2026-12-04
/// 13:24:48 UTC.
pub(crate) const CLOCK_NOW_MS: f64 = 1_796_390_688_000.0;

/// A fetcher that serves one page at [`CASE_PAGE`]; other URLs get a 404, and
/// `data:` URLs are fetched if the page was made `with_data_urls`.
pub(crate) struct OnePage {
    html: String,
    data_urls: bool,
}

impl OnePage {
    /// A fetcher for `html`; `data:` URLs get a 404.
    pub(crate) fn new(html: impl Into<String>) -> OnePage {
        OnePage {
            html: html.into(),
            data_urls: false,
        }
    }

    /// A fetcher for `html` that also serves `data:` URLs.
    pub(crate) fn with_data_urls(html: impl Into<String>) -> OnePage {
        OnePage {
            html: html.into(),
            data_urls: true,
        }
    }
}

impl Fetcher for OnePage {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        if self.data_urls && request.url.scheme() == "data" {
            return NetworkFetcher::new().fetch(request);
        }
        Ok(if request.url.as_str() == CASE_PAGE {
            html_response(request, 200, self.html.as_bytes().to_vec())
        } else {
            html_response(request, 404, b"not found".to_vec())
        })
    }
}

/// The repository root.
pub(crate) fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Runs `f` on a thread with the stack of swb's page thread.
pub(crate) fn on_page_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(f)
        .expect("cannot start the page thread")
        .join()
        .expect("the page thread panicked")
}

/// Runs `f` for each item on a thread with the stack of swb's page thread.
pub(crate) fn on_page_threads<T: Send + 'static>(
    items: impl IntoIterator<Item = impl FnOnce() -> T + Send + 'static>,
) -> Vec<T> {
    let runs: Vec<_> = items
        .into_iter()
        .map(|f| {
            std::thread::Builder::new()
                .stack_size(16 << 20)
                .spawn(f)
                .expect("cannot start the page thread")
        })
        .collect();
    runs.into_iter()
        .map(|run| run.join().expect("the page thread panicked"))
        .collect()
}

/// The CPU time that one script of a test may use (the browser's limit is 5 s of real time, and
/// the tests lift it). A script of the tests that needs more shows work that grew.
const SCRIPT_CPU_TIME: Duration = Duration::from_secs(10);

/// [`Page::evaluate`] (strict form); fails the test if this thread needs more than
/// [`SCRIPT_CPU_TIME`] for it.
fn evaluate(page: &mut Page, source: &str) -> Option<Evaluation> {
    let start = cpu_time();
    let value = page.evaluate(source, JsonForm::Strict);
    let used = cpu_time().saturating_sub(start);
    assert!(used < SCRIPT_CPU_TIME, "{used:?} of CPU time: {source}");
    value
}

/// The JSON text of the value of `source` (strict form); fails the test
/// if the script throws or the page has no script runtime.
pub(crate) fn value(page: &mut Page, source: &str) -> String {
    match evaluate(page, source) {
        Some(Evaluation::Value(text)) => text,
        other => panic!("{source}: {other:?}"),
    }
}

/// The answer to `expression` as JSON (strict form): an error is the
/// string `error: MESSAGE`, as in the probe cases.
pub(crate) fn answer(page: &mut Page, expression: &str) -> serde_json::Value {
    match evaluate(page, expression) {
        Some(Evaluation::Value(text)) => serde_json::from_str(&text).expect("valid JSON"),
        Some(Evaluation::Error(text)) => serde_json::Value::String(format!("error: {text}")),
        None => serde_json::Value::String("error: no script runtime".to_owned()),
    }
}

/// Runs `turn` on the page until the value of `source` is true; fails after `deadline`, with
/// the console and the `log` of the page.
pub(crate) fn until(
    page: &mut Page,
    source: &str,
    deadline: Duration,
    mut turn: impl FnMut(&mut Page),
) {
    let end = Instant::now() + deadline;
    while evaluate_json(page, source) != serde_json::json!(true) {
        assert!(
            Instant::now() < end,
            "{source}: {} {:?}",
            evaluate_json(page, "globalThis.log ?? null"),
            page.console_messages()
        );
        turn(page);
    }
}

/// Waits until `test` holds (a state of another thread); fails with `what` after `deadline`.
pub(crate) fn wait_for(what: &str, deadline: Duration, mut test: impl FnMut() -> bool) {
    let end = Instant::now() + deadline;
    while !test() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The value of `source` as JSON (strict form). Text that is no JSON is a string;
/// an error is the string `error: MESSAGE`, and a page without a script runtime
/// gives `no evaluation`.
pub(crate) fn evaluate_json(page: &mut Page, source: &str) -> serde_json::Value {
    use serde_json::Value as Json;
    match evaluate(page, source) {
        Some(Evaluation::Value(text)) => serde_json::from_str(&text).unwrap_or(Json::String(text)),
        Some(Evaluation::Error(text)) => Json::String(format!("error: {text}")),
        None => Json::String("no evaluation".to_owned()),
    }
}

/// The differences of two JSON values, by path: (path, `swb ..., Chromium ...`).
/// Arrays of one length and objects are compared element by element; a key that
/// only one object has is a difference (`(missing)` on the other side).
pub(crate) fn json_differences(
    path: &str,
    swb: &serde_json::Value,
    chromium: &serde_json::Value,
    out: &mut Vec<(String, String)>,
) {
    use serde_json::Value as Json;
    match (swb, chromium) {
        (Json::Array(a), Json::Array(b)) if a.len() == b.len() => {
            for (index, (x, y)) in a.iter().zip(b).enumerate() {
                json_differences(&format!("{path}[{index}]"), x, y, out);
            }
        }
        (Json::Object(a), Json::Object(b)) => {
            for key in b.keys().chain(a.keys().filter(|k| !b.contains_key(*k))) {
                let path = format!("{path}.{key}");
                match (a.get(key), b.get(key)) {
                    (Some(x), Some(y)) => json_differences(&path, x, y, out),
                    (x, y) => {
                        let shown = |v: Option<&Json>| {
                            v.map_or_else(|| "(missing)".to_owned(), ToString::to_string)
                        };
                        out.push((path, format!("swb {}, Chromium {}", shown(x), shown(y))));
                    }
                }
            }
        }
        _ if swb == chromium => {}
        _ => out.push((path.to_owned(), format!("swb {swb}, Chromium {chromium}"))),
    }
}

/// The lines of two answers that differ (the answer of a query that tests
/// many values has one line per value).
#[allow(clippy::many_single_char_names)]
pub(crate) fn differences(want: &serde_json::Value, got: &serde_json::Value) -> String {
    let (Some(want_text), Some(got_text)) = (want.as_str(), got.as_str()) else {
        return format!("  expected: {want}\n  actual:   {got}");
    };
    let (w, g): (Vec<&str>, Vec<&str>) = (want_text.lines().collect(), got_text.lines().collect());
    let mut out = String::new();
    for i in 0..w.len().max(g.len()) {
        let (a, b) = (w.get(i).copied(), g.get(i).copied());
        if a != b {
            let _ = writeln!(
                out,
                "  line {i}\n    expected: {}\n    actual:   {}",
                a.unwrap_or("(none)"),
                b.unwrap_or("(none)")
            );
        }
    }
    out
}

/// The color of the pixel at (`x`, `y`), without alpha.
pub(crate) fn rgb(pixmap: &Pixmap, x: u32, y: u32) -> (u8, u8, u8) {
    let p = pixmap
        .pixel(x, y)
        .expect("a pixel inside the pixmap")
        .demultiply();
    (p.red(), p.green(), p.blue())
}

/// Runs the tasks and loads until nothing is left, then lays the page out.
pub(crate) fn settle(page: &mut Page) {
    assert!(
        page.wait_until_idle(Duration::from_millis(30), Duration::from_secs(20)),
        "the page did not settle"
    );
    page.update_layout();
}

/// Creates a page with `fetcher`, the bundled test fonts and the scale
/// factor 1.
pub(crate) fn new_page(fetcher: Arc<dyn Fetcher>, network_threads: usize, viewport: Size) -> Page {
    new_page_at_scale(fetcher, network_threads, viewport, 1.0)
}

/// Like [`new_page`] with the scale factor `scale` (device pixels per CSS
/// pixel).
pub(crate) fn new_page_at_scale(
    fetcher: Arc<dyn Fetcher>,
    network_threads: usize,
    viewport: Size,
    scale: f32,
) -> Page {
    let config = PageConfig {
        fetcher,
        notify: Arc::new(|| {}),
        network_threads,
        // The script tests run on a thread with a 16 MiB stack
        // (`tests/scripts.rs`); other tests with JavaScript on run only
        // trivial scripts (`var a = 1`) on the test thread.
        scripts_allowed: true,
    };
    let mut page = Page::new(config, FontContext::for_tests(), viewport, scale);
    // The tests of a binary run in parallel: each page has its own places
    // for open media pipelines, not the process's.
    page.isolate_media(Duration::ZERO);
    // The browser's limit of 5 s for a task counts real time: whether a slow script reaches it
    // depends on the load of the machine. A test of the limits sets its own.
    page.set_agent_limits(AgentLimits::for_tests());
    page
}

/// The CPU time that this thread has used (accurate to a tick of the scheduler, 1 to 4 ms), for
/// a bound of the work that a page does on its thread. Real time would also count the time in
/// which other programs had the CPU.
pub(crate) fn cpu_time() -> Duration {
    let text = std::fs::read_to_string("/proc/thread-self/schedstat")
        .expect("the tests run on Linux with scheduler statistics");
    let numbers: Vec<u64> = text
        .split_whitespace()
        .map(|n| n.parse().expect("schedstat has numbers"))
        .collect();
    // The time on a CPU (0 in the first moments of a thread), the time in the queue, and how often
    // the thread got a CPU.
    let &[time, _, turns] = &numbers[..] else {
        panic!("schedstat has three numbers: {text}");
    };
    assert!(turns > 0, "the kernel has no scheduler statistics");
    Duration::from_nanos(time)
}

/// Renders the viewport of `page` into a new pixmap of its size.
pub(crate) fn render_viewport(page: &mut Page) -> Pixmap {
    let size = page.viewport();
    let mut pixmap =
        Pixmap::new(size.width as u32, size.height as u32).expect("a viewport-sized pixmap");
    page.render(&mut pixmap);
    pixmap
}

/// Runs the event loop of `page` (network results and tasks) for `duration`
/// of real time.
pub(crate) fn pump_for(page: &mut Page, duration: Duration) {
    let started = Instant::now();
    while started.elapsed() < duration {
        page.process_network();
        page.pump();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Loads the fixture `name` (`fixtures/js` if `javascript`, else
/// `fixtures/pages`) from its replay store into a page with `view`, and
/// waits for the load, with animations off as Chromium's references.
/// `configure` runs on the page before the navigation.
/// `None` if the fixture is missing (it is not committed for the JS ones).
pub(crate) fn load_fixture(
    name: &str,
    javascript: bool,
    view: Size,
    configure: impl FnOnce(&mut Page),
) -> Option<Page> {
    let dir = repo_root()
        .join(if javascript {
            "fixtures/js"
        } else {
            "fixtures/pages"
        })
        .join(name);
    if !dir.join("fixture.json").exists() {
        eprintln!("{name}: no fixture in {}", dir.display());
        return None;
    }
    let meta: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("fixture.json")).expect("a readable fixture.json"),
    )
    .expect("a valid fixture.json");
    let url = Url::parse(meta["url"].as_str().expect("a url in fixture.json"))
        .expect("a valid fixture URL");
    let fetcher = Arc::new(ReplayFetcher::load(&dir).expect("a replay store"));
    let mut page = new_page(fetcher, 4, view);
    page.set_javascript(javascript);
    // Chromium's references are taken with animations off (ADR 0044
    // section 10).
    page.set_animations(false);
    configure(&mut page);
    page.navigate(url);
    assert!(page.wait_until_loaded(Duration::from_secs(60)));
    Some(page)
}

/// The element with the ID `id`.
pub(crate) fn node(page: &Page, id: &str) -> NodeId {
    page.document()
        .expect("the page has a document")
        .element_by_id(id)
        .unwrap_or_else(|| panic!("no element #{id}"))
}

/// The border box of the element with the ID `id` (document coordinates).
pub(crate) fn rect(page: &mut Page, id: &str) -> Rect {
    let node = node(page, id);
    page.element_box(node)
        .unwrap_or_else(|| panic!("#{id} has no box"))
}

/// Shift held.
pub(crate) const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::NONE
};

/// Control held.
pub(crate) const CTRL: Modifiers = Modifiers {
    ctrl: true,
    ..Modifiers::NONE
};

/// Waits until the page is loaded, then lays it out. Fails the test if
/// loading takes longer than `timeout`.
pub(crate) fn finish_loading(page: &mut Page, timeout: Duration) {
    assert!(page.wait_until_loaded(timeout), "page did not load");
    page.update_layout();
}

/// Loads `url` with `fetcher` and the bundled test fonts, and returns the
/// element boxes. Elements with a `data-scroll="X Y"` attribute are
/// scrolled to that offset first (as `swbtools layout-refs` does in
/// Chromium). Animations are off, as in Chromium's references.
pub(crate) fn load_boxes(fetcher: Arc<dyn Fetcher>, url: Url, viewport: Size) -> Vec<ElementBox> {
    let mut page = new_page(fetcher, 4, viewport);
    // Chromium's references are taken with animations off (ADR 0044
    // section 10).
    page.set_animations(false);
    page.navigate(url);
    finish_loading(&mut page, Duration::from_secs(60));
    apply_data_scroll(&mut page);
    swb_engine::element_boxes(&page)
}

/// Scrolls the elements that have a `data-scroll="X Y"` attribute, in
/// tree order.
fn apply_data_scroll(page: &mut Page) {
    let doc = page.document().expect("the page has a document");
    let targets: Vec<(NodeId, swb_engine::Point)> = doc
        .descendants(NodeId::DOCUMENT)
        .filter_map(|n| {
            let value = doc.element(n)?.attr("data-scroll")?;
            let mut parts = value.split_whitespace().map(str::parse::<f32>);
            match (parts.next(), parts.next()) {
                (Some(Ok(x)), Some(Ok(y))) => Some((n, swb_engine::Point::new(x, y))),
                _ => panic!("data-scroll needs two numbers: {value:?}"),
            }
        })
        .collect();
    for (node, offset) in targets {
        page.scroll_element_to(node, offset);
    }
}

/// A 2x3 PNG.
pub(crate) fn tiny_png() -> Vec<u8> {
    Pixmap::new(2, 3)
        .expect("a 2x3 pixmap")
        .encode_png()
        .expect("PNG encoding")
}

/// The milliseconds since the Unix epoch of a UTC time `YYYY-MM-DDTHH:MM:SS(.fff)Z`.
pub(crate) fn iso_utc_ms(text: &str) -> Option<f64> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let mut date_parts = date.split('-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (
        date_parts.next()??,
        date_parts.next()??,
        date_parts.next()??,
    );
    let mut time_parts = time.split(':');
    let hours = time_parts.next()?.parse::<i64>().ok()?;
    let minutes = time_parts.next()?.parse::<i64>().ok()?;
    let seconds: f64 = time_parts.next()?.parse().ok()?;
    // Days from the civil date (the proleptic Gregorian calendar).
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_from_march = (month + 9) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(((days * 86_400 + hours * 3600 + minutes * 60) as f64 + seconds) * 1000.0)
}

/// The base64 of `data` with padding (for a `data:` URL).
pub(crate) fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ABC[(n >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Image sizes when no image is loaded.
pub(crate) struct NoImages;

impl ImageSizes for NoImages {
    fn size(&self, _image: &ImageRef) -> Option<swb_layout::NaturalSize> {
        None
    }
}

/// The display list of the page's layout, without images, without the
/// selection and without scroll offsets.
pub(crate) fn display_list(page: &mut Page) -> DisplayList {
    page.update_layout();
    swb_paint::build_display_list(
        page.fragments().expect("the page has a layout"),
        &NoImages,
        &NoHighlights,
        &Scrolling::NONE,
    )
}

/// Reads a box dump (`*.boxes.json`).
pub(crate) fn read_dump(path: &Path) -> Vec<ElementBox> {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let json: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
    json["elements"]
        .as_array()
        .expect("elements array")
        .iter()
        .map(|e| ElementBox {
            tag: e["tag"].as_str().unwrap_or("").to_ascii_lowercase(),
            rect: e["rect"].as_array().map(|r| {
                let v = |i: usize| r[i].as_f64().unwrap_or(0.0) as f32;
                Rect::new(v(0), v(1), v(2), v(3))
            }),
            parent: e["parent"].as_u64().map(|p| p as usize),
        })
        .collect()
}

/// Geometry comparison result.
#[derive(Debug)]
pub(crate) struct Comparison {
    /// Fraction of reference elements with a box whose swb box matches in
    /// position and size.
    pub(crate) geometry: f64,
    /// Human-readable mismatches (at most 20).
    pub(crate) mismatches: Vec<String>,
}

/// Compares swb's boxes with the reference (Chromium) boxes. Elements pair
/// by index if the tag sequences are equal, otherwise by a diff of the tag
/// sequences.
pub(crate) fn compare(
    reference: &[ElementBox],
    actual: &[ElementBox],
    tolerance: f32,
) -> Comparison {
    let pairs = align(reference, actual);
    let mut total = 0usize;
    let mut passed = 0usize;
    let mut mismatches = Vec::new();
    for (ri, ai) in pairs {
        let Some(expected) = reference[ri].rect else {
            continue;
        };
        total += 1;
        let got = ai.and_then(|i| actual[i].rect);
        let ok = got.is_some_and(|g| {
            (g.x - expected.x).abs() <= tolerance
                && (g.y - expected.y).abs() <= tolerance
                && (g.width - expected.width).abs() <= tolerance
                && (g.height - expected.height).abs() <= tolerance
        });
        if ok {
            passed += 1;
        } else if mismatches.len() < 20 {
            mismatches.push(format!(
                "#{ri} <{}>: expected {:?}, got {:?}",
                reference[ri].tag,
                fmt_rect(expected),
                got.map(fmt_rect)
            ));
        }
    }
    let geometry = if total == 0 {
        1.0
    } else {
        passed as f64 / total as f64
    };
    Comparison {
        geometry,
        mismatches,
    }
}

fn fmt_rect(r: Rect) -> (f32, f32, f32, f32) {
    (r.x, r.y, r.width, r.height)
}

/// Pairs every reference element with an element of `actual`, or `None`.
fn align(reference: &[ElementBox], actual: &[ElementBox]) -> Vec<(usize, Option<usize>)> {
    let ref_tags: Vec<&str> = reference.iter().map(|e| e.tag.as_str()).collect();
    let act_tags: Vec<&str> = actual.iter().map(|e| e.tag.as_str()).collect();
    if ref_tags == act_tags {
        return (0..reference.len()).map(|i| (i, Some(i))).collect();
    }
    let mut paired = vec![None; reference.len()];
    let diff = similar::capture_diff_slices(similar::Algorithm::Myers, &ref_tags, &act_tags);
    for op in diff {
        if let similar::DiffOp::Equal {
            old_index,
            new_index,
            len,
        } = op
        {
            for k in 0..len {
                paired[old_index + k] = Some(new_index + k);
            }
        }
    }
    paired.into_iter().enumerate().collect()
}

/// Serves the pages it knows and, for other URLs, a small page that shows
/// the URL. Records every request.
#[derive(Default)]
pub(crate) struct TestSite {
    pub(crate) pages: HashMap<String, String>,
    /// The `Content-Type` of the pages; `text/html; charset=utf-8` if not
    /// set.
    pub(crate) content_type: Option<&'static str>,
    /// Answer `POST` requests with a 303 redirect to the same URL.
    pub(crate) redirect_posts: bool,
    pub(crate) requests: Mutex<Vec<Request>>,
}

impl Fetcher for TestSite {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        self.requests
            .lock()
            .expect("the test fetcher lock")
            .push(request.clone());
        if self.redirect_posts && request.method == Method::Post {
            let headers: Headers = [("location", request.url.as_str())].into_iter().collect();
            return Ok(Response {
                url: request.url.clone(),
                status: 303,
                headers,
                body: Vec::new(),
                redirected: false,
            });
        }
        let mut url = request.url.clone();
        url.set_fragment(None);
        let body =
            self.pages.get(url.as_str()).cloned().unwrap_or_else(|| {
                format!("<!DOCTYPE html><title>result</title><p id=url>{url}</p>")
            });
        let content_type = self.content_type.unwrap_or("text/html; charset=utf-8");
        let headers: Headers = [("content-type", content_type)].into_iter().collect();
        Ok(Response {
            url: request.url.clone(),
            status: 200,
            headers,
            body: body.into_bytes(),
            redirected: false,
        })
    }
}

impl TestSite {
    pub(crate) fn requests(&self) -> Vec<Request> {
        self.requests.lock().expect("the test fetcher lock").clone()
    }

    pub(crate) fn last_request(&self) -> Request {
        self.requests()
            .last()
            .cloned()
            .expect("the site received a request")
    }
}

/// Loads `url` with a network fetcher (for `file:` URLs) into an 800×600
/// page with the test fonts.
pub(crate) fn open_url(url: Url) -> Page {
    let mut page = new_page(Arc::new(NetworkFetcher::new()), 2, Size::new(800.0, 600.0));
    page.navigate(url);
    finish_loading(&mut page, Duration::from_secs(20));
    page
}

/// The center of `r`.
pub(crate) fn center(r: Rect) -> (f32, f32) {
    (r.x + r.width / 2.0, r.y + r.height / 2.0)
}

/// Clicks the center of the element with `id` (the page is not scrolled).
pub(crate) fn click(page: &mut Page, id: &str) -> bool {
    let (x, y) = center(rect(page, id));
    page.click(x, y)
}

/// Clicks `dx` px right of the left edge of the element with `id`, at the
/// vertical center.
pub(crate) fn click_offset(page: &mut Page, id: &str, dx: f32) -> bool {
    let r = rect(page, id);
    page.click(r.x + dx, r.y + r.height / 2.0)
}

/// A key press without modifiers.
pub(crate) fn key(page: &mut Page, key: &Key) -> bool {
    page.key_down(key, Modifiers::NONE)
}
