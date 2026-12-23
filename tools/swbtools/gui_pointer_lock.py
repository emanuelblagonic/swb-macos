"""`swbtools gui-pointer-lock`: the pointer lock in swb's GUI, on a private X
server (M23 step 7b, ADR 0062, docs/testing.md "GUI pointer lock").

The tool starts its own `Xvfb` (a free display number; it never uses the
desktop's display), runs the GUI there (the Wayland variables removed) on a
small page with a canvas, and drives it with XTEST (`swbtools/xinput.py`):
a click locks the pointer, relative motion reaches `movementX`, a click on
the toolbar's rows and a wheel notch go to the page while locked, Escape ends
the lock with `pointerlockchange` and no Escape key event, a second click
locks again, and a window that loses the keyboard focus ends the lock. The
page's state is read through the automation server (`page.evaluate`); the
GUI's own log (`swb::gui::lock`) shows the grab and the release.

What Xvfb cannot show: whether the cursor is hidden (no window manager, no
cursor image to read), and Wayland's `Locked` grab (only X11 here: the
grab is `Confined`).

Every process that the tool starts is stopped by its PID, also after an
error.
"""

import json
import logging
import subprocess
import tempfile
import threading
import time
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from swbtools import automation, paths, swb
from swbtools.gui_latency import TOOLBAR_HEIGHT, gui_environment, start_xvfb, stop
from swbtools.xinput import XDisplay, XError

log = logging.getLogger(__name__)

WINDOW = (800, 600)
"""The window size in pixels."""

CANVAS = (200, 150)
"""A point of the canvas in window pixels (the canvas is 400 x 300 CSS px at the
top left of the page area, below the toolbar)."""

PAGE = """<!DOCTYPE html>
<meta charset="utf-8">
<title>pointer lock</title>
<style>body{margin:0}#c{display:block;width:400px;height:300px;background:#468}</style>
<canvas id="c" width="400" height="300"></canvas>
<script>
var S = {changes: [], errors: 0, mx: 0, my: 0, moves: 0, downs: 0, ups: 0, wheels: 0,
         keys: [], clicks: 0, last: null, lockedMoves: 0, auto: null, fullscreens: 0};
var c = document.getElementById('c');
function relock() {
  var p = c.requestPointerLock();
  if (p) p.catch(function (e) { S.errors++; S.error = e.name; });
}
c.onclick = function () {
  S.clicks++;
  if (S.auto === 'fs' && !document.fullscreenElement) {
    S.fullscreens++;
    document.documentElement.requestFullscreen().catch(function () { S.errors++; });
    return;
  }
  if (!document.pointerLockElement) {
    var p = c.requestPointerLock();
    if (p) p.catch(function (e) { S.errors++; S.error = e.name; });
  }
};
document.onpointerlockchange = function () {
  S.changes.push(document.pointerLockElement ? document.pointerLockElement.id : null);
  // No user activation here: a request from the event itself must fail.
  if (!document.pointerLockElement && S.auto === 'change') relock();
  if (!document.pointerLockElement && S.auto === 'timer') setTimeout(relock, 50);
};
document.onpointerlockerror = function () { S.errors++; };
document.onmousemove = function (e) {
  S.moves++;
  if (document.pointerLockElement) {
    S.lockedMoves++; S.mx += e.movementX; S.my += e.movementY;
    S.last = [e.clientX, e.clientY];
  }
};
document.onmousedown = function () { S.downs++; };
document.onmouseup = function () { S.ups++; };
document.onwheel = function () { S.wheels++; };
document.onkeydown = function (e) { S.keys.push('down:' + e.key); };
document.onkeyup = function (e) { S.keys.push('up:' + e.key); };
// The title mirrors the state, so that a poll needs no evaluation (every
// evaluation gives the page a user activation).
setInterval(function () { document.title = state(); }, 30);
function state() {
  var e = document.pointerLockElement;
  return JSON.stringify(Object.assign({locked: e ? e.id : null,
                                       fullscreen: !!document.fullscreenElement}, S));
}
</script>
"""


@dataclass
class Check:
    """One check of the run."""

    name: str
    passed: bool
    detail: str = ""


@dataclass
class Result:
    """What the run found."""

    checks: list[Check] = field(default_factory=list)
    notes: dict[str, Any] = field(default_factory=dict)
    log_lines: list[str] = field(default_factory=list)

    def expect(self, name: str, passed: bool, detail: str = "") -> None:
        """Records a check."""
        self.checks.append(Check(name, bool(passed), detail))
        log.info("%s: %s %s", "ok" if passed else "FAIL", name, detail)

    @property
    def passed(self) -> bool:
        """True if every check passed."""
        return all(c.passed for c in self.checks)


class Page:
    """The test page through the automation server."""

    def __init__(self, browser: automation.Browser) -> None:
        self.browser = browser

    def state(self) -> dict[str, Any]:
        """The page's record (`state()` of the page's script)."""
        value = self.browser.call("page.evaluate", expression="state()")["value"]
        return json.loads(value)

    def passive_state(self) -> dict[str, Any]:
        """The state from the page's title: no evaluation, so no user activation."""
        title = self.browser.call("page.info")["title"]
        try:
            return json.loads(title)
        except ValueError:
            return self.state()

    def run(self, expression: str) -> None:
        """Runs a statement in the page."""
        self.browser.call("page.evaluate", expression=expression)

    def wait(
        self,
        test: Callable[[dict[str, Any]], bool],
        timeout_s: float = 5.0,
        passive: bool = False,
    ) -> dict[str, Any]:
        """Polls the state until `test` holds or the time is up; returns the last state."""
        read = self.passive_state if passive else self.state
        deadline = time.monotonic() + timeout_s
        state = read()
        while not test(state) and time.monotonic() < deadline:
            time.sleep(0.1)
            state = read()
        return state


def collect(stream: Any, lines: list[str]) -> threading.Thread:
    def read() -> None:
        for line in stream:
            lines.append(line.rstrip())

    thread = threading.Thread(target=read, daemon=True)
    thread.start()
    return thread


def move_by(display: XDisplay, x: int, y: int, steps: int, dx: int, dy: int) -> tuple[int, int]:
    """Moves the pointer from (x, y) in `steps` steps of (dx, dy); returns the end."""
    for _ in range(steps):
        x, y = x + dx, y + dy
        display.motion(x, y)
        time.sleep(0.02)
    return x, y


def drive(display: XDisplay, window: int, page: Page, result: Result) -> None:
    """Plays the scenario and records the checks."""
    cx, cy = CANVAS[0], CANVAS[1] + TOOLBAR_HEIGHT
    display.motion(cx, cy)
    time.sleep(0.3)
    # 1. A click locks.
    display.button(1, True)
    display.button(1, False)
    state = page.wait(lambda s: s["locked"] == "c")
    result.expect(
        "a click locks the pointer", state["locked"] == "c", f"changes={state['changes']}"
    )
    result.expect("the page got one click", state["clicks"] == 1)
    result.expect("the request did not fail", state["errors"] == 0, str(state.get("error")))
    # 2. Relative motion. Xvfb's XTEST pointer is an absolute device: its raw
    # values are positions, not distances, so the sums below are not pixels
    # (a real mouse reports distances). The check is that raw motion reaches
    # the page as `movementX`, and not the absolute positions (`clientX` stays
    # the lock's point).
    before = page.state()
    x, y = move_by(display, cx, cy, 10, 5, 0)
    state = page.wait(
        lambda s: s["lockedMoves"] > before["lockedMoves"] and s["mx"] != before["mx"]
    )
    result.notes["movement_x_sum_of_ten_moves"] = state["mx"] - before["mx"]
    result.expect(
        "relative motion reaches movementX",
        state["lockedMoves"] > before["lockedMoves"] and state["mx"] != before["mx"],
        f"mousemove events {state['lockedMoves'] - before['lockedMoves']}, "
        f"movementX sum {state['mx'] - before['mx']}",
    )
    result.expect(
        "the events keep the lock's point",
        state["last"] is not None and abs(state["last"][0] - CANVAS[0]) < 80,
        f"clientX,Y of the last move {state['last']}",
    )
    # 3. Motion with the pointer at the window's edge ("no edge"): the grab
    # confines the cursor, the raw motion goes on.
    before = page.state()
    move_by(display, x, y, 40, 40, 0)
    state = page.wait(lambda s: s["lockedMoves"] - before["lockedMoves"] >= 20)
    result.expect(
        "motion past the edge still arrives",
        state["lockedMoves"] - before["lockedMoves"] >= 20,
        f"{state['lockedMoves'] - before['lockedMoves']} mousemove events for 40 moves to x=1850"
        f" in a window {WINDOW[0]} wide",
    )
    # 4. A click over the toolbar and a wheel notch go to the page.
    display.motion(100, 10)
    time.sleep(0.2)
    before = page.state()
    display.button(1, True)
    display.button(1, False)
    display.button(5, True)
    display.button(5, False)
    state = page.wait(lambda s: s["downs"] > before["downs"] and s["wheels"] > before["wheels"])
    result.expect(
        "a click on the toolbar rows goes to the page",
        state["downs"] > before["downs"] and state["ups"] > before["ups"],
        f"downs {before['downs']} -> {state['downs']}",
    )
    result.expect("the wheel goes to the page", state["wheels"] > before["wheels"])
    result.expect("the lock holds", state["locked"] == "c")
    # 5. Escape ends the lock, and the page sees no Escape key.
    display.focus(window)
    display.key("Escape")
    state = page.wait(lambda s: s["locked"] is None)
    result.expect("Escape ends the lock", state["locked"] is None)
    state = page.wait(lambda s: len(s["changes"]) >= 2)
    result.expect(
        "the page got pointerlockchange for it",
        state["changes"][-2:] == ["c", None],
        f"changes={state['changes']}",
    )
    time.sleep(0.2)
    state = page.state()
    result.expect(
        "the page got no Escape key",
        not any("Escape" in key for key in state["keys"]),
        f"keys={state['keys']}",
    )
    # 6. A second click locks again.
    display.motion(cx, cy)
    time.sleep(0.2)
    display.button(1, True)
    display.button(1, False)
    state = page.wait(lambda s: s["locked"] == "c")
    result.expect(
        "a second click locks again", state["locked"] == "c", f"changes={state['changes']}"
    )
    # 7. A window that loses the focus loses the lock.
    display.focus(display.root)
    state = page.wait(lambda s: len(s["changes"]) >= 4)
    result.expect(
        "a lost focus ends the lock",
        state["locked"] is None and state["changes"][-1] is None,
        f"changes={state['changes']}",
    )
    display.focus(window)
    time.sleep(0.3)
    drive_escape_cases(display, window, page, result)


def _click_lock(display: XDisplay, page: Page, passive: bool = False) -> dict[str, Any]:
    """Clicks the canvas and waits for the lock."""
    display.motion(CANVAS[0], CANVAS[1] + TOOLBAR_HEIGHT)
    time.sleep(0.2)
    display.button(1, True)
    display.button(1, False)
    return page.wait(lambda s: s["locked"] == "c", passive=passive)


def _grabs(result: Result) -> int:
    return sum("is grabbed" in line for line in result.log_lines)


def drive_escape_cases(display: XDisplay, window: int, page: Page, result: Result) -> None:
    """Escape with a modifier, no re-lock without a user activation, Escape with
    fullscreen and a lock."""
    # 8. Escape with a modifier held still ends the lock.
    state = _click_lock(display, page)
    result.expect("a click locks (modifier case)", state["locked"] == "c")
    display.key_event("Shift_L", True)
    display.key("Escape")
    display.key_event("Shift_L", False)
    state = page.wait(lambda s: s["locked"] is None)
    result.expect("Shift+Escape ends the lock", state["locked"] is None)
    # 9. After Escape, a request without a user activation is rejected: from a
    # timer and from the pointerlockchange handler. Then a click locks.
    for mode in ("timer", "change"):
        page.run(f"S.auto = '{mode}'")
        state = _click_lock(display, page, passive=True)
        result.expect(f"a click locks ({mode} case)", state["locked"] == "c")
        errors, grabs = state["errors"], _grabs(result)
        # The click's transient activation (5 s) must have run out.
        time.sleep(5.6)
        display.key("Escape")
        page.wait(lambda s, e=errors: s["errors"] > e, 3.0, passive=True)
        time.sleep(0.3)
        state = page.passive_state()
        result.expect(
            f"no re-lock without an activation ({mode})",
            state["locked"] is None and state["errors"] > errors and _grabs(result) == grabs,
            f"locked={state['locked']} errors {errors} -> {state['errors']}, "
            f"grabs {grabs} -> {_grabs(result)}",
        )
        page.run("S.auto = null")
        state = _click_lock(display, page)
        result.expect(f"a click locks again after the rejection ({mode})", state["locked"] == "c")
        display.key("Escape")
        page.wait(lambda s: s["locked"] is None)
    # 10. Fullscreen and a lock: the first Escape ends the lock, the second
    # leaves fullscreen.
    page.run("S.auto = 'fs'")
    display.motion(CANVAS[0], CANVAS[1] + TOOLBAR_HEIGHT)
    display.button(1, True)
    display.button(1, False)
    state = page.wait(lambda s: s["fullscreen"])
    result.expect("a click gives fullscreen", state["fullscreen"], f"errors={state['errors']}")
    time.sleep(0.5)
    page.run("S.auto = null")
    state = _click_lock(display, page)
    result.expect(
        "a click then locks in fullscreen",
        state["fullscreen"] and state["locked"] == "c",
        f"fullscreen={state['fullscreen']} locked={state['locked']} errors={state['errors']}",
    )
    display.key("Escape")
    state = page.wait(lambda s: s["locked"] is None)
    time.sleep(0.3)
    state = page.state()
    result.expect(
        "the first Escape ends the lock and keeps fullscreen",
        state["locked"] is None and state["fullscreen"],
        f"fullscreen={state['fullscreen']} locked={state['locked']}",
    )
    display.key("Escape")
    state = page.wait(lambda s: not s["fullscreen"])
    result.expect("the second Escape leaves fullscreen", not state["fullscreen"])
    result.expect(
        "the page got no Escape key",
        not any("Escape" in key for key in state["keys"]),
        f"keys={state['keys']}",
    )


def run(swb_path: Path | None, as_json: bool) -> int:
    """Runs the scenario; returns the exit code (0: every check passed)."""
    binary = swb.find_swb(swb_path)
    if binary is None:
        raise FileNotFoundError("the swb binary does not exist; run `just build`")
    scratch = paths.repo_root() / "tmp"
    scratch.mkdir(exist_ok=True)
    result = Result()
    with tempfile.TemporaryDirectory(dir=scratch) as directory:
        page_file = Path(directory) / "pointer-lock.html"
        page_file.write_text(PAGE)
        xvfb, name = start_xvfb()
        gui: subprocess.Popen[str] | None = None
        display: XDisplay | None = None
        reader: threading.Thread | None = None
        try:
            display = XDisplay(name)
            gui = subprocess.Popen(
                [str(binary), "--remote-port", "0", "--js", page_file.as_uri()],
                env=gui_environment(name, "swb::gui::lock=debug"),
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
            )
            reader = collect(gui.stderr, result.log_lines)
            address = automation.read_address(gui)
            window = display.wait_for_window(30.0)
            display.move_resize(window, 0, 0, *WINDOW)
            with automation.Browser(address) as browser:
                if not browser.wait_for_load(30_000):
                    raise RuntimeError("the page did not load in time")
                display.focus(window)
                time.sleep(0.5)
                drive(display, window, Page(browser), result)
            lines = [line for line in result.log_lines if "pointer lock" in line]
            grabs = sum("is grabbed" in line for line in lines)
            result.expect(
                "the GUI released the cursor after each grab",
                grabs >= 2 and sum("is released" in line for line in lines) == grabs,
                "; ".join(line.split("pointer lock: ")[-1] for line in lines),
            )
        except (XError, RuntimeError, OSError) as error:
            result.expect("the run completes", False, str(error))
        finally:
            if display is not None:
                display.close()
            if gui is not None:
                stop(gui)
            if reader is not None:
                reader.join(timeout=2)
            stop(xvfb)
    report(result, as_json)
    return 0 if result.passed else 1


def report(result: Result, as_json: bool) -> None:
    """Prints the result: the checks, one line each, or JSON."""
    if as_json:
        print(
            json.dumps(
                {
                    "passed": result.passed,
                    "notes": result.notes,
                    "checks": [c.__dict__ for c in result.checks],
                },
                indent=2,
            )
        )
    else:
        for check in result.checks:
            print(f"{'ok  ' if check.passed else 'FAIL'} {check.name}  {check.detail}")
        print(f"notes: {result.notes}")
