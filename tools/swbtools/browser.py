"""Chromium setup shared by all commands: launch flags, fonts, page options.

The settings make Chromium output stable and comparable with swb. The
reasons for each one are in docs/testing.md ("Chromium settings").
"""

import logging
import os
import tempfile
from collections.abc import AsyncIterator, Awaitable, Callable, Sequence
from contextlib import asynccontextmanager
from datetime import datetime
from html import escape
from pathlib import Path

from playwright.async_api import (
    Browser,
    BrowserContext,
    Page,
    Playwright,
    async_playwright,
)

from swbtools import paths, webgl
from swbtools.boxes import COLLECT_JS, BoxDump, from_page_data
from swbtools.pixels import write_png_unless_close

log = logging.getLogger(__name__)

PAGE_VIEWPORT = (1280, 800)
"""Viewport for page fixtures, in CSS px."""

LAYOUT_VIEWPORT = (800, 600)
"""Viewport for layout tests, in CSS px."""

CHROMIUM_ARGS = [
    # Linear (unhinted) glyph advances also for fallback fonts. Without it,
    # the headless shell hints the advances of fallback glyphs to whole
    # pixels.
    "--font-render-hinting=none",
    # Grayscale anti-aliasing and plain sRGB output, as swb renders.
    "--disable-lcd-text",
    "--force-color-profile=srgb",
    # Playwright starts Chromium with `--disable-features=` and a list that includes
    # ThirdPartyStoragePartitioning, so that third-party frames share `localStorage`
    # and `sessionStorage` with the first-party origin. A later switch replaces the
    # earlier one. This is Playwright's list without that feature; with it, a third-party
    # frame has an area per top-level site (both measured, M9 feature 14b). Compare the
    # list with Playwright's when you upgrade it (docs/testing.md).
    "--disable-features=AvoidUnnecessaryBeforeUnloadCheckSync,"
    "BoundaryEventDispatchTracksNodeRemoval,DestroyProfileOnBrowserClose,"
    "DialMediaRouteProvider,GlobalMediaControls,HttpsUpgrades,LensOverlay,MediaRouter,"
    "PaintHolding,Translate,AutoDeElevate,RenderDocument,OptimizationHints,"
    "msForceBrowserSignIn,msEdgeUpdateLaunchServicesPreferredVersion",
]


OFFLINE_ARGS = [
    # `replay` answers every HTTP request from a fixture (the Fetch domain) but cannot
    # intercept a WebSocket: the page's `new WebSocket(url)` would reach the real host (M16
    # step 1b: four replays of the 1.fm page reached its Socket.IO server). These switches
    # leave the loopback to the local servers (the live server, a test's server) and send
    # everything else to nothing: a host name does not resolve, and a request that does
    # not need a name (an address literal, a proxied request) goes to a proxy on the
    # loopback that refuses it. No packet leaves the machine (docs/testing.md "Replay
    # offline").
    "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1 , EXCLUDE localhost",
    "--proxy-server=http://127.0.0.1:9",
    "--proxy-bypass-list=127.0.0.1;localhost;[::1]",
]
"""Chromium's switches that keep a replay offline, also for WebSockets. Every path that
runs Chromium on a replay (a `Replayer`) or on a local fixture passes `offline=True` to
`session` or `launch`; a path that loads the real network on purpose (`capture`, the
live probes with `--url`) does not, and says so in its docstring."""


def chromium_args(extra_args: Sequence[str] = (), offline: bool = False) -> list[str]:
    """The command line switches of the launch: the test settings, `OFFLINE_ARGS` when
    `offline`, then `extra_args`."""
    return [
        *CHROMIUM_ARGS,
        *(OFFLINE_ARGS if offline else ()),
        *webgl.flags(webgl.selected()),
        *extra_args,
    ]


def disable_features(*extra: str) -> str:
    """The `--disable-features` switch of the test settings with more features added (a
    later switch replaces the earlier one, so a caller that needs another feature off
    passes this). `replay --live-route` turns off `LocalNetworkAccessChecks`: Chromium
    refuses a public page's request to the loopback address, where the local live
    server listens (M16 step 1b)."""
    base = next(arg for arg in CHROMIUM_ARGS if arg.startswith("--disable-features="))
    return ",".join([base, *extra])


# Rendering settings added to the bundled fonts.conf. fontconfig's default
# is full hinting, which makes Chromium round glyph advances to whole pixels.
# swb uses unhinted outlines and unrounded advances.
_RENDER_SETTINGS = """\
  <match target="font">
    <edit name="antialias" mode="assign"><bool>true</bool></edit>
    <edit name="hinting" mode="assign"><bool>false</bool></edit>
    <edit name="hintstyle" mode="assign"><const>hintnone</const></edit>
    <edit name="rgba" mode="assign"><const>none</const></edit>
    <edit name="embeddedbitmap" mode="assign"><bool>false</bool></edit>
  </match>
"""


def write_fontconfig() -> Path:
    """Writes `out/fontconfig/fonts.conf`: the bundled `fonts.conf` plus
    rendering settings. Returns its path."""
    bundled = paths.fonts_conf()
    if not bundled.is_file():
        raise FileNotFoundError(f"{bundled} does not exist; use --system-fonts")
    wrapper = paths.out_dir() / "fontconfig" / "fonts.conf"
    wrapper.parent.mkdir(parents=True, exist_ok=True)
    wrapper.write_text(
        '<?xml version="1.0"?>\n'
        '<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">\n'
        "<!-- Generated by swbtools (tools/swbtools/browser.py). Do not edit. -->\n"
        "<fontconfig>\n"
        f"  <include>{escape(str(bundled))}</include>\n"
        f"{_RENDER_SETTINGS}"
        "</fontconfig>\n",
        encoding="utf-8",
    )
    return wrapper


def browser_env(system_fonts: bool) -> dict[str, str]:
    """Returns the environment for Chromium."""
    env = dict(os.environ)
    if not system_fonts:
        env["FONTCONFIG_FILE"] = str(write_fontconfig())
    env.update(webgl.environment(webgl.selected()))
    return env


RENDERER: str | None = None
"""The renderer string that the page saw in the last `launch` with `--webgl` (None
without the option); probe results and CPU results list it."""


async def read_renderer(browser: Browser) -> str:
    """Reads the WebGL renderer string (`WEBGL_debug_renderer_info`) in a page of its
    own."""
    context = await browser.new_context(java_script_enabled=True)
    try:
        page = await context.new_page()
        return str(await page.evaluate(webgl.PROBE_JS))
    finally:
        await context.close()


async def launch(
    playwright: Playwright,
    system_fonts: bool = False,
    extra_args: Sequence[str] = (),
    offline: bool = False,
) -> Browser:
    """Launches headless Chromium with the test settings. `extra_args` are
    added to the command line (for example `--js-flags=--jitless`); `offline`
    adds `OFFLINE_ARGS`. With `--webgl NAME`, fails when the page's renderer is not
    the one that NAME asks for (`webgl.check_renderer`)."""
    browser = await playwright.chromium.launch(
        args=chromium_args(extra_args, offline), env=browser_env(system_fonts), headless=True
    )
    log.info("Chromium %s", browser.version)
    global RENDERER
    name = webgl.selected()
    RENDERER = await read_renderer(browser) if name else None
    if name is not None and RENDERER is not None:
        log.warning("WebGL renderer %s: %s", name, RENDERER)
        try:
            webgl.check_renderer(name, RENDERER)
        except RuntimeError:
            await browser.close()
            raise
    return browser


async def new_context(
    browser: Browser,
    viewport: tuple[int, int],
    time_zone: str | None = None,
    javascript: bool = False,
) -> BrowserContext:
    """Creates a browser context: JavaScript disabled (unless `javascript`),
    device scale factor 1, and the same media features as swb. `time_zone` is
    an IANA name (the time zone of `Date`); without it the context has the
    machine's zone."""
    width, height = viewport
    return await browser.new_context(
        timezone_id=time_zone,
        viewport={"width": width, "height": height},
        device_scale_factor=1,
        java_script_enabled=javascript,
        locale="en-US",
        color_scheme="light",
        reduced_motion="no-preference",
        service_workers="block",
    )


# Starts the page clock at a fixed time. The clock runs on from there at real
# speed: `Date.now()` is the real time plus a constant offset. The wrapper
# is a Proxy of the real `Date`, so statics, the prototype and `instanceof`
# work as before. With `frozen`, `Date.now()` is the start time itself. Not
# covered: `Intl.DateTimeFormat().format()` without an argument, `Temporal`
# and workers. Each document computes its own offset, so a frame that loads
# later than its parent also starts at the fixed time.
# Playwright's `clock.install` is not used: it replaces the timer functions,
# `requestAnimationFrame`, `performance` and `Date.prototype.constructor` with
# its own implementations (measured in docs/testing.md, "Fixed start time").
_FIXED_START_JS = """
(() => {
  const RealDate = Date;
  const offset = %(ms)d - RealDate.now();
  const now = %(frozen)s ? () => %(ms)d : () => RealDate.now() + offset;
  const FakeDate = new Proxy(RealDate, {
    construct(target, args, newTarget) {
      const target2 = newTarget === FakeDate ? target : newTarget;
      return Reflect.construct(target, args.length === 0 ? [now()] : args, target2);
    },
    apply() { return new RealDate(now()).toString(); },
    get(target, property) { return property === 'now' ? now : Reflect.get(target, property); },
  });
  Object.defineProperty(RealDate.prototype, 'constructor',
    { value: FakeDate, writable: true, configurable: true });
  Object.defineProperty(window, 'Date',
    { value: FakeDate, writable: true, configurable: true });
})();
"""


# Removes `SharedWorker`, so that a page that tests for it takes its path for
# browsers without it (swb has no `SharedWorker`). Used with the global option
# `--no-shared-worker`.
_NO_SHARED_WORKER_JS = "delete window.SharedWorker;"

# Removes `Intl` (swb has none), so that a page loads its JavaScript
# implementation of it. Used with the global option `--no-intl`. Dates still
# format with the native `toLocale*String`, which swb has not either; the
# option measures the cost of the polyfills.
_NO_INTL_JS = "delete window.Intl;"


async def fix_start_time(context: BrowserContext, start: datetime, frozen: bool = False) -> None:
    """Makes the page clock of every document in the context start at
    `start` (see `_FIXED_START_JS`). With `frozen`, `Date.now()` stays at
    `start` (M17 step 1: a page that reads the clock once gets the same
    milliseconds in every run)."""
    milliseconds = int(start.timestamp() * 1000)
    script = _FIXED_START_JS % {"ms": milliseconds, "frozen": "true" if frozen else "false"}
    await context.add_init_script(script)


@asynccontextmanager
async def session(
    viewport: tuple[int, int],
    system_fonts: bool = False,
    javascript: bool = False,
    extra_args: Sequence[str] = (),
    start_time: datetime | None = None,
    offline: bool = False,
) -> AsyncIterator[tuple[Browser, BrowserContext, Page]]:
    """Starts Chromium with the test settings and yields the browser, a
    context with `viewport` and a new page. Closes Chromium on exit, also
    when the body fails. With `start_time`, the page clock starts then. With
    `offline` (a replay or a local fixture), `OFFLINE_ARGS` are added."""
    async with async_playwright() as playwright:
        chromium = await launch(playwright, system_fonts, extra_args, offline)
        try:
            context = await new_context(chromium, viewport, javascript=javascript)
            if javascript and paths.no_shared_worker():
                await context.add_init_script(_NO_SHARED_WORKER_JS)
            if javascript and paths.no_intl():
                await context.add_init_script(_NO_INTL_JS)
            if start_time is not None:
                await fix_start_time(context, start_time)
            yield chromium, context, await context.new_page()
        finally:
            await chromium.close()


async def in_chromium[T](
    run: Callable[[Page, Path], Awaitable[T]], extra_args: Sequence[str] = ()
) -> T:
    """Calls `run` with a Chromium page (the layout test settings) and a
    temporary directory for the pages. `extra_args` are flags for Chromium's
    launch."""
    async with session(LAYOUT_VIEWPORT, extra_args=extra_args) as (_, _, page):
        with tempfile.TemporaryDirectory(prefix="swb-measure-") as directory:
            return await run(page, Path(directory))


async def load_html(page: Page, path: Path, html: str, query: str = "") -> None:
    """Writes `html` to `path` and loads that file in `page`, with `query`
    (`?a=1`, or empty) after the file's URL."""
    path.write_text(html, encoding="utf-8")
    await page.goto(path.as_uri() + query, wait_until="load")


async def scroll_through(page: Page, pause_ms: int = 250, max_steps: int | None = None) -> None:
    """Scrolls down the whole page in steps, then back to the top, so that
    lazy-loaded images load. `max_steps` stops early; use it for pages with
    scripts, where the height can grow for ever (infinite scroll)."""
    step = int(page.viewport_size["height"] * 0.8) if page.viewport_size else 600
    y = 0
    steps = 0
    while max_steps is None or steps < max_steps:
        steps += 1
        height = await page.evaluate("document.documentElement.scrollHeight")
        if y >= height:
            break
        await page.evaluate(f"window.scrollTo({{top: {y}, left: 0, behavior: 'instant'}})")
        await page.wait_for_timeout(pause_ms)
        y += step
    await scroll_to_top(page)


async def scroll_to_top(page: Page) -> None:
    """Scrolls to the top at once. A page with `scroll-behavior: smooth` on
    the root (GitHub) animates a plain `scrollTo(0, 0)`, and the box dump and
    the screenshot then come from the middle of the animation (M10 step 1:
    the reference of github-swb was scrolled by 394 px)."""
    await page.evaluate("window.scrollTo({top: 0, left: 0, behavior: 'instant'})")


# A constructed stylesheet, so that no element is added to the document.
_STOP_ANIMATIONS_JS = """
() => {
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(
    '*, *::before, *::after { animation: none !important; transition: none !important; }'
  );
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
}
"""


async def stop_animations(page: Page) -> None:
    """Turns off CSS animations and transitions, so that every element has
    its base style. Box dumps and screenshots then do not depend on timing.
    swb does not run animations either."""
    await page.evaluate(_STOP_ANIMATIONS_JS)


_WAIT_FOR_FONTS_JS = """
async () => {
  // Layout starts the loads of the fonts that the text uses; a load that
  // starts after the `load` event is not part of it. Force layout, wait,
  // and repeat for loads that the first fonts' text triggers.
  for (let i = 0; i < 3; i++) {
    document.documentElement.offsetHeight;
    await document.fonts.ready;
  }
}
"""


async def wait_for_fonts(page: Page) -> None:
    """Waits until the web fonts that the page uses have loaded (or
    failed), so that measurements do not depend on the timing of the font
    loads."""
    await page.evaluate(_WAIT_FOR_FONTS_JS)


async def collect_boxes(page: Page, url: str) -> BoxDump:
    """Returns the box dump of the page. Call it with the page scrolled to
    the top, so that fixed elements are at their initial position."""
    return from_page_data(url, await page.evaluate(COLLECT_JS))


async def screenshot(page: Page, path: Path) -> None:
    """Saves a PNG of the first viewport. Keeps an existing file that differs
    only by noise (see `write_png_unless_close`)."""
    png = await page.screenshot(animations="disabled", caret="hide")
    write_png_unless_close(path, png)


async def wait_for_network_idle(page: Page, timeout_ms: int = 15000) -> None:
    """Waits until the page makes no requests for 500 ms. Logs a timeout."""
    try:
        await page.wait_for_load_state("networkidle", timeout=timeout_ms)
    except Exception as error:
        log.warning("network did not become idle: %s", error)


class PendingRequests:
    """Tracks the requests of a page that have not finished. Scripts (ads,
    analytics) can keep the network busy for ever; after a capped wait the
    tool logs what is still pending."""

    def __init__(self, page: Page) -> None:
        self.urls: dict[object, str] = {}
        page.on("request", lambda request: self.urls.__setitem__(request, request.url))
        page.on("requestfinished", lambda request: self.urls.pop(request, None))
        page.on("requestfailed", lambda request: self.urls.pop(request, None))

    def pending(self) -> list[str]:
        """Returns the URLs of the requests that have not finished."""
        return sorted(self.urls.values())
