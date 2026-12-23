"""`swbtools gui-voxel`: the voxel game (target 16, `fixtures/js/sunvale`) in
swb's GUI with WebGL, on a private X server (M23 step 8a, ADR 0062 section 8,
docs/testing.md "GUI voxel game").

The tool starts its own `Xvfb` (a free display number; it never uses the
desktop's display) and the GUI of a `webgl` build there (the Wayland
variables removed), with the fixture served by `--replay` and JavaScript on,
sets the window to a 1280 x 720 page area, and plays the game with XTEST
(`swbtools/xinput.py`): a click on the canvas starts the game and locks the
pointer, motion turns the camera, `W` moves the player, Escape ends the lock
and opens the pause menu, a click on Resume locks again, a window that loses
the focus pauses the game, and the page area of the window shows the world.
The game's state is read through the automation server (`page.evaluate`: the
page's own variables); the GUI's log (`swb::gui::lock`) shows the grab and
the release.

The GPU process runs on llvmpipe (Mesa's software renderer: the environment
of `just test-webgl`) unless `--renderer default` leaves the environment as
it is (then the GPU process takes the machine's GPU). The tool records no
times.

Limits (Xvfb): XTEST's pointer is an absolute device, so the size and sign of
a relative motion are not reliable (the tool checks that the camera turns, not
by how much); there is no window manager and no cursor image (a hidden cursor
cannot be seen); X11 has no `Locked` grab (the grab is `Confined`).

Every process that the tool starts is stopped by its PID, also after an
error.
"""

import json
import logging
import os
import subprocess
import threading
import time
from collections.abc import Mapping
from pathlib import Path
from typing import Any

from swbtools import automation, paths, swb
from swbtools.gui_latency import TOOLBAR_HEIGHT, gui_environment, start_xvfb, stop
from swbtools.gui_pointer_lock import Result, collect, move_by, report
from swbtools.pages import read_meta
from swbtools.xinput import XDisplay, XError

log = logging.getLogger(__name__)

PAGE_AREA = (1280, 720)
"""The page area in pixels: the window is this wide and `TOOLBAR_HEIGHT`
higher."""

RENDERERS = ("llvmpipe", "default")
"""The values of `--renderer`."""

TITLE_TIMEOUT_S = 60.0
"""How long the title screen may take on llvmpipe (the first frame builds the
world and compiles the shaders)."""

FRAME_MEAN_LIMIT = 2.0
"""The largest mean difference (0 to 255 a channel) between the window's page
area and the GUI's own frame of the page."""

FRAME_OVER_16_LIMIT = 0.02
"""The largest share of the channel values that differ by more than 16."""

WORLD_SPREAD_MIN = 12.0
"""The smallest standard deviation of the window's page area: the message
"This world needs WebGL 2" on a flat background is below it."""

STATE = """(() => {
  const lock = document.pointerLockElement;
  return JSON.stringify({
    ready: typeof chunks !== 'undefined' && chunks.length > 0
      && chunks.some(c => c.land.count > 0),
    started, playing, menu, lock: lock ? lock.id : null,
    veil: !document.getElementById('veil').hidden,
    panel: document.getElementById('panel').textContent.slice(0, 120),
    yaw: player.yaw, pitch: player.pitch, x: player.x, y: player.y, z: player.z,
    keys: window.__keys || [], inner: [innerWidth, innerHeight],
  });
})()"""
"""The page's state. The game's `let` variables are global lexical bindings of
the classic script, which an evaluation reads by name."""

KEY_RECORDER = """(() => {
  window.__keys = [];
  for (const type of ['keydown', 'keyup']) {
    window.addEventListener(type, e => window.__keys.push(type + ':' + e.code), true);
  }
})()"""
"""Records every key event that reaches the page (capture phase on the
window), to see that Escape does not."""

BUTTON_CENTER = """(() => {
  const r = document.querySelector(%s).getBoundingClientRect();
  return JSON.stringify([r.x + r.width / 2, r.y + r.height / 2]);
})()"""
"""The center of an element in page pixels (`%s`: its selector as a JSON
string)."""


def vendor_file(directory: Path = Path("/usr/share/glvnd/egl_vendor.d")) -> Path | None:
    """Mesa's EGL vendor file (the first file of `directory` that names
    `libEGL_mesa`; `SWB_TEST_EGL_VENDOR_FILE` overrides it, as in `just
    test-webgl`), or None."""
    named = os.environ.get("SWB_TEST_EGL_VENDOR_FILE")
    if named:
        return Path(named)
    if directory.is_dir():
        for path in sorted(directory.glob("*.json")):
            if "libEGL_mesa" in path.read_text(encoding="utf-8", errors="replace"):
                return path
    return None


def renderer_environment(renderer: str, vendor: Path | None) -> dict[str, str]:
    """The environment variables that choose the GPU process's renderer:
    for `llvmpipe` those of `just test-webgl` (Mesa's vendor file, software
    rendering, two threads); for `default` none."""
    if renderer == "default":
        return {}
    if renderer != "llvmpipe":
        raise ValueError(f"unknown renderer {renderer!r}")
    if vendor is None:
        raise FileNotFoundError("Mesa's EGL vendor file is missing (needed for llvmpipe)")
    return {
        "__EGL_VENDOR_LIBRARY_FILENAMES": str(vendor),
        "LIBGL_ALWAYS_SOFTWARE": "1",
        "LP_NUM_THREADS": "2",
    }


def frame_difference(window: bytes, frame: bytes) -> tuple[float, float]:
    """The mean difference and the share of differences over 16 of the
    channel values of two pictures of the same size: `window` as 4 bytes a
    pixel (blue, green, red, unused: `XDisplay.image`), `frame` as 3 bytes a
    pixel (red, green, blue)."""
    import numpy as np

    a = np.frombuffer(window, dtype=np.uint8).reshape(-1, 4)[:, 2::-1].astype(np.int16)
    b = np.frombuffer(frame, dtype=np.uint8).reshape(-1, 3).astype(np.int16)
    if a.shape != b.shape:
        raise ValueError(f"pictures of different sizes: {a.shape[0]} and {b.shape[0]} pixels")
    difference = np.abs(a - b)
    return float(difference.mean()), float((difference > 16).mean())


def spread(window: bytes) -> float:
    """The standard deviation of the color values of a window picture."""
    import numpy as np

    a = np.frombuffer(window, dtype=np.uint8).reshape(-1, 4)[:, :3]
    return float(a.std())


class Game:
    """The game's page through the automation server."""

    def __init__(self, browser: automation.Browser) -> None:
        self.browser = browser

    def evaluate(self, expression: str) -> Any:
        """The value of an expression."""
        return self.browser.call("page.evaluate", expression=expression)["value"]

    def state(self) -> dict[str, Any]:
        """The page's state (`STATE`); `{"error": ...}` while the game's
        variables do not exist yet."""
        try:
            return dict(json.loads(self.evaluate(STATE)))
        except (automation.AutomationError, ValueError, TypeError) as error:
            return {"error": str(error)}

    def wait(self, test: Any, timeout_s: float = 10.0) -> dict[str, Any]:
        """Polls the state until `test(state)` holds or the time is up; returns
        the last state."""
        deadline = time.monotonic() + timeout_s
        state = self.state()
        while not test(state) and time.monotonic() < deadline:
            time.sleep(0.1)
            state = self.state()
        return state

    def center(self, selector: str) -> tuple[float, float]:
        """The center of the first element that matches `selector`, in page
        pixels."""
        x, y = json.loads(self.evaluate(BUTTON_CENTER % json.dumps(selector)))
        return float(x), float(y)


def _grabs(result: Result) -> int:
    return sum("the cursor is grabbed" in line for line in result.log_lines)


def _releases(result: Result) -> int:
    return sum("the cursor is released" in line for line in result.log_lines)


def _click_page(display: XDisplay, x: float, y: float) -> None:
    """A click at a point of the page area."""
    display.motion(round(x), round(y) + TOOLBAR_HEIGHT)
    time.sleep(0.2)
    display.button(1, True)
    display.button(1, False)


def _wait_log(result: Result, test: Any, timeout_s: float = 3.0) -> bool:
    """Waits until `test(result)` holds (the log lines come from a thread)."""
    deadline = time.monotonic() + timeout_s
    while not test(result) and time.monotonic() < deadline:
        time.sleep(0.05)
    return bool(test(result))


def drive(display: XDisplay, window: int, game: Game, result: Result) -> None:
    """Plays the scenario and records the checks."""
    # 1. The title screen.
    state = game.wait(lambda s: s.get("ready") and not s.get("error"), TITLE_TIMEOUT_S)
    result.expect(
        "the title screen comes",
        bool(state.get("ready")) and not state.get("started"),
        f"started={state.get('started')} veil={state.get('veil')} {state.get('error', '')}",
    )
    result.expect(
        "the page area is 1280 x 720",
        state.get("inner") == list(PAGE_AREA),
        f"inner={state.get('inner')}",
    )
    result.expect(
        "the page did not stop at the WebGL message",
        "needs WebGL" not in str(state.get("panel")),
        str(state.get("panel")),
    )
    game.evaluate(KEY_RECORDER)
    display.focus(window)
    time.sleep(0.5)
    # 2. A click on the canvas starts the game and locks the pointer.
    _click_page(display, PAGE_AREA[0] / 2, PAGE_AREA[1] / 2)
    state = game.wait(lambda s: s.get("lock") == "world" and s.get("playing"))
    result.expect(
        "a click starts the game and locks the canvas",
        state.get("lock") == "world" and bool(state.get("playing")) and not state.get("veil"),
        f"lock={state.get('lock')} playing={state.get('playing')} veil={state.get('veil')}",
    )
    result.expect(
        "the GUI grabbed the cursor",
        _wait_log(result, lambda r: _grabs(r) >= 1),
        f"grabs={_grabs(result)}",
    )
    # 3. Motion turns the camera. Xvfb's motion is not relative, so the sizes
    # and signs mean nothing: the camera must turn.
    before = game.state()
    x, y = PAGE_AREA[0] // 2, PAGE_AREA[1] // 2 + TOOLBAR_HEIGHT
    x, y = move_by(display, x, y, 10, 5, 0)
    move_by(display, x, y, 10, 0, 5)
    state = game.wait(lambda s: (s["yaw"], s["pitch"]) != (before["yaw"], before["pitch"]), 5.0)
    result.expect(
        "motion turns the camera",
        (state["yaw"], state["pitch"]) != (before["yaw"], before["pitch"]),
        f"yaw {before['yaw']:.3f} -> {state['yaw']:.3f}, "
        f"pitch {before['pitch']:.3f} -> {state['pitch']:.3f}",
    )
    # 4. W held for about a second moves the player.
    display.focus(window)
    before = game.state()
    display.key_event("w", True)
    time.sleep(1.0)
    display.key_event("w", False)
    time.sleep(0.3)
    state = game.state()
    moved = ((state["x"] - before["x"]) ** 2 + (state["z"] - before["z"]) ** 2) ** 0.5
    result.notes["moved_blocks_with_w"] = round(moved, 2)
    result.expect("W moves the player", moved > 0.3, f"moved {moved:.2f} blocks")
    # 5. Escape ends the lock, releases the grab and opens the pause menu; the
    # page gets no Escape key.
    releases = _releases(result)
    display.key("Escape")
    state = game.wait(lambda s: s.get("lock") is None and s.get("menu") == "pause")
    result.expect(
        "Escape ends the lock and shows the pause menu",
        state.get("lock") is None and state.get("menu") == "pause" and bool(state.get("veil")),
        f"lock={state.get('lock')} menu={state.get('menu')} veil={state.get('veil')}",
    )
    result.expect(
        "the GUI released the grab",
        _wait_log(result, lambda r: _releases(r) > releases),
        f"grabs={_grabs(result)} releases={_releases(result)}",
    )
    time.sleep(0.5)
    state = game.state()
    result.expect(
        "the page got no Escape key and did not lock again",
        not any("Escape" in key for key in state["keys"])
        and state["lock"] is None
        and not state["playing"],
        f"keys={state['keys']} lock={state['lock']} playing={state['playing']}",
    )
    # 6. A click on Resume locks again.
    grabs = _grabs(result)
    cx, cy = game.center("#resume")
    _click_page(display, cx, cy)
    state = game.wait(lambda s: s.get("lock") == "world" and s.get("playing"))
    result.expect(
        "a click on Resume locks again",
        state.get("lock") == "world" and bool(state.get("playing")) and not state.get("veil"),
        f"lock={state.get('lock')} playing={state.get('playing')} menu={state.get('menu')}",
    )
    result.expect(
        "the GUI grabbed the cursor again",
        _wait_log(result, lambda r: _grabs(r) > grabs),
        f"grabs={_grabs(result)}",
    )
    # 7. A window that loses the focus pauses the game and releases the grab.
    releases = _releases(result)
    display.focus(display.root)
    state = game.wait(lambda s: s.get("menu") == "pause" and not s.get("playing"))
    result.expect(
        "a lost focus pauses the game",
        state.get("menu") == "pause" and state.get("lock") is None and not state.get("playing"),
        f"lock={state.get('lock')} playing={state.get('playing')} menu={state.get('menu')}",
    )
    result.expect(
        "a lost focus releases the grab",
        _wait_log(result, lambda r: _releases(r) > releases),
        f"grabs={_grabs(result)} releases={_releases(result)}",
    )
    display.focus(window)
    # 8. The window shows the world: in the pause menu the world does not move
    # (the game's clock stops with a menu), so the window and the GUI's frame
    # can be compared.
    time.sleep(2.0)
    check_frame(display, window, game, result)


def check_frame(display: XDisplay, window: int, game: Game, result: Result) -> None:
    """Compares the page area of the window with the GUI's screenshot."""
    from io import BytesIO

    from PIL import Image

    width, height = PAGE_AREA
    picture = display.image(window, 0, TOOLBAR_HEIGHT, width, height)
    png = game.browser.screenshot()
    frame = Image.open(BytesIO(png)).convert("RGB")
    if frame.size != PAGE_AREA:
        result.expect("the window shows the GUI's frame", False, f"the frame is {frame.size}")
        return
    mean, over = frame_difference(picture, frame.tobytes())
    result.notes["frame_difference"] = {"mean": round(mean, 3), "over_16": round(over, 5)}
    result.expect(
        "the window shows the GUI's frame",
        mean <= FRAME_MEAN_LIMIT and over <= FRAME_OVER_16_LIMIT,
        f"mean {mean:.3f} (at most {FRAME_MEAN_LIMIT}), "
        f"{over * 100:.2f} % over 16 (at most {FRAME_OVER_16_LIMIT * 100:.0f} %)",
    )
    deviation = spread(picture)
    result.expect(
        "the window shows the world",
        deviation >= WORLD_SPREAD_MIN and "needs WebGL" not in str(game.state().get("panel")),
        f"standard deviation of the colors {deviation:.1f} (at least {WORLD_SPREAD_MIN})",
    )


def run(swb_path: Path | None, renderer: str, as_json: bool) -> int:
    """Runs the scenario; returns the exit code (0: every check passed)."""
    binary = swb.find_swb(swb_path)
    if binary is None:
        raise FileNotFoundError("the swb binary does not exist; run `just build`")
    environment = renderer_environment(renderer, vendor_file())
    fixture = paths.fixture_directory("sunvale", True)
    meta = read_meta(fixture)
    result = Result()
    xvfb, name = start_xvfb()
    gui: subprocess.Popen[str] | None = None
    display: XDisplay | None = None
    reader: threading.Thread | None = None
    try:
        display = XDisplay(name)
        env: Mapping[str, str] = {**gui_environment(name, "swb::gui::lock=debug"), **environment}
        gui = subprocess.Popen(
            [str(binary), "--remote-port", "0", "--replay", str(fixture), "--js", meta.url],
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        reader = collect(gui.stderr, result.log_lines)
        address = automation.read_address(gui)
        window = display.wait_for_window(30.0)
        display.move_resize(window, 0, 0, PAGE_AREA[0], PAGE_AREA[1] + TOOLBAR_HEIGHT)
        with automation.Browser(address) as browser:
            if not browser.wait_for_load(int(TITLE_TIMEOUT_S * 1000)):
                raise RuntimeError("the page did not load in time")
            drive(display, window, Game(browser), result)
    except (XError, RuntimeError, OSError, automation.AutomationError) as error:
        result.expect("the run completes", False, str(error))
    except KeyError as error:
        # `Game.state` gives `{"error": ...}` when the page cannot answer.
        result.expect("the run completes", False, f"the page's state has no {error}")
    finally:
        if display is not None:
            display.close()
        if gui is not None:
            stop(gui)
        if reader is not None:
            reader.join(timeout=2)
        stop(xvfb)
    result.notes["renderer"] = renderer
    report(result, as_json)
    return 0 if result.passed else 1
