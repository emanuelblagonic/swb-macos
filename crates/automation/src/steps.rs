//! Input steps for tools: `swb --headless --steps=JSON` runs a list of
//! steps through the same `input.*` methods that the protocol offers
//! (`docs/testing.md`, "Probe Chromium behaviour"). The probe tool sends
//! the same steps to Chromium through Playwright's mouse and keyboard and
//! compares the events that the page saw.
//!
//! A step is an object with one key (and `modifiers` for the point steps):
//! `click`, `dblclick`, `tripleclick`, `rightclick`, `middleclick` and `hover` take a CSS
//! selector (the center of the first match; see [`split_selector`] for the
//! Playwright forms `:visible` and `>> nth=N`) or `[x, y]`; `mousedown` and
//! `mouseup` take a button name at the pointer position; `type` takes
//! text; `ime` a step of an input method (`set:TEXT`, `commit:TEXT`, `cancel`;
//! the option `repeat` repeats it, with `{n}` in the text for the number of the
//! repetition, in swb only); `key` a key name with modifiers (`Shift+Tab`); `keydown` and
//! `keyup` the press and the release alone of a key (a held key); `wheel` takes
//! `[dx, dy]` at the pointer position; `lockmove` takes `[dx, dy]`, the relative
//! motion of a locked pointer; `wait` takes milliseconds of page
//! time; `focus` takes a selector (the forms of the pointer steps); `eval`
//! takes an expression; `record` takes an expression and prints its answer
//! line to standard output, as `--eval` does; `screenshot` takes a file
//! name and writes a PNG of the viewport (and logs `screenshot FILE` at
//! level `info`, so that a log shows which messages came before it);
//! `viewport` takes `[width, height]`
//! (`page.setViewport`); `colorScheme` takes `"light"` or `"dark"`
//! (`prefers-color-scheme`); `back` and `forward` take `true`
//! (`page.back`, `page.forward`: the history of the tab). The window steps of the
//! probe tool's zoom cases (`docs/testing.md`, "Probe page zoom") send the
//! browser's own input through `input.browserKey` and `input.zoomWheel`: `xkey`,
//! `xkeydown` and `xkeyup` take X key names joined by `+` (`ctrl+equal`,
//! `ctrl+shift+equal`, `KP_Add`; see [`x_key`]), `xwheel` takes the notches
//! (negative is up) with `at`, the point of the page in CSS px at 100 %, and
//! `modifiers` (`ctrl`), `xnumlock` takes `true` or `false` (Num Lock), `goto`
//! takes a URL and `reload` takes `true`; `settle` (page milliseconds, at most
//! [`MAX_SETTLE_MS`]) and `interval_ms` are accepted as the tool has them. A point step may
//! have `frame`, the path of a frame (`#a >> #b`: CSS selectors of `iframe`
//! elements from the top-level document, see [`resolve_frame`]): its
//! selector is looked up in that frame, and a point `[x, y]` is in the
//! frame's viewport.

use std::io::Write;
use std::time::Duration;

use serde_json::{Value, json};
use swb_dom::NodeId;
use swb_engine::{Evaluation, FrameId, JsonForm, Page, Url};

use crate::methods::{Outcome, execute};

/// How long the due tasks after a step may run, in real time ([`run_steps`]).
const STEP_PATIENCE: Duration = Duration::from_secs(5);

/// How long an `eval` step waits for its promise at least, in real time: the limit of
/// `Page::evaluate`.
const EVAL_TIME: Duration = Duration::from_secs(30);

/// Runs the steps in order. Returns the first error with its step number.
/// The tasks that are due run after each step, as they do in Chromium while
/// Playwright waits for its next call (a `javascript:` URL of a link, a
/// `setTimeout(0)` of a listener).
pub fn run_steps(page: &mut Page, steps: &[Value]) -> Result<(), String> {
    run_steps_within(page, steps, STEP_PATIENCE)
}

/// [`run_steps`], where the due tasks after a step may run for `patience` of real time (and a
/// `wait` step for that much more than its own time, and the promise of an `eval` step for
/// `patience` when that is more than 30 s). A test of a slow page gives more than the default, so
/// that a busy machine does not end a step early.
pub fn run_steps_within(
    page: &mut Page,
    steps: &[Value],
    patience: Duration,
) -> Result<(), String> {
    run_steps_in(page, steps, patience, &mut Steps::default())
}

/// [`run_steps`] that returns the answer lines of the `record` steps instead of
/// printing them (for a test).
pub fn run_steps_recording(page: &mut Page, steps: &[Value]) -> Result<Vec<String>, String> {
    let mut state = Steps {
        records: Some(Vec::new()),
        ..Steps::default()
    };
    run_steps_in(page, steps, STEP_PATIENCE, &mut state)?;
    Ok(state.records.unwrap_or_default())
}

/// What the steps of one list keep between them.
#[derive(Default)]
struct Steps {
    /// Num Lock (the `xnumlock` step; off at the start, as on the probe
    /// tool's display).
    num_lock: bool,
    /// The answer lines of the `record` steps, if they are collected.
    records: Option<Vec<String>>,
}

fn run_steps_in(
    page: &mut Page,
    steps: &[Value],
    patience: Duration,
    state: &mut Steps,
) -> Result<(), String> {
    for (number, step) in steps.iter().enumerate() {
        run_step(page, step, patience, state)
            .map_err(|error| format!("step {}: {error}", number + 1))?;
        page.run_event_loop(Duration::from_micros(1), patience);
    }
    Ok(())
}

/// Calls a method and returns its result.
fn call(page: &mut Page, method: &str, params: Value) -> Result<Value, String> {
    match execute(page, method, params) {
        Outcome::Done(Ok(value)) => Ok(value),
        Outcome::Done(Err(error)) => Err(format!("{method}: {}", error.message)),
        Outcome::Wait(..) | Outcome::Close => Err(format!("{method}: not a step")),
    }
}

/// The frame of a frame path: CSS selectors of `iframe` elements, joined by
/// ` >> `, from the top-level document (Playwright's form of
/// `frame_locator`). The first element that a selector matches must be an
/// `iframe` that has a frame.
pub fn resolve_frame(page: &mut Page, path: &str) -> Result<FrameId, String> {
    let mut frame = FrameId::TOP;
    for selector in path.split(">>").map(str::trim) {
        if selector.is_empty() {
            return Err(format!("the frame path {path:?} has an empty selector"));
        }
        let found = page
            .with_frame(frame, |p| {
                let first = p.query_selector_all(selector).map(|n| n.first().copied());
                let is_iframe = |n| {
                    p.document()
                        .is_some_and(|d| d.is_html_element(n, &swb_dom::local_name!("iframe")))
                };
                first.map(|n| n.map(|n| (n, is_iframe(n))))
            })
            .ok_or_else(|| format!("no frame for {selector:?} in {path:?}"))?;
        let node = match found {
            None => return Err(format!("{selector:?} is not a valid selector")),
            Some(None) => return Err(format!("no iframe matches {selector:?} in {path:?}")),
            Some(Some((_, false))) => {
                return Err(format!("the first match of {selector:?} is not an iframe"));
            }
            Some(Some((node, true))) => node,
        };
        frame = page
            .frame_of(frame, node)
            .ok_or_else(|| format!("the iframe {selector:?} of {path:?} has no frame"))?;
    }
    Ok(frame)
}

/// Which match of a selector a step takes.
#[derive(Debug, PartialEq, Clone, Copy)]
enum Nth {
    /// The N-th match, counted from 0 (`>> nth=N`).
    First(usize),
    /// The last match (`>> nth=-1`).
    Last,
}

/// A step selector split into its parts: the CSS selector, whether
/// Playwright's `:visible` ended it, and the match of `>> nth=N`.
#[derive(Debug, PartialEq)]
struct SelectorForm<'a> {
    css: &'a str,
    visible: bool,
    nth: Option<Nth>,
}

/// The byte position of the last `needle` in `text` outside quoted strings
/// (`'..'` and `".."`, with a backslash escape).
fn rfind_unquoted(text: &str, needle: &str) -> Option<usize> {
    let mut found = None;
    let mut quote = None;
    let mut escaped = false;
    for (at, ch) in text.char_indices() {
        match quote {
            Some(open) => {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == open {
                    quote = None;
                }
            }
            None if ch == '\'' || ch == '"' => quote = Some(ch),
            None if text[at..].starts_with(needle) => found = Some(at),
            None => {}
        }
    }
    found
}

/// The error for a selector form that the steps do not take.
fn unsupported(selector: &str, form: &str) -> String {
    format!(
        "the selector {selector:?} uses {form}, which is not supported (a step takes a CSS \
         selector, a trailing `:visible` and a trailing `>> nth=N` or `>> nth=-1`)"
    )
}

/// Splits `S`, `S:visible`, `S >> nth=N` and `S:visible >> nth=N`
/// (Playwright's selector engines: `:visible` keeps the elements with a
/// non-empty bounding box and `visibility` other than `hidden`; `nth=N`
/// picks the N-th match, counted from 0, of what comes before it, and
/// `nth=-1` the last). Other uses of `>>` and `:visible` (a chain, a
/// `:visible` inside the selector) are an error, not a CSS selector.
fn split_selector(selector: &str) -> Result<SelectorForm<'_>, String> {
    let mut css = selector.trim();
    let mut nth = None;
    if let Some(at) = rfind_unquoted(css, ">>")
        && let Some(n) = css[at + 2..].trim().strip_prefix("nth=")
    {
        nth = Some(match n {
            "-1" => Nth::Last,
            _ => Nth::First(
                n.parse()
                    .ok()
                    .filter(|_| n.bytes().all(|b| b.is_ascii_digit()))
                    .ok_or_else(|| unsupported(selector, &format!("`nth={n}`")))?,
            ),
        });
        css = css[..at].trim_end();
    }
    let visible = css.strip_suffix(":visible");
    let css = visible.unwrap_or(css);
    if rfind_unquoted(css, ">>").is_some() {
        return Err(unsupported(selector, "`>>` (a chain of selector engines)"));
    }
    if rfind_unquoted(css, ":visible").is_some() {
        return Err(unsupported(selector, "`:visible` before the end"));
    }
    Ok(SelectorForm {
        css,
        visible: visible.is_some(),
        nth,
    })
}

/// The match that a step selector names: its position among all matches of
/// the CSS part (in document order) and its node index (`None` if
/// nothing matches). The plain selector takes the first match; the
/// `:visible` and `>> nth=N` forms pick as Playwright does (`nth` counts
/// the visible matches if `:visible` is there).
fn find(
    page: &mut Page,
    selector: &str,
    frame: Option<u64>,
) -> Result<Option<(usize, u64)>, String> {
    let form = split_selector(selector)?;
    let mut query = json!({ "selector": form.css });
    if let Some(id) = frame {
        query["frameId"] = json!(id);
    }
    let found = call(page, "dom.querySelectorAll", query)?;
    let ids = found
        .get("nodeIds")
        .and_then(Value::as_array)
        .map(|ids| ids.iter().filter_map(Value::as_u64))
        .into_iter()
        .flatten()
        .enumerate()
        .collect::<Vec<_>>();
    let frame_id = frame.map_or(FrameId::TOP, FrameId::from_u64);
    let matches: Vec<(usize, u64)> = ids
        .into_iter()
        .filter(|&(_, id)| {
            !form.visible || {
                let node = u32::try_from(id).ok().and_then(NodeId::from_bits);
                node.and_then(|n| page.with_frame(frame_id, |p| p.is_visible(n)))
                    .unwrap_or(false)
            }
        })
        .collect();
    Ok(match form.nth {
        None => matches.first().copied(),
        Some(Nth::First(n)) => matches.get(n).copied(),
        Some(Nth::Last) => matches.last().copied(),
    })
}

/// The parameters that name a point: `[x, y]`, or the first match of a
/// selector as a node; in the frame of `frame` (a frame path) if given.
fn target(page: &mut Page, argument: &Value, frame: Option<&str>) -> Result<Value, String> {
    let frame_id = match frame {
        Some(path) => Some(resolve_frame(page, path)?.to_u64()),
        None => None,
    };
    let mut params = if let Some([x, y]) = argument.as_array().map(Vec::as_slice) {
        json!({ "x": x, "y": y })
    } else {
        let selector = argument.as_str().ok_or("a selector or [x, y]")?;
        match find(page, selector, frame_id)? {
            Some((_, id)) => json!({ "nodeId": id }),
            None => return Err(format!("no element matches {selector}")),
        }
    };
    if let Some(id) = frame_id {
        params["frameId"] = json!(id);
    }
    Ok(params)
}

/// A point step with `modifiers`: as Playwright's runner does, the modifier
/// keys go down (with their events) before the pointer moves and up after the
/// click, so that the page sees `keydown` of Shift, then the moves and the
/// click with `shiftKey`, then `keyup`.
fn modified_point_step(
    page: &mut Page,
    kind: &str,
    params: Value,
    modifiers: &Value,
) -> Result<(), String> {
    let names: Vec<&str> = modifiers
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    for name in &names {
        call(page, "input.keyDown", json!({ "key": name }))?;
    }
    let result = point_step(page, kind, params);
    for name in names.iter().rev() {
        call(page, "input.keyUp", json!({ "key": name }))?;
    }
    result
}

/// A step with a point (`params` names it): the pointer moves there, and
/// the kind of step then clicks or not.
fn point_step(page: &mut Page, kind: &str, mut params: Value) -> Result<(), String> {
    // Playwright moves the pointer to the point first, also when it is
    // there.
    call(page, "input.mouseMove", params.clone())?;
    if kind != "hover" {
        params["button"] = json!(match kind {
            "rightclick" => "right",
            "middleclick" => "middle",
            _ => "left",
        });
        params["clickCount"] = json!(match kind {
            "dblclick" => 2,
            "tripleclick" => 3,
            _ => 1,
        });
        call(page, "input.click", params)?;
    }
    Ok(())
}

/// The keys of a step that are options of its kind, not its kind.
const STEP_OPTIONS: [&str; 6] = [
    "modifiers",
    "frame",
    "at",
    "settle",
    "interval_ms",
    "repeat",
];

fn run_step(
    page: &mut Page,
    step: &Value,
    patience: Duration,
    state: &mut Steps,
) -> Result<(), String> {
    let object = step.as_object().ok_or("a step is an object")?;
    let modifiers = object
        .get("modifiers")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let (kind, argument) = object
        .iter()
        .find(|(key, _)| !STEP_OPTIONS.contains(&key.as_str()))
        .ok_or("a step needs a kind")?;
    let frame = match object.get("frame") {
        Some(path) => Some(path.as_str().ok_or("frame is a frame path (a string)")?),
        None => None,
    };
    if frame.is_some()
        && !matches!(
            kind.as_str(),
            "click" | "dblclick" | "tripleclick" | "rightclick" | "middleclick" | "hover"
        )
    {
        return Err(format!("the step {kind} does not take a frame"));
    }
    if object.contains_key("repeat") && kind != "ime" {
        return Err(format!("the step {kind} does not take repeat"));
    }
    match kind.as_str() {
        "click" | "dblclick" | "tripleclick" | "rightclick" | "middleclick" | "hover" => {
            let params = target(page, argument, frame)?;
            modified_point_step(page, kind, params, &modifiers)?;
        }
        "mousedown" | "mouseup" => mouse_button_step(page, kind, argument)?,
        "type" => type_text(page, argument, patience)?,
        "ime" => {
            // `repeat` (swb only, for the hostile cases): the step N times,
            // with `{n}` in the text replaced by the number of the repetition.
            let times = object.get("repeat").and_then(Value::as_u64).unwrap_or(1);
            for n in 0..times.min(MAX_REPEAT) {
                match argument.as_str() {
                    Some(text) if times > 1 => {
                        ime_step(page, &Value::from(text.replace("{n}", &n.to_string())))?;
                    }
                    _ => ime_step(page, argument)?,
                }
            }
        }
        "key" => key_step(page, argument)?,
        "keydown" | "keyup" => key_hold_step(page, kind, argument)?,
        "wheel" => wheel_step(page, argument)?,
        "lockmove" => lockmove_step(page, argument)?,
        "wait" => wait_step(page, argument, patience)?,
        "focus" => {
            let selector = argument.as_str().ok_or("focus needs a selector")?;
            focus(page, selector)?;
        }
        "eval" => {
            let source = argument.as_str().ok_or("eval needs an expression")?;
            // A promise gets the 30 s of `Page::evaluate`, or the caller's patience when that is
            // longer: the frames of a WebGL page on a slow software renderer (Apple's draws
            // about one frame of the voxel game a second, ADR 0179) take more.
            let time = patience.max(EVAL_TIME);
            let value = page.evaluate_with_timeout(source, JsonForm::Strict, time);
            if let Some(Evaluation::Error(error)) = value {
                log::warn!("the step eval {source}: {error}");
            }
        }
        "record" => {
            let source = argument.as_str().ok_or("record needs an expression")?;
            record(page, source, state)?;
        }
        "xkey" | "xkeydown" | "xkeyup" => {
            x_key_step(page, kind, argument, object, state, patience)?;
        }
        "xwheel" => x_wheel_step(page, argument, object, patience)?,
        "xnumlock" => num_lock_step(page, argument, state)?,
        "goto" => goto_step(page, argument)?,
        "reload" => {
            call(page, "page.reload", Value::Null)?;
            page.wait_until_loaded(RELOAD_PATIENCE);
        }
        "screenshot" => screenshot(page, argument)?,
        "viewport" => viewport_step(page, argument)?,
        "colorScheme" => match argument.as_str() {
            Some("dark") => page.set_color_scheme(true),
            Some("light") => page.set_color_scheme(false),
            _ => return Err("colorScheme needs \"light\" or \"dark\"".to_owned()),
        },
        // swb has no `prefers-reduced-motion` setting: it always says
        // `no-preference`. The scrolls are the same under `reduce` (measured in
        // Chromium 148, ADR 0077), so the step only checks its argument.
        "reducedMotion" => match argument.as_str() {
            Some("reduce" | "no-preference") => {}
            _ => return Err("reducedMotion needs \"reduce\" or \"no-preference\"".to_owned()),
        },
        "back" | "forward" => history_step(page, kind, argument)?,
        other => return Err(format!("unknown step {other}")),
    }
    Ok(())
}

/// The `mousedown` and `mouseup` steps: a button press or release at the
/// pointer.
fn mouse_button_step(page: &mut Page, kind: &str, button: &Value) -> Result<(), String> {
    let at = page.pointer_position().unwrap_or_default();
    let params = json!({ "x": at.x, "y": at.y, "button": button });
    let method = if kind == "mousedown" {
        "input.mouseDown"
    } else {
        "input.mouseUp"
    };
    call(page, method, params)?;
    Ok(())
}

/// The `type` step: types the text.
fn type_text(page: &mut Page, argument: &Value, patience: Duration) -> Result<(), String> {
    let text = argument.as_str().ok_or("type needs text")?;
    // One character at a time, with the due tasks between: Playwright
    // awaits each key, so a task queued by one character (a
    // `selectionchange`) runs before the next.
    for ch in text.chars() {
        call(page, "input.type", json!({ "text": ch.to_string() }))?;
        page.run_event_loop(Duration::from_micros(1), patience);
    }
    Ok(())
}

/// The most that the option `repeat` of the `ime` step repeats it.
const MAX_REPEAT: u64 = 1_000_000;

/// The `ime` step: a step of an input method (M27 step 6): `set:TEXT` shows
/// the composition text, `commit:TEXT` ends the composition with the text,
/// `cancel` ends it without text.
fn ime_step(page: &mut Page, argument: &Value) -> Result<(), String> {
    let spec = argument
        .as_str()
        .ok_or("ime needs set:TEXT, commit:TEXT or cancel")?;
    let (verb, text) = spec.split_once(':').unwrap_or((spec, ""));
    if !matches!(verb, "set" | "commit" | "cancel") {
        return Err("ime needs set:TEXT, commit:TEXT or cancel".to_owned());
    }
    call(page, "input.ime", json!({ "step": verb, "text": text }))?;
    Ok(())
}

/// The `key` step: presses a key, with modifiers as in `Control+a`.
fn key_step(page: &mut Page, argument: &Value) -> Result<(), String> {
    let spec = argument.as_str().ok_or("key needs a key name")?;
    let (modifiers, key) = split_key(spec);
    call(
        page,
        "input.key",
        json!({ "key": key, "modifiers": modifiers }),
    )?;
    Ok(())
}

/// The `keydown` and `keyup` steps: only the press or only the release of a
/// key (the key stays held between the steps).
fn key_hold_step(page: &mut Page, kind: &str, argument: &Value) -> Result<(), String> {
    let spec = argument
        .as_str()
        .ok_or("keydown and keyup need a key name")?;
    let (modifiers, key) = split_key(spec);
    let method = if kind == "keydown" {
        "input.keyDown"
    } else {
        "input.keyUp"
    };
    call(page, method, json!({ "key": key, "modifiers": modifiers }))?;
    Ok(())
}

/// The `wheel` step: a wheel event at the pointer.
fn wheel_step(page: &mut Page, argument: &Value) -> Result<(), String> {
    let delta = argument.as_array().ok_or("wheel needs [dx, dy]")?;
    let at = page.pointer_position().unwrap_or_default();
    let params = json!({ "x": at.x, "y": at.y, "dx": delta.first(), "dy": delta.get(1) });
    call(page, "input.wheel", params)?;
    Ok(())
}

/// The `lockmove` step: the relative motion `[dx, dy]` of the mouse while
/// the pointer is locked (`input.pointerMotion`).
fn lockmove_step(page: &mut Page, argument: &Value) -> Result<(), String> {
    let delta = argument.as_array().ok_or("lockmove needs [dx, dy]")?;
    let params = json!({ "dx": delta.first(), "dy": delta.get(1) });
    call(page, "input.pointerMotion", params)?;
    Ok(())
}

/// The `wait` step: runs the event loop for the given milliseconds.
fn wait_step(page: &mut Page, argument: &Value, patience: Duration) -> Result<(), String> {
    let ms = argument.as_u64().ok_or("wait needs milliseconds")?;
    let time = Duration::from_millis(ms);
    page.run_event_loop(time, time.saturating_add(patience));
    Ok(())
}

/// The `viewport` step: sets the viewport size.
fn viewport_step(page: &mut Page, argument: &Value) -> Result<(), String> {
    let size = argument
        .as_array()
        .ok_or("viewport needs [width, height]")?;
    let params = json!({ "width": size.first(), "height": size.get(1) });
    call(page, "page.setViewport", params)?;
    Ok(())
}

/// The `focus` step: calls `focus()` on the element that the selector names
/// (the forms of the pointer steps).
fn focus(page: &mut Page, selector: &str) -> Result<(), String> {
    let css = split_selector(selector)?.css;
    let Some((position, _)) = find(page, selector, None)? else {
        return Err(format!("no element matches {selector}"));
    };
    let source = format!(
        "document.querySelectorAll({})[{position}].focus()",
        Value::String(css.to_owned())
    );
    // The step's own script: it gives the page no user activation.
    page.evaluate_internal(&source, JsonForm::Strict);
    Ok(())
}

/// The `screenshot` step: writes the viewport as a PNG file.
fn screenshot(page: &mut Page, argument: &Value) -> Result<(), String> {
    let path = argument.as_str().ok_or("screenshot needs a file name")?;
    let pixmap = page
        .screenshot(false)
        .map_err(|e| format!("screenshot: {e}"))?;
    pixmap
        .save_png(path)
        .map_err(|e| format!("screenshot: cannot write {path}: {e}"))?;
    log::info!("screenshot {path}");
    Ok(())
}

/// How long a `record` step waits for the promise that its expression
/// returns.
const RECORD_TIMEOUT: Duration = Duration::from_secs(5);

/// The `record` step: evaluates `source` as `--eval` does and prints its
/// answer line (`{"value": V}` or `{"error": "..."}`, see [`answer_line`])
/// to standard output, so that a tool can read the state of the page
/// between steps.
fn record(page: &mut Page, source: &str, state: &mut Steps) -> Result<(), String> {
    let evaluation = page.evaluate_with_timeout(source, JsonForm::Probe, RECORD_TIMEOUT);
    let line = answer_line(evaluation);
    if let Some(records) = &mut state.records {
        records.push(line);
        return Ok(());
    }
    let mut out = std::io::stdout().lock();
    writeln!(out, "{line}").map_err(|e| format!("record: {e}"))?;
    out.flush().map_err(|e| format!("record: {e}"))
}

/// The line of one answer of `--eval` or of a `record` step (docs/testing.md,
/// "The `--eval` contract"): `{"value": V}` with V in the probe's JSON form
/// (`NaN`, `Infinity`, `-0.0` allowed), or `{"error": "Name: message"}`.
/// `None` is a page without scripts.
pub fn answer_line(evaluation: Option<Evaluation>) -> String {
    match evaluation {
        Some(Evaluation::Value(text)) => format!("{{\"value\": {text}}}"),
        Some(Evaluation::Error(message)) => {
            format!("{{\"error\": {}}}", Value::String(message))
        }
        None => "{\"error\": \"JavaScript is off (use --js)\"}".to_owned(),
    }
}

/// The `back` and `forward` steps: the argument is `true`.
fn history_step(page: &mut Page, kind: &str, argument: &Value) -> Result<(), String> {
    if argument != &json!(true) {
        return Err(format!("{kind} needs true"));
    }
    let method = if kind == "back" {
        "page.back"
    } else {
        "page.forward"
    };
    call(page, method, Value::Null).map(drop)
}

/// The most page time that a `settle` option makes a step wait: the
/// probe tool waits for Chromium's browser process to do its work (200 ms by
/// default); swb needs a rendering update, which one frame (16 ms) gives.
const MAX_SETTLE_MS: u64 = 50;

/// How long a `goto` or `reload` step waits for the page to load.
const RELOAD_PATIENCE: Duration = Duration::from_secs(30);

/// Waits the `settle` time of a window step (`MAX_SETTLE_MS` at most; 200
/// ms without the option), so that a rendering update runs.
fn settle(page: &mut Page, object: &serde_json::Map<String, Value>, patience: Duration) {
    let ms = object
        .get("settle")
        .and_then(Value::as_u64)
        .unwrap_or(200)
        .min(MAX_SETTLE_MS);
    let time = Duration::from_millis(ms);
    page.run_event_loop(time, time.saturating_add(patience));
}

/// The modifiers (DOM names) and the key (a DOM `key` or a keypad `code`)
/// of an X key chord such as `ctrl+shift+equal` or `KP_Add`. X names stand
/// for key codes, not characters: `equal` and `plus` are the key `=` (`+`
/// with Shift), `minus` is `-`, and the keypad's keys have their own codes
/// (`KP_Insert` is `KP_0`: Num Lock decides what the page sees).
///
/// Names: `ctrl`, `shift`, `alt` and `meta` before the key; for the key,
/// `equal`, `plus`, `minus`, `KP_Add`, `KP_Subtract`, `KP_Multiply`,
/// `KP_Divide`, `KP_Decimal`, `KP_Enter`, `KP_0` to `KP_9` and the names of
/// the keypad's keys with Num Lock off (`KP_Insert`, `KP_End`, `KP_Down`,
/// `KP_Next`, `KP_Left`, `KP_Begin`, `KP_Right`, `KP_Home`, `KP_Up`,
/// `KP_Prior`, `KP_Delete`), or a DOM key value (`a`, `0`, `Tab`).
fn x_key(spec: &str) -> Result<(Vec<&'static str>, String), String> {
    let mut modifiers = Vec::new();
    let mut key = None;
    for part in spec.split('+').filter(|p| !p.is_empty()) {
        match x_modifier(part) {
            Some(modifier) => modifiers.push(modifier),
            None if key.is_none() => key = Some(part),
            None => return Err(format!("the key chord {spec:?} has two keys")),
        }
    }
    let name = key.ok_or_else(|| format!("the key chord {spec:?} has no key"))?;
    let shifted = modifiers.contains(&"Shift");
    let pick =
        |plain: &str, with_shift: &str| (if shifted { with_shift } else { plain }).to_owned();
    let key = match name {
        "equal" | "plus" => pick("=", "+"),
        "minus" => pick("-", "_"),
        "0" => pick("0", ")"),
        "KP_Add" => "NumpadAdd".to_owned(),
        "KP_Subtract" => "NumpadSubtract".to_owned(),
        "KP_Multiply" => "NumpadMultiply".to_owned(),
        "KP_Divide" => "NumpadDivide".to_owned(),
        "KP_Decimal" | "KP_Delete" => "NumpadDecimal".to_owned(),
        "KP_Enter" => "NumpadEnter".to_owned(),
        "KP_Insert" => "Numpad0".to_owned(),
        "KP_End" => "Numpad1".to_owned(),
        "KP_Down" => "Numpad2".to_owned(),
        "KP_Next" => "Numpad3".to_owned(),
        "KP_Left" => "Numpad4".to_owned(),
        "KP_Begin" => "Numpad5".to_owned(),
        "KP_Right" => "Numpad6".to_owned(),
        "KP_Home" => "Numpad7".to_owned(),
        "KP_Up" => "Numpad8".to_owned(),
        "KP_Prior" => "Numpad9".to_owned(),
        other => match other.strip_prefix("KP_") {
            Some(digit) if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() => {
                format!("Numpad{digit}")
            }
            _ => other.to_owned(),
        },
    };
    Ok((modifiers, key))
}

/// The DOM key of a modifier name of the probe tool (`ctrl`, `shift`, `alt`,
/// `meta`).
fn x_modifier(name: &str) -> Option<&'static str> {
    match name {
        "ctrl" => Some("Control"),
        "shift" => Some("Shift"),
        "alt" => Some("Alt"),
        "meta" => Some("Meta"),
        _ => None,
    }
}

/// The most notches of one `xwheel` step (each is a call and a turn of the
/// event loop).
const MAX_X_WHEEL_NOTCHES: u64 = 100;

/// The `xkey`, `xkeydown` and `xkeyup` steps.
fn x_key_step(
    page: &mut Page,
    kind: &str,
    argument: &Value,
    object: &serde_json::Map<String, Value>,
    state: &Steps,
    patience: Duration,
) -> Result<(), String> {
    let spec = argument.as_str().ok_or("a key step needs a key chord")?;
    let (modifiers, key) = x_key(spec)?;
    let action = match kind {
        "xkey" => "press",
        "xkeydown" => "down",
        _ => "up",
    };
    // `down` and `up` leave the modifiers to the chord's own keys: the
    // chord `ctrl+equal` of `xkeydown` presses Control, then the key.
    if action == "down" {
        for name in &modifiers {
            call(page, "input.keyDown", json!({ "key": name }))?;
        }
    }
    let params = json!({
        "key": key,
        "modifiers": if action == "press" { json!(modifiers) } else { json!([]) },
        "action": action,
        "numLock": state.num_lock,
    });
    let result = call(page, "input.browserKey", params);
    if action == "up" {
        for name in modifiers.iter().rev() {
            call(page, "input.keyUp", json!({ "key": name }))?;
        }
    }
    result?;
    settle(page, object, patience);
    Ok(())
}

/// The `xwheel` step: `argument` notches (negative is up) at the point `at` of
/// the page (CSS px at 100 %), with the `modifiers` held (names as the probe
/// tool has them: `ctrl`). The pointer stays where it is on the screen when
/// the zoom changes, so its point in CSS px changes with it.
fn x_wheel_step(
    page: &mut Page,
    argument: &Value,
    object: &serde_json::Map<String, Value>,
    patience: Duration,
) -> Result<(), String> {
    let notches = argument
        .as_i64()
        .filter(|n| n.unsigned_abs() <= MAX_X_WHEEL_NOTCHES)
        .ok_or("xwheel needs a number of notches, at most 100 either way")?;
    let at = object
        .get("at")
        .and_then(Value::as_array)
        .filter(|a| a.len() == 2)
        .ok_or("xwheel needs at, [x, y]")?;
    let (x, y) = (
        at[0].as_f64().ok_or("at is [x, y]")?,
        at[1].as_f64().ok_or("at is [x, y]")?,
    );
    let names: Vec<&str> = object
        .get("modifiers")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let dom_names = names
        .iter()
        .map(|name| x_modifier(name).ok_or(format!("xwheel: unknown modifier {name:?}")))
        .collect::<Result<Vec<&str>, String>>()?;
    for name in &dom_names {
        call(page, "input.keyDown", json!({ "key": name }))?;
    }
    let ctrl = dom_names.contains(&"Control");
    let mut result = Ok(());
    for _ in 0..notches.unsigned_abs() {
        // The screen position is fixed: the zoom of now gives the CSS point.
        let zoom = page.shown_zoom();
        let (px, py) = (x / zoom, y / zoom);
        let step = if ctrl {
            let params = json!({ "x": px, "y": py, "notches": notches.signum() });
            call(page, "input.zoomWheel", params).map(drop)
        } else {
            let params = json!({ "x": px, "y": py, "dx": 0, "dy": 120 * notches.signum() });
            call(page, "input.wheel", params).map(drop)
        };
        if step.is_err() {
            result = step;
            break;
        }
        page.run_event_loop(Duration::from_micros(1), patience);
    }
    for name in dom_names.iter().rev() {
        call(page, "input.keyUp", json!({ "key": name }))?;
    }
    result?;
    settle(page, object, patience);
    Ok(())
}

/// The `xnumlock` step: Num Lock on or off. A press of the key when the
/// state differs; the page sees it.
fn num_lock_step(page: &mut Page, argument: &Value, state: &mut Steps) -> Result<(), String> {
    let on = argument.as_bool().ok_or("xnumlock needs true or false")?;
    if on != state.num_lock {
        call(page, "input.key", json!({ "key": "NumLock" }))?;
        state.num_lock = on;
    }
    Ok(())
}

/// The `goto` step: navigates to the URL and waits for the load.
fn goto_step(page: &mut Page, argument: &Value) -> Result<(), String> {
    let text = argument.as_str().ok_or("goto needs a URL")?;
    let url = Url::parse(text).map_err(|e| format!("goto: bad URL {text:?}: {e}"))?;
    page.navigate(url);
    if !page.wait_until_loaded(RELOAD_PATIENCE) {
        return Err(format!("goto: {text} did not load"));
    }
    Ok(())
}

/// Splits `Shift+Tab` into the modifiers and the key. A `+` at the end is
/// the key itself.
fn split_key(spec: &str) -> (Vec<&str>, &str) {
    let mut modifiers = Vec::new();
    let mut rest = spec;
    while let Some((head, tail)) = rest.split_once('+') {
        if tail.is_empty() || !matches!(head, "Shift" | "Control" | "Alt" | "Meta") {
            break;
        }
        modifiers.push(head);
        rest = tail;
    }
    (modifiers, rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selectors_split_into_css_visible_and_nth() {
        let form = |css, visible, nth| Ok(SelectorForm { css, visible, nth });
        assert_eq!(split_selector("a.b"), form("a.b", false, None));
        assert_eq!(split_selector("a:visible"), form("a", true, None));
        assert_eq!(
            split_selector("a >> nth=2"),
            form("a", false, Some(Nth::First(2)))
        );
        assert_eq!(
            split_selector("li a.x:visible >> nth=0"),
            form("li a.x", true, Some(Nth::First(0)))
        );
        assert_eq!(
            split_selector("a >> nth=-1"),
            form("a", false, Some(Nth::Last))
        );
        // `>>` and `:visible` inside a quoted attribute value are CSS.
        assert_eq!(
            split_selector("a[title='x >> nth=1']"),
            form("a[title='x >> nth=1']", false, None)
        );
        assert_eq!(
            split_selector("a[title=\"y:visible\"]:visible"),
            form("a[title=\"y:visible\"]", true, None)
        );
    }

    #[test]
    fn unsupported_forms_say_so() {
        for selector in [
            "a >> b",
            "a >> nth=1 >> nth=0",
            "a:visible b",
            "a:visible, b",
            "a >> nth=-2",
            "a >> nth=+1",
            "a >> nth= 1",
            "a >> nth=x",
        ] {
            let error = split_selector(selector).unwrap_err();
            assert!(error.contains("not supported"), "{selector}: {error}");
        }
    }

    #[test]
    fn keys_split_into_modifiers_and_key() {
        assert_eq!(split_key("Enter"), (vec![], "Enter"));
        assert_eq!(split_key("Shift+Tab"), (vec!["Shift"], "Tab"));
        assert_eq!(
            split_key("Control+Shift+a"),
            (vec!["Control", "Shift"], "a")
        );
        assert_eq!(split_key("+"), (vec![], "+"));
        assert_eq!(split_key("Control++"), (vec!["Control"], "+"));
    }
}
