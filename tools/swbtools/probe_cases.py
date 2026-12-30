"""The case files of `swbtools probe`: the case, query and resource records and
the parser of the JSON format (see `probe.py` for the format)."""

import base64
import dataclasses
import json
import re
from collections.abc import Sequence
from dataclasses import dataclass, field
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

from swbtools import browser, paths, swb
from swbtools.live_stream import FORMS, Plan
from swbtools.probe_socket import INVALID_KINDS
from swbtools.xinput import parse_keys

DEFAULT_VIEWPORT = browser.LAYOUT_VIEWPORT
QUERY_KINDS = ("boxes", "rects", "style", "js", "ink", "pixels", "watch")


class ProbeError(Exception):
    """A bad case file or an unusable request. The message says what to fix."""


def query_problem(value: str) -> str | None:
    """Why `value` is no query of a page's URL (empty, or it starts with `?` and has
    no `#`), or None if it is one."""
    if value and not value.startswith("?"):
        return "a query starts with '?'"
    if "#" in value:
        return "a query has no '#'"
    return None


# --- Case files ------------------------------------------------------------


@dataclass(frozen=True)
class Query:
    """One measurement of a case."""

    kind: str
    """One of `QUERY_KINDS`."""
    target: str
    """The CSS selector (`boxes`, `rects`, `style`, `ink`) or the expression
    (`js`)."""
    props: tuple[str, ...] = ()
    """The properties of a `style` query."""
    points: tuple[tuple[int, int], ...] = ()
    """The points of a `pixels` query: (x, y) in px from the top left of the
    element's border box (also outside the box)."""
    frame: str | None = None
    """The frame of a `js` query: CSS selectors of `iframe` elements from the
    top-level document, joined by ` >> ` (Playwright's `frame_locator`)."""
    ms: int = 0
    """How long a `watch` query takes screenshots, in ms."""
    caret: bool = False
    """True leaves the text caret in the screenshot of a `pixels` query
    (Playwright hides it otherwise)."""


@dataclass(frozen=True)
class SocketSpec:
    """How a resource answers a WebSocket handshake (M27 step 1; see
    `probe_socket.py` and the key `socket` in the module comment)."""

    actions: tuple[dict[str, Any], ...] = ()
    """The script: each action runs after its `delay_ms`."""
    protocol: str = "none"
    """Which of the client's subprotocols the answer selects: `none`, `first`
    or `last`."""
    fixed_protocol: str | None = None
    """A subprotocol that the answer always selects, also one that the client
    did not offer."""
    refuse: int | None = None
    """Answers the handshake with this status (and the resource's headers)
    instead of 101."""
    never: bool = False
    """Never answers the handshake."""
    bad_accept: bool = False
    """Sends a wrong `Sec-WebSocket-Accept`."""
    reply_close: bool = True
    """Answers the client's close frame with a close frame and ends TCP;
    false: the server neither answers nor closes (the client's closing
    handshake times out)."""
    headers: tuple[tuple[str, str], ...] = ()
    """Extra headers of the 101 answer or of the refusal."""


@dataclass(frozen=True)
class Resource:
    """A text file that the local server serves next to the page of a case."""

    name: str
    text: str
    delay_ms: int = 0
    """How long the server waits before it answers."""
    content_type: str | None = None
    """The `Content-Type`; `None` takes it from the extension."""
    status: int = 200
    """The status of the answer to every method but `OPTIONS`."""
    headers: tuple[tuple[str, str], ...] = ()
    """Extra response headers, in order (`$ORIGIN` and `$OTHER` are
    replaced)."""
    options: Any = "none"
    """The answer to `OPTIONS`: `"none"`, `"deny"`, `"permissive"` or an
    object with `status`, `headers` and `max_age`."""
    parts: tuple[tuple[int, str], ...] = ()
    """More of the body after `text`, each part after its delay in ms (M22
    step 6: a body that arrives in steps)."""
    cut: bool = False
    """The `Content-Length` promises more than the body has, and the server
    closes the connection after the last part: a connection that breaks in
    the body."""
    answers: tuple["Resource", ...] = ()
    """Per-request answers (M27 step 1, for `EventSource` reconnection): the
    first request gets the first, later requests the next, the last repeats.
    An answer without `content_type` or `headers` takes the resource's."""
    hold_ms: int = 0
    """After the last part the body stays open (no `Content-Length`) until the
    client closes or this time has passed: an event stream that stays."""
    socket: SocketSpec | None = None
    """The resource answers a WebSocket handshake with this script."""


@dataclass(frozen=True)
class Case:
    """One HTML document and what to measure in it."""

    name: str
    html: str
    viewport: tuple[int, int]
    queries: tuple[Query, ...]
    files: tuple[tuple[str, Path], ...] = ()
    """Files to copy next to the page: (published name, source path)."""
    time_zone: str | None = None
    """The IANA name of the time zone of the page, or `None` for the
    machine's zone."""
    javascript: bool = False
    """True if the scripts of the page run."""
    resources: tuple[Resource, ...] = ()
    """Files that the local HTTP server serves; with them the page loads
    over HTTP."""
    steps: tuple[dict[str, Any], ...] = ()
    """The input to send before the queries (see the module comment)."""
    animations: bool = False
    """True leaves CSS animations and transitions on (the tool otherwise
    turns them off after the load, as `reference` does)."""
    http: bool = False
    """True loads the page over HTTP from the case server, also without
    `resources`: the `files` are then served by it (media files, with `Range`
    requests; see `probe_server.py`)."""
    ranges: bool | str = True
    """False makes the case server ignore `Range` headers and send no
    `Accept-Ranges` (a server that cannot seek). `"ignore"` makes it ignore
    `Range` but send `Accept-Ranges: bytes` and `Content-Length` (a server
    that claims ranges and answers 200)."""
    serve: str | None = None
    """A hostile way to serve the media `files` (M14 feature 10a; see
    `SERVE_MODES` and `probe_server.py`)."""
    live: tuple["LiveRoute", ...] = ()
    """Files that the case server serves as live streams (M16 step 1b; needs
    `http`)."""
    js_timeout_s: int | None = None
    """How long a `js` query may run in Chromium; `None`: `probe.JS_TIMEOUT_S`."""
    now: datetime | None = None
    """The time at which the page clock starts (M17 step 1; `Date` runs on from
    there at real speed, in Chromium and in swb); `None`: the real time."""
    now_frozen: bool = False
    """True keeps `Date.now()` at `now` (swb: `--virtual-time`, so the clock
    moves only when a timer is due)."""
    query: str = ""
    """The query of the page's URL (`?demo&t=5`), in Chromium and in swb (M18
    step 1: a game that reads `location.search`); empty or starting with `?`."""
    scale: float = 1.0
    """The device scale factor (M24 steps 1a and 1c; `0 < scale <= 8`, as swb's `--scale`):
    Chromium runs the case in a browser launched with that real device scale factor and a
    window of `viewport` device px (so the CSS viewport is `viewport / scale`), swb gets
    `--scale` and the fractional `--size`. In a `window` case it is the desktop's scale
    factor (`--force-device-scale-factor`)."""
    window: bool = False
    """True runs the case in a Chromium with a window on a private X display, with input
    through the X server (`probe_window.py`); no swb run."""
    fixture: str | None = None
    """The name of a fixture (`fixtures/pages/NAME`, or `fixtures/js/NAME` with
    `fixture_js`) that a `window` case loads, with its resources, instead of `html`."""
    fixture_js: bool = False


@dataclass(frozen=True)
class LiveRoute:
    """A plain audio file that the case server serves as a live stream
    (`live_stream.LiveServer`: `HTTP/1.0 200` without a length, a burst, then the
    bit rate, every request from the start)."""

    name: str
    """The published name (a plain file name; the page uses it as a relative URL)."""
    file: Path
    burst_s: float = 20.0
    """The seconds of audio that the burst sends at once."""
    bit_rate: float | None = None
    """Bytes per second; `None`: the file's size over its audio seconds."""
    content_type: str | None = None
    """The `Content-Type`; `None`: from the extension; `""`: none is sent."""
    plan: Plan = field(default_factory=Plan)
    """The delivery (`live_stream.Plan`)."""
    form: str = "http10"
    """The shape of the response head (M16 step 3b2; `live_stream.FORMS`)."""
    length: int | str | None = None
    """A `Content-Length` to send: a number (a lie when it is larger than the stream) or
    `"real"` (the file's size); `None`: none."""
    accept_ranges: str | None = None
    """A claim of ranges (`bytes`) that the server does not honour; `None`: the form's."""


SERVE_MODES = ("stall", "endless", "endless-skip", "lie-range", "lie-total")
"""The values of a case's `serve`: `stall` holds each request of a media file
without an answer; `endless` answers 200 without a length, sends the file and
then holds the connection open; `endless-skip` sends the file and then
`free` boxes of 64 KiB (an MP4 demuxer skips them) until the client closes;
`lie-range` answers the `Range` requests after the first with a
`Content-Range` that starts one byte later than asked; `lie-total` gives
them a total that grows by one at each answer."""


def _parse_viewport(value: Any, where: str) -> tuple[int, int]:
    ok = (
        isinstance(value, list)
        and len(value) == 2
        and all(isinstance(v, int) and not isinstance(v, bool) and v > 0 for v in value)
    )
    if not ok:
        raise ProbeError(f"{where}: viewport must be [width, height] (positive integers)")
    return (value[0], value[1])


def _parse_query(item: Any, where: str) -> Query:
    if not isinstance(item, dict):
        raise ProbeError(f"{where}: a measure entry must be an object")
    kinds = [key for key in item if key in QUERY_KINDS]
    if len(kinds) != 1:
        found = ", ".join(item) or "none"
        raise ProbeError(
            f"{where}: a measure entry needs exactly one query kind"
            f" ({', '.join(QUERY_KINDS)}); its keys: {found}"
        )
    kind = kinds[0]
    extra = set(item) - {kind, "props", "points", "frame", "ms", "caret"}
    if "caret" in item and kind != "pixels":
        raise ProbeError(f"{where}: caret belongs to pixels, not {kind}")
    if "ms" in item and kind != "watch":
        raise ProbeError(f"{where}: ms belongs to watch, not {kind}")
    if extra:
        raise ProbeError(f"{where}: unknown key {sorted(extra)[0]!r} in a {kind} entry")
    frame = item.get("frame")
    if "frame" in item and kind != "js":
        raise ProbeError(f"{where}: frame belongs to js, not {kind}")
    if "frame" in item and not (isinstance(frame, str) and frame.strip()):
        raise ProbeError(f"{where}: frame must be a non-empty string (a frame path)")
    target = item[kind]
    if not isinstance(target, str) or not target.strip():
        raise ProbeError(f"{where}: {kind} must be a non-empty string")
    if kind == "pixels":
        return _parse_pixels(item, target, where)
    if kind == "watch":
        ms = item.get("ms")
        if not isinstance(ms, int) or isinstance(ms, bool) or not 0 < ms <= 60000:
            raise ProbeError(f"{where}: watch needs ms, 1 to 60000")
        return Query("watch", target, points=_parse_pixels(item, target, where).points, ms=ms)
    if "points" in item:
        raise ProbeError(f"{where}: points belongs to pixels, not {kind}")
    if kind != "style":
        if "props" in item:
            raise ProbeError(f"{where}: props belongs to style, not {kind}")
        return Query(kind, target, frame=frame)
    props = item.get("props")
    if not isinstance(props, list) or not props or not all(isinstance(p, str) for p in props):
        raise ProbeError(f"{where}: style needs props, a non-empty list of property names")
    return Query(kind, target, tuple(props))


def _parse_pixels(item: dict[str, Any], target: str, where: str) -> Query:
    if "props" in item:
        raise ProbeError(f"{where}: props belongs to style, not pixels")
    points = item.get("points")
    ok = (
        isinstance(points, list)
        and bool(points)
        and all(
            isinstance(p, list)
            and len(p) == 2
            and all(isinstance(v, int) and not isinstance(v, bool) for v in p)
            for p in points
        )
    )
    if not ok:
        raise ProbeError(f"{where}: pixels needs points, a non-empty list of [x, y] integers")
    caret = _parse_flag(item.get("caret", False), where, "caret")
    return Query("pixels", target, points=tuple((p[0], p[1]) for p in points), caret=caret)


def _parse_time_zone(value: Any, where: str) -> str | None:
    if value is None:
        return None
    if not isinstance(value, str) or not value.strip():
        raise ProbeError(f"{where}: time_zone must be a non-empty string (an IANA name)")
    return value


def _parse_flag(value: Any, where: str, key: str) -> bool:
    if not isinstance(value, bool):
        raise ProbeError(f"{where}: {key} must be true or false")
    return value


def _parse_now(value: Any, where: str) -> datetime | None:
    """The `now` key: an ISO 8601 time with an offset or `Z`, or `None`."""
    if value is None:
        return None
    if not isinstance(value, str):
        raise ProbeError(
            f"{where}: now must be an ISO 8601 string with an offset (2026-06-21T12:00:00Z)"
        )
    try:
        parsed = datetime.fromisoformat(value)
    except ValueError as error:
        raise ProbeError(f"{where}: now {value!r}: {error}") from error
    if parsed.tzinfo is None:
        raise ProbeError(f"{where}: now {value!r} needs an offset or Z")
    return parsed.astimezone(UTC)


def _parse_javascript(value: Any, where: str) -> bool:
    return _parse_flag(value, where, "javascript")


@dataclass(frozen=True)
class Page:
    """The document of a file or a case that is not given as `html` (M19 step 1b): the text of
    a file with edits, so that cases do not repeat a page of 180 KB."""

    source: Path | None = None
    """The file (relative to the repository root), or `None`."""
    replace: tuple[tuple[str, str], ...] = ()
    """The edits: each text occurs exactly once and is replaced by the other."""


def _parse_page(item: dict[str, Any], where: str, base: Page | None = None) -> Page | None:
    """The `html_file` and `html_replace` keys of a file or a case. A case's edits come after
    the file's; its `html_file` replaces the file's."""
    if "html_file" not in item and "html_replace" not in item:
        return base
    source = base.source if base else None
    replace = base.replace if base else ()
    if "html_file" in item:
        name = item["html_file"]
        if not isinstance(name, str) or not name:
            raise ProbeError(f"{where}: html_file must be a path")
        path = Path(name)
        source = path if path.is_absolute() else paths.repo_root() / path
    edits = item.get("html_replace", [])
    ok = isinstance(edits, list) and all(
        isinstance(e, list) and len(e) == 2 and all(isinstance(t, str) for t in e) and e[0] != ""
        for e in edits
    )
    if not ok:
        raise ProbeError(
            f"{where}: html_replace must be a list of [old, new] texts (old not empty)"
        )
    return Page(source, replace + tuple((e[0], e[1]) for e in edits))


def page_text(page: Page, where: str) -> str:
    """The text of a `Page`: the file with the edits applied. Raises `ProbeError` if there is no
    file, it cannot be read, or an edit's text does not occur exactly once."""
    if page.source is None:
        raise ProbeError(f"{where}: html_replace needs an html_file")
    try:
        text = page.source.read_text(encoding="utf-8")
    except OSError as error:
        raise ProbeError(
            f"{where}: cannot read {page.source}: {error.strerror or error}"
        ) from error
    except UnicodeDecodeError as error:
        raise ProbeError(f"{where}: {page.source} is not UTF-8: {error}") from error
    for old, new in page.replace:
        count = text.count(old)
        if count != 1:
            raise ProbeError(f"{where}: html_replace text {old[:60]!r} occurs {count} times, not 1")
        text = text.replace(old, new)
    return text


def _parse_case(
    item: Any,
    number: int,
    default_viewport: tuple[int, int],
    default_zone: str | None = None,
    default_javascript: bool = False,
    default_animations: bool = False,
    default_now: datetime | None = None,
    default_now_frozen: bool = False,
    default_page: Page | None = None,
    default_scale: float = 1.0,
    default_window: bool = False,
) -> Case:
    if not isinstance(item, dict):
        raise ProbeError(f"case {number}: must be an object")
    name = item.get("name")
    if not isinstance(name, str) or not name.strip():
        raise ProbeError(f"case {number}: missing name")
    where = f"case {name!r}"
    html = item.get("html")
    fixture, fixture_js = _parse_fixture(item, where)
    if fixture is not None:
        html = ""
    elif "html" not in item and (page := _parse_page(item, where, default_page)) is not None:
        html = page_text(page, where)
    elif "html" in item and ("html_file" in item or "html_replace" in item):
        raise ProbeError(f"{where}: html and html_file cannot be used together")
    if not isinstance(html, str):
        raise ProbeError(f"{where}: html must be a string")
    viewport = _parse_viewport(item["viewport"], where) if "viewport" in item else default_viewport
    measure = item.get("measure")
    if not isinstance(measure, list) or not measure:
        raise ProbeError(f"{where}: measure must be a non-empty list")
    queries = tuple(_parse_query(q, f"{where}, measure {i}") for i, q in enumerate(measure, 1))
    zone = _parse_time_zone(item["time_zone"], where) if "time_zone" in item else default_zone
    javascript = (
        _parse_javascript(item["javascript"], where) if "javascript" in item else default_javascript
    )
    animations = (
        _parse_flag(item["animations"], where, "animations")
        if "animations" in item
        else default_animations
    )
    now = _parse_now(item["now"], where) if "now" in item else default_now
    now_frozen = (
        _parse_flag(item["now_frozen"], where, "now_frozen")
        if "now_frozen" in item
        else default_now_frozen
    )
    if now_frozen and now is None:
        raise ProbeError(f"{where}: now_frozen needs now")
    query = item.get("query", "")
    if not isinstance(query, str) or query_problem(query):
        raise ProbeError(f"{where}: query must be a string that starts with ? (no #)")
    files = _parse_files(item.get("files", {}), where)
    resources = _parse_resources(item.get("resources", {}), where)
    scale = _parse_scale(item["scale"], where) if "scale" in item else default_scale
    window = _parse_flag(item["window"], where, "window") if "window" in item else default_window
    if window and not javascript:
        raise ProbeError(f"{where}: a window case needs javascript")
    if fixture is not None and not window:
        raise ProbeError(f"{where}: fixture belongs to a window case")
    steps = parse_steps(item.get("steps", []), where, window)
    if steps and not javascript:
        raise ProbeError(f"{where}: steps need javascript")
    if scale != 1 and not window and any("viewport" in step for step in steps):
        # The step is Playwright's viewport override, which would replace the real scale.
        raise ProbeError(f"{where}: a viewport step does not work in a case with a scale")
    http = _parse_flag(item.get("http", False), where, "http")
    ranges = item.get("ranges", True)
    if ranges != "ignore":
        ranges = _parse_flag(ranges, where, "ranges")
    serve = item.get("serve")
    if serve is not None and serve not in SERVE_MODES:
        raise ProbeError(f"{where}: serve must be one of {', '.join(SERVE_MODES)}")
    if serve is not None and not http:
        raise ProbeError(f"{where}: serve needs http")
    live = _parse_live(item.get("live", {}), where)
    if live and not http:
        raise ProbeError(f"{where}: live needs http")
    js_timeout = item.get("js_timeout_s")
    if js_timeout is not None and (
        not isinstance(js_timeout, int) or isinstance(js_timeout, bool) or js_timeout <= 0
    ):
        raise ProbeError(f"{where}: js_timeout_s must be a positive integer")
    return Case(
        name,
        html,
        viewport,
        queries,
        files,
        zone,
        javascript,
        resources,
        steps,
        animations,
        http,
        ranges,
        serve,
        live,
        js_timeout,
        now,
        now_frozen,
        query,
        scale,
        window,
        fixture,
        fixture_js,
    )


def _parse_scale(value: Any, where: str) -> float:
    """The `scale` key: a number above 0 and at most swb's `MAX_SCALE`."""
    if not swb.valid_scale(value):
        raise ProbeError(f"{where}: scale must be a number above 0 and at most {swb.MAX_SCALE:g}")
    return float(value)


def _parse_fixture(item: dict[str, Any], where: str) -> tuple[str | None, bool]:
    """The `fixture` and `fixture_js` keys of a case: the name of a fixture directory."""
    name = item.get("fixture")
    js = item.get("fixture_js", False)
    if name is None:
        if "fixture_js" in item:
            raise ProbeError(f"{where}: fixture_js needs fixture")
        return None, False
    if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]*", name):
        raise ProbeError(f"{where}: fixture must be the name of a fixture directory")
    if "html" in item or "html_file" in item or "html_replace" in item:
        raise ProbeError(f"{where}: fixture and html cannot be used together")
    return name, _parse_flag(js, where, "fixture_js")


# The step kinds of `swb_automation::run_steps` that the probe tool also runs
# in Chromium. `screenshot` is swb's only: the tool refuses it ("unknown
# step 'screenshot'"). `shot` is Chromium's only (`{"shot": "name"}` saves a
# screenshot of the viewport, see `probe.py`); `--with-swb` leaves it out of
# the steps that it sends to swb.
STEP_KINDS = (
    "click",
    "dblclick",
    "tripleclick",
    "rightclick",
    "middleclick",
    "hover",
    "mousedown",
    "mouseup",
    "type",
    "ime",
    "key",
    "keydown",
    "keyup",
    "wheel",
    "lockmove",
    "wait",
    "focus",
    "eval",
    "record",
    "viewport",
    "colorScheme",
    "reducedMotion",
    "back",
    "forward",
    "shot",
)
WINDOW_STEP_KINDS = ("xkey", "xkeydown", "xkeyup", "xwheel", "xnumlock", "goto", "reload")
"""The steps of the `window` cases (M24 step 1a; `probe_window.py`): input through the X
server (`xkey`, `xkeydown`, `xkeyup`, `xwheel`, `xnumlock`) and two navigations of the
browser (`goto`, `reload`). Chromium only, an error in a case without `window`."""
_POINT_STEPS = ("click", "dblclick", "tripleclick", "rightclick", "middleclick", "hover")
STEP_OPTIONS = ("modifiers", "frame", "at", "settle", "interval_ms")
"""The keys of a step that are not its kind."""
X_MODIFIERS = ("ctrl", "shift", "alt", "meta")
"""The modifiers of an `xwheel` step (names of `xinput.KEY_ALIASES`)."""
MAX_WHEEL_NOTCHES = 100


def _is_point(argument: Any) -> bool:
    return (
        isinstance(argument, list)
        and len(argument) == 2
        and all(isinstance(v, (int, float)) and not isinstance(v, bool) for v in argument)
    )


def _is_ms(value: Any, limit: int) -> bool:
    return isinstance(value, int) and not isinstance(value, bool) and 0 <= value <= limit


def _window_step_problem(kind: str, argument: Any, item: dict[str, Any]) -> str | None:
    """What is wrong with the argument and options of a window step, or `None`."""
    allowed = {
        "xkey": {"settle"},
        "xwheel": {"settle", "at", "modifiers", "interval_ms"},
    }.get(kind, set())
    options = set(item) - {kind}
    if options - allowed:
        return f"{sorted(options - allowed)[0]} does not belong to {kind}"
    if "settle" in item and not _is_ms(item["settle"], 60_000):
        return "settle is milliseconds, 0 to 60000"
    if kind in ("xkey", "xkeydown", "xkeyup"):
        try:
            parse_keys(argument if isinstance(argument, str) else "")
        except ValueError as error:
            return str(error)
    elif kind == "xwheel":
        ok = isinstance(argument, int) and not isinstance(argument, bool)
        if not ok or argument == 0 or abs(argument) > MAX_WHEEL_NOTCHES:
            return f"xwheel is a number of notches, not 0, at most {MAX_WHEEL_NOTCHES}"
        at = item.get("at")
        if not (_is_point(at) and all(v >= 0 for v in at)):
            return "xwheel needs at, [x, y] in the viewport"
        modifiers = item.get("modifiers", [])
        if not isinstance(modifiers, list) or any(m not in X_MODIFIERS for m in modifiers):
            return f"xwheel modifiers are names of {', '.join(X_MODIFIERS)}"
        if "interval_ms" in item and not _is_ms(item["interval_ms"], 5000):
            return "interval_ms is milliseconds, 0 to 5000"
    elif kind == "xnumlock":
        if not isinstance(argument, bool):
            return "xnumlock is true or false"
    elif kind == "goto":
        if not isinstance(argument, str) or not argument:
            return "goto is a URL"
    elif argument is not True:
        return "reload is true"
    return None


def parse_steps(value: Any, where: str, window: bool = False) -> tuple[dict[str, Any], ...]:
    """The `steps` of a case: objects with one key of `STEP_KINDS` (and, in a `window` case,
    of `WINDOW_STEP_KINDS`), and the options of their kind."""
    if not isinstance(value, list):
        raise ProbeError(f"{where}: steps must be a list")
    steps = []
    for number, item in enumerate(value, 1):
        if not isinstance(item, dict) or not item:
            raise ProbeError(f"{where}, step {number}: a step is an object with one key")
        modifiers = item.get("modifiers")
        frame = item.get("frame")
        rest = {k: v for k, v in item.items() if k not in STEP_OPTIONS}
        if len(rest) != 1:
            raise ProbeError(f"{where}, step {number}: a step is an object with one key")
        ((kind, argument),) = rest.items()
        if kind in WINDOW_STEP_KINDS:
            if not window:
                raise ProbeError(f'{where}, step {number}: {kind} needs "window": true')
            problem = _window_step_problem(kind, argument, item)
            if problem:
                raise ProbeError(f"{where}, step {number}: {problem}")
            steps.append(item)
            continue
        if {"at", "settle", "interval_ms"} & set(item):
            raise ProbeError(
                f"{where}, step {number}: at, settle and interval_ms belong to x steps"
            )
        if modifiers is not None and not (
            kind in _POINT_STEPS
            and isinstance(modifiers, list)
            and all(m in ("Shift", "Control", "Alt", "Meta") for m in modifiers)
        ):
            raise ProbeError(f"{where}, step {number}: bad modifiers")
        if kind not in STEP_KINDS:
            raise ProbeError(f"{where}, step {number}: unknown step {kind!r}")
        if "frame" in item and not (
            kind in _POINT_STEPS and isinstance(argument, str) and isinstance(frame, str) and frame
        ):
            raise ProbeError(
                f"{where}, step {number}: frame (a frame path) belongs to a point step"
                " with a selector"
            )
        if kind in _POINT_STEPS:
            ok = _is_point(argument) or (isinstance(argument, str) and bool(argument))
        elif kind in ("wheel", "lockmove"):
            ok = _is_point(argument)
        elif kind == "viewport":
            ok = _is_point(argument) and all(1 <= v <= 16384 for v in argument)
        elif kind == "colorScheme":
            ok = argument in ("light", "dark")
        elif kind == "reducedMotion":
            ok = argument in ("reduce", "no-preference")
        elif kind in ("back", "forward"):
            ok = argument is True
        elif kind == "wait":
            ok = isinstance(argument, int) and not isinstance(argument, bool) and argument >= 0
        elif kind in ("mousedown", "mouseup"):
            ok = argument in ("left", "middle", "right")
        elif kind == "ime":
            ok = isinstance(argument, str) and bool(
                re.fullmatch(r"(set|commit):.*|cancel", argument, re.S)
            )
        elif kind == "shot":
            ok = (
                isinstance(argument, str) and re.fullmatch(r"[A-Za-z0-9_.-]+", argument) is not None
            )
        else:
            ok = isinstance(argument, str) and bool(argument)
        if not ok:
            raise ProbeError(f"{where}, step {number}: bad argument for {kind}")
        steps.append(item)
    return tuple(steps)


_RESOURCE_KEYS = {
    "text",
    "delay_ms",
    "content_type",
    "status",
    "headers",
    "options",
    "parts",
    "cut",
    "hold_ms",
}
_ANSWER_KEYS = _RESOURCE_KEYS - {"options"}


def _parse_resources(value: Any, where: str) -> tuple[Resource, ...]:
    """The `resources` of a case: plain file names to text, delay and type."""
    if not isinstance(value, dict):
        raise ProbeError(f"{where}: resources must be an object of name to resource")
    resources = []
    for name, item in value.items():
        if not name or "/" in name or "\\" in name or name in (".", ".."):
            raise ProbeError(f"{where}: resource name {name!r} must be a plain file name")
        if not isinstance(item, dict):
            raise ProbeError(f"{where}: resource {name!r} needs a text string")
        resources.append(_parse_resource(name, item, where))
    return tuple(resources)


def _parse_resource(name: str, item: dict[str, Any], where: str) -> Resource:
    """One resource. `text` is needed unless `answers` or `socket` is given."""
    extra = set(item) - {*_RESOURCE_KEYS, "answers", "socket"}
    if extra:
        raise ProbeError(f"{where}: unknown key {sorted(extra)[0]!r} in resource {name!r}")
    if not isinstance(item.get("text", ""), str) or (
        "text" not in item and "answers" not in item and "socket" not in item
    ):
        raise ProbeError(f"{where}: resource {name!r} needs a text string")
    base = _parse_answer(name, item, where, _RESOURCE_KEYS)
    answers = item.get("answers", [])
    if not isinstance(answers, list) or not all(isinstance(a, dict) for a in answers):
        raise ProbeError(f"{where}: answers of {name!r} must be a list of objects")
    parsed = tuple(
        _inherit(
            base, _parse_answer(name, answer, f"{where}: answer {index}", _ANSWER_KEYS), answer
        )
        for index, answer in enumerate(answers)
    )
    socket = (
        _parse_socket(item["socket"], f"{where}: socket of {name!r}") if "socket" in item else None
    )
    return dataclasses.replace(base, answers=parsed, socket=socket)


def _inherit(base: Resource, answer: Resource, given: dict[str, Any]) -> Resource:
    """An answer takes the `content_type` and the `headers` of its resource
    unless it has its own. The resource's `delay_ms` applies to every
    request; an answer's own `delay_ms` comes after it."""
    return dataclasses.replace(
        answer,
        content_type=answer.content_type if "content_type" in given else base.content_type,
        headers=answer.headers if "headers" in given else base.headers,
    )


def _parse_answer(name: str, item: dict[str, Any], where: str, allowed: set[str]) -> Resource:
    """The keys that a resource and each of its answers share."""
    extra = set(item) - allowed - {"answers", "socket"}
    if extra:
        raise ProbeError(f"{where}: unknown key {sorted(extra)[0]!r} in resource {name!r}")
    text = item.get("text", "")
    if not isinstance(text, str):
        raise ProbeError(f"{where}: text of {name!r} must be a string")
    delay = _parse_ms(item.get("delay_ms", 0), f"{where}: delay_ms of {name!r}")
    kind = item.get("content_type")
    if kind is not None and (not isinstance(kind, str) or not kind):
        raise ProbeError(f"{where}: content_type of {name!r} must be a non-empty string")
    status = _parse_status(item.get("status", 200), f"{where}: status of {name!r}")
    headers = _parse_headers(item.get("headers", {}), f"{where}: headers of {name!r}")
    options = _parse_options(item.get("options", "none"), f"{where}: options of {name!r}")
    parts = _parse_parts(item.get("parts", []), f"{where}: parts of {name!r}")
    cut = item.get("cut", False)
    if not isinstance(cut, bool):
        raise ProbeError(f"{where}: cut of {name!r} must be true or false")
    hold = _parse_ms(item.get("hold_ms", 0), f"{where}: hold_ms of {name!r}")
    return Resource(name, text, delay, kind, status, headers, options, parts, cut, hold_ms=hold)


def _parse_ms(value: Any, where: str) -> int:
    if not isinstance(value, int) or isinstance(value, bool) or not 0 <= value <= 10_000:
        raise ProbeError(f"{where} must be 0 to 10000")
    return value


_SOCKET_KEYS = {
    "actions",
    "protocol",
    "fixed_protocol",
    "refuse",
    "never",
    "bad_accept",
    "reply_close",
    "headers",
}
_ACTION_KEYS = (
    "send",
    "binary",
    "fragments",
    "ping",
    "pong",
    "echo",
    "wait",
    "close",
    "drop",
    "hold",
    "invalid",
    "raw",
)


def _parse_socket(value: Any, where: str) -> SocketSpec:
    """The `socket` of a resource (see the module comment)."""
    if not isinstance(value, dict) or set(value) - _SOCKET_KEYS:
        raise ProbeError(f"{where} must be an object with the keys {sorted(_SOCKET_KEYS)}")
    protocol = value.get("protocol", "none")
    if protocol not in ("none", "first", "last"):
        raise ProbeError(f"{where}: protocol must be none, first or last")
    fixed = value.get("fixed_protocol")
    if fixed is not None and not isinstance(fixed, str):
        raise ProbeError(f"{where}: fixed_protocol must be a string")
    refuse = value.get("refuse")
    if refuse is not None:
        refuse = _parse_status(refuse, f"{where}: refuse")
    for key in ("never", "bad_accept", "reply_close"):
        if not isinstance(value.get(key, False), bool):
            raise ProbeError(f"{where}: {key} must be true or false")
    actions = value.get("actions", [])
    if not isinstance(actions, list) or len(actions) > 100:
        raise ProbeError(f"{where}: actions must be a list of at most 100")
    return SocketSpec(
        tuple(_parse_action(a, f"{where}: action {i}") for i, a in enumerate(actions)),
        protocol,
        fixed,
        refuse,
        value.get("never", False),
        value.get("bad_accept", False),
        value.get("reply_close", True),
        _parse_headers(value.get("headers", {}), f"{where}: headers"),
    )


def _parse_action(item: Any, where: str) -> dict[str, Any]:
    """One action of a socket script: `delay_ms` and one action key."""
    if not isinstance(item, dict):
        raise ProbeError(f"{where} must be an object")
    keys = [key for key in item if key in _ACTION_KEYS]
    allowed = {"delay_ms", *keys, *(["timeout_ms"] if keys in (["wait"], ["close"]) else [])}
    if len(keys) != 1 or set(item) - allowed:
        raise ProbeError(f"{where}: one of {', '.join(_ACTION_KEYS)} (and delay_ms) is needed")
    key = keys[0]
    argument = item[key]
    if "delay_ms" in item:
        _parse_ms(item["delay_ms"], f"{where}: delay_ms")
    if "timeout_ms" in item:
        _parse_ms(item["timeout_ms"], f"{where}: timeout_ms")
    if not _action_argument_ok(key, argument):
        raise ProbeError(f"{where}: bad argument for {key}")
    return dict(item)


def _is_base64(value: Any) -> bool:
    if not isinstance(value, str):
        return False
    try:
        base64.b64decode(value, validate=True)
    except ValueError:
        return False
    return True


def _action_argument_ok(key: str, argument: Any) -> bool:
    """Whether the argument of a socket action has the right form."""
    if key in ("send", "ping", "pong"):
        return (
            isinstance(argument, str)
            and len(argument) <= 1 << 20
            and (key == "send" or len(argument.encode()) <= 125)
        )
    if key in ("binary", "raw"):
        return _is_base64(argument) and len(argument) <= 1 << 22
    if key in ("echo", "hold"):
        return isinstance(argument, bool)
    if key == "wait":
        return isinstance(argument, int) and not isinstance(argument, bool) and argument >= 0
    if key == "drop":
        return argument is True or argument == "reset"
    if key == "invalid":
        return argument in INVALID_KINDS
    if key == "close":
        return (
            isinstance(argument, dict)
            and not set(argument) - {"code", "reason"}
            and (
                "code" not in argument
                or (
                    isinstance(argument["code"], int)
                    and not isinstance(argument["code"], bool)
                    and 0 <= argument["code"] <= 65535
                )
            )
            and isinstance(argument.get("reason", ""), str)
            and ("reason" not in argument or "code" in argument)
        )
    if key == "fragments":
        return _fragments_ok(argument)
    return False


def _fragments_ok(argument: Any) -> bool:
    if not isinstance(argument, dict) or set(argument) - {
        "kind",
        "parts",
        "ping_between",
        "gap_ms",
    }:
        return False
    parts = argument.get("parts")
    binary = argument.get("kind", "text") == "binary"
    return (
        argument.get("kind", "text") in ("text", "binary")
        and isinstance(parts, list)
        and 1 <= len(parts) <= 1000
        and all(_is_base64(p) if binary else isinstance(p, str) for p in parts)
        and isinstance(argument.get("ping_between", False), bool)
        and isinstance(argument.get("gap_ms", 0), int)
        and 0 <= argument.get("gap_ms", 0) <= 1000
    )


def _parse_parts(value: Any, where: str) -> tuple[tuple[int, str], ...]:
    """The later parts of a body: a list of `[delay_ms, text]`."""
    if not isinstance(value, list):
        raise ProbeError(f"{where} must be a list of [delay_ms, text]")
    parts = []
    for item in value:
        ok = (
            isinstance(item, list)
            and len(item) == 2
            and isinstance(item[0], int)
            and not isinstance(item[0], bool)
            and 0 <= item[0] <= 10_000
            and isinstance(item[1], str)
        )
        if not ok:
            raise ProbeError(f"{where}: each part must be [delay_ms 0 to 10000, text]")
        parts.append((item[0], item[1]))
    return tuple(parts)


def _parse_status(value: Any, where: str) -> int:
    if not isinstance(value, int) or isinstance(value, bool) or not 100 <= value <= 599:
        raise ProbeError(f"{where} must be 100 to 599")
    return value


def _parse_headers(value: Any, where: str) -> tuple[tuple[str, str], ...]:
    """Response headers: an object of name to a string or a list of strings."""
    if not isinstance(value, dict):
        raise ProbeError(f"{where} must be an object")
    pairs = []
    for name, item in value.items():
        values = [item] if isinstance(item, str) else item
        if not name or not isinstance(values, list) or not all(isinstance(v, str) for v in values):
            raise ProbeError(f"{where}: {name!r} must be a string or a list of strings")
        pairs.extend((name, v) for v in values)
    return tuple(pairs)


def _parse_options(value: Any, where: str) -> Any:
    """The answer to `OPTIONS`: a keyword or `{status, headers, max_age}`."""
    if value in ("none", "deny", "permissive"):
        return value
    if not isinstance(value, dict) or set(value) - {"status", "headers", "max_age"}:
        raise ProbeError(f"{where} must be none, deny, permissive or an object")
    result: dict[str, Any] = {}
    if "status" in value:
        result["status"] = _parse_status(value["status"], f"{where}: status")
    if "headers" in value:
        result["headers"] = _parse_headers(value["headers"], f"{where}: headers")
    if "max_age" in value:
        max_age = value["max_age"]
        if not isinstance(max_age, int) or isinstance(max_age, bool) or max_age < 0:
            raise ProbeError(f"{where}: max_age must be a non-negative integer")
        result["max_age"] = max_age
    return result


_PLAN_KEYS = {
    "burst": bool,
    "initial_s": (int, float),
    "rate": (int, float),
    "catch_up": bool,
    "loop": bool,
    "close_at": (int, float),
    "reset": bool,
    "silent": bool,
}


def _parse_plan(value: Any, where: str) -> Plan:
    """The `plan` of a live route: the options of `live_stream.Plan` by name;
    `pauses` is a list of `[at, seconds]`."""
    if not isinstance(value, dict):
        raise ProbeError(f"{where}: plan must be an object")
    extra = set(value) - {*_PLAN_KEYS, "pauses"}
    if extra:
        raise ProbeError(f"{where}: unknown plan option {sorted(extra)[0]!r}")
    options: dict[str, Any] = {}
    for key, kind in _PLAN_KEYS.items():
        if key in value:
            item = value[key]
            if not isinstance(item, kind) or (kind is not bool and isinstance(item, bool)):
                raise ProbeError(f"{where}: plan option {key!r} has the wrong type")
            options[key] = item
    pauses = value.get("pauses", [])
    ok = isinstance(pauses, list) and all(
        isinstance(p, list)
        and len(p) == 2
        and all(isinstance(v, (int, float)) and not isinstance(v, bool) for v in p)
        for p in pauses
    )
    if not ok:
        raise ProbeError(f"{where}: pauses must be a list of [at, seconds]")
    if options.get("rate", 1.0) <= 0:
        raise ProbeError(f"{where}: plan rate must be above 0")
    return Plan(pauses=tuple((float(a), float(s)) for a, s in pauses), **options)


_LIVE_ROUTE_KEYS = {
    "file",
    "burst_s",
    "bit_rate",
    "content_type",
    "plan",
    "form",
    "length",
    "accept_ranges",
}


def _parse_live(value: Any, where: str) -> tuple[LiveRoute, ...]:
    """The `live` routes of a case: a published name to `{file, burst_s, bit_rate,
    content_type, plan}`."""
    if not isinstance(value, dict):
        raise ProbeError(f"{where}: live must be an object of name to route")
    routes = []
    for name, item in value.items():
        if not name or "/" in name or "\\" in name or name in (".", ".."):
            raise ProbeError(f"{where}: live name {name!r} must be a plain file name")
        if not isinstance(item, dict) or not isinstance(item.get("file"), str):
            raise ProbeError(f"{where}: live route {name!r} needs a file path")
        extra = set(item) - _LIVE_ROUTE_KEYS
        if extra:
            raise ProbeError(f"{where}: unknown key {sorted(extra)[0]!r} in live route {name!r}")
        burst_s = item.get("burst_s", 20.0)
        bit_rate = item.get("bit_rate")
        kind = item.get("content_type")
        numbers_ok = all(
            v is None or (isinstance(v, (int, float)) and not isinstance(v, bool) and v >= 0)
            for v in (burst_s, bit_rate)
        )
        if not numbers_ok or burst_s is None or bit_rate == 0:
            raise ProbeError(
                f"{where}: burst_s of {name!r} must be a number from 0, bit_rate one above 0"
            )
        if kind is not None and not isinstance(kind, str):
            raise ProbeError(f"{where}: content_type of {name!r} must be a string")
        form = item.get("form", "http10")
        length = item.get("length")
        ranges = item.get("accept_ranges")
        if form not in FORMS:
            raise ProbeError(f"{where}: form of {name!r} must be one of {', '.join(FORMS)}")
        length_ok = (
            length is None
            or length == "real"
            or (isinstance(length, int) and not isinstance(length, bool) and length >= 0)
        )
        if not length_ok:
            raise ProbeError(f'{where}: length of {name!r} must be a number or "real"')
        if ranges is not None and not isinstance(ranges, str):
            raise ProbeError(f"{where}: accept_ranges of {name!r} must be a string")
        path = Path(item["file"])
        plan = _parse_plan(item.get("plan", {}), f"{where}, live route {name!r}")
        full = path if path.is_absolute() else paths.repo_root() / path
        routes.append(
            LiveRoute(name, full, float(burst_s), bit_rate, kind, plan, form, length, ranges)
        )
    return tuple(routes)


def _parse_files(value: Any, where: str) -> tuple[tuple[str, Path], ...]:
    """The `files` of a case. Published names are plain file names."""
    if not isinstance(value, dict):
        raise ProbeError(f"{where}: files must be an object of name to source path")
    files = []
    for name, source in value.items():
        if not name or "/" in name or "\\" in name or name in (".", ".."):
            raise ProbeError(f"{where}: file name {name!r} must be a plain file name")
        if not isinstance(source, str) or not source:
            raise ProbeError(f"{where}: the source of {name!r} must be a path")
        path = Path(source)
        files.append((name, path if path.is_absolute() else paths.repo_root() / path))
    return tuple(files)


def parse_cases(text: str, origin: str = "case file") -> list[Case]:
    """Parses and validates the text of a case file."""
    try:
        data = json.loads(text)
    except json.JSONDecodeError as error:
        raise ProbeError(f"{origin}: not valid JSON: {error}") from error
    try:
        return _parse_data(data)
    except ProbeError as error:
        raise ProbeError(f"{origin}: {error}") from error


def _parse_data(data: Any) -> list[Case]:
    if not isinstance(data, dict) or not isinstance(data.get("cases"), list):
        raise ProbeError('the top level must be an object with a "cases" list')
    viewport = _parse_viewport(data["viewport"], "file") if "viewport" in data else DEFAULT_VIEWPORT
    zone = _parse_time_zone(data.get("time_zone"), "file")
    javascript = _parse_javascript(data.get("javascript", False), "file")
    animations = _parse_flag(data.get("animations", False), "file", "animations")
    now = _parse_now(data.get("now"), "file")
    now_frozen = _parse_flag(data.get("now_frozen", False), "file", "now_frozen")
    scale = _parse_scale(data["scale"], "file") if "scale" in data else 1.0
    window = _parse_flag(data.get("window", False), "file", "window")
    page = _parse_page(data, "file")
    if page is not None and page.source is not None:
        # Check the file's own page even when every case has its own `html`.
        page_text(page, "file")
    cases = [
        _parse_case(
            item, i, viewport, zone, javascript, animations, now, now_frozen, page, scale, window
        )
        for i, item in enumerate(data["cases"], 1)
    ]
    seen: set[str] = set()
    for case in cases:
        if case.name in seen:
            raise ProbeError(f"duplicate case name {case.name!r}")
        seen.add(case.name)
    return cases


def read_cases(path: Path) -> list[Case]:
    """Reads a case file."""
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as error:
        raise ProbeError(f"{path}: cannot read: {error.strerror or error}") from error
    return parse_cases(text, str(path))


def select_cases(cases: Sequence[Case], names: Sequence[str]) -> list[Case]:
    """Returns the cases with the given names (all if `names` is empty), in
    file order. Raises `ProbeError` for a name that no case has."""
    known = {case.name for case in cases}
    unknown = [name for name in names if name not in known]
    if unknown:
        raise ProbeError(f"unknown case {unknown[0]!r} (known: {', '.join(sorted(known))})")
    return [case for case in cases if not names or case.name in names]
