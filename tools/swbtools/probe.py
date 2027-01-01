"""`swbtools probe`: ask Chromium (and optionally swb) about small HTML cases.

Use it during development instead of one-off scripts. `measure` regenerates
checked data; `probe` answers a question about one layout.

A case file is JSON (committed ones are in `tools/probes/`):

```json
{"viewport": [800, 600],
 "cases": [
   {"name": "bfc-next-to-float",
    "html": "<!DOCTYPE html><style>...</style><div id=a>...</div>",
    "viewport": [800, 600],
    "measure": [
      {"boxes": "#a, #a > p"},
      {"rects": "span.x"},
      {"style": "#a", "props": ["width", "line-height"]},
      {"js": "document.scrollingElement.scrollHeight"},
      {"ink": "#a"}
    ],
    "files": {"x.ttf": "fixtures/fonts/DejaVuSans.ttf"},
    "resources": {"a.js": {"text": "log('a')", "delay_ms": 200}}}]}
```

- `viewport` (file and case, optional; default 800x600): the layout viewport.
- `html`: the whole document, used verbatim. Without a doctype the page is in
  quirks mode, on purpose.
- `boxes`: for each element that matches the CSS selector, the border box
  in document coordinates, as the box dump computes it (union of the
  `getClientRects()`, rounded to 2 decimals).
- `rects`: each rectangle of `getClientRects()` of each matching element
  (the line fragments of an inline element), document coordinates.
- `style`: `getComputedStyle` values of the properties in `props`.
- `js`: the JSON value of an expression.
- `ink`: for each matching element, what Chromium paints in its border box
  (a screenshot of the area): `ink`, the sum of the darkness of all
  pixels (0 for white, 1 for black, by luminance), and `bbox`, the
  bounding box of the pixels that are not white, relative to the box. It
  shows synthetic bold (more ink) and slanted glyphs (a wider box) where
  the geometry does not change.
- `pixels`: `{"pixels": "#a", "points": [[0, 0], [5, 3]]}`: the RGB values
  of a screenshot of the page at the points, in px from the top left of the
  border box of each matching element (a point can lie outside the box, for
  a blur). Output `pixels  #a[1]  255,0,0 10,20,30`. With `--with-swb`, swb's
  values follow, with `!` when a channel differs by more than
  `PIXEL_TOLERANCE`. The page background should be set (the screenshot has
  no alpha). `"caret": true` (M28 step 5) leaves the text caret in the
  screenshot (Playwright hides it otherwise): focus the field in an earlier
  `js` query; the caret blinks, so take the pixels at once. It has no effect in a window
  case (`shoot`), whose screenshot comes from the GUI.
- `watch`: `{"watch": "#a", "points": [[0, 0]], "ms": 2500}` (M20 step 4b): takes screenshots
  of the box of the first match one after another for `ms` ms and gives the colors at the
  points each time they change, with the time of the screenshot (resolution 20 to 40 ms):
  `{"changes": [[t, [[r, g, b], ...]], ...]}`. For what an animated image shows (the canvas
  `drawImage` of Chromium draws the first frame). The query only gives Chromium's values.
- `html_file` and `html_replace` (file and case, optional; M19 step 1b): the
  document of the cases that have no `html`: the text of the file (a path
  relative to the repository root) with the edits applied, each `[old, new]`
  of `html_replace` with `old` occurring exactly once. A case's `html_file`
  replaces the file's, and its edits follow the file's. Use it for a page of
  hundreds of KB (a fixture's page with an init script inserted and its web
  font link replaced) that many cases share.
- `files` (case, optional): files to put next to the page, as
  `{"published name": "source path"}`; a relative source path is relative
  to the repository root. Use it for fonts (`@font-face`) and images.
- `resources` (case, optional): text files that a local HTTP server serves
  next to the page, as `{"name": {"text": "...", "delay_ms": 200,
  "content_type": "text/css"}}` (`delay_ms` and `content_type` are
  optional; the type comes from the extension). A case with resources is
  loaded from `http://127.0.0.1:PORT/` in Chromium and in swb, and each
  resource is answered after its delay, so that a case can order the
  arrival of scripts and stylesheets. A resource can also set `status`
  (default 200), `headers` (an object of name to a string or a list of
  strings: CORS headers, `Set-Cookie`, `Location`) and `options`, the answer
  to an `OPTIONS` request: `"none"` (default, 404), `"deny"` (200 without
  CORS headers), `"permissive"` (204 that allows the request's origin,
  credentials, method and headers; `"max_age": N` in the object form adds
  `Access-Control-Max-Age`) or an object `{"status": 204, "headers": {...},
  "max_age": 600}` for an exact answer. Any method is answered with the
  resource. The server listens on two ports, so a case has two origins: in
  the page, in resource texts and in header values `$ORIGIN` is the origin
  of the page and `$OTHER` the other origin (both `http://127.0.0.1:PORT`).
  The server logs the requests of each case: `GET <case folder>/__log`
  (relative URL `__log`) answers a JSON array of `{"method", "path",
  "server": "main"|"other", "origin", "cookie", "headers", "body"}` for the
  requests since the page of the case was loaded (the page itself and
  `__log` are not listed; `headers` has `accept`, `authorization`,
  `content-type`, `range`, `access-control-request-*` and the `x-*`
  headers; `last-event-id` too since M27 step 1). A case can then tell
  whether a preflight ran and whether cookies went.
- Per-request answers and held bodies (M27 step 1, `EventSource`): a resource
  can have `answers`, a list of objects with the keys `text`, `delay_ms`,
  `content_type`, `status`, `headers`, `parts` and `cut` (not `options`). The
  first request gets the first answer, later requests the next, the last
  repeats (`OPTIONS` does not count; loading the case page starts over). An
  answer without `content_type` or `headers` takes the resource's. The `__log`
  entry has `answer`, the index. `hold_ms` (0 to 10000, in a resource or an
  answer) keeps the body open after the last part, without `Content-Length`,
  until the client closes or the time has passed: an event stream that stays.
- `socket` (resource key; M27 step 1, `WebSocket`; `probe_socket.py`): the
  resource answers a WebSocket handshake (RFC 6455) with a script, on both
  origins; a request without `Upgrade: websocket` gets the resource's plain
  answer. Keys: `protocol` (`none` default, `first` or `last`: the
  subprotocol that the answer selects from the client's list),
  `fixed_protocol` (always this one, also when the client offered none),
  `refuse` (a status instead of 101, with the resource's `headers`, for
  example 302 and `Location`), `never` (no answer), `bad_accept`,
  `reply_close` (default true; false: the server neither answers a close
  frame nor closes TCP), `headers` (extra headers of the 101 answer: `Set-Cookie`,
  `Sec-WebSocket-Extensions`) and `actions`, a list run in order, each after
  its `delay_ms`: `{"send": "text"}`, `{"binary": BASE64}`, `{"fragments":
  {"kind": "text"|"binary", "parts": [...], "ping_between": true, "gap_ms": 0}}`,
  `{"ping": "x"}`, `{"pong": "x"}`, `{"echo": true|false}` (echo every complete
  data message; leading echo actions apply before the first frame is read),
  `{"wait": N, "timeout_ms": 10000}` (until the client has sent N messages in
  all), `{"close": {"code": 4001, "reason": "r"}, "timeout_ms": 5000}` (a close
  frame, then wait for the client's, then end TCP; `{}` sends an empty
  payload), `{"drop": true|"reset"}` (end TCP without a close frame; reset
  sends a RST), `{"hold": true}`, `{"invalid": KIND}` (a frame that a server
  must not send: `utf8`, `masked`, `reserved_opcode`, `reserved_control`,
  `reserved_bits`, `big_control`, `fragmented_control`, `continuation_first`,
  `interleaved`, `close_one_byte`, `close_bad_code`, `close_low_code`,
  `close_bad_utf8`) and `{"raw": BASE64}` (bytes as given). The connection
  stays open after the last action until the client or the case ends (60 s
  at most). The server answers pings, answers the client's close frame with
  the same payload and ends TCP, fails a connection with an unmasked client
  frame (1002) and closes with 1009 at a client frame above 16 MiB. The
  `__log` entry of the handshake has `query` and a `socket` object:
  `status` (101, the refusal, or null), `chosen` (the selected subprotocol),
  `version`, `key_length`, `upgrade`, `connection`, `protocols`,
  `extensions`, `user_agent` (present or not), `header_names` (sorted, lower
  case) and `frames`, the client's frames in order (`op`, `fin`, `masked`,
  `len`, and `text` (200 characters), `hex` (16 bytes) or `code` and
  `reason`), and `end`: how the connection ended (`close-frame`, `tcp-eof`,
  `reset`, `server-close`, `server-drop`, `too-large`, `unmasked`, `refused`,
  `stop`, `timeout`). The case builds the URL from `location` (relative
  URLs work: `new WebSocket('echo')`) and reads the log with `fetch('__log')`.
  Chromium splits a long message into frames of varying sizes: a query
  that reads the frames of a large message must join the continuation frames.
- `http` (case, optional; M14): `true` loads the page from the local server
  also without `resources`; the `files` are then served with `Range` support
  (206, `Content-Range`) and their `__log` entries have `status`, `sent` and
  `content_range`. `ranges: false` makes the server ignore `Range`. Used for
  media files (docs/testing.md, "Media: test files, real files and probes").
- `live` (case, optional; M16 step 1b; needs `http`): `{"live.mp3": {"file":
  "fixtures/media/live-mp3.mp3", "burst_s": 20, "plan": {...}}}` serves the file
  as a live stream at the relative URL `live.mp3` (`HTTP/1.0 200` without a
  length, a burst, then the bit rate; the plan options are those of
  `live_stream.Plan`: `burst`, `initial_s`, `rate`, `pauses`, `catch_up`,
  `loop`, `close_at`, `reset`, `silent`). The `__log` entry of the request
  has `sent`, `sends`, `late`, `blocked_s`, `closed_by`, `seconds` and
  `at_ms`. `js_timeout_s` (case, optional) changes how long a `js` query may
  run (default `JS_TIMEOUT_S`). See `tools/probes/live-audio.json`. A route
  also takes (M16 step 3b2) `form` (`live_stream.FORMS`: the shape of the
  response head, for example `icy` for `ICY 200 OK`, `chunked`), `content_type`
  (`""` sends none), `length` (a `Content-Length` to send: a number or `"real"`)
  and `accept_ranges` (`"bytes"`: a claim that the server does not honour); see
  `tools/probes/live-forms.json`.
- A step `{"shot": "name"}` (Chromium only) saves a PNG of the viewport as
  `SHOTS/CASE-name.png` (`--shots-dir`, default `out/probe-shots/`).
- `time_zone` (file and case, optional): the IANA name of the time zone of
  the page (`"Europe/Zagreb"`), for the results of `Date`. Without it the
  page has the machine's zone. Chromium gets it as the `timezone_id` of a
  browser context; a case with its own zone runs in a context of that zone.

- `now` and `now_frozen` (file and case, optional; M17 step 1): an ISO 8601
  time (`"2026-06-21T12:00:00Z"`) at which the page clock starts, and whether
  `Date.now()` stays at it (default false). With `--with-swb`, swb gets
  `--now MS` (and `--virtual-time` for `now_frozen`). A case with its own
  `now` runs in a context of its own. Details and limits: docs/testing.md,
  "Probe Chromium behaviour", the key `now`.
- `javascript` (file and case, optional; default false): true runs the
  scripts of the page. The case runs in a Chromium context with JavaScript
  on (contexts are keyed by time zone and this flag). With `--with-swb`, swb
  runs the case with `--js`, and the `js` queries are also evaluated in swb
  (`--eval`, docs/testing.md "Probe Chromium behaviour").
- `animations` (file and case, optional; default false; needs `javascript`
  for the animations to be useful): true leaves CSS animations and
  transitions on. Without it the tool injects `animation: none !important;
  transition: none !important` after the load (as `reference` does) and takes
  screenshots with Playwright's `animations: "disabled"` (finite animations
  jump to their end, infinite ones restart). With it the injection is
  skipped and screenshots use `animations: "allow"`, so a `js` query can
  pause and seek the animations (`document.getAnimations()`,
  `animation.currentTime`) and a later `pixels` or `ink` query sees that
  time (docs/testing.md, "Probe animations and transitions").
- `steps` (case, optional; needs `javascript`): input to send before the
  queries, in order. Chromium gets it through Playwright's mouse and
  keyboard; swb through the `input.*` methods of the automation API
  (`--steps`). Each step is an object with one key: `click`, `dblclick`, `tripleclick`,
  `rightclick`, `middleclick` and `hover` take a selector (the center of the
  element) or `[x, y]` in viewport coordinates; `mousedown` and `mouseup`
  take a button name (`left`, `middle`, `right`) at the current position;
  `ime` takes `set:TEXT`, `commit:TEXT` or `cancel` (a step of an input method),
  `type` takes text, `key` a key name (`Enter`, `Tab`, `a`, `Shift+Tab`),
  `wheel` takes `[dx, dy]` at the current position, `wait` takes
  milliseconds (the event loop runs meanwhile), `focus` takes a selector
  and calls `element.focus()` in the page, `eval` takes an expression,
  `back` and `forward` (`true`) go in the history of the tab.
  The point steps take `"modifiers": ["Shift", "Control", "Alt", "Meta"]`,
  held during the step. A point step with a selector may have
  `"frame": "SEL >> SEL"`: CSS selectors of `iframe` elements from the
  top-level document (Playwright's `frame_locator`; swb's frame paths); the
  selector is looked up in that frame, and the click goes to the point in
  the page's viewport. A `js` query may have `"frame"` too: Chromium
  evaluates it in that frame, swb with `--eval-frame` (until scripts run in
  frames, swb answers `FrameError`).

- `scale` (file and case, optional; default 1; above 0, at most 8; M24 steps 1a and 1c): the
  device scale factor, as of a browser zoom. `viewport` is then the window in device px (the
  CSS viewport is `viewport / scale`, fractional). Chromium runs the case in a browser of its
  own, launched with a real device scale factor (`--force-device-scale-factor` and
  `--window-size`, no DevTools emulation: the borders are rounded to device px as under a
  zoom); swb gets `--scale` and the fractional `--size`. `boxes` stay in CSS px, `pixels`
  read the device pixel under each point and `ink` the device pixels of the box.
- `window` (file and case, optional; needs `javascript`; M24 step 1a): runs the case in
  Chromium with a window on a private Xvfb, with input through the X server, so that the
  browser's own shortcuts (zoom) see it. Extra steps: `xkey`, `xkeydown`, `xkeyup`, `xwheel`,
  `xnumlock`, `goto`, `reload`; `record` keeps a value as a row. Placeholders `$LOCALHOST`,
  `$LOCALHOST_OTHER`, `$FILEDIR`; the keys `fixture` and `fixture_js` load a fixture. With
  `--with-swb` swb runs the case with the same steps (`swb_automation::run_steps` has the window
  steps: `xkey` and the others go through `input.browserKey` and `input.zoomWheel`; a case with
  a fixture is skipped). See `probe_window.py` and docs/testing.md.

Chromium has the settings of the other tools (`browser.py`: bundled fonts,
JavaScript disabled unless the case sets `javascript`, scale 1). The page is a
file in a temporary directory, loaded by navigation (see `measure.py`).

Output: one line per value, `CASE  KIND  LABEL  VALUES`. A label is the
selector and the 1-based index among its matches (`#a > p[2]`; a selector
list goes in parentheses: `(#a, #b)[2]`); `rects` adds `#N`, the
fragment. With `--with-swb`, swb renders the same page; each `boxes` element is
looked up by its index in `document.querySelectorAll('*')`, and a line
`CASE  swb  LABEL  VALUES  dx=.. dy=.. dw=.. dh=..` follows the Chromium
line, with `!` when a delta is above the tolerance. For `ink`, swb also
writes a full-page screenshot, and the same area of it (Chromium's border
box of the element) gives swb's ink and bounding box: a line
`CASE  swb  LABEL  ink=.. bbox=..  dink=..` with `!` when the ink differs
by more than `INK_TOLERANCE` (relative, at least 2) or an edge of the
bounding box by more than the tolerance. `rects` and `style` are Chromium
only, and so is `js` in a case without `javascript`; in a JavaScript case a
line `CASE  swb    EXPR  VALUE` follows the `js` line, with `!` when the
value differs.
"""

import asyncio
import io
import json
import logging
import math
import time
from collections.abc import Awaitable, Callable, Sequence
from contextlib import AsyncExitStack
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from PIL import Image
from playwright.async_api import Browser, Page, async_playwright

from swbtools import browser, leftovers, paths, swb
from swbtools.boxes import BoxDump, Rect, read_dump, round2, union
from swbtools.probe_cases import (
    _POINT_STEPS,
    Case,
    ProbeError,
    Query,
    read_cases,
    select_cases,
)
from swbtools.probe_format import (
    CaseResult,
    Row,
    SwbBox,
    SwbInk,
    SwbPixels,
    SwbValue,
    _values,
    format_json,
    format_text,
)
from swbtools.probe_server import CaseServer, serve_case, write_case_files
from swbtools.probe_window import Hooks, WindowRunner
from swbtools.reference import scaled_viewport

log = logging.getLogger(__name__)

DEFAULT_TOLERANCE = 1.0
"""Default maximum difference in px between swb and Chromium."""
INK_TOLERANCE = 0.05
"""The largest relative difference of swb's ink from Chromium's (at least 2
units), for anti-aliasing differences."""

JS_TIMEOUT_S = 90
"""How long a `js` query may run in Chromium. A promise that never settles (a
media element that waits for a source) gives an error row, not a hang."""

LOAD_LIMIT_S = 40
STATIC_LOAD_LIMIT_S = 15
QUERY_LIMIT_S = 20
"""How long the load of a case may take (Playwright ends the navigation itself after 30 s),
that of a case without JavaScript and without a server, and a query other than `js`. Some
pages hang Chromium's layout, which then takes about 0.4 GB of memory per second: the probe
ends Chromium and names the case (`_within`)."""

PIXEL_TOLERANCE = 2
"""The largest difference of one channel of a `pixels` value between swb and
Chromium that still counts as equal (anti-aliasing and rounding)."""


# --- Comparing with swb ----------------------------------------------------


def compare_box(tag: str, index: int, rect: Rect | None, dump: BoxDump, tolerance: float) -> SwbBox:
    """Compares Chromium's box of the element at `index` (with `tag`) with
    the same index in swb's dump."""
    if index >= len(dump.elements):
        return SwbBox("missing", outside=True)
    element = dump.elements[index]
    if element.tag != tag:
        return SwbBox("tag-mismatch", tag=element.tag, outside=True)
    if rect is None and element.rect is None:
        return SwbBox("ok")
    if rect is None or element.rect is None:
        return SwbBox("box-mismatch", rect=element.rect, outside=True)
    delta = tuple(round2(s - c) for s, c in zip(element.rect, rect, strict=True))
    outside = any(abs(d) > tolerance for d in delta)
    return SwbBox("ok", rect=element.rect, delta=delta, outside=outside)  # type: ignore[arg-type]


def compare_ink(
    ink: float,
    bbox: tuple[int, int, int, int] | None,
    swb_ink: float,
    swb_bbox: tuple[int, int, int, int] | None,
    tolerance: float,
) -> SwbInk:
    """Compares swb's ink in an area with Chromium's (see the module
    documentation)."""
    outside = abs(swb_ink - ink) > max(2.0, INK_TOLERANCE * ink)
    if (bbox is None) != (swb_bbox is None):
        outside = True
    elif bbox is not None and swb_bbox is not None:
        edges = (bbox[0], bbox[1], bbox[0] + bbox[2], bbox[1] + bbox[3])
        swb_edges = (
            swb_bbox[0],
            swb_bbox[1],
            swb_bbox[0] + swb_bbox[2],
            swb_bbox[1] + swb_bbox[3],
        )
        outside |= any(abs(a - b) > tolerance for a, b in zip(edges, swb_edges, strict=True))
    return SwbInk(swb_ink, swb_bbox, outside)


def ink_in(
    screenshot: Image.Image, rect: Rect, scale: float = 1.0
) -> tuple[float, tuple[int, int, int, int] | None]:
    """The ink of the area `rect` (CSS px) of a screenshot at device scale `scale`: the
    device pixels of the box, `round(edge * scale)` for each edge."""
    x, y, w, h = rect
    box = (
        round(x * scale),
        round(y * scale),
        round((x + w) * scale),
        round((y + h) * scale),
    )
    return ink_of_image(screenshot.crop(box))


def pixels_in(
    screenshot: Image.Image, area: Rect, points: Sequence[Sequence[int]], scale: float = 1.0
) -> list[tuple[int, int, int]]:
    """The RGB values of a screenshot at `points`, in CSS px from the top left
    of `area` (a point outside the image is white). At a device scale other than 1 the
    value is that of the device pixel under the point: `round(left * scale)` plus
    `floor((x + 0.5) * scale)` (the middle of the point's CSS px, so that at scale 1 it
    is the pixel `left + x`)."""
    rgb = screenshot.convert("RGB")
    left, top = round(area[0] * scale), round(area[1] * scale)
    values = []
    for x, y in points:
        px = left + (x if scale == 1 else math.floor((x + 0.5) * scale))
        py = top + (y if scale == 1 else math.floor((y + 0.5) * scale))
        inside = 0 <= px < rgb.width and 0 <= py < rgb.height
        values.append(rgb.getpixel((px, py)) if inside else (255, 255, 255))
    return values  # type: ignore[return-value]


def compare_pixels(
    pixels: Sequence[Sequence[int]], swb_pixels: Sequence[Sequence[int]]
) -> SwbPixels:
    """Compares swb's pixels with Chromium's: a channel that differs by more
    than `PIXEL_TOLERANCE` is outside."""
    outside = len(pixels) != len(swb_pixels) or any(
        abs(a - b) > PIXEL_TOLERANCE
        for chromium, swb_value in zip(pixels, swb_pixels, strict=False)
        for a, b in zip(chromium, swb_value, strict=True)
    )
    return SwbPixels([tuple(p) for p in swb_pixels], outside)  # type: ignore[misc]


def attach_swb(
    result: CaseResult,
    dump: BoxDump,
    tolerance: float,
    screenshot: Image.Image | None = None,
    scale: float = 1.0,
) -> None:
    """Sets the swb comparison on each `boxes` row of the result, and on
    each `ink` and `pixels` row if there is a screenshot (device pixels at `scale`)."""
    for row in result.rows:
        if row.kind == "boxes" and "index" in row.data:
            row.swb = compare_box(
                row.data["tag"], row.data["index"], row.data["rect"], dump, tolerance
            )
        elif row.kind == "ink" and screenshot is not None and row.data.get("area"):
            ink, bbox = ink_in(screenshot, row.data["area"], scale)
            row.swb_ink = compare_ink(row.data["ink"], row.data["bbox"], ink, bbox, tolerance)
        elif row.kind == "pixels" and screenshot is not None and row.data.get("area"):
            swb_pixels = pixels_in(screenshot, row.data["area"], row.data["points"], scale)
            row.swb_pixels = compare_pixels(row.data["pixels"], swb_pixels)


def any_outside(results: Sequence[CaseResult]) -> bool:
    """True if a compared box or ink is outside the tolerance (or swb
    failed)."""
    return any(r.swb_error for r in results) or any(
        (row.swb is not None and row.swb.outside)
        or (row.swb_ink is not None and row.swb_ink.outside)
        or (row.swb_pixels is not None and row.swb_pixels.outside)
        or (row.swb_value is not None and row.swb_value.outside)
        for r in results
        for row in r.rows
    )


def any_error(results: Sequence[CaseResult]) -> bool:
    """True if a query failed in Chromium (a bad selector or expression)."""
    return any("error" in row.data for r in results for row in r.rows)


# --- Chromium --------------------------------------------------------------

_ELEMENTS_JS = """
(selector) => {
  const all = Array.from(document.querySelectorAll('*'));
  const index = new Map(all.map((element, i) => [element, i]));
  const sx = window.scrollX;
  const sy = window.scrollY;
  return Array.from(document.querySelectorAll(selector), (element) => ({
    index: index.get(element),
    tag: element.localName,
    rects: Array.from(element.getClientRects(), (r) => [r.x + sx, r.y + sy, r.width, r.height]),
  }));
}
"""

_STYLE_JS = """
([selector, props]) => Array.from(document.querySelectorAll(selector), (element) => {
  const style = getComputedStyle(element);
  return Object.fromEntries(props.map((p) => [p, style.getPropertyValue(p)]));
})
"""


def _label(selector: str, number: int) -> str:
    """`selector[number]`; a selector list goes in parentheses."""
    shown = f"({selector})" if "," in selector else selector
    return f"{shown}[{number}]"


def _no_match(kind: str, selector: str) -> Row:
    return Row(kind, selector, {"matched": False, "rect": None})


def _box_rows(selector: str, elements: list[dict[str, Any]]) -> list[Row]:
    if not elements:
        return [_no_match("boxes", selector)]
    return [
        Row(
            "boxes",
            _label(selector, n),
            {"tag": e["tag"].lower(), "index": e["index"], "rect": union(e["rects"])},
        )
        for n, e in enumerate(elements, 1)
    ]


def _rect_rows(selector: str, elements: list[dict[str, Any]]) -> list[Row]:
    if not elements:
        return [_no_match("rects", selector)]
    rows = []
    for n, element in enumerate(elements, 1):
        rects = element["rects"] or [None]
        for f, rect in enumerate(rects, 1):
            rounded = None if rect is None else tuple(round2(v) for v in rect)
            rows.append(Row("rects", f"{_label(selector, n)}#{f}", {"rect": rounded}))
    return rows


def ink_of(png: bytes) -> tuple[float, tuple[int, int, int, int] | None]:
    """The ink of a screenshot: the sum of the darkness of its pixels (by
    luminance, 1 for black), rounded to 2 decimals, and the bounding box
    (x, y, width, height) of the pixels that are not white."""
    with Image.open(io.BytesIO(png)) as image:
        return ink_of_image(image)


def ink_of_image(image: Image.Image) -> tuple[float, tuple[int, int, int, int] | None]:
    """`ink_of` for a decoded image."""
    gray = image.convert("L")
    darkness = [255 - v for v in gray.tobytes()]
    ink = round(sum(darkness) / 255, 2)
    width = gray.width
    inked = [i for i, d in enumerate(darkness) if d > 0]
    if not inked:
        return ink, None
    xs = [i % width for i in inked]
    ys = [i // width for i in inked]
    return ink, (min(xs), min(ys), max(xs) - min(xs) + 1, max(ys) - min(ys) + 1)


async def _screenshot(page: Page, clip: dict[str, float], animations: bool = False) -> bytes:
    """A screenshot of `clip` (document coordinates). The first screenshot
    of a session can fail before the page has painted once; it is tried
    again after a short wait."""
    for attempt in range(2):
        try:
            return await page.screenshot(
                clip=clip,
                full_page=True,
                animations="allow" if animations else "disabled",
                caret="hide",
            )
        except Exception:
            if attempt == 1:
                raise
            await page.wait_for_timeout(100)
    raise AssertionError("unreachable")


Shooter = Callable[[], Awaitable[tuple[Image.Image, tuple[float, float]]]]
"""What a window case uses instead of Playwright's screenshot (whose image under a browser
zoom is cropped to the CSS size of the viewport): the image of the page area in device
pixels, and the document point (scroll offset) at its top left corner."""


def _shifted(rect: Rect, offset: tuple[float, float]) -> Rect:
    """`rect` (document coordinates) in the coordinates of an image of the viewport."""
    return (rect[0] - offset[0], rect[1] - offset[1], rect[2], rect[3])


async def _ink_rows(
    page: Page,
    selector: str,
    animations: bool = False,
    scale: float = 1.0,
    shoot: Shooter | None = None,
) -> list[Row]:
    """The ink of each match. At a device scale other than 1 the values are of device
    pixels: the box is cut from one full-page screenshot with `ink_in`, as swb's is. With
    `shoot` (a window case) the image is that of the viewport."""
    elements = await page.evaluate(_ELEMENTS_JS, selector)
    if not elements:
        return [Row("ink", selector, {"matched": False})]
    whole = None
    offset = (0.0, 0.0)
    if shoot is not None:
        whole, offset = await shoot()
    rows = []
    for n, element in enumerate(elements, 1):
        rect = union(element["rects"])
        if rect is None or rect[2] <= 0 or rect[3] <= 0:
            rows.append(Row("ink", _label(selector, n), {"ink": 0.0, "bbox": None}))
            continue
        if shoot is not None:
            assert whole is not None
            ink, bbox = ink_in(whole, _shifted(rect, offset), scale)
        elif scale == 1:
            x, y, w, h = rect
            clip = {"x": x, "y": y, "width": w, "height": h}
            ink, bbox = ink_of(await _screenshot(page, clip, animations))
        else:
            if whole is None:
                png = await page.screenshot(
                    full_page=True, animations="allow" if animations else "disabled", caret="hide"
                )
                whole = Image.open(io.BytesIO(png))
            ink, bbox = ink_in(whole, rect, scale)
        rows.append(Row("ink", _label(selector, n), {"ink": ink, "bbox": bbox, "area": rect}))
    return rows


async def _pixel_rows(
    page: Page,
    selector: str,
    points: Sequence[Sequence[int]],
    animations: bool = False,
    scale: float = 1.0,
    shoot: Shooter | None = None,
    caret: bool = False,
) -> list[Row]:
    """The RGB values at `points` (CSS px from the top left of the element's
    border box; at a device `scale` the pixel under each point) of a screenshot of the
    whole page, for each match. With `shoot` (a window case) the image is that of the
    viewport; `caret` has no effect then (the GUI shooter takes the screenshot)."""
    elements = await page.evaluate(_ELEMENTS_JS, selector)
    if not elements:
        return [Row("pixels", selector, {"matched": False})]
    offset = (0.0, 0.0)
    if shoot is not None:
        image, offset = await shoot()
    else:
        png = await page.screenshot(
            full_page=True,
            animations="allow" if animations else "disabled",
            caret="initial" if caret else "hide",
        )
        image = Image.open(io.BytesIO(png))
    rows = []
    with image:
        for n, element in enumerate(elements, 1):
            rect = union(element["rects"])
            if rect is None:
                rows.append(Row("pixels", _label(selector, n), {"matched": False}))
                continue
            pixels = pixels_in(image, _shifted(rect, offset), points, scale)
            data = {"pixels": pixels, "points": [list(p) for p in points], "area": rect}
            rows.append(Row("pixels", _label(selector, n), data))
    return rows


async def _watch_rows(page: Page, query: Query) -> list[Row]:
    """The colors at `points` of the first matching element, watched for `ms` ms with a
    screenshot of its box after another (M20 step 4b: an animated image shows its frames
    only on screen). The value is `{"changes": [[t, [[r, g, b], ...]], ...]}`: the time in ms
    (the middle of the screenshot, from the start of the query) and the colors, each time
    they differ from the last ones. A screenshot takes about 20 to 40 ms, which is the
    resolution of the times."""
    elements = await page.evaluate(_ELEMENTS_JS, query.target)
    rect = union(elements[0]["rects"]) if elements else None
    if rect is None:
        return [_no_match("watch", query.target)]
    clip = {"x": rect[0], "y": rect[1], "width": rect[2], "height": rect[3]}
    changes: list[list[Any]] = []
    last = None
    started = time.perf_counter()
    while True:
        before = time.perf_counter()
        png = await page.screenshot(clip=clip, animations="allow", caret="hide")
        after = time.perf_counter()
        with Image.open(io.BytesIO(png)) as image:
            colors = [list(c) for c in pixels_in(image, (0, 0, 0, 0), query.points)]
        if colors != last:
            changes.append([round((before + after) / 2 * 1000 - started * 1000), colors])
            last = colors
        if (after - started) * 1000 >= query.ms:
            break
    return [Row("js", query.target, {"value": {"changes": changes}})]


async def _run_query(
    page: Page,
    query: Query,
    animations: bool = False,
    js_timeout_s: float = JS_TIMEOUT_S,
    scale: float | None = 1.0,
    shoot: Shooter | None = None,
) -> list[Row]:
    """Runs one query. A failing selector or expression gives an error row.
    `animations` leaves the page's animations as they are in screenshots;
    `js_timeout_s` is how long a `js` query may run. `scale` is the device scale
    factor of the page for `pixels` and `ink` (None: read the page's
    `devicePixelRatio`, for a window case, where a zoom changes it); `shoot` takes the
    screenshot of a window case."""
    try:
        if scale is None and query.kind in ("pixels", "ink"):
            scale = float(await page.evaluate("window.devicePixelRatio"))
        scale = 1.0 if scale is None else scale
        if query.kind == "pixels":
            return await _pixel_rows(
                page, query.target, query.points, animations, scale, shoot, query.caret
            )
        if query.kind == "watch":
            return await _watch_rows(page, query)
        if query.kind == "js":
            scope = await frame_at(page, query.frame) if query.frame else page
            try:
                value = await asyncio.wait_for(scope.evaluate(query.target), js_timeout_s)
            except TimeoutError as error:
                raise ProbeError(f"the expression did not finish in {js_timeout_s} s") from error
            try:
                json.dumps(value)
            except TypeError as error:
                raise ProbeError(f"the value is not JSON: {error}") from error
            return [Row("js", query.target, {"value": value})]
        if query.kind == "ink":
            return await _ink_rows(page, query.target, animations, scale, shoot)
        if query.kind == "style":
            styles = await page.evaluate(_STYLE_JS, [query.target, list(query.props)])
            if not styles:
                return [_no_match("style", query.target)]
            return [
                Row("style", _label(query.target, n), {"style": style})
                for n, style in enumerate(styles, 1)
            ]
        elements = await page.evaluate(_ELEMENTS_JS, query.target)
        build = _box_rows if query.kind == "boxes" else _rect_rows
        return build(query.target, elements)
    except Exception as error:
        message = first_line(error, type(error).__name__)
        return [Row(query.kind, query.target, {"error": message})]


def first_line(error: Exception, fallback: str = "failed") -> str:
    """The first line of the message of `error`, or `fallback` if it has none."""
    text = str(error).strip()
    return text.splitlines()[0] if text else fallback


_BUTTONS = {"click": "left", "dblclick": "left", "rightclick": "right", "middleclick": "middle"}
_CLICKS = {"click": 1, "dblclick": 2, "tripleclick": 3, "rightclick": 1, "middleclick": 1}


async def ime_step(page: Page, argument: str) -> None:
    """One step of an input method (M27 step 6), through the DevTools protocol:
    `set:TEXT` shows the composition text (`Input.imeSetComposition`), `commit:TEXT`
    ends the composition with the text (`Input.insertText`), `cancel` ends it
    without text (an empty composition)."""
    session = await page.context.new_cdp_session(page)
    try:
        verb, _, text = argument.partition(":")
        if verb == "set":
            end = len(text)
            await session.send(
                "Input.imeSetComposition",
                {"text": text, "selectionStart": end, "selectionEnd": end},
            )
        elif verb == "commit":
            await session.send("Input.insertText", {"text": text})
        elif verb == "cancel":
            await session.send(
                "Input.imeSetComposition", {"text": "", "selectionStart": 0, "selectionEnd": 0}
            )
        else:
            raise ProbeError(f"ime step {argument!r}: set:TEXT, commit:TEXT or cancel")
    finally:
        await session.detach()


async def frame_at(page: Page, path: str) -> Any:
    """The frame of a frame path: CSS selectors of `iframe` elements from the
    top-level document, joined by ` >> `. The first element that a selector
    matches must be an `iframe`."""
    frame = page.main_frame
    for selector in (part.strip() for part in path.split(">>")):
        handle = await frame.query_selector(selector)
        if handle is None:
            raise ProbeError(f"frame {path!r}: nothing matches {selector!r}")
        child = await handle.content_frame()
        if child is None:
            raise ProbeError(f"frame {path!r}: {selector!r} is not an iframe")
        frame = child
    return frame


async def _point_of(
    page: Page, argument: Any, frame_path: str | None = None
) -> tuple[float, float]:
    """The viewport point of a step: `[x, y]`, or the center of the first
    element that the selector matches (scrolled into view; in the frame of
    `frame_path` if given: the box is still in the page's viewport)."""
    if isinstance(argument, list):
        return float(argument[0]), float(argument[1])
    scope = await frame_at(page, frame_path) if frame_path else page
    locator = scope.locator(argument).first
    await locator.scroll_into_view_if_needed(timeout=5000)
    box = await locator.bounding_box(timeout=5000)
    if box is None:
        raise ProbeError(f"step: {argument!r} has no box")
    return box["x"] + box["width"] / 2, box["y"] + box["height"] / 2


async def run_steps(
    page: Page,
    steps: Sequence[dict[str, Any]],
    pause_ms: int = 0,
    shots: Path | None = None,
    shot_prefix: str = "",
) -> None:
    """Sends the input of the steps to Chromium. `pause_ms` is a pause after
    each step (page time), for tools that record page state between steps.
    A `shot` step saves a PNG of the viewport as `SHOTS/PREFIX-NAME.png`
    (without `shots` it is an error)."""
    for step in steps:
        modifiers = step.get("modifiers", [])
        ((kind, argument),) = [(k, v) for k, v in step.items() if k not in ("modifiers", "frame")]
        for modifier in modifiers:
            await page.keyboard.down(modifier)
        if kind in _POINT_STEPS:
            x, y = await _point_of(page, argument, step.get("frame"))
            if kind == "hover":
                await page.mouse.move(x, y)
            else:
                button = _BUTTONS.get(kind, "left")
                await page.mouse.click(x, y, button=button, click_count=_CLICKS[kind])
        elif kind == "mousedown":
            await page.mouse.down(button=argument)
        elif kind == "mouseup":
            await page.mouse.up(button=argument)
        elif kind == "ime":
            await ime_step(page, argument)
        elif kind == "type":
            await page.keyboard.type(argument)
        elif kind == "key":
            await page.keyboard.press(argument)
        elif kind == "keydown":
            await page.keyboard.down(argument)
        elif kind == "keyup":
            await page.keyboard.up(argument)
        elif kind == "wheel":
            await page.mouse.wheel(argument[0], argument[1])
        elif kind == "lockmove":
            # Relative motion of a locked pointer (M23 step 7a). Headless
            # Chromium measures the motion of a locked pointer from (0, 0)
            # (the point that it warps the pointer to), so a move to
            # (dx, dy) is a motion of (dx, dy). It then sends a motion back
            # to (0, 0), a negative one: a case counts only positive motion.
            await page.mouse.move(argument[0], argument[1])
        elif kind == "wait":
            await page.wait_for_timeout(argument)
        elif kind == "focus":
            await page.evaluate("(s) => document.querySelector(s).focus()", argument)
        elif kind == "eval":
            await page.evaluate(argument)
        elif kind == "record":
            # swb prints the value; the Chromium side of a tool reads the
            # state itself (`swbtools replay --record`), so the step only runs.
            await page.evaluate(argument)
        elif kind == "viewport":
            await page.set_viewport_size({"width": argument[0], "height": argument[1]})
        elif kind == "shot":
            if shots is None:
                raise ProbeError("a shot step needs a screenshot directory (probe --shots-dir)")
            shots.mkdir(parents=True, exist_ok=True)
            target = shots / f"{shot_prefix}{argument}.png"
            # `animations: "allow"`: a video keeps playing, and the controls fade.
            target.write_bytes(await page.screenshot(animations="allow", caret="hide"))
            log.info("shot %s", target)
        elif kind == "colorScheme":
            await page.emulate_media(color_scheme=argument)
        elif kind == "reducedMotion":
            await page.emulate_media(reduced_motion=argument)
        elif kind == "back":
            await page.go_back()
        elif kind == "forward":
            await page.go_forward()
        for modifier in reversed(modifiers):
            await page.keyboard.up(modifier)
        if pause_ms:
            await page.wait_for_timeout(pause_ms)


async def restore_window(page: Page) -> None:
    """Puts the browser window of `page` back to its normal state (CDP
    `Browser.setWindowBounds`). A case that ends in fullscreen leaves the
    window fullscreen after the next navigation, and Chromium then refuses
    to resize it."""
    session = await page.context.new_cdp_session(page)
    try:
        info = await session.send("Browser.getWindowForTarget")
        await session.send(
            "Browser.setWindowBounds",
            {"windowId": info["windowId"], "bounds": {"windowState": "normal"}},
        )
    finally:
        await session.detach()


async def set_viewport(page: Page, viewport: tuple[int, int]) -> None:
    """Sets the viewport size. When the window is still fullscreen from an
    earlier case (M15 step 1b, `tools/probes/fullscreen-api.json`), it is
    restored first."""
    size = {"width": viewport[0], "height": viewport[1]}
    try:
        await page.set_viewport_size(size)
    except Exception as error:
        if "fullscreen" not in str(error):
            raise
        await restore_window(page)
        await page.set_viewport_size(size)


async def _within[T](limit_s: float, case: Case, what: str, work: Awaitable[T]) -> T:
    """The result of `work`. When it takes longer than `limit_s`, the page hangs Chromium:
    every Chromium of this process is killed and the run ends with the name of the case."""
    try:
        async with asyncio.timeout(limit_s) as limit:
            return await work
    except TimeoutError as error:
        if not limit.expired():
            raise
        leftovers.end_chromium()
        raise ProbeError(
            f"case {case.name!r} hangs Chromium: {what} did not finish in {limit_s:g} s"
            " (Chromium was ended)"
        ) from error


async def _load_case(
    page: Page, directory: Path, number: int, case: Case, server: CaseServer | None
) -> tuple[Path, str]:
    """Loads the case. Returns the path of the page file and its URL."""
    if case.scale == 1:
        # At another scale the window is that of the browser's launch (`_scaled_browser`);
        # a viewport override would replace the real device scale factor.
        await set_viewport(page, case.viewport)
    if case.resources or case.http:
        if server is None:
            raise ProbeError(f"case {case.name!r}: resources need the case server")
        path, url = serve_case(case, number, directory, server)
        url += case.query
        await page.goto(url, wait_until="load")
    else:
        path = directory / f"case-{number}.html"
        write_case_files(case, directory)
        await browser.load_html(page, path, case.html, case.query)
        url = path.as_uri() + case.query
    await browser.wait_for_fonts(page)
    if not case.animations:
        await browser.stop_animations(page)
    return path, url


async def probe_case(
    page: Page,
    directory: Path,
    number: int,
    case: Case,
    server: CaseServer | None = None,
    shots: Path | None = None,
) -> tuple[CaseResult, Path, str]:
    """Loads the case in Chromium and runs its queries. Returns the result,
    the path of the page file and its URL (`http:` from `server` for a case
    with resources or `http`, else `file:`). `shots` is the directory of the
    `shot` steps."""
    static = not (case.javascript or case.resources or case.http)
    path, url = await _within(
        STATIC_LOAD_LIMIT_S if static else LOAD_LIMIT_S,
        case,
        "the load",
        _load_case(page, directory, number, case, server),
    )
    if case.steps:
        try:
            await run_steps(page, case.steps, 0, shots, f"{case.name}-")
        except ProbeError:
            raise
        except Exception as error:
            message = first_line(error)
            raise ProbeError(f"case {case.name!r}: step failed: {message}") from error
    result = CaseResult(case.name, case.viewport)
    js_limit_s = case.js_timeout_s or JS_TIMEOUT_S
    for query in case.queries:
        # A `js` query ends at its own limit with an error row.
        extra_s = js_limit_s if query.kind == "js" else query.ms / 1000
        work = _run_query(page, query, case.animations, js_limit_s, case.scale)
        name = f"the query {query.kind!r}"
        result.rows.extend(await _within(QUERY_LIMIT_S + extra_s, case, name, work))
    return result, path, url


# --- swb -------------------------------------------------------------------


@dataclass
class SwbRun:
    """What one swb run of a case produced."""

    dump: BoxDump
    image: Image.Image | None
    """The full-page screenshot, if it was requested."""
    stdout: list[str]
    """The lines swb printed to stdout (the `--eval` answers)."""


def run_swb(
    binary: Path,
    page: Path,
    viewport: tuple[int, int],
    directory: Path,
    screenshot: bool = False,
    extra: list[str] | None = None,
    url: str | None = None,
    animations: bool = True,
) -> SwbRun:
    """Renders the page in swb and returns its box dump, with `screenshot`
    its full-page screenshot, and its stdout. `extra` are additional swb
    options; `url` is the page's URL if it is not the file's (a case served
    over HTTP); without `animations`, swb runs with `--animations off`.
    Raises `ProbeError` if swb fails."""
    dump_path = directory / f"{page.stem}.swb-boxes.json"
    log_path = directory / f"{page.stem}.swb.log"
    out_path = directory / f"{page.stem}.swb.out"
    shot_path = directory / f"{page.stem}.swb.png" if screenshot else None
    command = swb.probe_command(
        binary, url or page.as_uri(), viewport, dump_path, shot_path, extra, animations
    )
    status = swb.run(command, log_path, out_path)
    if status != 0 or not dump_path.is_file():
        tail = log_path.read_text(encoding="utf-8", errors="replace").strip().splitlines()[-3:]
        raise ProbeError(f"swb failed (exit {status}): {' | '.join(tail)}")
    image = None
    if shot_path is not None:
        with Image.open(shot_path) as shot:
            image = shot.convert("RGB")
    text = out_path.read_text(encoding="utf-8", errors="replace")
    stdout = [line for line in text.splitlines() if line.strip()]
    return SwbRun(read_dump(dump_path), image, stdout)


# --- swb values of `js` queries ----------------------------------------------

JS_OPTION = "--js"
EVAL_OPTION = "--eval"
EVAL_FRAME_OPTION = "--eval-frame"
STEPS_OPTION = "--steps"
_PLAYWRIGHT_PREFIX = "Page.evaluate: "


def eval_arguments(queries: Sequence[Query]) -> list[str]:
    """The `--eval` arguments of the `js` queries of a case, in order, with
    `--eval-frame` before a query whose frame differs from the one before
    (an empty path goes back to the top-level document)."""
    arguments = []
    frame = None
    for query in queries:
        if query.kind != "js":
            continue
        if query.frame != frame:
            frame = query.frame
            arguments.append(f"{EVAL_FRAME_OPTION}={frame or ''}")
        arguments.append(f"{EVAL_OPTION}={query.target}")
    return arguments


def printed_error(message: str) -> str:
    """The first line of Chromium's error message as the probe prints it,
    without Playwright's `Page.evaluate: ` prefix."""
    return message.removeprefix(_PLAYWRIGHT_PREFIX)


def parse_swb_value(line: str) -> str:
    """The printed form of one `--eval` answer: the line is `{"value": V}`
    or `{"error": "MESSAGE"}` (docs/testing.md, "Probe Chromium behaviour").
    A value is parsed (Python's JSON reader accepts `NaN`, `Infinity` and
    `-Infinity`) and printed as the probe prints Chromium's, so that the
    two compare as text. A line that does not follow the contract gives
    `invalid answer: LINE`."""
    try:
        answer = json.loads(line)
    except json.JSONDecodeError:
        return f"invalid answer: {line}"
    if isinstance(answer, dict) and set(answer) == {"value"}:
        return json.dumps(answer["value"], ensure_ascii=False)
    if isinstance(answer, dict) and set(answer) == {"error"} and isinstance(answer["error"], str):
        return f"error: {printed_error(answer['error'])}"
    return f"invalid answer: {line}"


def attach_swb_values(result: CaseResult, answers: list[str]) -> None:
    """Sets swb's value on each `record` row (the answers of the `record` steps, which swb
    prints while it runs its steps) and each `js` row (the `--eval` answers, after them) of
    the result, from the answer lines in order. Raises `ProbeError` if the number of
    answers is wrong."""
    rows = [row for row in result.rows if row.kind == "record"]
    rows += [row for row in result.rows if row.kind == "js"]
    if len(answers) != len(rows):
        raise ProbeError(
            f"swb printed {len(answers)} answers for {len(rows)} record steps "
            "and --eval expressions"
        )
    for row, answer in zip(rows, answers, strict=True):
        text = parse_swb_value(answer)
        if "error" in row.data:
            chromium = f"error: {printed_error(row.data['error'])}"
        else:
            chromium = _values(row)
        row.swb_value = SwbValue(text, outside=text != chromium)


def attach_live_comparison(result: CaseResult, name: str) -> None:
    """For a live case (M16 step 3a): the swb value is compared with Chromium's run of the
    same case by `live_compare` (the events, the times within 50 ms, the states, the end),
    not as text: the numbers of two runs never are equal. The row's swb text is the report."""
    from swbtools.live_compare import compact_value, compare_case, format_reports

    for row in result.rows:
        chromium, swb_row = row.data.get("value"), row.swb_value
        if row.kind != "js" or swb_row is None or not isinstance(chromium, dict):
            continue
        try:
            swb_value = json.loads(swb_row.text)
        except json.JSONDecodeError:
            continue
        if not isinstance(swb_value, dict):
            continue
        report = compare_case(name, compact_value(chromium), swb_value)
        row.swb_value = SwbValue(
            format_reports([report]).replace("\n", " | "), outside=report.failed
        )


# --- Running ---------------------------------------------------------------


async def _new_context_page(chromium: Browser, case: Case) -> Page:
    """A page in a new browser context of `chromium` with the time zone and the
    JavaScript setting of the case (the context is closed with the
    browser)."""
    try:
        context = await browser.new_context(
            chromium, case.viewport, case.time_zone, case.javascript, case.scale
        )
    except Exception as error:
        message = first_line(error)
        raise ProbeError(f"case {case.name!r}: time zone {case.time_zone!r}: {message}") from error
    if case.now is not None:
        await browser.fix_start_time(context, case.now, case.now_frozen)
    return await context.new_page()


def _compare_with_swb(
    result: CaseResult,
    case: Case,
    binary: Path,
    tolerance: float,
    path: Path,
    directory: Path,
    url: str | None = None,
) -> None:
    """Runs swb on the case (the page at `url`, else the file `path`) and
    attaches its boxes, ink and values to the result. A JavaScript case
    runs with `--js` and `--eval` for its `js` queries."""
    extra = [JS_OPTION] if case.javascript else []
    extra += swb.scale_option(case.scale)
    # The viewport of a window case is the page area in CSS px at 100 % (the desktop's scale
    # does not divide it, and swb's zoom steps come from the case's own `xkey` steps).
    viewport = case.viewport if case.window else scaled_viewport(case.viewport, case.scale)
    if case.now is not None:
        extra += ["--now", str(int(case.now.timestamp() * 1000))]
        if case.now_frozen:
            extra.append("--virtual-time")
    if case.live or case.js_timeout_s:
        # The live cases wait with timers against the live server's clock for up to
        # `js_timeout_s`: swb runs in real time (its default; never `--virtual-time`) and
        # its `--eval` waits that long (M16 step 3a). A case with `js_timeout_s` gets the
        # same limit also without `live` (the timing cases of M23 step 1b; also the two
        # cases of `rts-frames.json`, which then wait up to 90 s instead of 30 s).
        extra += ["--timeout", str(case.js_timeout_s or JS_TIMEOUT_S)]
    swb_steps = [step for step in case.steps if "shot" not in step]
    if swb_steps:
        extra.append(f"{STEPS_OPTION}={json.dumps(swb_steps)}")
    if case.javascript:
        extra += eval_arguments(case.queries)
    wants_ink = any(query.kind in ("ink", "pixels") for query in case.queries)
    try:
        run = run_swb(binary, path, viewport, directory, wants_ink, extra, url, case.animations)
        attach_swb(result, run.dump, tolerance, run.image, case.scale)
        if case.javascript:
            attach_swb_values(result, run.stdout)
            if case.live:
                attach_live_comparison(result, case.name)
    except ProbeError as error:
        result.swb_error = str(error)


WINDOW_SKIPPED = "skipped: a window case with a fixture does not run in swb"
"""What the output says for a window case of a fixture with `--with-swb` (the other window
cases run in swb with the same steps: `xkey` and the other window steps are swb's own)."""


async def _run_window_case(
    runner: WindowRunner,
    case: Case,
    number: int,
    directory: Path,
    server: CaseServer,
    shots: Path | None,
) -> CaseResult:
    hooks = Hooks(run_steps, _run_query, first_line, JS_TIMEOUT_S)
    return await runner.run(case, number, directory, server, hooks, shots)


async def _scaled_browser(
    stack: AsyncExitStack,
    browsers: dict[tuple[float, tuple[int, int]], Browser],
    case: Case,
    chromium_args: Sequence[str],
) -> Browser:
    """The headless Chromium with the real device scale factor and the window of the case
    (`browser.launch`), started on the first case that needs it and closed with `stack`."""
    key = (case.scale, case.viewport)
    if key not in browsers:
        playwright = await stack.enter_async_context(async_playwright())
        chromium = await browser.launch(
            playwright, extra_args=chromium_args, window=case.viewport, scale=case.scale
        )
        stack.push_async_callback(browser.close, chromium)
        browsers[key] = chromium
    return browsers[key]


async def _probe_all(
    cases: Sequence[Case],
    binary: Path | None,
    tolerance: float,
    page: Page,
    directory: Path,
    shots: Path | None = None,
    chromium_args: Sequence[str] = (),
) -> list[CaseResult]:
    results = []
    chromium = page.context.browser
    if chromium is None:
        raise ProbeError("the page has no browser")
    pages = {(None, False, None, False, 1.0, None): page}
    scaled: dict[tuple[float, tuple[int, int]], Browser] = {}
    needs_server = any(case.resources or case.http or case.window for case in cases)
    server = CaseServer(directory) if needs_server else None
    runner = WindowRunner() if any(case.window for case in cases) else None
    stack = AsyncExitStack()
    try:
        if runner is not None:
            await runner.__aenter__()
        for number, case in enumerate(cases, 1):
            if case.window:
                assert runner is not None and server is not None
                result = await _run_window_case(runner, case, number, directory, server, shots)
                if binary is not None and runner.swb_target is None:
                    result.swb_skipped = WINDOW_SKIPPED
                elif binary is not None:
                    target, target_path, target_url = runner.swb_target
                    _compare_with_swb(
                        result, target, binary, tolerance, target_path, directory, target_url
                    )
                result.renderer = browser.RENDERER
                results.append(result)
                continue
            at_scale = case.scale != 1
            key = (
                case.time_zone,
                case.javascript,
                case.now,
                case.now_frozen,
                case.scale,
                case.viewport if at_scale else None,
            )
            if key not in pages:
                owner = chromium
                if at_scale:
                    # A real device scale factor is a switch of the launch: one browser per
                    # scale and window (M24 step 1c).
                    owner = await _scaled_browser(stack, scaled, case, chromium_args)
                pages[key] = await _new_context_page(owner, case)
            # Input steps get a page of their own: the mouse position of a
            # page carries over to its next document.
            case_page = await pages[key].context.new_page() if case.steps else pages[key]
            try:
                result, path, url = await probe_case(
                    case_page, directory, number, case, server, shots
                )
            finally:
                if case.steps:
                    await case_page.close()
            if binary is not None:
                _compare_with_swb(result, case, binary, tolerance, path, directory, url)
            result.renderer = browser.RENDERER
            results.append(result)
    finally:
        await stack.aclose()
        if runner is not None:
            await runner.__aexit__(None, None, None)
        if server is not None:
            server.close()
    return results


def probe(
    files: Sequence[Path],
    case_names: Sequence[str],
    swb_binary: Path | None,
    tolerance: float,
    as_json: bool,
    chromium_args: Sequence[str] = (),
    shots_dir: Path | None = None,
    compact: bool = False,
) -> int:
    """Runs the cases of the files and prints the results. Returns 1 if a
    query failed (a bad selector or expression) or if swb was compared and
    a box is outside the tolerance, 2 for a bad request. `chromium_args` are
    added to Chromium's command line (`--chromium-arg`); `shots_dir` is where
    the `shot` steps write (default `out/probe-shots/`)."""
    try:
        cases = select_cases([case for path in files for case in read_cases(path)], case_names)
    except ProbeError as error:
        log.error("%s", error)
        return 2
    if not cases:
        log.error("no cases to run")
        return 2
    shots = shots_dir or paths.out_dir() / "probe-shots"
    try:
        results = asyncio.run(
            browser.in_chromium(
                lambda page, directory: _probe_all(
                    cases, swb_binary, tolerance, page, directory, shots, chromium_args
                ),
                chromium_args,
            )
        )
    except ProbeError as error:
        log.error("%s", error)
        return 2
    print(format_json(results, compact) if as_json else format_text(results))
    skipped = sum(1 for r in results if r.swb_skipped)
    if skipped and not as_json:
        print(f"swb: {skipped} window case(s) skipped")
    if any_error(results):
        return 1
    return 1 if swb_binary is not None and any_outside(results) else 0
