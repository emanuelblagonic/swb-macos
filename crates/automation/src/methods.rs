//! The protocol methods, executed on the page thread. The method list and
//! the parameters are documented in `docs/automation.md`.

use std::time::{Duration, Instant};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use swb_engine::{
    ClipboardContents, CompositionStep, Evaluation, EvaluationId, EvaluationStart, FlushCounters,
    FrameId, JsonForm, Key, KeypadButton, LoadState, MAX_ZOOM, MIN_ZOOM, Modifiers, MouseButton,
    NodeId, Page, Point, Rect, Size, Url, WHEEL_NOTCH, ZoomStep, check_scale, check_viewport_size,
};
use swb_net::CookieJar;

use crate::protocol::RpcError;

/// What a method call produced.
pub(crate) enum Outcome {
    /// The result or the error.
    Done(Result<Value, RpcError>),
    /// Answer when the condition holds, or at the deadline.
    Wait(Condition, Instant),
    /// The client asked to close the browser.
    Close,
}

/// What a waiting request waits for.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Condition {
    /// `page.waitForLoad`: the page and its subresources are loaded.
    Load,
    /// `page.waitForIdle`: nothing loads and no task is due within the
    /// quiet time.
    Idle(Duration),
    /// `page.evaluate` of a promise: it settled.
    Evaluation(EvaluationId),
}

impl Condition {
    /// The answer if the condition holds now, or with `timed_out` at the
    /// deadline.
    pub(crate) fn answer(self, page: &mut Page, timed_out: bool) -> Option<MethodResult> {
        match self {
            Condition::Load => {
                let loaded = page.is_fully_loaded();
                (loaded || timed_out).then(|| Ok(json!({ "loaded": loaded })))
            }
            Condition::Idle(quiet) => {
                let idle = page.is_idle(quiet);
                (idle || timed_out).then(|| Ok(json!({ "idle": idle })))
            }
            Condition::Evaluation(id) => match page.poll_evaluation(id, JsonForm::Strict) {
                Some(evaluation) => Some(evaluation_result(Some(evaluation))),
                None if timed_out => {
                    if let Some(script) = page.script_runtime_mut() {
                        script.cancel_evaluation(id);
                    }
                    Some(Ok(json!({ "error": NOT_SETTLED })))
                }
                None => None,
            },
        }
    }
}

/// The error of an evaluation whose promise did not settle in time.
const NOT_SETTLED: &str = "Error: the promise did not settle in time";

/// The default quiet time of `page.waitForIdle`.
const DEFAULT_QUIET_MS: u64 = 100;

type MethodResult = Result<Value, RpcError>;

/// The default timeout of `page.waitForLoad`.
const DEFAULT_TIMEOUT_MS: u64 = 30_000;

/// The longest accepted timeout: one hour.
const MAX_TIMEOUT_MS: u64 = 3_600_000;

/// The longest real time of a call that runs the event loop at once in
/// virtual time: the server answers no other request meanwhile, and a page
/// can keep the loop busy (an endless interval never lets it be idle).
const MAX_BLOCKING_MS: u64 = 30_000;

/// Executes a method.
pub(crate) fn execute(page: &mut Page, method: &str, params: Value) -> Outcome {
    match frame_param(&params) {
        Ok(Some(frame)) => return execute_in_frame(page, frame, method, params),
        Ok(None) => {}
        Err(e) => return Outcome::Done(Err(e)),
    }
    let result = match method {
        "page.navigate" => navigate(page, params),
        "page.reload" => {
            page.reload();
            Ok(json!({}))
        }
        "page.back" => Ok(json!({ "navigated": page.go_back() })),
        "page.forward" => Ok(json!({ "navigated": page.go_forward() })),
        "page.stop" => {
            page.stop();
            Ok(json!({}))
        }
        "page.waitForLoad" => return wait_for_load(params),
        "page.waitForIdle" => return wait_for_idle(page, params),
        "page.info" => Ok(info(page)),
        "page.frames" => Ok(frames(page)),
        "page.setJavaScript" => set_javascript(page, params),
        "page.setAnimations" => set_animations(page, params),
        "page.setSmoothScrolling" => set_smooth_scrolling(page, params),
        "page.evaluate" => return evaluate(page, params),
        "page.consoleMessages" => Ok(console_messages(page)),
        "page.setViewport" => set_viewport(page, params),
        "page.zoom" => zoom(page, params),
        "page.setZoom" => set_zoom(page, params),
        "page.screenshot" => screenshot(page, params),
        "page.scrollTo" => scroll_to(page, params),
        "page.scrollBy" => scroll_by(page, params),
        "dom.querySelectorAll" => query_selector_all(page, params),
        "dom.querySelector" => query_selector(page, params),
        "dom.text" => with_node(
            page,
            params,
            |page, node| json!({ "text": page.element_text(node) }),
        ),
        "dom.outerHtml" => with_node(page, params, |page, node| {
            let html = page
                .document()
                .map_or_else(String::new, |doc| swb_dom::outer_html(doc, node));
            json!({ "html": html })
        }),
        "dom.attributes" => with_node(page, params, attributes),
        "dom.value" => with_node(page, params, |page, node| {
            json!({
                "value": page.control_value(node),
                "checked": page.control_checked(node),
            })
        }),
        "dom.box" => with_node(
            page,
            params,
            |page, node| json!({ "rect": page.element_box(node).map(rect_json) }),
        ),
        "dom.boxes" => {
            page.update_layout();
            let url = page.url().map_or("", Url::as_str).to_owned();
            Ok(crate::box_dump(page, &url))
        }
        "dom.scrollTo" => scroll_element_to(page, params),
        "dom.scrollInfo" => with_node(page, params, scroll_info),
        "input.click" => click(page, params),
        "input.wheel" => wheel(page, params),
        "input.pointerMotion" => pointer_motion(page, params),
        "input.mouseMove" => mouse_move(page, params),
        "input.mouseDown" => mouse_down(page, params),
        "input.mouseUp" => mouse_up(page, params),
        "input.key" => key(page, params),
        "input.browserKey" => browser_key(page, params),
        "input.zoomWheel" => zoom_wheel(page, params),
        "input.keyDown" => key_hold(page, params, true),
        "input.keyUp" => key_hold(page, params, false),
        "input.type" => type_text(page, params),
        "input.ime" => ime(page, params),
        "clipboard.get" => {
            let contents = page.clipboard_contents();
            Ok(json!({ "text": contents.text, "html": contents.html }))
        }
        "clipboard.set" => set_clipboard(page, params),
        "selection.get" => Ok(json!({ "text": page.selected_text() })),
        "selection.selectAll" => Ok(json!({ "changed": page.select_all() })),
        "selection.clear" => Ok(json!({ "changed": page.clear_selection() })),
        "cookies.get" => Ok(cookies(page)),
        "cookies.clear" => {
            if let Some(jar) = page.cookie_jar() {
                jar.clear();
            }
            Ok(json!({}))
        }
        "browser.close" => return Outcome::Close,
        _ => Err(RpcError::new(
            RpcError::METHOD_NOT_FOUND,
            format!("unknown method {method}"),
        )),
    };
    Outcome::Done(result)
}

/// The `frameId` of the parameters: `None` for the top-level frame or no
/// parameter.
fn frame_param(params: &Value) -> Result<Option<FrameId>, RpcError> {
    // `null` is the top-level frame, as no `frameId`.
    let Some(value) = params.get("frameId").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let id = value
        .as_u64()
        .ok_or_else(|| RpcError::invalid_params("frameId is a frame ID of page.frames"))?;
    Ok(Some(FrameId::from_u64(id)).filter(|&f| f != FrameId::TOP))
}

/// `page.frames`: the frames in tree order, the top-level one first. Each
/// has its `frameId`, the `parentId` (`null` for the top-level frame), the
/// `url` and `origin` of its document, its `name` (the `name` attribute of
/// its container), the `nodeId` of the container in the parent's document
/// and the container's content box in the parent's document coordinates
/// (`[x, y, width, height]`, the viewport of the frame; `null` without a
/// box). The last three are `null` for the top-level frame.
fn frames(page: &mut Page) -> Value {
    let frames: Vec<Value> = page
        .frame_ids()
        .into_iter()
        .map(|id| {
            let document = page.frame_document(id);
            let (url, origin) = (
                document.map(|d| d.url().as_str().to_owned()),
                document.map(swb_engine::DocumentState::origin_string),
            );
            json!({
                "frameId": id.to_u64(),
                "parentId": page.frame_parent(id).map(FrameId::to_u64),
                "url": url,
                "origin": origin,
                "name": page.frame_name(id),
                "nodeId": page.frame_container(id).map(NodeId::index),
                "box": page.frame_content_box(id).map(rect_json),
            })
        })
        .collect();
    json!({ "frames": frames })
}

/// Executes a method of a frame (`frameId` in the parameters): the `dom.*`
/// methods and the input that takes a node act on the frame's document
/// (node IDs, boxes and coordinates are the frame's). `page.evaluate` runs in
/// the frame's document, in the runtime of its origin (ADR 0031 section 5).
/// `page.consoleMessages` gives the messages of the frame.
fn execute_in_frame(page: &mut Page, frame: FrameId, method: &str, params: Value) -> Outcome {
    let mut params = params;
    if let Some(object) = params.as_object_mut() {
        object.remove("frameId");
    }
    let result = match method {
        _ if page.frame_document(frame).is_none() => {
            Err(RpcError::failed(format!("no frame {}", frame.to_u64())))
        }
        "page.evaluate" => evaluate_in_frame(page, frame, params),
        "page.consoleMessages" => Ok(console_messages_of(page, Some(frame))),
        "dom.boxes" => page
            .with_frame(frame, |page| {
                page.update_layout();
                let url = page
                    .document_state()
                    .map_or("", |d| d.url().as_str())
                    .to_owned();
                Ok(crate::box_dump(page, &url))
            })
            .unwrap_or_else(|| Err(RpcError::failed("the frame is busy"))),
        m if m.starts_with("dom.") => {
            return page
                .with_frame(frame, |page| execute(page, method, params))
                .unwrap_or_else(|| Outcome::Done(Err(RpcError::failed("the frame is busy"))));
        }
        "input.click" | "input.mouseMove" | "input.mouseDown" | "input.mouseUp" => {
            framed_input(page, frame, method, &params)
        }
        _ => Err(RpcError::invalid_params(format!(
            "{method} does not take a frameId"
        ))),
    };
    Outcome::Done(result)
}

/// An `input.*` method on a node (or a point) of a frame: the page gets the
/// input at the point in its own viewport.
fn framed_input(page: &mut Page, frame: FrameId, method: &str, params: &Value) -> MethodResult {
    let p: MouseParams = parse(params.clone())?;
    let local = page
        .with_frame(frame, |frame_page| p.point(frame_page))
        .ok_or_else(|| RpcError::failed("the frame is busy"))??;
    let origin = page
        .frame_origin(frame)
        .ok_or_else(|| RpcError::failed("the frame has no box"))?;
    let mut object = params.as_object().cloned().unwrap_or_default();
    object.remove("nodeId");
    object.insert("x".to_owned(), json!(origin.x + local.x));
    object.insert("y".to_owned(), json!(origin.y + local.y));
    match execute(page, method, Value::Object(object)) {
        Outcome::Done(result) => result,
        Outcome::Wait(..) | Outcome::Close => Err(RpcError::failed("not an input method")),
    }
}

/// Parses the parameters of a method. Null counts as an empty object.
fn parse<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    let params = if params.is_null() { json!({}) } else { params };
    serde_json::from_value(params).map_err(|e| RpcError::invalid_params(e.to_string()))
}

#[derive(Deserialize)]
struct UrlParams {
    url: String,
}

fn navigate(page: &mut Page, params: Value) -> MethodResult {
    let p: UrlParams = parse(params)?;
    let url = Url::parse(&p.url).map_err(|e| RpcError::invalid_params(format!("bad URL: {e}")))?;
    page.navigate(url);
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WaitParams {
    #[serde(default = "default_timeout")]
    timeout_ms: u64,
}

fn default_timeout() -> u64 {
    DEFAULT_TIMEOUT_MS
}

fn wait_for_load(params: Value) -> Outcome {
    match parse::<WaitParams>(params) {
        Ok(p) => {
            let timeout = Duration::from_millis(p.timeout_ms.min(MAX_TIMEOUT_MS));
            Outcome::Wait(Condition::Load, Instant::now() + timeout)
        }
        Err(e) => Outcome::Done(Err(e)),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdleParams {
    #[serde(default = "default_timeout")]
    timeout_ms: u64,
    #[serde(default = "default_quiet")]
    quiet_ms: u64,
}

fn default_quiet() -> u64 {
    DEFAULT_QUIET_MS
}

/// `page.waitForIdle`: in real time a waiting request; in virtual time the
/// event loop runs at once (its clock jumps), up to the timeout and at most
/// [`MAX_BLOCKING_MS`].
fn wait_for_idle(page: &mut Page, params: Value) -> Outcome {
    let p = match parse::<IdleParams>(params) {
        Ok(p) => p,
        Err(e) => return Outcome::Done(Err(e)),
    };
    let timeout = Duration::from_millis(p.timeout_ms.min(MAX_TIMEOUT_MS));
    let quiet = Duration::from_millis(p.quiet_ms.min(MAX_TIMEOUT_MS));
    if page.clock().is_virtual() {
        let timeout = timeout.min(Duration::from_millis(MAX_BLOCKING_MS));
        let idle = page.wait_until_idle(quiet, timeout);
        return Outcome::Done(Ok(json!({ "idle": idle })));
    }
    Outcome::Wait(Condition::Idle(quiet), Instant::now() + timeout)
}

/// All cookies of the session, oldest first. Empty if the fetcher has no
/// cookie jar (fixture replay).
fn cookies(page: &Page) -> Value {
    let cookies: Vec<Value> = page
        .cookie_jar()
        .map(CookieJar::cookies)
        .unwrap_or_default()
        .into_iter()
        .map(|c| {
            json!({
                "name": c.name,
                "value": c.value,
                "domain": c.domain,
                "hostOnly": c.host_only,
                "path": c.path,
                "secure": c.secure,
                "httpOnly": c.http_only,
                "sameSite": c.same_site.as_str(),
                "expires": c.expires,
            })
        })
        .collect();
    json!({ "cookies": cookies })
}

fn info(page: &mut Page) -> Value {
    let content = page.content_size();
    let scroll = page.scroll_position();
    let viewport = page.viewport();
    json!({
        "url": page.url().map(Url::as_str),
        "title": page.title(),
        "loadState": match page.load_state() {
            LoadState::Idle => "idle",
            LoadState::LoadingDocument => "loadingDocument",
            LoadState::LoadingResources => "loadingResources",
            LoadState::Complete => "complete",
            LoadState::Failed => "failed",
        },
        "error": page.error(),
        "scroll": { "x": scroll.x, "y": scroll.y },
        "viewport": { "width": viewport.width, "height": viewport.height, "scale": page.scale() },
        "zoom": page.zoom(),
        "contentSize": { "width": content.width, "height": content.height },
        "canGoBack": page.can_go_back(),
        "canGoForward": page.can_go_forward(),
        "focusedNode": page.focused_element().map(NodeId::index),
        "hoveredLink": page.hovered_link().map(Url::as_str),
        "cursor": page.cursor().as_str(),
        "javascript": page.javascript(),
        "documentJavascript": page.document_has_scripting(),
        "frames": page.frame_count(),
        "flushes": flushes_json(page.flush_counters()),
    })
}

/// The style and layout runs of the document (ADR 0028 section 9): counts
/// and milliseconds, all runs and those that script queries forced.
fn flushes_json(c: FlushCounters) -> Value {
    let ms = |d: Duration| (d.as_secs_f64() * 1e6).round() / 1e3;
    json!({
        "style": c.style_runs,
        "styleMs": ms(c.style_time),
        "layout": c.layout_runs,
        "layoutMs": ms(c.layout_time),
        "forcedStyle": c.forced_style_runs,
        "forcedStyleMs": ms(c.forced_style_time),
        "forcedLayout": c.forced_layout_runs,
        "forcedLayoutMs": ms(c.forced_layout_time),
        "elementStyle": c.element_style_runs,
        "elementStyleMs": ms(c.element_style_time),
        "stylist": c.stylist_runs,
        "stylistMs": ms(c.stylist_time),
        "sheetChanges": c.sheet_changes,
        "containerPasses": c.container_passes,
        "containerPassLimits": c.container_pass_limits,
    })
}

#[derive(Deserialize)]
struct JavaScriptParams {
    enabled: bool,
}

/// `page.setJavaScript`: the setting for the next document.
fn set_javascript(page: &mut Page, params: Value) -> MethodResult {
    let params: JavaScriptParams = parse(params)?;
    page.set_javascript(params.enabled);
    Ok(json!({}))
}

/// `page.setAnimations`: CSS animations and transitions on or off for the
/// next document (ADR 0044 section 10).
fn set_animations(page: &mut Page, params: Value) -> MethodResult {
    let params: JavaScriptParams = parse(params)?;
    page.set_animations(params.enabled);
    Ok(json!({}))
}

/// `page.setSmoothScrolling`: the wheel and the keys scroll over some frames
/// (as in a browser window) or at once (ADR 0077). Off by default.
fn set_smooth_scrolling(page: &mut Page, params: Value) -> MethodResult {
    let params: JavaScriptParams = parse(params)?;
    page.set_smooth_user_scroll(params.enabled);
    Ok(json!({}))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvaluateParams {
    expression: String,
    #[serde(default = "default_timeout")]
    timeout_ms: u64,
}

/// `page.evaluate`: the value of an expression in the document's global
/// scope as JSON, or the error. A promise is awaited through the event
/// loop: in real time as a waiting request, in virtual time at once (for
/// at most [`MAX_BLOCKING_MS`]). A document without a script runtime
/// (JavaScript off) is an error of the call.
fn evaluate(page: &mut Page, params: Value) -> Outcome {
    let params: EvaluateParams = match parse(params) {
        Ok(p) => p,
        Err(e) => return Outcome::Done(Err(e)),
    };
    let timeout = Duration::from_millis(params.timeout_ms.min(MAX_TIMEOUT_MS));
    if page.clock().is_virtual() {
        let timeout = timeout.min(Duration::from_millis(MAX_BLOCKING_MS));
        let evaluation = page.evaluate_with_timeout(&params.expression, JsonForm::Strict, timeout);
        return Outcome::Done(evaluation_result(evaluation));
    }
    match page.start_evaluation(&params.expression, JsonForm::Strict) {
        Some(EvaluationStart::Done(evaluation)) => {
            Outcome::Done(evaluation_result(Some(evaluation)))
        }
        Some(EvaluationStart::Pending(id)) => {
            Outcome::Wait(Condition::Evaluation(id), Instant::now() + timeout)
        }
        None => Outcome::Done(evaluation_result(None)),
    }
}

/// The answer of `page.evaluate`.
fn evaluation_result(evaluation: Option<Evaluation>) -> MethodResult {
    match evaluation {
        Some(Evaluation::Value(text)) => {
            let value: Value = serde_json::from_str(&text).map_err(|e| {
                RpcError::new(RpcError::FAILED, format!("the value is not JSON: {e}"))
            })?;
            Ok(json!({ "value": value }))
        }
        Some(Evaluation::Error(message)) => Ok(json!({ "error": message })),
        None => Err(RpcError::new(
            RpcError::FAILED,
            "the document has no scripts (JavaScript is off)",
        )),
    }
}

/// `page.evaluate` with a `frameId`: as [`evaluate`], and a promise is awaited
/// here for at most [`MAX_BLOCKING_MS`].
fn evaluate_in_frame(page: &mut Page, frame: FrameId, params: Value) -> MethodResult {
    let params: EvaluateParams = parse(params)?;
    let timeout = Duration::from_millis(params.timeout_ms.min(MAX_BLOCKING_MS));
    match page.evaluate_in_frame(frame, &params.expression, JsonForm::Strict, timeout) {
        Some(evaluation) => evaluation_result(Some(evaluation)),
        None => Err(RpcError::failed(
            "the frame has no script runtime (JavaScript off, past a budget of the page, or its runtime reached the heap limit)",
        )),
    }
}

/// `page.consoleMessages`: the console lines of the page's documents.
fn console_messages(page: &Page) -> Value {
    console_messages_of(page, None)
}

/// The console lines of `frame`, or of all documents, each with its frame.
fn console_messages_of(page: &Page, frame: Option<FrameId>) -> Value {
    let messages: Vec<Value> = page
        .console_messages()
        .into_iter()
        .filter(|m| frame.is_none_or(|f| FrameId::from_number(m.frame) == f))
        .map(|m| {
            let id = FrameId::from_number(m.frame).to_u64();
            json!({ "level": m.level.name(), "text": m.text, "frameId": id })
        })
        .collect();
    json!({ "messages": messages })
}

#[derive(Deserialize)]
struct ViewportParams {
    width: f32,
    height: f32,
    #[serde(default = "default_scale")]
    scale: f32,
}

fn default_scale() -> f32 {
    1.0
}

fn set_viewport(page: &mut Page, params: Value) -> MethodResult {
    let p: ViewportParams = parse(params)?;
    let size = Size::new(p.width, p.height);
    check_viewport_size(size)
        .and_then(|()| check_scale(p.scale))
        .map_err(|e| RpcError::invalid_params(e.to_string()))?;
    page.set_viewport(size, p.scale);
    Ok(json!({}))
}

#[derive(Deserialize)]
struct ZoomParams {
    step: String,
}

/// `page.zoom`: one zoom step, `"in"`, `"out"` or `"reset"` (ADR 0063).
fn zoom(page: &mut Page, params: Value) -> MethodResult {
    let p: ZoomParams = parse(params)?;
    let step = match p.step.as_str() {
        "in" => ZoomStep::In,
        "out" => ZoomStep::Out,
        "reset" => ZoomStep::Reset,
        other => {
            return Err(RpcError::invalid_params(format!(
                "step is \"in\", \"out\" or \"reset\", not {other:?}"
            )));
        }
    };
    let changed = page.zoom_step(step);
    Ok(json!({ "changed": changed, "zoom": page.zoom() }))
}

#[derive(Deserialize)]
struct SetZoomParams {
    zoom: f64,
}

/// `page.setZoom`: the zoom of the page and its host, from 0.25 to 5 (1 is
/// 100 %).
fn set_zoom(page: &mut Page, params: Value) -> MethodResult {
    let p: SetZoomParams = parse(params)?;
    if !p.zoom.is_finite() || !(MIN_ZOOM..=MAX_ZOOM).contains(&p.zoom) {
        return Err(RpcError::invalid_params(format!(
            "zoom must be between {MIN_ZOOM} and {MAX_ZOOM}"
        )));
    }
    let changed = page.set_zoom(p.zoom);
    Ok(json!({ "changed": changed, "zoom": page.zoom() }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScreenshotParams {
    #[serde(default)]
    full_page: bool,
}

fn screenshot(page: &mut Page, params: Value) -> MethodResult {
    let p: ScreenshotParams = parse(params)?;
    let pixmap = page
        .screenshot(p.full_page)
        .map_err(|e| RpcError::failed(e.to_string()))?;
    let png = pixmap
        .encode_png()
        .map_err(|e| RpcError::failed(format!("cannot encode PNG: {e}")))?;
    Ok(json!({
        "width": pixmap.width(),
        "height": pixmap.height(),
        "png": data_encoding::BASE64.encode(&png),
    }))
}

#[derive(Deserialize)]
struct PointParams {
    x: f32,
    y: f32,
}

#[derive(Deserialize)]
struct DeltaParams {
    dx: f32,
    dy: f32,
}

fn scroll_to(page: &mut Page, params: Value) -> MethodResult {
    let p: PointParams = parse(params)?;
    page.scroll_to(Point::new(finite(p.x)?, finite(p.y)?));
    Ok(scroll_json(page))
}

fn scroll_by(page: &mut Page, params: Value) -> MethodResult {
    let p: DeltaParams = parse(params)?;
    page.scroll_by(finite(p.dx)?, finite(p.dy)?);
    Ok(scroll_json(page))
}

fn scroll_json(page: &Page) -> Value {
    let scroll = page.scroll_position();
    json!({ "scroll": { "x": scroll.x, "y": scroll.y } })
}

/// Rejects coordinates that do not fit in an `f32`.
fn finite(v: f32) -> Result<f32, RpcError> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(RpcError::invalid_params("a coordinate is out of range"))
    }
}

#[derive(Deserialize)]
struct SelectorParams {
    selector: String,
}

fn matching(page: &Page, params: Value) -> Result<Vec<NodeId>, RpcError> {
    let p: SelectorParams = parse(params)?;
    if page.document().is_none() {
        return Err(RpcError::failed("no document is loaded"));
    }
    page.query_selector_all(&p.selector)
        .ok_or_else(|| RpcError::invalid_params(format!("invalid selector: {}", p.selector)))
}

fn query_selector_all(page: &Page, params: Value) -> MethodResult {
    let nodes: Vec<usize> = matching(page, params)?
        .into_iter()
        .map(NodeId::index)
        .collect();
    Ok(json!({ "nodeIds": nodes }))
}

fn query_selector(page: &Page, params: Value) -> MethodResult {
    let node = matching(page, params)?.first().map(|n| n.index());
    Ok(json!({ "nodeId": node }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeParams {
    node_id: usize,
}

/// Resolves a node ID of the current document.
fn node(page: &Page, id: usize) -> Result<NodeId, RpcError> {
    let doc = page
        .document()
        .ok_or_else(|| RpcError::failed("no document is loaded"))?;
    NodeId::from_index(id)
        .filter(|&n| doc.get(n).is_some())
        .ok_or_else(|| RpcError::failed(format!("no node {id}")))
}

fn with_node(
    page: &mut Page,
    params: Value,
    f: impl FnOnce(&mut Page, NodeId) -> Value,
) -> MethodResult {
    let p: NodeParams = parse(params)?;
    let node = node(page, p.node_id)?;
    Ok(f(page, node))
}

fn attributes(page: &mut Page, node: NodeId) -> Value {
    let attributes: serde_json::Map<String, Value> = page
        .document()
        .and_then(|doc| doc.element(node))
        .map(|e| {
            e.attributes()
                .iter()
                .map(|a| (a.name.local.to_string(), Value::from(a.value.as_str())))
                .collect()
        })
        .unwrap_or_default();
    json!({ "attributes": attributes })
}

fn rect_json(r: Rect) -> Value {
    json!([r.x, r.y, r.width, r.height])
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScrollElementParams {
    node_id: usize,
    x: f32,
    y: f32,
}

/// Scrolls an element (a scroll container, or the element that scrolls the
/// page: the root element, in quirks mode the body if it is not a scroll
/// container), as the DOM's `scrollTo`: a scroll container that snaps goes
/// to the snap position nearest to the offset and stays there.
fn scroll_element_to(page: &mut Page, params: Value) -> MethodResult {
    let p: ScrollElementParams = parse(params)?;
    let node = node(page, p.node_id)?;
    let offset = Point::new(finite(p.x)?, finite(p.y)?);
    page.scroll_element_to(node, offset).ok_or_else(no_box)?;
    Ok(scroll_info(page, node))
}

/// The scroll state of an element: its offset, the size of its
/// scrollable overflow and of its scrollport (`null` without a box).
fn scroll_info(page: &mut Page, node: NodeId) -> Value {
    match page.element_scroll(node) {
        Some(s) => json!({
            "scroll": { "x": s.offset.x, "y": s.offset.y },
            "scrollWidth": s.scroll_size.width,
            "scrollHeight": s.scroll_size.height,
            "clientWidth": s.client_size.width,
            "clientHeight": s.client_size.height,
            "scrollable": s.scrollable,
        }),
        None => Value::Null,
    }
}

#[derive(Deserialize)]
struct WheelParams {
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
}

/// A mouse wheel event at a point in viewport coordinates.
fn wheel(page: &mut Page, params: Value) -> MethodResult {
    let p: WheelParams = parse(params)?;
    let scrolled = page.wheel(finite(p.x)?, finite(p.y)?, finite(p.dx)?, finite(p.dy)?);
    Ok(json!({ "scrolled": scrolled }))
}

#[derive(Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Button {
    #[default]
    Left,
    Middle,
    Right,
    Back,
    Forward,
}

impl From<Button> for MouseButton {
    fn from(b: Button) -> MouseButton {
        match b {
            Button::Left => MouseButton::Primary,
            Button::Middle => MouseButton::Middle,
            Button::Right => MouseButton::Secondary,
            Button::Back => MouseButton::Back,
            Button::Forward => MouseButton::Forward,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MouseParams {
    x: Option<f32>,
    y: Option<f32>,
    node_id: Option<usize>,
    #[serde(default)]
    button: Button,
    #[serde(default = "one")]
    click_count: u32,
    #[serde(default)]
    modifiers: Vec<String>,
}

fn one() -> u32 {
    1
}

impl MouseParams {
    /// The point in viewport coordinates: `x` and `y`, or the center of
    /// the node's box (scrolled into view first, if the viewport or a
    /// scroll container hides the center).
    fn point(&self, page: &mut Page) -> Result<Point, RpcError> {
        match (self.x, self.y, self.node_id) {
            (Some(x), Some(y), None) => Ok(Point::new(finite(x)?, finite(y)?)),
            (None, None, Some(id)) => {
                let node = node(page, id)?;
                match click_target(page, node) {
                    Some((point, true)) => Ok(point),
                    Some(_) => {
                        page.scroll_into_view(node);
                        click_target(page, node).map(|(p, _)| p).ok_or_else(no_box)
                    }
                    None => Err(no_box()),
                }
            }
            _ => Err(RpcError::invalid_params("give x and y, or nodeId")),
        }
    }
}

/// Where a click on `node` goes, in viewport coordinates, and whether the
/// center of its box is visible (inside the viewport and the scrollports
/// of its scroll containers). If the center is hidden but a part of the box
/// is visible, the point is the center of that part. `None` if the node has
/// no box.
fn click_target(page: &mut Page, node: NodeId) -> Option<(Point, bool)> {
    let rect = page.element_box(node)?;
    let scroll = page.scroll_position();
    let viewport = page.viewport();
    let view = Rect::new(scroll.x, scroll.y, viewport.width, viewport.height);
    let clip = page.scroll_clip(node);
    let visible = match clip {
        None => rect.intersection(&view),
        Some(clip) => clip
            .and_then(|c| c.intersection(&rect))
            .and_then(|r| r.intersection(&view)),
    };
    let center = Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    // The intersection excludes boxes without area: their center counts
    // if it is in the view and in the clip of the scroll containers (edges
    // included).
    let in_clip =
        |c: Rect| (c.x..=c.right()).contains(&center.x) && (c.y..=c.bottom()).contains(&center.y);
    let center_visible = match visible {
        Some(v) => v.contains(center),
        None => {
            (rect.width <= 0.0 || rect.height <= 0.0)
                && view.contains(center)
                && clip.is_none_or(|c| c.is_some_and(in_clip))
        }
    };
    let point = match visible {
        Some(v) if !center_visible => Point::new(v.x + v.width / 2.0, v.y + v.height / 2.0),
        _ => center,
    };
    Some((
        Point::new(point.x - scroll.x, point.y - scroll.y),
        center_visible,
    ))
}

fn no_box() -> RpcError {
    RpcError::failed("the node has no box")
}

fn modifiers(names: &[String]) -> Result<Modifiers, RpcError> {
    let mut m = Modifiers::default();
    for name in names {
        match name.as_str() {
            "Shift" => m.shift = true,
            "Control" | "Ctrl" => m.ctrl = true,
            "Alt" => m.alt = true,
            "Meta" => m.meta = true,
            other => {
                return Err(RpcError::invalid_params(format!(
                    "unknown modifier {other}"
                )));
            }
        }
    }
    Ok(m)
}

/// The modifiers of an input: those of its parameters and the modifier keys
/// that earlier `input.keyDown` calls left held (Playwright's keyboard keeps
/// them held too).
fn with_held(page: &Page, modifiers: Modifiers) -> Modifiers {
    let held = page.held_modifiers();
    Modifiers {
        shift: modifiers.shift || held.shift,
        ctrl: modifiers.ctrl || held.ctrl,
        alt: modifiers.alt || held.alt,
        meta: modifiers.meta || held.meta,
    }
}

/// The modifiers of the event of `key`: if `key` is Shift, Control, Alt or
/// Meta, its own flag is set on its press and clear on its release (Chromium:
/// `shiftKey` is true on the `keydown` of Shift and false on its `keyup`).
fn with_key_flag(key: &Key, modifiers: Modifiers, down: bool) -> Modifiers {
    let mut m = modifiers;
    match key {
        Key::Shift(_) => m.shift = down,
        Key::Control(_) => m.ctrl = down,
        Key::Alt(_) => m.alt = down,
        Key::Meta(_) => m.meta = down,
        _ => {}
    }
    m
}

#[derive(Deserialize)]
struct MotionParams {
    dx: f32,
    dy: f32,
}

/// `input.pointerMotion`: the relative motion of the mouse while the pointer
/// is locked (`Page::pointer_motion`).
fn pointer_motion(page: &mut Page, params: Value) -> MethodResult {
    let p: MotionParams = parse(params)?;
    let moved = page.pointer_motion(finite(p.dx)?, finite(p.dy)?);
    Ok(json!({ "changed": moved, "locked": page.pointer_lock_active() }))
}

/// Presses the named modifier keys (the left ones), in order, with their
/// events and the flags that Chromium gives them: each key's own flag is set
/// with those of the keys before it. Returns the keys.
fn press_modifiers(page: &mut Page, names: &[String]) -> Vec<Key> {
    let mut pressed = Vec::new();
    for name in names {
        let Some(key) = Key::from_dom(name).filter(Key::is_modifier) else {
            continue;
        };
        let flags = with_key_flag(&key, with_held(page, Modifiers::NONE), true);
        page.key_down_repeating(&key, flags, page.modifier_key_held(&key));
        pressed.push(key);
    }
    pressed
}

/// Releases the keys that [`press_modifiers`] pressed, in reverse order.
fn release_modifiers(page: &mut Page, pressed: &[Key]) {
    for key in pressed.iter().rev() {
        let flags = with_key_flag(key, with_held(page, Modifiers::NONE), false);
        page.key_up(key, flags);
    }
}

fn click(page: &mut Page, params: Value) -> MethodResult {
    let p: MouseParams = parse(params)?;
    let point = p.point(page)?;
    let explicit = modifiers(&p.modifiers)?;
    let pressed = press_modifiers(page, &p.modifiers);
    let modifiers = with_held(page, explicit);
    let button = MouseButton::from(p.button);
    for count in 1..=p.click_count.clamp(1, 3) {
        page.mouse_down(point.x, point.y, button, modifiers, count);
        page.mouse_up(point.x, point.y, button);
    }
    release_modifiers(page, &pressed);
    Ok(json!({}))
}

fn mouse_move(page: &mut Page, params: Value) -> MethodResult {
    let p: MouseParams = parse(params)?;
    let point = p.point(page)?;
    page.mouse_move(point.x, point.y);
    Ok(json!({}))
}

fn mouse_down(page: &mut Page, params: Value) -> MethodResult {
    let p: MouseParams = parse(params)?;
    let point = p.point(page)?;
    let modifiers = with_held(page, modifiers(&p.modifiers)?);
    page.mouse_down(
        point.x,
        point.y,
        p.button.into(),
        modifiers,
        p.click_count.max(1),
    );
    Ok(json!({}))
}

fn mouse_up(page: &mut Page, params: Value) -> MethodResult {
    let p: MouseParams = parse(params)?;
    let point = p.point(page)?;
    page.mouse_up(point.x, point.y, p.button.into());
    Ok(json!({}))
}

#[derive(Deserialize)]
struct KeyParams {
    key: String,
    #[serde(default)]
    modifiers: Vec<String>,
}

#[derive(Deserialize)]
struct TypeParams {
    text: String,
}

/// Types text into the focused text field or text area, as keyboard input
/// would: line breaks press Enter (a new line in a text area, implicit
/// submission in a text field) and tabs press Tab (the focus moves to the
/// next element). Typing stops when Enter starts a navigation (the rest
/// would go to the old document) or when the focus leaves editable
/// fields. With scripts the keys go to the focused element or the body
/// whatever it is, and typing goes on when the target stops being editable
/// (a page may listen to keys without a field; Playwright's
/// `keyboard.type` does the same). Without scripts a key can only edit, so
/// the call fails if no editable element has the focus.
fn type_text(page: &mut Page, params: Value) -> MethodResult {
    let p: TypeParams = parse(params)?;
    let scripted = page.has_script_runtime();
    if !scripted && !page.has_editable_focus() {
        return Err(RpcError::failed("no editable element is focused"));
    }
    let text = p.text.replace("\r\n", "\n").replace('\r', "\n");
    let mut rest = text.as_str();
    loop {
        let end = rest.find(['\n', '\t']).unwrap_or(rest.len());
        let (chunk, tail) = rest.split_at(end);
        type_chunk(page, chunk);
        let Some(separator) = tail.chars().next() else {
            break;
        };
        let key = if separator == '\n' {
            Key::Enter
        } else {
            Key::Tab
        };
        let held = page.held_modifiers();
        page.key_down(&key, held);
        page.key_up(&key, held);
        if page.load_state() == LoadState::LoadingDocument
            || (!scripted && !page.has_editable_focus())
        {
            break;
        }
        rest = &tail[separator.len_utf8()..];
    }
    Ok(json!({}))
}

/// Types a run of characters. With JavaScript off it is one insertion.
/// With scripts each character is a key press (`keydown`, `keypress`,
/// `beforeinput`, `input`, `keyup`), as Playwright's `keyboard.type` sends
/// it; a character that is not on the US keyboard layout is inserted as
/// text without key events, as Playwright does.
fn type_chunk(page: &mut Page, chunk: &str) {
    if !page.has_script_runtime() {
        page.insert_text(chunk);
        return;
    }
    for c in chunk.chars() {
        let key = Key::Character(c.to_string());
        if key.is_on_us_layout() {
            let held = page.held_modifiers();
            page.key_down(&key, held);
            page.key_up(&key, held);
        } else {
            // Without an editable element there is nothing to insert into.
            page.insert_text(&c.to_string());
        }
    }
}

#[derive(Deserialize)]
struct ImeParams {
    /// `set`, `commit` or `cancel`.
    step: String,
    #[serde(default)]
    text: String,
}

/// `input.ime`: a step of an input method or a dead key (`Page::compose`).
fn ime(page: &mut Page, params: Value) -> MethodResult {
    let p: ImeParams = parse(params)?;
    let step = match p.step.as_str() {
        "set" => CompositionStep::Update(p.text),
        "commit" => CompositionStep::Commit(p.text),
        "cancel" => CompositionStep::Cancel,
        other => {
            return Err(RpcError::invalid_params(format!(
                "step is \"set\", \"commit\" or \"cancel\", not {other:?}"
            )));
        }
    };
    Ok(json!({ "handled": page.compose(&step) }))
}

#[derive(Deserialize)]
struct ClipboardParams {
    #[serde(default)]
    text: String,
    #[serde(default)]
    html: Option<String>,
}

/// `clipboard.set`: the text and the markup that a paste reads (the page's
/// clipboard; headless runs have one in memory).
fn set_clipboard(page: &mut Page, params: Value) -> MethodResult {
    let p: ClipboardParams = parse(params)?;
    page.set_clipboard_contents(&ClipboardContents {
        text: p.text,
        html: p.html,
    });
    Ok(json!({}))
}

fn key(page: &mut Page, params: Value) -> MethodResult {
    let p: KeyParams = parse(params)?;
    let key = Key::from_dom(&p.key)
        .ok_or_else(|| RpcError::invalid_params(format!("unknown key {}", p.key)))?;
    let explicit = modifiers(&p.modifiers)?;
    // Playwright presses the modifiers of `Control+Shift+a` first and
    // releases them after the key, each with its events.
    let pressed = press_modifiers(page, &p.modifiers);
    let modifiers = with_held(page, explicit);
    let handled = page.key_down(&key, with_key_flag(&key, modifiers, true));
    page.key_up(&key, with_key_flag(&key, modifiers, false));
    release_modifiers(page, &pressed);
    Ok(json!({ "handled": handled }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrowserKeyParams {
    key: String,
    #[serde(default)]
    modifiers: Vec<String>,
    /// `press` (down and up), `down` or `up`.
    #[serde(default = "default_key_action")]
    action: String,
    /// True for a key that is held (the host's repeat).
    #[serde(default)]
    repeat: Option<bool>,
    /// Num Lock, for the keypad keys.
    #[serde(default = "default_num_lock")]
    num_lock: bool,
}

fn default_key_action() -> String {
    "press".to_owned()
}

fn default_num_lock() -> bool {
    true
}

/// The key of a name: a DOM `key` (as `input.key`), or a keypad key by its
/// `code` (`NumpadAdd`, `Numpad0`; with `num_lock`).
fn browser_key_of(name: &str, num_lock: bool) -> Option<Key> {
    let button = match name.strip_prefix("Numpad") {
        Some("Add") => KeypadButton::Add,
        Some("Subtract") => KeypadButton::Subtract,
        Some("Multiply") => KeypadButton::Multiply,
        Some("Divide") => KeypadButton::Divide,
        Some("Decimal") => KeypadButton::Decimal,
        Some("Enter") => KeypadButton::Enter,
        Some(digit) => match digit.parse::<u8>() {
            Ok(n) if n <= 9 && digit.len() == 1 => KeypadButton::Digit(n),
            _ => return None,
        },
        None => return Key::from_dom(name),
    };
    Some(Key::Keypad { button, num_lock })
}

/// `input.browserKey`: a key that the browser may use, as `input.key`,
/// `input.keyDown` and `input.keyUp` send it (`action` `press`, `down`,
/// `up`), with the browser's rules after the page: Ctrl with `=`, `+`, `-`
/// or `0` (and the keypad's keys) zooms unless the page cancels `keydown`
/// (ADR 0063 section 2). `key` is a DOM key value or a keypad `code`
/// (`NumpadAdd`, `Numpad0`; `numLock`, default true, decides the digits).
fn browser_key(page: &mut Page, params: Value) -> MethodResult {
    let p: BrowserKeyParams = parse(params)?;
    let key = browser_key_of(&p.key, p.num_lock)
        .ok_or_else(|| RpcError::invalid_params(format!("unknown key {}", p.key)))?;
    let explicit = modifiers(&p.modifiers)?;
    let pressed = if p.action == "press" {
        press_modifiers(page, &p.modifiers)
    } else {
        Vec::new()
    };
    let modifiers = with_held(page, explicit);
    let handled = match p.action.as_str() {
        "press" => {
            let handled = page.browser_key_down(&key, with_key_flag(&key, modifiers, true), false);
            page.key_up(&key, with_key_flag(&key, modifiers, false));
            handled
        }
        "down" => {
            let repeat = p.repeat.unwrap_or_else(|| page.modifier_key_held(&key));
            page.browser_key_down(&key, with_key_flag(&key, modifiers, true), repeat)
        }
        "up" => {
            page.key_up(&key, with_key_flag(&key, modifiers, false));
            false
        }
        other => {
            return Err(RpcError::invalid_params(format!(
                "action is \"press\", \"down\" or \"up\", not {other:?}"
            )));
        }
    };
    release_modifiers(page, &pressed);
    Ok(json!({ "handled": handled, "zoom": page.zoom() }))
}

#[derive(Deserialize)]
struct ZoomWheelParams {
    x: f32,
    y: f32,
    /// The turn in notches: negative is up (zooms in), 1 is one notch.
    notches: f32,
}

/// `input.zoomWheel`: a Ctrl + wheel turn at the point (`x`, `y`) of the
/// viewport; the page gets the `wheel` event first, and the zoom changes
/// unless a listener cancels it (ADR 0063 section 2). Hold Control with
/// `input.keyDown` for the keyboard events of the key.
fn zoom_wheel(page: &mut Page, params: Value) -> MethodResult {
    let p: ZoomWheelParams = parse(params)?;
    let delta = finite(p.notches)? * WHEEL_NOTCH;
    let handled = page.zoom_wheel(finite(p.x)?, finite(p.y)?, delta);
    Ok(json!({ "handled": handled, "zoom": page.zoom() }))
}

/// `input.keyDown` and `input.keyUp`: only the press or only the release
/// of a key (Playwright's `keyboard.down` and `keyboard.up`), so that a
/// key can stay held while the page runs (a game that steers while a key is
/// down).
fn key_hold(page: &mut Page, params: Value, down: bool) -> MethodResult {
    let p: KeyParams = parse(params)?;
    let key = Key::from_dom(&p.key)
        .ok_or_else(|| RpcError::invalid_params(format!("unknown key {}", p.key)))?;
    let modifiers = with_held(page, modifiers(&p.modifiers)?);
    if down {
        // A modifier key that is held already repeats, as Playwright's does
        // (measured: `repeat` is true on the second `keydown` of Shift, and
        // false on the `keydown` of the other Shift key).
        let repeat = page.modifier_key_held(&key);
        let modifiers = with_key_flag(&key, modifiers, true);
        Ok(json!({ "handled": page.key_down_repeating(&key, modifiers, repeat) }))
    } else {
        // Releasing a key releases its modifier, as Playwright does, also
        // when the other key of the pair is still down.
        let modifiers = with_key_flag(&key, modifiers, false);
        page.key_up(&key, modifiers);
        Ok(json!({}))
    }
}
