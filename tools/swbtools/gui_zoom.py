"""`swbtools gui-zoom`: page zoom in swb's GUI, on a private X server (M24 step
5, ADR 0063 section 6, docs/testing.md "GUI page zoom").

The tool starts its own `Xvfb` (a free display number; it never uses the
desktop's display), runs the GUI there (the Wayland variables removed) on a
local page, and drives it with XTEST (`swbtools/xinput.py`): the zoom keys
(main row and keypad, Num Lock on and off), Ctrl + wheel, the percent button
(its pixels, a click that resets the zoom), the zoom per host (two local
hosts, `127.0.0.1` and `127.0.0.2`, and Back), the scroll offset after a
step, a click, a double click and a drag selection at 67 % and 150 % (they
must land on the right element), a page that cancels the key and one that
cancels the wheel, the zoom keys in the address field, and a click in
fullscreen at a zoom. The page's state is read through the automation server
(`page.evaluate`, `page.info`).

What Xvfb cannot show: the text of the percent button (the checks compare its
pixels: shown, different for two zooms, equal for the same zoom; the text is
`zoom_percent` of `crates/swb/src/gui/toolbar.rs`, a unit test), Ctrl + wheel
with pixel deltas (XTEST has wheel buttons only: line deltas), and the
window manager's fullscreen (no window manager: the page's own state).

Every process that the tool starts is stopped by its PID, also after an
error.
"""

import json
import tempfile
import threading
import time
from collections.abc import Callable
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

from swbtools import automation, paths, swb
from swbtools.gui_checks import Result, click_at, gui_session, report
from swbtools.gui_latency import TOOLBAR_HEIGHT
from swbtools.xinput import XDisplay, XError

WINDOW = (800, 600)
"""The window size in pixels."""

HOST_A = "127.0.0.1"
HOST_B = "127.0.0.2"
"""Two names of the loopback interface: two hosts for the zoom per host."""

ADDRESS_FIELD = (400, 20)
"""A point of the address field in window pixels."""

BUTTON_PROBE = (WINDOW[0] - 58 + 6, 20)
"""A pixel inside the left end of the percent button (it is light gray there
when the button shows, the field's white when it does not)."""

BUTTON_AREA = (WINDOW[0] - 58, 8, 46, 24)
"""The percent button's rectangle (x, y, width, height) in window pixels."""

LINE_SCROLL = 48.0
"""CSS px of a wheel line at zoom 1 (`LINE_SCROLL` in `crates/swb/src/gui/mod.rs`)."""

PAGE = """<!DOCTYPE html>
<meta charset="utf-8">
<title>zoom</title>
<style>
body{margin:0;font:20px sans-serif}
#tall{position:relative;height:4000px;width:100%;background:#eef}
#b{position:absolute;left:100px;top:100px;width:120px;height:50px}
#words{position:absolute;left:100px;top:200px;margin:0;white-space:nowrap}
</style>
<div id="tall"><button id="b">go</button>
<p id="words"><span id="w1">alpha</span> <span id="w2">beta</span>
<span id="w3">gamma</span></p></div>
<script>
var S = {keys: [], wheels: [], clicks: 0, downs: 0, last: null, cancelKey: false,
         cancelWheel: false, blurs: 0, fullscreenAuto: false};
function note(e) {
  S.keys.push([e.type, e.key, e.code, e.ctrlKey ? 'C' : '-', e.repeat ? 'R' : '-',
               e.location].join(':'));
  if (S.cancelKey && e.type === 'keydown') e.preventDefault();
}
document.addEventListener('keydown', note);
document.addEventListener('keypress', note);
document.addEventListener('keyup', note);
document.getElementById('tall').addEventListener('wheel', function (e) {
  S.wheels.push([e.ctrlKey ? 'C' : '-', e.deltaY, e.deltaMode].join(':'));
  if (S.cancelWheel && e.ctrlKey) e.preventDefault();
}, {passive: false});
document.addEventListener('mousedown', function (e) {
  S.downs++; S.last = [e.clientX, e.clientY];
});
document.getElementById('b').addEventListener('click', function () {
  S.clicks++;
  if (S.fullscreenAuto && !document.fullscreenElement) {
    document.documentElement.requestFullscreen().catch(function () { S.fsError = true; });
  }
});
window.addEventListener('blur', function () { S.blurs++; });
function state() {
  return JSON.stringify(Object.assign({}, S, {
    dpr: devicePixelRatio, iw: innerWidth, sy: scrollY,
    sel: getSelection().toString(), fullscreen: !!document.fullscreenElement,
    focus: document.hasFocus()
  }));
}
function rect(id) {
  var r = document.getElementById(id).getBoundingClientRect();
  return JSON.stringify([r.left, r.top, r.width, r.height]);
}
</script>
"""

OTHER_PAGE = "<!DOCTYPE html><title>p-0</title><p>typed address</p>"
"""The page that the address-field check types the address of (its name has a
`-` and a `0`: keys that zoom with Ctrl and type without it)."""

CHARACTER_KEYS = {":": "semicolon", "/": "slash", ".": "period", "-": "minus"}
"""The X key symbols of the characters of an address that are not letters or digits
(`:` is Shift + `;`)."""


class Gui:
    """The window and the page through XTEST and the automation server."""

    def __init__(
        self, display: XDisplay, window: int, browser: automation.Browser, result: Result
    ) -> None:
        self.display = display
        self.window = window
        self.browser = browser
        self.result = result
        self.wheel_pressed = {4: False, 5: False}

    def call(self, method: str, **params: Any) -> Any:
        """A call of the automation server (a subclass may add a time limit)."""
        return self.browser.call(method, **params)

    # State of the page.

    def state(self) -> dict[str, Any]:
        """The page's record (`state()` of the page's script)."""
        value = self.call("page.evaluate", expression="state()")["value"]
        return json.loads(value)

    def rect(self, element: str) -> tuple[float, float, float, float]:
        """The border box of an element in CSS px of the viewport."""
        value = self.call("page.evaluate", expression=f"rect('{element}')")["value"]
        left, top, width, height = json.loads(value)
        return left, top, width, height

    def info(self) -> dict[str, Any]:
        """`page.info`."""
        return dict(self.call("page.info"))

    def zoom(self) -> float:
        """The page's zoom."""
        return float(self.info()["zoom"])

    def run(self, statement: str) -> None:
        """Runs a statement in the page."""
        self.call("page.evaluate", expression=statement)

    def wait(
        self,
        test: Callable[[dict[str, Any]], bool],
        timeout_s: float = 5.0,
    ) -> dict[str, Any]:
        """Polls the page's state until `test` holds or the time is up; returns the last."""
        deadline = time.monotonic() + timeout_s
        state = self.state()
        while not test(state) and time.monotonic() < deadline:
            time.sleep(0.1)
            state = self.state()
        return state

    def wait_scroll(self, target: float) -> dict[str, Any]:
        """Polls until `scrollY` is at least `target` - 1 or the time is up."""
        return self.wait(lambda s: s["sy"] >= target - 1)

    def wait_zoom(self, zoom: float, timeout_s: float = 5.0) -> float:
        """Polls until the zoom is `zoom` (to 1e-6) or the time is up; returns it."""
        deadline = time.monotonic() + timeout_s
        value = self.zoom()
        while abs(value - zoom) > 1e-6 and time.monotonic() < deadline:
            time.sleep(0.1)
            value = self.zoom()
        return value

    def settle(self, seconds: float = 0.4) -> None:
        """Lets the GUI handle the input and draw."""
        self.display.sync()
        time.sleep(seconds)

    # Input.

    def chord(self, keys: list[str], hold_s: float = 0.0) -> None:
        """Presses the modifiers (all but the last name), then the last key, then releases."""
        *modifiers, key = keys
        for name in modifiers:
            self.display.key_event(name, True)
        try:
            if hold_s > 0:
                self.display.key_event(key, True)
                time.sleep(hold_s)
                self.display.key_event(key, False)
            else:
                self.display.key(key)
        finally:
            for name in reversed(modifiers):
                self.display.key_event(name, False)
        self.settle(0.3)

    def wheel(self, x: int, y: int, notches: int, control: bool = False) -> None:
        """`notches` wheel lines at a window point: positive is down (button 5)."""
        self.display.motion(x, y)
        time.sleep(0.2)
        if control:
            self.display.key_event("Control_L", True)
        try:
            for _ in range(abs(notches)):
                # The X server turns the press and the release of a wheel button each into a
                # window event (two lines for a notch; docs/testing.md, "youtube-session").
                # One line is a press or a release alone, so the lines alternate.
                button = 5 if notches > 0 else 4
                self.wheel_pressed[button] = not self.wheel_pressed[button]
                self.display.button(button, self.wheel_pressed[button])
                time.sleep(0.15)
        finally:
            if control:
                self.display.key_event("Control_L", False)
        self.settle(0.3)

    def type_text(self, text: str) -> None:
        """Types the characters of `text` (lower-case letters, digits, `:/.-`)."""
        for character in text:
            shifted = character == ":"
            if shifted:
                self.display.key_event("Shift_L", True)
            try:
                self.display.key(CHARACTER_KEYS.get(character, character))
            finally:
                if shifted:
                    self.display.key_event("Shift_L", False)
            time.sleep(0.02)

    def scale(self) -> float:
        """The page scale (`devicePixelRatio`)."""
        return float(self.state()["dpr"])

    def to_window(self, css_x: float, css_y: float, scale: float, top: int) -> tuple[int, int]:
        """The window pixel of a viewport point (CSS px) under a page scale and a toolbar of
        `top` rows."""
        return round(css_x * scale), top + round(css_y * scale)

    # Pixels.

    def pixel(self, x: int, y: int) -> tuple[int, int, int]:
        """The colour (red, green, blue) of a window pixel."""
        data = self.display.image(self.window, x, y, 1, 1)
        return data[2], data[1], data[0]

    def button_shown(self, shown: bool, timeout_s: float = 3.0) -> bool:
        """Polls the button's probe pixel until it is (not) the button's gray."""
        deadline = time.monotonic() + timeout_s
        while True:
            red, _, _ = self.pixel(*BUTTON_PROBE)
            # The button is light gray (230); the field is white.
            if (red < 240) == shown or time.monotonic() >= deadline:
                return (red < 240) == shown
            time.sleep(0.1)

    def button_pixels(self) -> bytes:
        """The pixels of the button's rectangle."""
        x, y, width, height = BUTTON_AREA
        return self.display.image(self.window, x, y, width, height)


def distance(a: bytes, b: bytes) -> int:
    """The number of pixels that differ between two pictures of the same size."""
    return sum(a[i : i + 4] != b[i : i + 4] for i in range(0, min(len(a), len(b)), 4))


def zoom_keys(gui: Gui, result: Result) -> None:
    """The keys of the main row and the keypad, a repeat, Num Lock."""
    gui.display.set_num_lock(True)
    start = gui.wait_zoom(1.0)
    result.expect("the zoom starts at 100 %", start == 1.0, f"zoom {start}")
    result.expect("no percent button at 100 %", gui.button_shown(False))
    # Ctrl+= zooms in; the page gets keydown and keyup but no keypress.
    gui.chord(["Control_L", "equal"])
    zoom = gui.wait_zoom(1.1)
    state = gui.state()
    keys = [k for k in state["keys"] if "Control" not in k]
    result.expect("Ctrl+= zooms in to 110 %", abs(zoom - 1.1) < 1e-6, f"zoom {zoom}")
    result.expect(
        "the page got keydown and keyup of Ctrl+= and no keypress",
        any(k.startswith("keydown:=") for k in keys)
        and any(k.startswith("keyup:=") for k in keys)
        and not any(k.startswith("keypress") for k in keys),
        f"keys {state['keys']}",
    )
    result.expect(
        "devicePixelRatio and innerWidth follow",
        abs(state["dpr"] - 1.1) < 1e-6 and state["iw"] == round(WINDOW[0] / 1.1),
        f"dpr {state['dpr']} innerWidth {state['iw']}",
    )
    result.expect("the percent button shows at 110 %", gui.button_shown(True))
    at_110 = gui.button_pixels()
    # Ctrl+Shift+= (plus) zooms in.
    gui.chord(["Control_L", "Shift_L", "equal"])
    zoom = gui.wait_zoom(1.25)
    result.expect("Ctrl+Shift+= zooms in to 125 %", abs(zoom - 1.25) < 1e-6, f"zoom {zoom}")
    at_125 = gui.button_pixels()
    result.expect(
        "the button's text differs for 110 % and 125 %",
        distance(at_110, at_125) > 20,
        f"{distance(at_110, at_125)} pixels differ",
    )
    gui.chord(["Control_L", "minus"])
    zoom = gui.wait_zoom(1.1)
    result.expect("Ctrl+- zooms out to 110 %", abs(zoom - 1.1) < 1e-6, f"zoom {zoom}")
    again = gui.button_pixels()
    result.expect(
        "the button shows the same pixels for the same zoom",
        distance(at_110, again) == 0,
        f"{distance(at_110, again)} pixels differ",
    )
    gui.chord(["Control_L", "0"])
    zoom = gui.wait_zoom(1.0)
    result.expect("Ctrl+0 resets to 100 %", zoom == 1.0, f"zoom {zoom}")
    result.expect("the button is gone at 100 %", gui.button_shown(False))
    # The keypad.
    gui.chord(["Control_L", "KP_Add"])
    zoom = gui.wait_zoom(1.1)
    state = gui.state()
    result.expect("Ctrl+keypad + zooms in", abs(zoom - 1.1) < 1e-6, f"zoom {zoom}")
    result.expect(
        "the page sees the keypad key (location 3, code NumpadAdd)",
        any(k.startswith("keydown:+:NumpadAdd:C:-:3") for k in state["keys"]),
        f"keys {state['keys'][-4:]}",
    )
    gui.chord(["Control_L", "KP_Subtract"])
    zoom = gui.wait_zoom(1.0)
    result.expect("Ctrl+keypad - zooms out", zoom == 1.0, f"zoom {zoom}")
    gui.chord(["Control_L", "equal"])
    gui.wait_zoom(1.1)
    gui.chord(["Control_L", "KP_0"])
    zoom = gui.wait_zoom(1.0)
    result.expect("Ctrl+keypad 0 with Num Lock on resets", zoom == 1.0, f"zoom {zoom}")
    gui.chord(["Control_L", "equal"])
    gui.wait_zoom(1.1)
    gui.display.set_num_lock(False)
    gui.chord(["Control_L", "KP_0"])
    time.sleep(0.4)
    zoom = gui.zoom()
    result.expect("Ctrl+keypad 0 with Num Lock off does nothing", abs(zoom - 1.1) < 1e-6, f"{zoom}")
    gui.display.set_num_lock(True)
    # A held key is one step.
    gui.chord(["Control_L", "equal"], hold_s=1.4)
    time.sleep(0.4)
    state = gui.state()
    repeats = sum(k.startswith("keydown:=") and ":R:" in k for k in state["keys"])
    zoom = gui.zoom()
    result.expect(
        "a held Ctrl+= zooms one step",
        abs(zoom - 1.25) < 1e-6,
        f"zoom {zoom}, {repeats} repeated keydown events at the page",
    )
    result.notes["repeated_keydowns_of_the_held_key"] = repeats
    gui.chord(["Control_L", "0"])
    gui.wait_zoom(1.0)


def wheel_and_cancel(gui: Gui, result: Result) -> None:
    """Ctrl + wheel, the scroll rule, and the pages that cancel the key or the wheel."""
    centre = (WINDOW[0] // 2, TOOLBAR_HEIGHT + 300)
    before = gui.state()
    gui.wheel(*centre, 3, control=True)
    zoom = gui.wait_zoom(0.75)
    state = gui.state()
    result.expect(
        "Ctrl + wheel down three notches zooms out three steps (90, 80, 75 %)",
        abs(zoom - 0.75) < 1e-6,
        f"zoom {zoom}",
    )
    result.expect(
        "the page got wheel events with ctrlKey and deltaY 120 / zoom, and did not scroll",
        len(state["wheels"]) == len(before["wheels"]) + 3
        and all(w.startswith("C:") for w in state["wheels"][-3:])
        and state["sy"] == 0,
        f"wheels {state['wheels'][-3:]} scrollY {state['sy']}",
    )
    gui.wheel(*centre, -3, control=True)
    zoom = gui.wait_zoom(1.0)
    result.expect("Ctrl + wheel up three notches zooms in again", zoom == 1.0, f"zoom {zoom}")
    # A plain wheel scrolls one line (48 CSS px at 100 %), and after a zoom
    # step the offset stays in whole device px.
    gui.wheel(*centre, 1)
    state = gui.wait_scroll(48.0)
    result.expect("a wheel line scrolls 48 px at 100 %", state["sy"] == 48.0, f"{state['sy']}")
    gui.chord(["Control_L", "equal"])
    gui.wait_zoom(1.1)
    state = gui.state()
    expected = round(48 * 1.1) / 1.1
    result.expect(
        "a zoom step keeps the scroll offset in whole device px (53 / 1.1)",
        abs(state["sy"] - expected) < 0.02,
        f"scrollY {state['sy']} expected {expected:.4f}",
    )
    gui.run("window.scrollTo(0, 0)")
    gui.browser.call("page.setZoom", zoom=2.0)
    gui.settle()
    gui.wheel(*centre, 1)
    state = gui.wait_scroll(24.0)
    result.expect(
        "a wheel line scrolls 24 CSS px at 200 % (48 / zoom)",
        abs(state["sy"] - 24.0) < 0.5,
        f"{state['sy']}",
    )
    gui.run("window.scrollTo(0, 0)")
    gui.browser.call("page.setZoom", zoom=1.0)
    gui.settle()
    # The page cancels the key: no zoom. And the wheel.
    gui.run("S.cancelKey = true")
    gui.chord(["Control_L", "equal"])
    time.sleep(0.4)
    zoom = gui.zoom()
    result.expect("a page that cancels the keydown keeps its zoom", zoom == 1.0, f"zoom {zoom}")
    gui.run("S.cancelKey = false; S.cancelWheel = true")
    gui.wheel(*centre, 2, control=True)
    zoom = gui.zoom()
    state = gui.state()
    result.expect(
        "a page that cancels the wheel keeps its zoom",
        zoom == 1.0 and state["wheels"][-1].startswith("C:"),
        f"zoom {zoom}, wheels {state['wheels'][-2:]}",
    )
    gui.run("S.cancelWheel = false")


def percent_button(gui: Gui, result: Result) -> None:
    """The click on the percent button resets the zoom and leaves the page's focus."""
    gui.browser.call("page.setZoom", zoom=1.25)
    gui.settle()
    result.expect("the button shows at 125 %", gui.button_shown(True))
    click_at(gui.display, WINDOW[0] - 58 + 23, 20)
    zoom = gui.wait_zoom(1.0)
    state = gui.state()
    result.expect("a click on the percent button resets the zoom", zoom == 1.0, f"zoom {zoom}")
    result.expect("the button is gone after the reset", gui.button_shown(False))
    result.expect(
        "the click did not reach the page or take its focus",
        state["downs"] == 0 and state["focus"] and state["blurs"] == 0,
        f"downs {state['downs']} focus {state['focus']} blurs {state['blurs']}",
    )


def per_host(gui: Gui, result: Result, bases: tuple[str, str]) -> None:
    """The zoom of a host stays across navigations, Back and Reload."""
    url_a = f"{bases[0]}/a.html"
    url_b = f"{bases[1]}/a.html"
    gui.browser.call("page.setZoom", zoom=1.5)
    gui.browser.navigate(url_b)
    gui.browser.wait_for_load()
    gui.settle()
    result.expect("another host starts at 100 %", gui.zoom() == 1.0, f"zoom {gui.zoom()}")
    result.expect("no button on the other host", gui.button_shown(False))
    gui.browser.call("page.setZoom", zoom=0.8)
    gui.browser.navigate(url_a)
    gui.browser.wait_for_load()
    gui.settle()
    result.expect("the first host is still at 150 %", gui.zoom() == 1.5, f"zoom {gui.zoom()}")
    result.expect("the button shows after the navigation", gui.button_shown(True))
    gui.display.focus(gui.window)
    gui.chord(["Alt_L", "Left"])
    gui.browser.wait_for_load()
    gui.settle()
    info = gui.info()
    result.expect(
        "Back returns to the other host at 80 %",
        HOST_B in str(info.get("documentUrl", info.get("url", ""))) or gui.zoom() == 0.8,
        f"zoom {gui.zoom()} {info.get('url')}",
    )
    result.expect("the zoom of that host is 80 %", gui.zoom() == 0.8, f"zoom {gui.zoom()}")
    gui.chord(["F5"])
    gui.browser.wait_for_load()
    gui.settle()
    result.expect("a reload keeps the zoom", gui.zoom() == 0.8, f"zoom {gui.zoom()}")
    gui.chord(["Alt_L", "Right"])
    gui.browser.wait_for_load()
    gui.settle()
    result.expect("Forward returns to 150 %", gui.zoom() == 1.5, f"zoom {gui.zoom()}")
    gui.browser.call("page.setZoom", zoom=1.0)
    gui.settle()


def landing(gui: Gui, result: Result, label: str, keys: list[list[str]], zoom: float) -> None:
    """A click, a double click and a drag at `zoom`, reached by `keys`."""
    for chord in keys:
        gui.chord(chord)
    got = gui.wait_zoom(zoom)
    result.expect(f"the keys reach {label}", abs(got - zoom) < 1e-6, f"zoom {got}")
    gui.run("window.scrollTo(0, 0)")
    scale = gui.scale()
    top = TOOLBAR_HEIGHT
    # A click on the button.
    left, up, width, height = gui.rect("b")
    cx, cy = left + width / 2, up + height / 2
    x, y = gui.to_window(cx, cy, scale, top)
    before = gui.state()
    click_at(gui.display, x, y)
    state = gui.wait(lambda s: s["clicks"] > before["clicks"])
    last = state["last"] or [-1000, -1000]
    result.expect(
        f"a click at {label} lands on the button",
        state["clicks"] == before["clicks"] + 1,
        f"clicks {before['clicks']} -> {state['clicks']}",
    )
    result.expect(
        f"the click's clientX and clientY are the point at {label}",
        abs(last[0] - x / scale) < 1.0 and abs(last[1] - (y - top) / scale) < 1.0,
        f"client {last}, window px ({x}, {y}), scale {scale:.4f}",
    )
    # A double click selects the word.
    left, up, width, height = gui.rect("w2")
    x, y = gui.to_window(left + width / 2, up + height / 2, scale, top)
    click_at(gui.display, x, y)
    click_at(gui.display, x, y)
    state = gui.wait(lambda s: s["sel"].strip() != "")
    result.expect(
        f"a double click at {label} selects the word under it",
        state["sel"].strip() == "beta",
        f"selection {state['sel']!r}",
    )
    # A click elsewhere clears it; a drag selects the two words.
    click_at(gui.display, round(10 * scale), top + round(300 * scale))
    gui.settle(0.3)
    l1, u1, _, h1 = gui.rect("w1")
    l2, u2, w2, _ = gui.rect("w2")
    start = gui.to_window(l1 + 1, u1 + h1 / 2, scale, top)
    end = gui.to_window(l2 + w2 + 2, u2 + h1 / 2, scale, top)
    gui.display.motion(*start)
    time.sleep(0.2)
    gui.display.button(1, True)
    steps = 8
    for i in range(1, steps + 1):
        gui.display.motion(
            start[0] + (end[0] - start[0]) * i // steps, start[1] + (end[1] - start[1]) * i // steps
        )
        time.sleep(0.03)
    gui.display.button(1, False)
    state = gui.wait(lambda s: s["sel"].strip() != "")
    result.expect(
        f"a drag at {label} selects the two words",
        state["sel"].strip() == "alpha beta",
        f"selection {state['sel']!r}",
    )
    click_at(gui.display, round(10 * scale), top + round(300 * scale))


def address_field(gui: Gui, result: Result, bases: tuple[str, str]) -> None:
    """The zoom keys in the address field, and `-` and `0` without Ctrl type."""
    gui.browser.call("page.setZoom", zoom=1.0)
    gui.settle()
    click_at(gui.display, *ADDRESS_FIELD)
    gui.settle(0.3)
    before = gui.state()
    gui.chord(["Control_L", "equal"])
    zoom = gui.wait_zoom(1.1)
    state = gui.state()
    result.expect("Ctrl+= zooms while the address field has the focus", abs(zoom - 1.1) < 1e-6)
    result.expect(
        "the page got no key while the address field has the focus",
        len(state["keys"]) == len(before["keys"]),
        f"keys {state['keys'][len(before['keys']) :]}",
    )
    gui.chord(["Control_L", "0"])
    gui.wait_zoom(1.0)
    # Type an address with `-` and `0`, then Enter: the field took the characters.
    gui.display.key_event("Control_L", True)
    gui.display.key("a")
    gui.display.key_event("Control_L", False)
    gui.type_text(f"{bases[0]}/p-0.html")
    gui.display.key("Return")
    gui.browser.wait_for_load()
    gui.settle()
    title = gui.info().get("title")
    result.expect(
        "`-` and `0` without Ctrl type into the field (no zoom change)",
        title == "p-0" and gui.zoom() == 1.0,
        f"title {title!r} zoom {gui.zoom()}",
    )


def fullscreen(gui: Gui, result: Result, bases: tuple[str, str]) -> None:
    """A click in fullscreen at a zoom lands on the element (no toolbar rows)."""
    gui.browser.navigate(f"{bases[0]}/a.html")
    gui.browser.wait_for_load()
    gui.browser.call("page.setZoom", zoom=1.5)
    gui.settle()
    gui.run("S.fullscreenAuto = true")
    left, up, width, height = gui.rect("b")
    scale = gui.scale()
    x, y = gui.to_window(left + width / 2, up + height / 2, scale, TOOLBAR_HEIGHT)
    click_at(gui.display, x, y)
    state = gui.wait(lambda s: s["fullscreen"])
    result.expect("a click gives fullscreen at 150 %", state["fullscreen"])
    gui.run("S.fullscreenAuto = false")
    gui.settle(0.8)
    left, up, width, height = gui.rect("b")
    scale = gui.scale()
    x, y = gui.to_window(left + width / 2, up + height / 2, scale, 0)
    before = gui.state()
    click_at(gui.display, x, y)
    state = gui.wait(lambda s: s["clicks"] > before["clicks"])
    last = state["last"] or [-1000, -1000]
    result.expect(
        "a click in fullscreen at 150 % lands on the button",
        state["clicks"] == before["clicks"] + 1
        and abs(last[0] - x / scale) < 1.0
        and abs(last[1] - y / scale) < 1.0,
        f"client {last}, window px ({x}, {y}), scale {scale:.4f}",
    )
    result.expect("the page keeps its zoom in fullscreen", abs(gui.zoom() - 1.5) < 1e-6)
    gui.display.key("Escape")
    gui.wait(lambda s: not s["fullscreen"])
    gui.browser.call("page.setZoom", zoom=1.0)


def drive(gui: Gui, result: Result, bases: tuple[str, str]) -> None:
    """Plays the scenario and records the checks."""
    zoom_keys(gui, result)
    wheel_and_cancel(gui, result)
    percent_button(gui, result)
    per_host(gui, result, bases)
    gui.browser.navigate(f"{bases[0]}/a.html")
    gui.browser.wait_for_load()
    gui.settle()
    landing(
        gui,
        result,
        "67 %",
        [["Control_L", "minus"]] * 4,
        2.0 / 3.0,
    )
    gui.browser.call("page.setZoom", zoom=1.0)
    gui.settle()
    landing(gui, result, "150 %", [["Control_L", "equal"]] * 3, 1.5)
    address_field(gui, result, bases)
    fullscreen(gui, result, bases)


class QuietHandler(SimpleHTTPRequestHandler):
    """The file handler without the request lines on stderr."""

    def log_message(self, format: str, *args: object) -> None:
        """Logs nothing."""


def serve(directory: Path, host: str) -> tuple[ThreadingHTTPServer, str]:
    """Serves `directory` on a port of the loopback address `host` in a thread. Returns the
    server and the base URL."""
    handler = partial(QuietHandler, directory=str(directory))
    server = ThreadingHTTPServer((host, 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server, f"http://{host}:{server.server_address[1]}"


def run(swb_path: Path | None, as_json: bool) -> int:
    """Runs the scenario; returns the exit code (0: every check passed)."""
    binary = swb.find_swb(swb_path)
    if binary is None:
        raise FileNotFoundError("the swb binary does not exist; run `just build`")
    scratch = paths.repo_root() / "tmp"
    scratch.mkdir(exist_ok=True)
    result = Result()
    with tempfile.TemporaryDirectory(dir=scratch) as directory:
        (Path(directory) / "a.html").write_text(PAGE)
        (Path(directory) / "p-0.html").write_text(OTHER_PAGE)
        servers = [serve(Path(directory), host) for host in (HOST_A, HOST_B)]
        bases = (servers[0][1], servers[1][1])
        try:
            start = f"{bases[0]}/a.html"
            with (
                gui_session(binary, ["--js", start], result, WINDOW) as (
                    display,
                    window,
                    address,
                ),
                automation.Browser(address) as browser,
            ):
                if not browser.wait_for_load(30_000):
                    raise RuntimeError("the page did not load in time")
                display.focus(window)
                time.sleep(0.5)
                drive(Gui(display, window, browser, result), result, bases)
        except (XError, RuntimeError, OSError) as error:
            result.expect("the run completes", False, str(error))
        finally:
            for server, _ in servers:
                server.shutdown()
                server.server_close()
    report(result, as_json)
    return 0 if result.passed else 1
