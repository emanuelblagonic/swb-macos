"""`swbtools gui-zoom --robust`: the second set of checks of page zoom in swb's GUI,
on a private X server (M24 step 6a, ADR 0063 section 6, docs/testing.md "GUI page
zoom").

The 54 checks of `gui_zoom` test each part of the zoom on a small page. This set
is for what goes wrong when the zoom meets a busy or unusual page: fast key
presses, the extremes (500 % and 25 %) on a real page, a zoom while the page
loads, fullscreen, a locked pointer, a WebGL canvas and a video. Every case
starts its own `Xvfb` and GUI (`gui_checks.gui_session`) and reads the page through
the automation server. Every case fails on

- a panic in the GUI's log,
- a GUI that does not answer `page.evaluate` within `ANSWER_S` (10 s),
- a wrong zoom (`page.info` zoom and `devicePixelRatio` at each point),

and has its own checks (below, in the `CASES` table). A case that the build cannot
run (the WebGL case needs the feature `webgl`, the video case the feature `media`,
read from `swb --version`) or whose fixture is missing is reported as "skipped",
never as passed. The WebGL case runs the GPU process on llvmpipe only
(`webgl.swb_llvmpipe_environment`); the video case is silent (`--no-audio-output`,
an empty `PIPEWIRE_RUNTIME_DIR`, a file without an audio track).

Every process that the tool starts is stopped by its PID, also after an error.
"""

import contextlib
import json
import re
import shutil
import struct
import tempfile
import threading
import time
import zlib
from collections.abc import Callable, Iterator
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

from swbtools import automation, live_stream, paths, pw_private, swb, webgl
from swbtools.compare import parse_captured
from swbtools.gui_checks import Result, click_at, gui_session, move_by
from swbtools.gui_latency import RUST_LOG, TOOLBAR_HEIGHT
from swbtools.gui_pointer_lock import CANVAS as LOCK_CANVAS
from swbtools.gui_pointer_lock import PAGE as LOCK_PAGE
from swbtools.gui_zoom import Gui, serve
from swbtools.hostile import has_media, has_webgl
from swbtools.pages import read_meta
from swbtools.xinput import XDisplay, XError

ANSWER_S = 10.0
"""A GUI that does not answer `page.evaluate` or `page.info` in this time has hung."""

WINDOW = (800, 600)
"""The window of the small pages, in pixels."""

WIKIPEDIA_WINDOW = (1280, 900)
"""The window of the fixtures' cases (as `gui-latency`)."""

PAGE_ZOOMS = (0.25, 5.0)
"""The extremes of the zoom (`MIN_ZOOM` and `MAX_ZOOM` of `page/zoom.rs`)."""

SILENT_VIDEO = "mp4-h264-video-only.mp4"
"""The video of the video case: a file of `fixtures/media/` without an audio track."""

WEBGL_PAGE = """<!DOCTYPE html>
<meta charset="utf-8">
<title>webgl zoom</title>
<style>body{margin:0}canvas{display:block;width:200px;height:100px}</style>
<canvas id="c"></canvas>
<script>
var S = {frames: 0, resizes: 0, error: null};
var c = document.getElementById('c');
var gl = c.getContext('webgl2');
if (!gl) S.error = 'no webgl2 context';
function fit() {
  c.width = Math.round(c.clientWidth * devicePixelRatio);
  c.height = Math.round(c.clientHeight * devicePixelRatio);
  if (gl) gl.viewport(0, 0, c.width, c.height);
  S.resizes++;
}
window.addEventListener('resize', fit);
fit();
function draw(t) {
  if (gl) {
    gl.clearColor((t / 1000) % 1, 0.3, 0.6, 1);
    gl.clear(gl.COLOR_BUFFER_BIT);
  }
  S.frames++;
  requestAnimationFrame(draw);
}
requestAnimationFrame(draw);
function state() {
  return JSON.stringify({
    frames: S.frames, resizes: S.resizes, error: S.error, width: c.width, height: c.height,
    drawingWidth: gl ? gl.drawingBufferWidth : -1, drawingHeight: gl ? gl.drawingBufferHeight : -1,
    clientWidth: c.clientWidth, dpr: devicePixelRatio
  });
}
</script>
"""

VIDEO_PAGE = """<!DOCTYPE html>
<meta charset="utf-8">
<title>video zoom</title>
<style>body{margin:0}video{display:block;width:50vw}</style>
<video id="v" src="video.mp4" muted autoplay loop playsinline></video>
<script>
var v = document.getElementById('v');
var S = {advance: 0, last: 0, errors: 0};
v.addEventListener('error', function () { S.errors++; });
// The video loops: the time that it moved forward, summed over short intervals.
setInterval(function () {
  var now = v.currentTime;
  if (now > S.last) S.advance += now - S.last;
  S.last = now;
}, 50);
function state() {
  var r = v.getBoundingClientRect();
  return JSON.stringify({
    advance: S.advance, time: v.currentTime, paused: v.paused, errors: S.errors,
    ready: v.readyState, box: [r.left, r.top, r.width, r.height], dpr: devicePixelRatio,
    iw: innerWidth
  });
}
</script>
"""

FULLSCREEN_PAGE = """<!DOCTYPE html>
<meta charset="utf-8">
<title>fullscreen zoom</title>
<style>body{margin:0}#go{position:absolute;left:20px;top:20px;width:120px;height:40px}
#box{width:300px;height:200px;background:#8ac;position:absolute;left:20px;top:100px}</style>
<button id="go">go</button>
<div id="box"></div>
<script>
var S = {clicks: 0, last: null, boxClicks: 0};
document.getElementById('go').addEventListener('click', function () {
  document.getElementById('box').requestFullscreen().catch(function () { S.fsError = true; });
});
document.getElementById('box').addEventListener('click', function (e) {
  S.boxClicks++; S.last = [e.clientX, e.clientY]; S.target = e.target.id;
});
function state() {
  var f = document.fullscreenElement;
  return JSON.stringify(Object.assign({}, S, {
    fullscreen: f ? f.id : null, dpr: devicePixelRatio, iw: innerWidth, ih: innerHeight
  }));
}
</script>
"""

CLICK_PROBE = """
window.__clicks = [];
document.addEventListener('click', function (e) {
  window.__clicks.push([e.clientX, e.clientY, e.target.tagName]);
  e.preventDefault();
}, true);
"""
"""Installed in a script page: records each click and keeps a link from navigating."""

CLICK_TARGETS = """(function () {
  var found = [];
  var all = document.querySelectorAll('a[href], button');
  for (var i = 0; i < all.length && found.length < 60; i++) {
    var r = all[i].getBoundingClientRect();
    if (r.width >= 6 && r.height >= 6) found.push(i);
  }
  return found;
})()"""
"""The indexes of the first links and buttons that have a box of at least 6 x 6 CSS px."""

TARGET_BOX = """(function (i) {
  var e = document.querySelectorAll('a[href], button')[i];
  e.scrollIntoView({block: 'center', inline: 'center'});
  var r = e.getBoundingClientRect();
  var x = r.left + r.width / 2, y = r.top + r.height / 2;
  var hit = document.elementFromPoint(x, y);
  return {x: x, y: y, tag: hit ? hit.tagName : null,
    ok: !!hit && (hit === e || e.contains(hit)), inView:
    x >= 0 && y >= 0 && x < innerWidth && y < innerHeight};
})(%d)"""
"""The centre of a link or button after it is scrolled into view, and whether a click
there reaches it."""


class Unresponsive(Exception):
    """The GUI did not answer within `ANSWER_S`."""


@dataclass
class Context:
    """What a case needs."""

    binary: Path
    scratch: Path
    media: bool
    webgl: bool


class RobustGui(Gui):
    """`gui_zoom.Gui` whose calls to the automation server give up after `ANSWER_S`."""

    def call(self, method: str, **params: Any) -> Any:
        """A call of the automation server; raises `Unresponsive` after `ANSWER_S`."""
        try:
            return self.browser.call(method, timeout_s=ANSWER_S, **params)
        except TimeoutError as error:
            raise Unresponsive(f"no answer to {method} in {ANSWER_S:g} s") from error

    def eval(self, expression: str) -> Any:
        """The value of a JavaScript expression (through `JSON.stringify`)."""
        value = self.call("page.evaluate", expression=f"JSON.stringify({expression})")["value"]
        return json.loads(value) if value not in (None, "undefined") else None

    def page_state(self) -> dict[str, Any]:
        """The record of the page's `state()`."""
        return dict(self.eval("JSON.parse(state())"))

    def dpr(self) -> float:
        """`devicePixelRatio` of the page."""
        return float(self.eval("devicePixelRatio"))

    def frames(self, result: Result) -> int:
        """The number of presented frames in the GUI's log so far."""
        return sum(" frame at=" in line for line in result.log_lines)

    def wait_frame(self, result: Result, before: int, timeout_s: float = 5.0) -> bool:
        """Polls the log until it has a frame after `before`; whether it has."""
        deadline = time.monotonic() + timeout_s
        while self.frames(result) <= before and time.monotonic() < deadline:
            time.sleep(0.05)
        return self.frames(result) > before


def expect_zoom(
    gui: RobustGui, result: Result, label: str, zoom: float, stable_s: float = 0.5
) -> None:
    """Waits for `zoom`, then `stable_s` more and reads again (a press that is still queued
    would change it), and checks the zoom and `devicePixelRatio`."""
    got = gui.wait_zoom(zoom, 10.0)
    if abs(got - zoom) < 1e-6:
        time.sleep(stable_s)
        later = gui.zoom()
    else:
        later = got
    dpr = gui.dpr()
    result.expect(
        f"{label}: the zoom is {zoom:g} and devicePixelRatio follows",
        abs(got - zoom) < 1e-6 and abs(later - zoom) < 1e-6 and abs(dpr - zoom) < 1e-4,
        f"zoom {got}, {stable_s:g} s later {later}, devicePixelRatio {dpr}",
    )


def press_zoom_keys(display: XDisplay, key: str, count: int, gap_s: float = 0.02) -> None:
    """`count` presses of Ctrl and `key` (each a press and a release), `gap_s` apart, with
    Control held for all of them."""
    display.key_event("Control_L", True)
    try:
        for _ in range(count):
            display.key_event(key, True)
            display.key_event(key, False)
            time.sleep(gap_s)
    finally:
        display.key_event("Control_L", False)
    display.sync()


def fixture_arguments(fixture: Path, javascript: bool) -> list[str]:
    """The swb arguments that replay a fixture as `gui-latency` does (the test fonts, the
    fixture's clock with JavaScript)."""
    meta = read_meta(fixture)
    arguments = ["--replay", str(fixture), "--test-fonts"]
    if javascript:
        now = round(parse_captured(meta.captured).timestamp() * 1000)
        arguments += ["--js", "--now", str(now)]
    return [*arguments, meta.url]


@contextlib.contextmanager
def open_gui(
    context: Context,
    result: Result,
    arguments: list[str],
    window: tuple[int, int],
    environment: dict[str, str | None] | None = None,
    wait_load: bool = True,
) -> Iterator[RobustGui]:
    """The GUI of `context.binary` with `arguments` on a private X server, with a window of
    `window`; waits for the load (unless `wait_load` is false) and gives the keyboard focus
    to the window. At the end, checks that the GUI still answers."""
    with (
        gui_session(context.binary, arguments, result, window, environment) as (
            display,
            win,
            address,
        ),
        automation.Browser(address) as browser,
    ):
        if wait_load and not browser.wait_for_load(60_000):
            raise RuntimeError("the page did not load in time")
        display.focus(win)
        time.sleep(0.5)
        gui = RobustGui(display, win, browser, result)
        yield gui
        gui.eval("1 + 1")
        result.expect("the GUI answers page.evaluate at the end", True)


# ----- Case 1: fast presses on the Wikipedia fixture -----


def scroll_checks(gui: RobustGui, result: Result, label: str, zoom: float) -> None:
    """Page Down and the wheel move `scrollY` and present a frame, at `zoom`."""
    gui.call("page.setZoom", zoom=zoom)
    expect_zoom(gui, result, label, zoom)
    gui.settle(0.5)
    room = gui.eval("document.documentElement.scrollHeight - innerHeight")
    result.notes[f"scroll_room_css_px_at_{zoom:g}"] = round(room, 1)
    if room < 2:
        result.expect(
            f"{label}: the page can scroll (scrollHeight above innerHeight)",
            False,
            f"room {room}",
        )
        return
    gui.run("window.scrollTo(0, 0)")
    gui.settle(0.3)
    before = gui.frames(result)
    gui.display.key("Next")
    deadline = time.monotonic() + 5
    while gui.eval("scrollY") <= 0 and time.monotonic() < deadline:
        time.sleep(0.1)
    moved = gui.eval("scrollY")
    result.expect(f"{label}: Page Down moves scrollY", moved > 0, f"scrollY {moved}")
    presented = gui.wait_frame(result, before)
    result.expect(
        f"{label}: Page Down presents a frame",
        presented,
        f"frames {before} -> {gui.frames(result)}",
    )
    centre = (WIKIPEDIA_WINDOW[0] // 2, TOOLBAR_HEIGHT + 300)
    start = gui.eval("scrollY")
    before = gui.frames(result)
    gui.wheel(*centre, 3)
    deadline = time.monotonic() + 5
    while gui.eval("scrollY") <= start and time.monotonic() < deadline:
        time.sleep(0.1)
    after = gui.eval("scrollY")
    result.expect(f"{label}: the wheel moves scrollY", after > start, f"scrollY {start} -> {after}")
    presented = gui.wait_frame(result, before)
    result.expect(
        f"{label}: the wheel presents a frame",
        presented,
        f"frames {before} -> {gui.frames(result)}",
    )


def case_fast_presses(context: Context, result: Result) -> None:
    """12 fast Ctrl+=, 20 fast Ctrl+-, Ctrl+0; then scrolling at 500 % and 25 %."""
    fixture = paths.fixture_dir("wikipedia-web-browser")
    arguments = fixture_arguments(fixture, True)
    with open_gui(context, result, arguments, WIKIPEDIA_WINDOW) as gui:
        press_zoom_keys(gui.display, "equal", 12)
        expect_zoom(gui, result, "after 12 presses of Ctrl+=", 5.0)
        press_zoom_keys(gui.display, "minus", 20)
        expect_zoom(gui, result, "after 20 presses of Ctrl+-", 0.25)
        gui.chord(["Control_L", "0"])
        expect_zoom(gui, result, "after Ctrl+0", 1.0)
        scroll_checks(gui, result, "at 500 %", 5.0)
        scroll_checks(gui, result, "at 25 %", 0.25)
        gui.call("page.setZoom", zoom=1.0)
        expect_zoom(gui, result, "at the end", 1.0)


# ----- Case 2: the extremes on a script page -----


def click_a_target(gui: RobustGui, result: Result, label: str) -> None:
    """Clicks a link or a button of the page and checks that the page got the click there."""
    gui.run("window.scrollTo(0, 0)")
    gui.settle(0.3)
    scale = gui.dpr()
    for index in gui.eval(CLICK_TARGETS):
        box = gui.eval(TARGET_BOX % index)
        if box["ok"] and box["inView"]:
            break
    else:
        result.expect(f"{label}: a link or button is in the view", False, "none found")
        return
    gui.settle(0.3)
    box = gui.eval(TARGET_BOX % index)
    x, y = gui.to_window(box["x"], box["y"], scale, TOOLBAR_HEIGHT)
    before = len(gui.eval("window.__clicks"))
    click_at(gui.display, x, y)
    deadline = time.monotonic() + 5
    while len(gui.eval("window.__clicks")) <= before and time.monotonic() < deadline:
        time.sleep(0.1)
    clicks = gui.eval("window.__clicks")
    last = clicks[-1] if len(clicks) > before else None
    result.expect(
        f"{label}: the page got the click at the element",
        last is not None
        and abs(last[0] - box["x"]) <= 1.5 / scale + 0.5
        and abs(last[1] - box["y"]) <= 1.5 / scale + 0.5
        and last[2] == box["tag"],
        f"click {last}, element centre ({box['x']:.2f}, {box['y']:.2f}) on {box['tag']}, "
        f"scale {scale}",
    )


def case_script_page_extremes(context: Context, result: Result) -> None:
    """The GitHub fixture with JavaScript at 500 % and 25 %: a click, then Ctrl+0."""
    fixture = paths.fixture_directory("github-swb", True)
    arguments = fixture_arguments(fixture, True)
    with open_gui(context, result, arguments, WIKIPEDIA_WINDOW) as gui:
        gui.run(CLICK_PROBE)
        for zoom in PAGE_ZOOMS:
            label = f"at {zoom * 100:g} %"
            gui.call("page.setZoom", zoom=zoom)
            expect_zoom(gui, result, label, zoom)
            gui.settle(1.0)
            click_a_target(gui, result, label)
        gui.chord(["Control_L", "0"])
        expect_zoom(gui, result, "after Ctrl+0", 1.0)


# ----- Case 3: a zoom while the page loads -----


def png(size: int = 20) -> bytes:
    """A small grey PNG picture."""

    def chunk(kind: bytes, data: bytes) -> bytes:
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    rows = b"".join(b"\x00" + b"\x80" * size for _ in range(size))
    header = struct.pack(">IIBBBBB", size, size, 8, 0, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(rows))
        + chunk(b"IEND", b"")
    )


class LoadServer:
    """A local server whose page arrives in two halves: the head and the first half of the
    body at once, the rest after `PAUSE_S`; its image arrives `IMAGE_S` after the page's
    request."""

    PAUSE_S = 3.0
    IMAGE_S = 4.0
    FIRST = (
        b'<!DOCTYPE html><meta charset="utf-8"><title>load</title>'
        b"<style>body{margin:0}.v{height:10px;background:#cde}</style>"
        b'<div id="v0" class="v" style="width:100vw"></div>'
        b'<img id="img" src="/slow.png" width="20" height="20"><p>first half</p>'
    )
    SECOND = b'<div id="v1" class="v" style="width:100vw"></div><p id="end">second half</p>'

    def __init__(self) -> None:
        server = self
        self.started: list[float] = []
        """The time of each request of the page."""
        lock = threading.Lock()

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: object) -> None:
                """Logs nothing."""

            def do_GET(self) -> None:
                try:
                    if self.path.startswith("/slow.png"):
                        with lock:
                            origin = server.started[-1] if server.started else time.monotonic()
                        time.sleep(max(0.0, origin + server.IMAGE_S - time.monotonic()))
                        self.send_response(200)
                        self.send_header("Content-Type", "image/png")
                        self.end_headers()
                        self.wfile.write(png())
                        return
                    with lock:
                        server.started.append(time.monotonic())
                    self.send_response(200)
                    self.send_header("Content-Type", "text/html; charset=utf-8")
                    self.end_headers()
                    self.wfile.write(server.FIRST)
                    self.wfile.flush()
                    time.sleep(server.PAUSE_S)
                    self.wfile.write(server.SECOND)
                except OSError:
                    pass

        self._http = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self._http.daemon_threads = True
        threading.Thread(target=self._http.serve_forever, daemon=True).start()

    @property
    def url(self) -> str:
        """The URL of the page."""
        return f"http://127.0.0.1:{self._http.server_address[1]}/page.html"

    def close(self) -> None:
        self._http.shutdown()
        self._http.server_close()


def layout_matches(gui: RobustGui, result: Result, label: str) -> None:
    """Elements of `100vw` are `innerWidth` wide (within 1 px), in both halves of the page."""
    widths = gui.eval(
        "[innerWidth, document.getElementById('v0').getBoundingClientRect().width, "
        "document.getElementById('v1').getBoundingClientRect().width]"
    )
    result.expect(
        f"{label}: the 100vw elements are innerWidth wide",
        all(abs(w - widths[0]) <= 1.0 for w in widths[1:]),
        f"innerWidth {widths[0]}, v0 {widths[1]}, v1 {widths[2]}",
    )


def case_zoom_while_loading(context: Context, result: Result) -> None:
    """Three Ctrl+= while the second half of the page is awaited."""
    server = LoadServer()
    try:
        with open_gui(context, result, ["--js", server.url], WINDOW, wait_load=False) as gui:
            deadline = time.monotonic() + 20
            while not server.started and time.monotonic() < deadline:
                time.sleep(0.05)
            for _ in range(3):
                gui.chord(["Control_L", "equal"])
            waited = time.monotonic() - server.started[-1] if server.started else 99.0
            result.expect(
                "the three Ctrl+= were during the wait for the second half",
                waited < server.PAUSE_S - 0.2,
                f"{waited:.2f} s after the request (the pause is {server.PAUSE_S:g} s)",
            )
            if not gui.browser.wait_for_load(30_000):
                raise RuntimeError("the page did not load in time")
            # Three steps of the ladder (110, 125, 150 %).
            expect_zoom(gui, result, "after the load", 1.5)
            layout_matches(gui, result, "after the load")
            gui.chord(["F5"])
            time.sleep(0.5)
            if not gui.browser.wait_for_load(30_000):
                raise RuntimeError("the reload did not load in time")
            expect_zoom(gui, result, "after a reload", 1.5)
            layout_matches(gui, result, "after a reload")
    finally:
        server.close()


# ----- Case 4: fullscreen -----


def fullscreen_click(gui: RobustGui, result: Result, label: str) -> None:
    """A click on the middle of the window (the element fills it) reaches the element."""
    scale = gui.dpr()
    x, y = WINDOW[0] // 2, WINDOW[1] // 2
    before = gui.page_state()["boxClicks"]
    click_at(gui.display, x, y)
    deadline = time.monotonic() + 5
    state = gui.page_state()
    while state["boxClicks"] <= before and time.monotonic() < deadline:
        time.sleep(0.1)
        state = gui.page_state()
    last = state["last"] or [-1000, -1000]
    result.expect(
        f"{label}: a click in the element reaches it at the right point",
        state["boxClicks"] == before + 1
        and abs(last[0] - x / scale) <= 1.0 / scale + 0.5
        and abs(last[1] - y / scale) <= 1.0 / scale + 0.5
        and state.get("target") == "box",
        f"clicks {before} -> {state['boxClicks']}, client {last}, target {state.get('target')}, "
        f"window ({x}, {y}), scale {scale}",
    )


def step_to(gui: RobustGui, result: Result, key: str, zoom: float, label: str) -> None:
    """Presses Ctrl and `key` until the zoom is `zoom` (at most 20 presses)."""
    for _ in range(20):
        if abs(gui.zoom() - zoom) < 1e-6:
            break
        gui.chord(["Control_L", key])
        time.sleep(0.1)
    expect_zoom(gui, result, label, zoom)


def case_fullscreen(context: Context, result: Result, directory: Path) -> None:
    """Fullscreen of a `div`; the zoom keys and a click at 500 %, 25 % and 100 %."""
    (directory / "fullscreen.html").write_text(FULLSCREEN_PAGE)
    server, base = serve(directory, "127.0.0.1")
    try:
        with open_gui(context, result, ["--js", f"{base}/fullscreen.html"], WINDOW) as gui:
            scale = gui.dpr()
            go = gui.eval(
                "(function(){var r=document.getElementById('go')"
                ".getBoundingClientRect();return [r.left+r.width/2,r.top+r.height/2]})()"
            )
            x, y = gui.to_window(go[0], go[1], scale, TOOLBAR_HEIGHT)
            click_at(gui.display, x, y)
            deadline = time.monotonic() + 5
            while gui.page_state()["fullscreen"] != "box" and time.monotonic() < deadline:
                time.sleep(0.1)
            result.expect(
                "a click on the button gives fullscreen to the div",
                gui.page_state()["fullscreen"] == "box",
                f"fullscreenElement {gui.page_state()['fullscreen']}",
            )
            gui.settle(0.8)
            for key, zoom, label in (
                ("equal", 5.0, "at 500 %"),
                ("minus", 0.25, "at 25 %"),
                ("0", 1.0, "at 100 %"),
            ):
                step_to(gui, result, key, zoom, f"in fullscreen {label}")
                gui.settle(0.5)
                result.expect(
                    f"fullscreen {label}: the div is still the fullscreen element",
                    gui.page_state()["fullscreen"] == "box",
                    f"fullscreenElement {gui.page_state()['fullscreen']}",
                )
                fullscreen_click(gui, result, f"fullscreen {label}")
            gui.display.key("Escape")
            deadline = time.monotonic() + 5
            while gui.page_state()["fullscreen"] is not None and time.monotonic() < deadline:
                time.sleep(0.1)
            state = gui.page_state()
            result.expect(
                "Escape leaves fullscreen",
                state["fullscreen"] is None,
                f"fullscreenElement {state['fullscreen']}",
            )
            expect_zoom(gui, result, "after Escape", 1.0)
    finally:
        server.shutdown()
        server.server_close()


# ----- Case 5: pointer lock -----


def lock_state(gui: RobustGui) -> dict[str, Any]:
    """The record of the pointer lock page."""
    return gui.page_state()


def moves_at(gui: RobustGui, result: Result, label: str, zoom: float) -> None:
    """Moves the pointer under the lock and checks the page's `mousemove` events."""
    scale = gui.dpr()
    x = round(LOCK_CANVAS[0] * scale)
    y = TOOLBAR_HEIGHT + round(LOCK_CANVAS[1] * scale)
    before = lock_state(gui)
    gui.display.motion(x, y)
    time.sleep(0.1)
    move_by(gui.display, x, y, 10, 5, 0)
    deadline = time.monotonic() + 5
    state = lock_state(gui)
    while state["lockedMoves"] <= before["lockedMoves"] and time.monotonic() < deadline:
        time.sleep(0.1)
        state = lock_state(gui)
    moves = state["lockedMoves"] - before["lockedMoves"]
    mx = state["mx"] - before["mx"]
    result.notes.setdefault("pointer_lock_movement_x", {})[f"{zoom:g}"] = {
        "mousemove_events": moves,
        "movementX_sum_of_ten_moves": mx,
    }
    result.expect(
        f"{label}: mousemove events with movementX arrive",
        moves > 0 and mx != 0,
        f"{moves} events, movementX sum {mx}",
    )
    result.expect(f"{label}: the lock holds", state["locked"] == "c", f"locked {state['locked']}")


def case_pointer_lock(context: Context, result: Result, directory: Path) -> None:
    """A lock, Ctrl+= twice and moves, Ctrl+- twice and moves, then Escape."""
    page = directory / "pointer-lock.html"
    page.write_text(LOCK_PAGE)
    with open_gui(context, result, ["--js", page.as_uri()], WINDOW) as gui:
        click_at(gui.display, LOCK_CANVAS[0], LOCK_CANVAS[1] + TOOLBAR_HEIGHT)
        deadline = time.monotonic() + 5
        while lock_state(gui)["locked"] != "c" and time.monotonic() < deadline:
            time.sleep(0.1)
        result.expect(
            "a click locks the pointer",
            lock_state(gui)["locked"] == "c",
            f"locked {lock_state(gui)['locked']}",
        )
        moves_at(gui, result, "at 100 %", 1.0)
        for key, zoom in (("equal", 1.1), ("equal", 1.25), ("minus", 1.1), ("minus", 1.0)):
            gui.chord(["Control_L", key])
            expect_zoom(gui, result, f"under the lock, Ctrl+{key}", zoom)
            moves_at(gui, result, f"at {zoom * 100:g} %", zoom)
        gui.display.key("Escape")
        deadline = time.monotonic() + 5
        while lock_state(gui)["locked"] is not None and time.monotonic() < deadline:
            time.sleep(0.1)
        state = lock_state(gui)
        result.expect("Escape releases the lock", state["locked"] is None, f"{state['locked']}")
        result.expect(
            "the page got no Escape key",
            not any("Escape" in key for key in state["keys"]),
            f"keys {state['keys']}",
        )
        expect_zoom(gui, result, "after Escape", 1.0)


# ----- Case 6: a WebGL canvas -----

GPU_ERROR = re.compile(r"\b(ERROR|WARN)\b.*(gpu|webgl|egl|gl[ _]context|swb_gl)", re.IGNORECASE)
"""A line of the GUI's log that reports a problem of the GPU process or of WebGL. The
words match inside a module path (`swb_gpu::process`), so there is no `\\b` before them."""


GPU_DISPLAY = re.compile(r"\bdisplay [^:]*: (.*)")
"""The debug line of the GPU process that names its driver: `display KIND: VENDOR RENDERER
(VERSION)` (`swb_gpu::server`)."""


def gpu_renderer(lines: list[str]) -> str | None:
    """The driver text of the GPU process's `display ...` log line, or None."""
    for line in lines:
        match = GPU_DISPLAY.search(line)
        if match and "swb_gpu" in line:
            return match.group(1)
    return None


def webgl_reads(gui: RobustGui, result: Result, label: str, zoom: float) -> None:
    """The drawing buffer follows the zoom, and frames keep coming."""
    expect_zoom(gui, result, label, zoom)
    gui.settle(0.8)
    first = gui.page_state()
    time.sleep(0.6)
    second = gui.page_state()
    wanted = round(200 * zoom)
    result.expect(
        f"{label}: the drawing buffer is clientWidth x devicePixelRatio",
        first["width"] == wanted
        and first["height"] == round(100 * zoom)
        and first["drawingWidth"] == first["width"]
        and first["drawingHeight"] == first["height"],
        f"canvas {first['width']}x{first['height']}, drawing buffer "
        f"{first['drawingWidth']}x{first['drawingHeight']}, wanted {wanted}x{round(100 * zoom)}",
    )
    result.expect(
        f"{label}: requestAnimationFrame calls keep coming",
        second["frames"] >= first["frames"] + 3,
        f"{first['frames']} -> {second['frames']} in 0.6 s",
    )
    result.expect(f"{label}: the page has no error", first["error"] is None, f"{first['error']}")


def case_webgl(context: Context, result: Result, directory: Path) -> None:
    """A WebGL2 canvas that follows the zoom, on llvmpipe."""
    page = directory / "webgl.html"
    page.write_text(WEBGL_PAGE)
    environment: dict[str, str | None] = dict(webgl.swb_llvmpipe_environment())
    # The page sees only the masked string `WebKit WebGL` (swb has no
    # `WEBGL_debug_renderer_info`): the GPU process logs its driver at debug level.
    environment["RUST_LOG"] = f"{RUST_LOG},swb_gpu=debug"
    with open_gui(context, result, ["--js", page.as_uri()], WINDOW, environment) as gui:
        renderer = gpu_renderer(result.log_lines)
        result.expect(
            "the GPU process runs on llvmpipe",
            renderer is not None and "llvmpipe" in renderer.lower(),
            f"the GPU process log line is {renderer!r}",
        )
        webgl_reads(gui, result, "at 100 %", 1.0)
        for zoom in PAGE_ZOOMS:
            gui.call("page.setZoom", zoom=zoom)
            webgl_reads(gui, result, f"at {zoom * 100:g} %", zoom)
        gui.chord(["Control_L", "0"])
        webgl_reads(gui, result, "after Ctrl+0", 1.0)
    errors = [line for line in result.log_lines if GPU_ERROR.search(line)]
    result.expect("no GPU process or WebGL error in the log", not errors, "; ".join(errors[:3]))


# ----- Case 7: a video -----


def video_reads(gui: RobustGui, result: Result, label: str, zoom: float) -> None:
    """The video plays on, and its box follows the zoom (half of the window's width)."""
    expect_zoom(gui, result, label, zoom)
    gui.settle(0.5)
    first = gui.page_state()
    time.sleep(1.0)
    second = gui.page_state()
    result.expect(
        f"{label}: currentTime advances",
        second["advance"] > first["advance"] + 0.3 and second["errors"] == 0,
        f"advance {first['advance']:.2f} -> {second['advance']:.2f}, errors {second['errors']}",
    )
    width, height = second["box"][2], second["box"][3]
    device = width * second["dpr"]
    result.expect(
        f"{label}: the box is half the window wide and follows the zoom",
        abs(device - WINDOW[0] / 2) <= 1.5
        and abs(width - second["iw"] / 2) <= 1.0
        and abs(height - width * 0.75) <= 1.5,
        f"box {width:.2f} x {height:.2f} CSS px = {device:.1f} device px wide, "
        f"innerWidth {second['iw']}",
    )


def case_video(context: Context, result: Result, directory: Path) -> None:
    """A muted looping video at 500 %, 25 % and 100 %, silent."""
    video = paths.repo_root() / "fixtures" / "media" / SILENT_VIDEO
    audio = live_stream.has_audio_stream(video)
    result.expect(
        f"the video file has no audio track ({SILENT_VIDEO})", audio is False, f"ffprobe: {audio}"
    )
    if audio is not False:
        return
    (directory / "video.mp4").write_bytes(video.read_bytes())
    page = directory / "video.html"
    page.write_text(VIDEO_PAGE)
    runtime = directory / "empty-runtime"
    runtime.mkdir(mode=0o700)
    environment: dict[str, str | None] = {
        "PIPEWIRE_RUNTIME_DIR": str(runtime),
        "XDG_RUNTIME_DIR": str(runtime),
        # No server of the owner's may be reached.
        **dict.fromkeys(pw_private.OTHER_SERVER_NAMES),
    }
    arguments = ["--no-audio-output", "--js", page.as_uri()]
    with open_gui(context, result, arguments, WINDOW, environment) as gui:
        video_reads(gui, result, "at 100 %", 1.0)
        for zoom in PAGE_ZOOMS:
            gui.call("page.setZoom", zoom=zoom)
            video_reads(gui, result, f"at {zoom * 100:g} %", zoom)
        gui.chord(["Control_L", "0"])
        video_reads(gui, result, "after Ctrl+0", 1.0)


# ----- The set -----


@dataclass(frozen=True)
class Case:
    """One case of the set."""

    name: str
    run: Callable[[Context, Result], None]
    needs: str | None = None
    """`webgl` or `media` (a feature of the build), or None."""
    fixtures: tuple[Path, ...] = field(default=())
    """Directories that must exist."""
    programs: tuple[str, ...] = field(default=())
    """Programs that must be on the `PATH`."""


def scratch_case(function: Callable[[Context, Result, Path], None]) -> Callable[..., None]:
    """Gives a case a directory of its own under the run's scratch directory."""

    def run(context: Context, result: Result) -> None:
        directory = Path(tempfile.mkdtemp(dir=context.scratch, prefix=f"{function.__name__}-"))
        function(context, result, directory)

    run.__name__ = function.__name__
    return run


def cases() -> list[Case]:
    """The cases of the set, in order."""
    return [
        Case(
            "fast-presses",
            case_fast_presses,
            fixtures=(paths.fixture_dir("wikipedia-web-browser"),),
        ),
        Case(
            "script-page-extremes",
            case_script_page_extremes,
            fixtures=(paths.fixture_directory("github-swb", True),),
        ),
        Case("zoom-while-loading", case_zoom_while_loading),
        Case("fullscreen", scratch_case(case_fullscreen)),
        Case("pointer-lock", scratch_case(case_pointer_lock)),
        Case("webgl-canvas", scratch_case(case_webgl), needs="webgl"),
        Case(
            "video",
            scratch_case(case_video),
            needs="media",
            programs=("ffprobe",),
            fixtures=(paths.repo_root() / "fixtures" / "media" / SILENT_VIDEO,),
        ),
    ]


@dataclass
class CaseResult:
    """What one case did."""

    name: str
    result: Result
    skipped: str | None = None
    seconds: float = 0.0


def skip_reason(case: Case, context: Context) -> str | None:
    """Why `case` cannot run with this build and these fixtures, or None."""
    if case.needs == "webgl" and not context.webgl:
        return "skipped (no webgl)"
    if case.needs == "media" and not context.media:
        return "skipped (no media)"
    for path in case.fixtures:
        if not path.exists():
            return f"skipped (no fixture {path.name})"
    for program in case.programs:
        if shutil.which(program) is None:
            return f"skipped (no {program})"
    if case.needs == "webgl":
        try:
            webgl.swb_llvmpipe_environment()
        except FileNotFoundError as error:
            return f"skipped (no llvmpipe: {error})"
    return None


def run_case(case: Case, context: Context) -> CaseResult:
    """Runs one case and the checks that every case has."""
    result = Result()
    reason = skip_reason(case, context)
    if reason is not None:
        return CaseResult(case.name, result, reason)
    start = time.monotonic()
    try:
        case.run(context, result)
    except Unresponsive as error:
        result.expect(f"the GUI answers within {ANSWER_S:g} s", False, str(error))
    except (XError, RuntimeError, OSError, TimeoutError, automation.AutomationError) as error:
        result.expect("the case completes", False, f"{type(error).__name__}: {error}")
    except (KeyError, IndexError, TypeError, ValueError) as error:
        result.expect("the page answers as expected", False, f"{type(error).__name__}: {error}")
    panics = [line for line in result.log_lines if "panicked" in line]
    result.expect("no panic in the GUI log", not panics, "; ".join(panics[:2]))
    return CaseResult(case.name, result, None, time.monotonic() - start)


def run_set(
    binary: Path, selected: list[str] | None = None, scratch: Path | None = None
) -> list[CaseResult]:
    """Runs the cases (`selected`: by name; default all) with the build `binary`."""
    context = Context(
        binary, scratch or paths.repo_root() / "tmp", has_media(binary), has_webgl(binary)
    )
    context.scratch.mkdir(parents=True, exist_ok=True)
    chosen = [c for c in cases() if not selected or c.name in selected]
    with tempfile.TemporaryDirectory(dir=context.scratch) as directory:
        context = Context(binary, Path(directory), context.media, context.webgl)
        return [run_case(case, context) for case in chosen]


def counts(outcomes: list[CaseResult]) -> dict[str, int]:
    """The number of checks that passed and failed, and of cases that were skipped."""
    checks = [c for outcome in outcomes for c in outcome.result.checks]
    return {
        "passed": sum(c.passed for c in checks),
        "failed": sum(not c.passed for c in checks),
        "skipped_cases": sum(outcome.skipped is not None for outcome in outcomes),
    }


def report(outcomes: list[CaseResult], as_json: bool) -> None:
    """Prints the checks of each case and the counts."""
    total = counts(outcomes)
    if as_json:
        print(
            json.dumps(
                {
                    "passed": total["failed"] == 0,
                    "counts": total,
                    "cases": [
                        {
                            "name": o.name,
                            "skipped": o.skipped,
                            "seconds": round(o.seconds, 1),
                            "notes": o.result.notes,
                            "checks": [c.__dict__ for c in o.result.checks],
                        }
                        for o in outcomes
                    ],
                },
                indent=2,
            )
        )
        return
    for outcome in outcomes:
        if outcome.skipped is not None:
            print(f"{outcome.name}: {outcome.skipped}")
            continue
        print(f"{outcome.name} ({outcome.seconds:.1f} s)")
        for check in outcome.result.checks:
            print(f"  {'ok  ' if check.passed else 'FAIL'} {check.name}  {check.detail}")
        if outcome.result.notes:
            print(f"  notes: {outcome.result.notes}")
    print(
        f"{total['passed']} checks passed, {total['failed']} failed, "
        f"{total['skipped_cases']} cases skipped"
    )


def run(swb_path: Path | None, as_json: bool, selected: list[str] | None = None) -> int:
    """Runs the set; returns the exit code (0: no check failed)."""
    binary = swb.find_swb(swb_path)
    if binary is None:
        raise FileNotFoundError("the swb binary does not exist; run `just build`")
    unknown = [name for name in selected or [] if name not in {c.name for c in cases()}]
    if unknown:
        raise FileNotFoundError(f"unknown case: {', '.join(unknown)}")
    outcomes = run_set(binary, selected)
    report(outcomes, as_json)
    return 0 if counts(outcomes)["failed"] == 0 else 1
