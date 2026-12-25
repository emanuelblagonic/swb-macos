"""`swbtools reference NAME`: Chromium output for a page fixture.

Chromium loads the fixture's URL with every request answered from the
fixture, then writes `reference/boxes.json` and `reference/screenshot.png`.

`reference --js NAME` does the same for a JavaScript fixture
(`fixtures/js/NAME`): JavaScript on, the page clock starting at the capture
time, the output in `out/js-reference/NAME/` (docs/testing.md, "Compare with
JavaScript on").
"""

import asyncio
import logging
import struct
from dataclasses import dataclass, field
from datetime import UTC, datetime
from pathlib import Path

from playwright.async_api import Page

from swbtools import browser, paths
from swbtools.boxes import write_dump
from swbtools.manifest import Fixture
from swbtools.pages import (
    REFERENCE_BOXES,
    REFERENCE_DIR,
    REFERENCE_SCREENSHOT,
    list_fixtures,
    read_meta,
)
from swbtools.routing import Replayer, parse_live_route

log = logging.getLogger(__name__)


async def load_settled(page: Page, url: str) -> None:
    """Loads `url` (served from the fixture) and waits until the page is
    stable: lazy images loaded, web fonts loaded, animations off, scrolled to
    the top. `reference` and the live captures of `compare` share it."""
    await page.goto(url, wait_until="load", timeout=60_000)
    # Load lazy images everywhere on the page, then measure at the top.
    await browser.scroll_through(page, pause_ms=100)
    await browser.wait_for_network_idle(page)
    await browser.scroll_to_top(page)
    await browser.wait_for_fonts(page)
    await browser.stop_animations(page)


async def render_fixture(
    fixture_path: Path,
    url: str,
    output: Path,
    viewport: tuple[int, int] = browser.PAGE_VIEWPORT,
    system_fonts: bool = False,
    scale: float = 1.0,
) -> list[str]:
    """Loads `url` from the fixture and writes the box dump and the
    screenshot into `output`. Returns the URLs that were not in the fixture.
    With a `scale` other than 1, Chromium has that real device scale factor: `viewport` is
    the window in device px (the viewport is then `viewport / scale` CSS px), the box dump
    is in CSS px, the screenshot in device px."""
    fixture = Fixture(fixture_path)
    replayer = Replayer(fixture)
    async with browser.session(viewport, system_fonts, offline=True, scale=scale) as (
        _,
        context,
        page,
    ):
        await replayer.attach(context, page)
        await load_settled(page, url)
        dump = await browser.collect_boxes(page, url)
        write_dump(output / REFERENCE_BOXES, dump)
        await browser.screenshot(page, output / REFERENCE_SCREENSHOT, viewport, scale)
    return sorted(set(replayer.missing))


JS_IDLE_TIMEOUT_MS = 15_000
"""Cap of the wait for network idle after `load`, with JavaScript on."""

JS_SETTLE_MS = 1_000
"""Wait after the network is idle, for timers and layout that the scripts
start late. The page is not scrolled: scripts react to scrolling."""


async def load_settled_js(page: Page, url: str, animations: bool = False) -> None:
    """Loads `url` (served from the fixture) with JavaScript on and waits
    until the page is done: `load`, network idle (capped), `JS_SETTLE_MS`,
    web fonts loaded, animations off (unless `animations`: the page's
    animations and transitions keep running). No scrolling."""
    await page.goto(url, wait_until="load", timeout=60_000)
    await browser.wait_for_network_idle(page, JS_IDLE_TIMEOUT_MS)
    await page.wait_for_timeout(JS_SETTLE_MS)
    await browser.wait_for_fonts(page)
    if not animations:
        await browser.stop_animations(page)
    await browser.scroll_to_top(page)


@dataclass
class JsRender:
    """What `render_js_fixture` observed besides the output files."""

    missing: list[str] = field(default_factory=list)
    """Requested URLs that the fixture does not have."""
    errors: list[str] = field(default_factory=list)
    """Console errors and uncaught exceptions of the page."""


async def render_js_fixture(
    fixture_path: Path,
    url: str,
    output: Path,
    viewport: tuple[int, int],
    start_time: datetime,
    system_fonts: bool = False,
    scale: float = 1.0,
) -> JsRender:
    """Loads `url` from the fixture in Chromium with JavaScript on and the
    clock at `start_time`, and writes the box dump and the screenshot into
    `output` (`scale` other than 1: the real device scale factor, `viewport` the window in
    device px)."""
    fixture = Fixture(fixture_path)
    # The routes of the global `--js-route` (M16 step 3c): a local live server answers them;
    # Chromium is offline (always, as in `replay`) and may reach the loopback.
    routes = tuple(parse_live_route(text) for text in paths.js_routes())
    replayer = Replayer(fixture, routes=routes)
    extra_args = [browser.disable_features("LocalNetworkAccessChecks")] if routes else []
    result = JsRender()
    async with browser.session(
        viewport,
        system_fonts,
        javascript=True,
        extra_args=extra_args,
        start_time=start_time,
        offline=True,
        scale=scale,
    ) as (
        _,
        context,
        page,
    ):
        await replayer.attach(context, page)
        page.on(
            "console",
            lambda message: (
                result.errors.append(f"console: {message.text}")
                if message.type == "error"
                else None
            ),
        )
        page.on("pageerror", lambda error: result.errors.append(f"exception: {error}"))
        await load_settled_js(page, url)
        write_dump(output / REFERENCE_BOXES, await browser.collect_boxes(page, url))
        await browser.screenshot(page, output / REFERENCE_SCREENSHOT, viewport, scale)
    result.missing = sorted(set(replayer.missing))
    return result


def parse_captured(captured: str) -> datetime:
    """Parses the `captured` time of `fixture.json` (UTC, ISO 8601). A time
    without an offset is UTC."""
    time = datetime.fromisoformat(captured)
    return time if time.tzinfo is not None else time.replace(tzinfo=UTC)


def f32(value: float) -> float:
    """`value` rounded to a single-precision float (as Rust's `f32`)."""
    return struct.unpack("f", struct.pack("f", value))[0]


def scaled_viewport(viewport: tuple[int, int], scale: float) -> tuple[float, float]:
    """The CSS viewport of a window of `viewport` device px at `scale` (a page zoom of
    that factor): `width x (1 / scale)` and `height x (1 / scale)` in single precision, as
    swb's page zoom has it (`zoomed_view`; 1163.6364 for 1280 at 1.1; swb takes fractional
    sizes, and Chromium's layout viewport under a browser zoom is fractional too). The
    last bit matters: a `srcset` candidate that is exactly as wide as `25vw` needs is
    taken or not by it (M24 step 4b). At scale 1 it is `viewport`."""
    if scale == 1:
        return viewport
    inverse = f32(1 / f32(scale))
    return max(1.0, f32(f32(viewport[0]) * inverse)), max(1.0, f32(f32(viewport[1]) * inverse))


def width_only_viewport(viewport: tuple[int, int], scale: float) -> tuple[int, int]:
    """The whole CSS viewport of a zoom of `scale`: `round(width / scale) x round(height /
    scale)`, at least 1 px. `compare --width-only` runs both browsers at scale 1 with it."""
    return max(1, round(viewport[0] / scale)), max(1, round(viewport[1] / scale))


def effective(
    viewport: tuple[int, int], scale: float, width_only: bool
) -> tuple[tuple[int, int], float]:
    """The window (device px) and the device scale factor that both browsers run with for
    `--scale` and `--width-only`: `viewport` and `scale` as given, but with `width_only` the
    whole CSS viewport of the zoom at scale 1."""
    if width_only:
        return width_only_viewport(viewport, scale), 1.0
    return viewport, scale


def reference_js(
    names: list[str], system_fonts: bool, scale: float = 1.0, width_only: bool = False
) -> int:
    """Generates the JavaScript-on references of the named fixtures of
    `fixtures/js/` into `out/js-reference/NAME/` (`out/js-reference-x1.25/NAME/` at a
    `scale` other than 1: Chromium has that real device scale factor and a window of the
    fixture's viewport in device px; `out/js-reference-w1.25/NAME/` with `width_only`)."""
    status = 0
    for name in names:
        directory = paths.js_fixture_dir(name)
        try:
            meta = read_meta(directory)
        except FileNotFoundError:
            log.error("%s: no fixture.json in %s", name, directory)
            status = 1
            continue
        output = paths.js_reference_dir(name, scale, width_only)
        output.mkdir(parents=True, exist_ok=True)
        window, device_scale = effective(meta.viewport, scale, width_only)
        result = asyncio.run(
            render_js_fixture(
                directory,
                meta.url,
                output,
                window,
                parse_captured(meta.captured),
                system_fonts,
                device_scale,
            )
        )
        for url in result.missing:
            log.warning("%s: not in fixture: %s", name, url)
        for error in result.errors:
            log.warning("%s: %s", name, error)
        print(
            f"{name}: JavaScript reference written to {output} "
            f"({len(result.missing)} URLs not in fixture, {len(result.errors)} errors)"
        )
    return status


def reference(
    names: list[str], system_fonts: bool, scale: float = 1.0, width_only: bool = False
) -> int:
    """Generates the references of the named fixtures (all if empty). At a `scale` other
    than 1 they go to `out/reference-x1.25/NAME/` (not into the fixture; Chromium has that
    real device scale factor and a window of the fixture's viewport in device px), with
    `width_only` to `out/reference-w1.25/NAME/`."""
    status = 0
    for name in names or list_fixtures():
        directory = paths.fixture_dir(name)
        try:
            meta = read_meta(directory)
        except FileNotFoundError:
            log.error("%s: no fixture.json; capture the fixture first", name)
            status = 1
            continue
        output = (
            directory / REFERENCE_DIR
            if scale == 1
            else paths.scaled_reference_dir(name, scale, width_only)
        )
        if scale != 1:
            output.mkdir(parents=True, exist_ok=True)
        window, device_scale = effective(meta.viewport, scale, width_only)
        missing = asyncio.run(
            render_fixture(directory, meta.url, output, window, system_fonts, device_scale)
        )
        for url in missing:
            log.warning("%s: not in fixture: %s", name, url)
        print(f"{name}: reference written to {output} ({len(missing)} URLs not in fixture)")
    return status
