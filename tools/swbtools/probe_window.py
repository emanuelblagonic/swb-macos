"""The `window` cases of `swbtools probe` (M24 step 1a): Chromium with a window.

Playwright's keyboard and wheel go to the page through DevTools and never reach the
browser's own shortcuts (the zoom keys, Ctrl + wheel). A case with `"window": true` runs
in Playwright's full Chromium (`headless=False`) on a private `Xvfb` that the tool starts
and stops, and its `xkey`, `xkeydown`, `xkeyup`, `xwheel` and `xnumlock` steps go through
the X server (XTEST, `xinput.XDisplay`), as a person's input does.

- One Chromium per case, so that the zoom (kept per host for the life of a browser
  profile) of one case does not reach the next.
- No viewport emulation (`no_viewport`): the window decides the viewport. The tool sizes
  the window until the page area is the case's `viewport` at 100 % (`innerWidth` and
  `innerHeight`), or fails. With a `scale`, Chromium gets `--force-device-scale-factor` and
  the window is `viewport * scale` X pixels (the desktop's scale factor).
- Everything runs on the private display: Chromium gets an environment without
  `WAYLAND_*` and with `DISPLAY` set to it, and the flag `--ozone-platform=x11`.
- The page's state between steps is read through the page: a script appends to an
  array, the `record` step evaluates an expression and keeps its value (also across a
  navigation), and a `js` query reads the array at the end.

The format is in `probe.py` and docs/testing.md ("Probe Chromium behaviour", "Window cases").
"""

import asyncio
import json
import logging
import shutil
import subprocess
import tempfile
from collections.abc import Awaitable, Callable, Sequence
from dataclasses import dataclass, replace
from pathlib import Path
from typing import Any

from PIL import Image
from playwright.async_api import BrowserContext, Page, Playwright, async_playwright

from swbtools import browser, paths
from swbtools.gui_latency import start_xvfb, stop
from swbtools.manifest import Fixture
from swbtools.pages import read_meta
from swbtools.probe_cases import STEP_OPTIONS, Case, ProbeError
from swbtools.probe_format import CaseResult, Row
from swbtools.probe_server import CaseServer, serve_case, write_case_files
from swbtools.reference import load_settled_js, parse_captured
from swbtools.routing import Replayer
from swbtools.xinput import KEY_ALIASES, XDisplay, XError, parse_keys

log = logging.getLogger(__name__)

SETTLE_MS = 200
"""How long `xkey` and `xwheel` wait after the input (the `settle` option): the browser
changes the zoom, and the page sees it after a task or two."""

WHEEL_INTERVAL_MS = 30
"""The pause between the notches of an `xwheel` step (the `interval_ms` option)."""

POINTER_SETTLE_S = 0.05
"""The pause after the pointer moved to the wheel's point, before the first notch."""

SHOT_SETTLE_MS = 150
"""How long a `pixels` or `ink` query waits before it reads the screen (the compositor draws
the last frame)."""

FOCUS_WAIT_MS = 5000
FOCUS_SETTLE_MS = 300
FIT_ATTEMPTS = 6
FIT_WAIT_MS = 2000
WINDOW_TIMEOUT_S = 30.0
"""How long to wait for Chromium's window."""

WHEEL_UP = 4
WHEEL_DOWN = 5

RunSteps = Callable[..., Awaitable[None]]
RunQuery = Callable[..., Awaitable[list[Row]]]


@dataclass(frozen=True)
class Hooks:
    """The functions of `probe.py` that a window case uses (passed in because `probe.py`
    imports this module)."""

    run_steps: RunSteps
    """`probe.run_steps`: the steps that Playwright runs."""
    run_query: RunQuery
    """`probe._run_query`."""
    first_line: Callable[[Exception], str]
    js_timeout_s: float
    """The default time that a `js` query may run."""


def step_kind(step: dict[str, Any]) -> str:
    """The kind of a step: its key that is not an option."""
    return next(key for key in step if key not in STEP_OPTIONS)


def substitute_text(text: str, server: CaseServer, folder: str, file_dir: str) -> str:
    """Replaces the placeholders of a case in a text: those of `CaseServer.substitute` and
    `$FILEDIR`, the `file:` URL of the folder with the case's files and resources (with a
    trailing `/`)."""
    return server.substitute(text, folder).replace("$FILEDIR", file_dir)


def _substitute_value(value: Any, apply: Callable[[str], str]) -> Any:
    if isinstance(value, str):
        return apply(value)
    if isinstance(value, list):
        return [_substitute_value(v, apply) for v in value]
    if isinstance(value, dict):
        return {k: _substitute_value(v, apply) for k, v in value.items()}
    return value


def substitute_case(case: Case, apply: Callable[[str], str]) -> Case:
    """The case with the placeholders replaced in its page, its resources, its steps and
    its `js` queries."""
    steps = tuple(_substitute_value(step, apply) for step in case.steps)
    resources = tuple(replace(r, text=apply(r.text)) for r in case.resources)
    queries = tuple(
        replace(q, target=apply(q.target), frame=q.frame and apply(q.frame))
        if q.kind == "js"
        else q
        for q in case.queries
    )
    return replace(case, html=apply(case.html), resources=resources, steps=steps, queries=queries)


PROFILE_PATH_LIMIT = 100
"""The longest path of the profile directory's `SingletonSocket` that a headed Chromium
accepts (the path of a Unix socket has at most 107 bytes; a longer one makes it exit with
SIGTRAP at start; the headless shell has no such socket). The same holds for the sockets
that it makes in its `TMPDIR`, so the tool gives it the profile directory as `TMPDIR`."""


def short_profile_dir() -> Path:
    """A new empty profile directory for a windowed Chromium with a short path. Playwright
    would make one in the temporary directory, which in a git worktree (`TMPDIR` in the
    checkout's `tmp/`) can be too long (`PROFILE_PATH_LIMIT`); then the directory is in
    `~/.cache`. The caller removes it."""
    base = Path(tempfile.gettempdir())
    prefix = "swb-window-"
    longest = len(str(base)) + 1 + len(prefix) + 8 + len("/SingletonSocket")
    if longest > PROFILE_PATH_LIMIT:  # `mkdtemp` adds 8 characters
        base = Path.home() / ".cache"
        base.mkdir(parents=True, exist_ok=True)
    return Path(tempfile.mkdtemp(prefix=prefix, dir=base))


def chromium_environment(
    display: str, system_fonts: bool = False, tmpdir: Path | None = None
) -> dict[str, str]:
    """The environment of the windowed Chromium: the test settings, no Wayland variable,
    `DISPLAY` the private display, and `TMPDIR` the `tmpdir` (the profile directory: Chromium
    makes Unix sockets there, and a long path of a worktree's `tmp/` makes a headed Chromium
    exit with SIGTRAP at start). Raises `ProbeError` if the result could reach another
    display."""
    env = {
        k: v for k, v in browser.browser_env(system_fonts).items() if not k.startswith("WAYLAND_")
    }
    env["DISPLAY"] = display
    env["XDG_SESSION_TYPE"] = "x11"
    if tmpdir is not None:
        env["TMPDIR"] = str(tmpdir)
    if env["DISPLAY"] != display or any(k.startswith("WAYLAND_") for k in env):
        raise ProbeError("the window case would not run on the private display")
    return env


def chromium_arguments(scale: float, offline: bool = False) -> list[str]:
    """The command line switches of a windowed Chromium: the test settings, the X11
    platform, no audio, no scrollbars (as the headless shell: a headed Chromium has 15 px
    scrollbars that swb does not have), and the desktop's scale factor when it is not 1."""
    extra = ["--ozone-platform=x11", "--mute-audio", "--hide-scrollbars"]
    if scale != 1:
        extra.append(f"--force-device-scale-factor={scale:g}")
    return browser.chromium_args(extra, offline)


class WindowInput:
    """The input of a window case: keys and the wheel through XTEST, aimed at Chromium's
    top-level window."""

    def __init__(self, display: XDisplay, window: int, scale: float) -> None:
        self.display = display
        self.window = window
        self.scale = scale
        self.origin = (0, 0)
        """The screen position of the page area's top left corner, in X pixels."""

    def set_origin(self, viewport: tuple[int, int], inner: tuple[int, int]) -> None:
        """Sets `origin` from the window's geometry and the page area's size (`inner`, CSS
        px at 100 %): the page area is the bottom right part of the window (the browser's
        tab strip and toolbar are above it)."""
        geometry = self.display.geometry(self.window)
        if geometry is None:
            raise ProbeError("the browser window is gone")
        x, y, width, height = geometry
        self.origin = (
            x + width - round(inner[0] * self.scale),
            y + height - round(inner[1] * self.scale),
        )

    def page_image(self) -> Image.Image:
        """The pixels of the page area as the X server has them (device pixels: what is on
        the screen). Playwright's screenshot is no use under a browser zoom: it is cropped to
        the viewport's size in CSS px."""
        geometry = self.display.geometry(self.window)
        if geometry is None:
            raise ProbeError("the browser window is gone")
        x, y, width, height = geometry
        left, top = self.origin[0] - x, self.origin[1] - y
        data = self.display.image(self.window, left, top, width - left, height - top)
        return Image.frombytes("RGB", (width - left, height - top), data, "raw", "BGRX")

    def focus(self) -> None:
        """Gives the window the keyboard focus (Xvfb has no window manager)."""
        self.display.focus(self.window)

    def press(self, combination: str, down: bool, up: bool) -> None:
        """Presses the keys of `combination` in order and releases them in reverse order
        (`down` and `up` select the halves: a held key is `down` now and `up` later; the
        keys of a combination released later are released in reverse order too)."""
        keys = parse_keys(combination)
        self.focus()
        if down:
            for key in keys:
                self.display.key_event(key, True)
        if up:
            for key in reversed(keys):
                self.display.key_event(key, False)

    async def wheel(
        self,
        notches: int,
        point: tuple[float, float],
        modifiers: Sequence[str],
        interval_ms: int,
    ) -> None:
        """Moves the pointer to the viewport point `point` (CSS px of the page area at 100 %
        zoom), holds the modifiers and turns the wheel: button 4 for a negative number of
        notches (up), 5 for a positive one, one press and release per notch."""
        x = self.origin[0] + round(point[0] * self.scale)
        y = self.origin[1] + round(point[1] * self.scale)
        keys = [KEY_ALIASES[m] for m in modifiers]
        self.display.motion(x, y)
        await asyncio.sleep(POINTER_SETTLE_S)
        for key in keys:
            self.display.key_event(key, True)
        try:
            button = WHEEL_UP if notches < 0 else WHEEL_DOWN
            for number in range(abs(notches)):
                self.display.button(button, True)
                self.display.button(button, False)
                if interval_ms and number + 1 < abs(notches):
                    await asyncio.sleep(interval_ms / 1000)
        finally:
            for key in reversed(keys):
                self.display.key_event(key, False)


async def fit_window(page: Page, xinput: WindowInput, viewport: tuple[int, int]) -> tuple[int, int]:
    """Resizes the window until the page area (`innerWidth` x `innerHeight`) is `viewport`
    at 100 % zoom. Returns the size that the page reports. Raises `ProbeError` if it
    does not come to it (a window larger than the screen, say)."""
    scale = xinput.scale
    inner: tuple[int, int] = (0, 0)
    for _ in range(FIT_ATTEMPTS):
        inner = tuple(await page.evaluate("[innerWidth, innerHeight]"))  # type: ignore[assignment]
        dw, dh = (round((want - have) * scale) for want, have in zip(viewport, inner, strict=True))
        if dw == 0 and dh == 0:
            return inner
        geometry = xinput.display.geometry(xinput.window)
        if geometry is None:
            raise ProbeError("the browser window is gone")
        _, _, width, height = geometry
        xinput.display.move_resize(xinput.window, 0, 0, max(width + dw, 200), max(height + dh, 200))
        for _ in range(FIT_WAIT_MS // 50):
            await page.wait_for_timeout(50)
            if tuple(await page.evaluate("[innerWidth, innerHeight]")) != inner:
                break
    raise ProbeError(
        f"cannot size the window: the page area is {inner[0]}x{inner[1]}, "
        f"the case wants {viewport[0]}x{viewport[1]} (the screen is 5120x1440 X pixels)"
    )


async def wait_for_focus(page: Page) -> None:
    """Waits until the page has the keyboard focus (`document.hasFocus()`) and a little
    longer. A key that comes earlier does not reach the page: the browser takes it (it
    still zooms, but the page sees no `keydown`; measured in M24 step 1a). Raises
    `ProbeError` if the page does not get the focus."""
    for _ in range(FOCUS_WAIT_MS // 50):
        if await page.evaluate("document.hasFocus()"):
            await page.wait_for_timeout(FOCUS_SETTLE_MS)
            return
        await page.wait_for_timeout(50)
    raise ProbeError("the page did not get the keyboard focus")


def _json_value(value: Any) -> Any:
    try:
        json.dumps(value)
    except TypeError as error:
        raise ProbeError(f"the value is not JSON: {error}") from error
    return value


class WindowRunner:
    """Runs the window cases of a probe run: owns the private `Xvfb`, the connection to
    it and Playwright. Start it with `async with`; it stops Xvfb by its PID on exit."""

    def __init__(self, system_fonts: bool = False) -> None:
        self.system_fonts = system_fonts
        self._xvfb: subprocess.Popen[bytes] | None = None
        self._display: XDisplay | None = None
        self._name = ""
        self._playwright_manager = async_playwright()
        self._playwright: Playwright | None = None
        self.swb_target: tuple[Case, Path, str | None] | None = None
        """What swb needs to run the case that ran last (`--with-swb`): the case with its
        placeholders replaced, the page's path and its URL if it is served (`None`: the
        file). `None` for a case with a fixture, which swb does not replay here."""

    async def __aenter__(self) -> "WindowRunner":
        try:
            self._xvfb, self._name = start_xvfb()
            self._display = XDisplay(self._name)
        except XError as error:
            await self.__aexit__(None, None, None)
            raise ProbeError(f"window cases need Xvfb and libX11 with XTEST: {error}") from error
        try:
            self._playwright = await self._playwright_manager.__aenter__()
        except BaseException:
            # Xvfb must not stay behind when Playwright does not start.
            await self.__aexit__(None, None, None)
            raise
        return self

    async def __aexit__(self, *exc: object) -> None:
        if self._playwright is not None:
            await self._playwright_manager.__aexit__(None, None, None)
            self._playwright = None
        if self._display is not None:
            self._display.close()
            self._display = None
        if self._xvfb is not None:
            stop(self._xvfb)
            self._xvfb = None

    async def run(
        self,
        case: Case,
        number: int,
        directory: Path,
        server: CaseServer,
        hooks: Hooks,
        shots: Path | None = None,
    ) -> CaseResult:
        """Runs one window case in a new Chromium (and closes it) and returns its rows: the
        `record` rows of the steps, then the queries."""
        if self._playwright is None or self._display is None:
            raise ProbeError("the window runner is not started")
        folder = f"case-{number}"
        self.swb_target = None
        file_dir = _case_directory(case, number, directory, server)
        case = substitute_case(
            case,
            lambda text: substitute_text(text, server, folder, file_dir.as_uri() + "/"),
        )
        # Every case starts with the keyboard as Xvfb has it: Num Lock off (a case's
        # `xnumlock` step does not reach the next case).
        self._display.set_num_lock(False)
        profile = short_profile_dir()
        try:
            env = chromium_environment(self._name, self.system_fonts, profile)
            try:
                context = await self._playwright.chromium.launch_persistent_context(
                    str(profile),
                    headless=False,
                    args=chromium_arguments(case.scale, offline=case.fixture is not None),
                    env=env,
                    no_viewport=True,
                    timezone_id=case.time_zone,
                    java_script_enabled=True,
                    locale="en-US",
                    color_scheme="light",
                    reduced_motion="no-preference",
                    service_workers="block",
                )
            except Exception as error:
                # Playwright's own errors (a crash at start, a missing browser) become the
                # probe's, so that the run ends with a message and not a traceback.
                raise ProbeError(f"case {case.name!r}: Chromium did not start: {error}") from error
            try:
                return await self._run_in(context, case, number, directory, server, hooks, shots)
            finally:
                await browser.close(context)
        finally:
            shutil.rmtree(profile, ignore_errors=True)

    async def _run_in(
        self,
        context: BrowserContext,
        case: Case,
        number: int,
        directory: Path,
        server: CaseServer,
        hooks: Hooks,
        shots: Path | None,
    ) -> CaseResult:
        assert self._display is not None
        if case.now is not None:
            await browser.fix_start_time(context, case.now, case.now_frozen)
        page = context.pages[0] if context.pages else await context.new_page()
        replayer, fixture_url = None, None
        if case.fixture is not None:
            replayer, fixture_url = await self._attach_fixture(context, page, case)
        try:
            window = self._display.wait_for_window(WINDOW_TIMEOUT_S)
        except XError as error:
            raise ProbeError(f"case {case.name!r}: {error}") from error
        xinput = WindowInput(self._display, window, case.scale)
        inner = await fit_window(page, xinput, case.viewport)
        xinput.set_origin(case.viewport, inner)
        # The page loads after the window has its size: it lays out for the final viewport.
        if fixture_url is not None:
            await load_settled_js(page, fixture_url, case.animations)
        else:
            await self._load(page, case, number, directory, server)
        await browser.wait_for_fonts(page)
        if not case.animations:
            await browser.stop_animations(page)
        await page.bring_to_front()
        xinput.focus()
        await wait_for_focus(page)
        result = CaseResult(case.name, case.viewport)
        try:
            await self._steps(page, case, xinput, hooks, result, shots)
        except ProbeError:
            raise
        except Exception as error:
            raise ProbeError(
                f"case {case.name!r}: step failed: {hooks.first_line(error)}"
            ) from error

        async def shoot() -> tuple[Image.Image, tuple[float, float]]:
            await page.wait_for_timeout(SHOT_SETTLE_MS)
            scroll = await page.evaluate("[scrollX, scrollY]")
            return xinput.page_image(), (scroll[0], scroll[1])

        for query in case.queries:
            result.rows.extend(
                await hooks.run_query(
                    page,
                    query,
                    case.animations,
                    case.js_timeout_s or hooks.js_timeout_s,
                    None,
                    shoot,
                )
            )
        if replayer is not None and replayer.missing:
            log.warning("%s: %d URLs not in the fixture", case.name, len(set(replayer.missing)))
        return result

    async def _attach_fixture(
        self, context: BrowserContext, page: Page, case: Case
    ) -> tuple[Replayer, str]:
        """Makes the page answer every request from the fixture of the case (a JavaScript
        fixture starts the page clock at its capture time). Returns the replayer and the
        fixture's URL."""
        assert case.fixture is not None
        directory = paths.fixture_directory(case.fixture, case.fixture_js)
        try:
            meta = read_meta(directory)
        except FileNotFoundError as error:
            raise ProbeError(f"case {case.name!r}: no fixture {directory}") from error
        if case.now is None:
            await browser.fix_start_time(context, parse_captured(meta.captured))
        replayer = Replayer(Fixture(directory))
        await replayer.attach(context, page)
        return replayer, meta.url

    async def _load(
        self, page: Page, case: Case, number: int, directory: Path, server: CaseServer
    ) -> None:
        if case.resources or case.http:
            path, url = serve_case(case, number, directory, server)
            self.swb_target = (case, path, url)
            await page.goto(url + case.query, wait_until="load")
            return
        path = directory / f"case-{number}.html"
        write_case_files(case, directory)
        self.swb_target = (case, path, None)
        await browser.load_html(
            page, path, server.substitute(case.html, f"case-{number}"), case.query
        )

    async def _steps(
        self,
        page: Page,
        case: Case,
        xinput: WindowInput,
        hooks: Hooks,
        result: CaseResult,
        shots: Path | None,
    ) -> None:
        for index, step in enumerate(case.steps, 1):
            kind = step_kind(step)
            argument = step[kind]
            if kind in ("xkey", "xkeydown", "xkeyup"):
                xinput.press(argument, kind != "xkeyup", kind != "xkeydown")
                if kind == "xkey":
                    await page.wait_for_timeout(step.get("settle", SETTLE_MS))
            elif kind == "xwheel":
                await xinput.wheel(
                    argument,
                    tuple(step["at"]),
                    step.get("modifiers", []),
                    step.get("interval_ms", WHEEL_INTERVAL_MS),
                )
                await page.wait_for_timeout(step.get("settle", SETTLE_MS))
            elif kind == "xnumlock":
                xinput.display.set_num_lock(argument)
            elif kind == "goto":
                await page.goto(argument, wait_until="load")
            elif kind == "reload":
                await page.reload(wait_until="load")
            elif kind == "record":
                value = _json_value(await page.evaluate(argument))
                label = f"#{index} {argument}"
                result.rows.append(Row("record", label, {"value": value}))
            else:
                await hooks.run_steps(page, [step], 0, shots, f"{case.name}-")


def _case_directory(case: Case, number: int, directory: Path, server: CaseServer) -> Path:
    """The directory that holds the files and the resources of the case on disk (its
    `$FILEDIR`): the case's folder of the server, else the probe's temporary directory."""
    return directory / f"case-{number}" if (case.resources or case.http) else directory
