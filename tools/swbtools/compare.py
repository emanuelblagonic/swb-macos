"""`swbtools compare NAME`: run swb on a fixture and compare with Chromium.

Output goes to `out/compare/<name>/`: swb's box dump and screenshot, the
diff image, swb's log and `report.html`.

Two options extend the comparison (docs/testing.md, "Compare swb with
Chromium"):

- `--js` compares a JavaScript fixture (`fixtures/js/NAME`) with Chromium's
  JavaScript-on output in `out/js-reference/NAME/`; the output is in
  `out/compare/js-NAME/` ("Compare with JavaScript on" in docs/testing.md).
- `--full-page` adds Chromium's and swb's full-page screenshots, a
  full-page pixel score and the list of differing regions.
- `--scale Z` compares at a device scale factor (a page zoom of Z): a window of W x H
  device px (the fixture's viewport), so a CSS viewport of W / Z x H / Z (fractional).
  Chromium has the real device scale factor (`--force-device-scale-factor`, as under a
  browser zoom: borders are rounded to device px), swb `--scale Z` and the fractional
  `--size`. The references are kept per scale (`out/reference-x1.25/NAME/`,
  `out/js-reference-x1.25/NAME/`), the output in `out/compare/NAME-x1.25/`; at scale 1 all
  paths stay as they are.
- `--scale Z --width-only` is the baseline of that: both browsers at scale 1 with the CSS
  viewport `round(W / Z) x round(H / Z)` (`NAME-w1.25`, `out/reference-w1.25/`,
  `out/js-reference-w1.25/`). The difference of the two runs is what the scale itself changes.
- `--click SELECTOR` compares the page after clicks. Chromium's boxes and
  screenshots then come from a live capture, not from the committed
  reference. All file names of such a run end with the state name, so that
  the plain run's files stay.
"""

import asyncio
import hashlib
import json
import logging
import math
import re
import shutil
from dataclasses import dataclass
from pathlib import Path

from swbtools import paths, swb
from swbtools.automation import AutomationError, Browser
from swbtools.boxes import BoxDump, read_dump
from swbtools.fullpage import FullPage, compare_full_page
from swbtools.live import LiveOutput, capture_live
from swbtools.pages import (
    META_FILE,
    REFERENCE_BOXES,
    REFERENCE_DIR,
    REFERENCE_SCREENSHOT,
    read_meta,
)
from swbtools.pixels import compare_screenshots
from swbtools.reference import (
    effective,
    parse_captured,
    reference,
    reference_js,
    scaled_viewport,
)
from swbtools.report import write_report
from swbtools.scoring import Scores, compare
from swbtools.swb_state import StateError, capture_state

log = logging.getLogger(__name__)

SWB_BOXES = "boxes.json"
SWB_SCREENSHOT = "screenshot.png"
SWB_FULL_PAGE = "fullpage.png"
SWB_LOG = "swb.log"
SWB_FULL_PAGE_LOG = "swb-fullpage.log"
REFERENCE_COPY = "reference.png"
REFERENCE_LIVE_BOXES = "reference-boxes.json"
REFERENCE_FULL_PAGE = "reference-fullpage.png"
DIFF_IMAGE = "diff.png"
DIFF_FULL_PAGE = "diff-fullpage.png"
REPORT = "report.html"


@dataclass(frozen=True)
class Options:
    """What `compare` does beyond the plain first-viewport comparison."""

    full_page: bool = False
    clicks: tuple[str, ...] = ()
    """Selectors to click, in order, in both browsers."""
    javascript: bool = False
    """Compare a fixture of `fixtures/js/` with JavaScript on."""
    scale: float = 1.0
    """The device scale factor of both browsers (`--scale`); the window is the fixture's
    viewport in device px, the CSS viewport that divided by the scale (`scaled_viewport`)."""
    width_only: bool = False
    """With `scale`: both browsers at scale 1 with the whole CSS viewport of the zoom
    (`--width-only`, `width_only_viewport`)."""


def state_suffix(clicks: tuple[str, ...]) -> str:
    """The suffix of the output files of a state: empty for the plain run,
    else `-click-<slug>-<hash>` (the hash tells apart different selector
    lists with the same slug)."""
    if not clicks:
        return ""
    slug = re.sub(r"[^a-z0-9]+", "-", " ".join(clicks).lower()).strip("-")[:32].strip("-")
    digest = hashlib.sha256("\0".join(clicks).encode()).hexdigest()[:6]
    return f"-click-{slug}-{digest}" if slug else f"-click-{digest}"


def named(file: str, suffix: str) -> str:
    """Inserts the state suffix before the extension: `boxes.json` and
    `-click-a-1` give `boxes-click-a-1.json`."""
    stem, dot, extension = file.rpartition(".")
    return f"{stem}{suffix}{dot}{extension}"


def output_dir(
    name: str, javascript: bool = False, scale: float = 1.0, width_only: bool = False
) -> Path:
    """Returns `out/compare/<name>/`, or `out/compare/js-<name>/` for a
    JavaScript fixture. At a `scale` other than 1 the name ends with `-x1.25` (`-w1.25`
    with `width_only`)."""
    suffix = paths.scale_suffix(scale, width_only)
    if javascript:
        return paths.out_dir() / "compare" / f"js{paths.variant()}-{name}{suffix}"
    return paths.out_dir() / "compare" / f"{name}{suffix}"


def reference_path(
    name: str, javascript: bool = False, scale: float = 1.0, width_only: bool = False
) -> Path:
    """Returns the directory of Chromium's reference output (at a `scale` other than 1,
    one in `out/`: `out/reference-x1.25/NAME/`, `-w1.25` with `width_only`)."""
    if javascript:
        return paths.js_reference_dir(name, scale, width_only)
    if scale != 1:
        return paths.scaled_reference_dir(name, scale, width_only)
    return paths.fixture_dir(name) / REFERENCE_DIR


SWB_JS_SETTLE_MS = 1_500
"""The page time that swb runs the event loop after the load, in virtual
time: Chromium's reference waits for 500 ms of network idle and then
`JS_SETTLE_MS` (1 s) in real time (`reference.py`)."""


def swb_js_options(javascript: bool, captured: str | None = None) -> list[str]:
    """Returns the swb options for JavaScript. With `captured` (the
    fixture's capture time), the page clock starts at that time, as
    Chromium's does, runs in virtual time, and the event loop runs for
    `SWB_JS_SETTLE_MS` after the load."""
    if not javascript:
        return []
    options = ["--js"]
    for route in paths.js_routes():  # the global `--js-route` (M16 step 3c)
        options += ["--replay-route", route]
    if captured is not None:
        start = parse_captured(captured)
        options += [
            "--now",
            str(round(start.timestamp() * 1000)),
            "--virtual-time",
            "--settle-ms",
            str(SWB_JS_SETTLE_MS),
        ]
    return options


def run_swb(
    name: str,
    swb_binary: Path,
    output: Path,
    full_page: bool = False,
    javascript: bool = False,
    scale: float = 1.0,
    width_only: bool = False,
) -> bool:
    """Runs swb on the fixture. Returns True if it wrote a box dump. With
    `full_page`, a second run writes the full-page screenshot. With
    `javascript`, swb gets `--js` and the clock options. With `scale` swb gets `--scale`
    and the CSS viewport of `scaled_viewport` (with `width_only` scale 1 and the whole CSS
    viewport of the zoom)."""
    fixture = paths.fixture_directory(name, javascript)
    meta = read_meta(fixture)
    window, scale = effective(meta.viewport, scale, width_only)
    viewport = scaled_viewport(window, scale)
    extra = swb_js_options(javascript, meta.captured)
    for stale in (SWB_BOXES, SWB_SCREENSHOT, SWB_FULL_PAGE):
        (output / stale).unlink(missing_ok=True)
    command = swb.replay_command(
        swb_binary,
        fixture,
        meta.url,
        viewport,
        output / SWB_BOXES,
        output / SWB_SCREENSHOT,
        extra,
        scale,
    )
    status = swb.run(command, log_file=output / SWB_LOG)
    if status != 0:
        log.error("%s: swb exited with status %d; see %s", name, status, output / SWB_LOG)
    if not (output / SWB_BOXES).is_file():
        log.error("%s: swb wrote no box dump", name)
        return False
    if full_page:
        command = swb.full_page_command(
            swb_binary, fixture, meta.url, viewport, output / SWB_FULL_PAGE, scale
        )
        if swb.run(command, log_file=output / SWB_FULL_PAGE_LOG) != 0:
            log.error("%s: swb failed to take the full-page screenshot", name)
            return False
    return True


def run_swb_state(name: str, swb_binary: Path, output: Path, options: Options, suffix: str) -> bool:
    """Runs swb through the automation API: load, click, then write the box
    dump and the screenshots of the state. Returns True on success."""
    fixture = paths.fixture_directory(name, False)
    meta = read_meta(fixture)
    files = [named(f, suffix) for f in (SWB_BOXES, SWB_SCREENSHOT, SWB_FULL_PAGE)]
    for stale in files:
        (output / stale).unlink(missing_ok=True)
    try:
        log_file = output / named(SWB_LOG, suffix)
        with Browser.start(
            swb_binary, fixture, meta.viewport, log_file=log_file, animations=False
        ) as browser:
            capture_state(
                browser,
                meta.url,
                list(options.clicks),
                output / files[0],
                output / files[1],
                output / files[2] if options.full_page else None,
            )
    except (StateError, AutomationError, OSError, RuntimeError) as error:
        log.error(
            "%s: swb could not reach the state: %s; see %s",
            name,
            error,
            output / named(SWB_LOG, suffix),
        )
        return False
    return True


def run_chromium_state(name: str, output: Path, options: Options, suffix: str) -> bool:
    """Captures the live Chromium output of a run: the boxes, the viewport
    screenshot of a state and the full-page screenshot. Returns True on
    success."""
    fixture = paths.fixture_directory(name, False)
    meta = read_meta(fixture)
    window, scale = effective(meta.viewport, options.scale, options.width_only)
    live = LiveOutput(
        boxes=output / named(REFERENCE_LIVE_BOXES, suffix),
        viewport_png=output / named(REFERENCE_COPY, suffix) if options.clicks else None,
        full_page_png=output / named(REFERENCE_FULL_PAGE, suffix) if options.full_page else None,
    )
    try:
        result = asyncio.run(
            capture_live(
                fixture,
                meta.url,
                window,
                list(options.clicks),
                live,
                scale=scale,
            )
        )
    except Exception as error:
        log.error("%s: Chromium could not reach the state: %s", name, error)
        return False
    for url in result.missing:
        log.warning("%s: not in fixture: %s", name, url)
    return True


def compare_fixture(
    name: str,
    swb_binary: Path | None,
    tolerance: float,
    threshold: int,
    options: Options | None = None,
) -> Scores | None:
    """Compares one fixture. With `swb_binary=None`, uses the output that is
    already in the output directory (swb's and, for `--full-page` and
    `--click`, Chromium's). Returns None on failure."""
    options = options or Options()
    js = options.javascript
    fixture = paths.fixture_directory(name, js)
    scale = options.scale
    width_only = options.width_only
    reference_dir = reference_path(name, js, scale, width_only)
    suffix = state_suffix(options.clicks)
    if scale != 1 and (options.clicks or options.full_page):
        log.error("%s: --scale does not work with --click or --full-page", name)
        return None
    if js and (options.full_page or options.clicks):
        log.error("%s: --js does not work with --full-page or --click", name)
        return None
    if not (fixture / META_FILE).is_file():
        log.error("%s: %s does not exist; capture the fixture first", name, fixture / META_FILE)
        return None
    # A state is compared with a live capture; only the plain run needs the
    # committed reference.
    missing = not options.clicks and not (reference_dir / REFERENCE_BOXES).is_file()
    if missing and (scale == 1 or not make_scaled_reference(name, js, scale, width_only)):
        log.error(
            "%s: no reference; run `swbtools reference %s%s%s`",
            name,
            "--js " if js else "",
            f"--scale {scale:g} {'--width-only ' if width_only else ''}" if scale != 1 else "",
            name,
        )
        return None
    output = output_dir(name, js, scale, width_only)
    output.mkdir(parents=True, exist_ok=True)
    if swb_binary is not None and not run_outputs(name, swb_binary, output, options, suffix):
        return None
    swb_boxes = output / named(SWB_BOXES, suffix)
    if not swb_boxes.is_file():
        log.error("%s: %s does not exist", name, swb_boxes)
        return None

    if options.clicks:
        reference_boxes = output / named(REFERENCE_LIVE_BOXES, suffix)
        reference_png = output / named(REFERENCE_COPY, suffix)
    else:
        reference_boxes = reference_dir / REFERENCE_BOXES
        reference_png = reference_dir / REFERENCE_SCREENSHOT
    if not reference_boxes.is_file():
        log.error("%s: %s does not exist", name, reference_boxes)
        return None
    reference_dump = read_dump(reference_boxes)
    # With JavaScript, scripts, styles and frames without a box do not count:
    # they come and go at moments that differ from run to run.
    comparison = compare(reference_dump, read_dump(swb_boxes), tolerance, skip_ignored=js)

    images: dict[str, str] = {}
    pixels = None
    swb_png = output / named(SWB_SCREENSHOT, suffix)
    diff_png = named(DIFF_IMAGE, suffix)
    if reference_png.is_file():
        if not options.clicks:
            shutil.copyfile(reference_png, output / REFERENCE_COPY)
        images["Chromium"] = reference_png.name if options.clicks else REFERENCE_COPY
    if swb_png.is_file():
        images["swb"] = swb_png.name
        if reference_png.is_file():
            pixels = compare_screenshots(reference_png, swb_png, output / diff_png, threshold)
            images[f"Difference (channel delta > {threshold})"] = diff_png
    full_page = None
    full_images: dict[str, str] = {}
    if options.full_page:
        full_page = full_page_result(name, output, suffix, threshold, reference_dump)
        if full_page is None:
            return None
        full_images = {
            "Chromium": named(REFERENCE_FULL_PAGE, suffix),
            "swb": named(SWB_FULL_PAGE, suffix),
            f"Difference (channel delta > {threshold})": named(DIFF_FULL_PAGE, suffix),
        }
    scores = comparison.scores(pixels)
    log_name = named(SWB_LOG, suffix)
    report = output / named(REPORT, suffix)
    write_report(
        report,
        name,
        comparison,
        scores,
        images,
        log_name if (output / log_name).is_file() else None,
        full_page=full_page,
        full_page_images=full_images,
        clicks=options.clicks,
    )
    print(
        summary_line(
            (f"js-{name}" if js else name) + paths.scale_suffix(scale, width_only),
            scores,
            comparison.alignment.identical,
            report,
            full_page,
        )
    )
    return scores


def make_scaled_reference(
    name: str, javascript: bool, scale: float, width_only: bool = False
) -> bool:
    """Makes Chromium's reference of a fixture at a `scale` other than 1 (the references
    at the zoom levels are not committed: the first `compare --scale` makes them, as
    `reference --scale` does). Returns True if it wrote one."""
    log.info("%s: making the reference at scale %g", name, scale)
    status = (
        reference_js([name], False, scale, width_only)
        if javascript
        else reference([name], False, scale, width_only)
    )
    return (
        status == 0
        and (reference_path(name, javascript, scale, width_only) / REFERENCE_BOXES).is_file()
    )


def run_outputs(name: str, swb_binary: Path, output: Path, options: Options, suffix: str) -> bool:
    """Runs swb and, if needed, Chromium. Returns True on success."""
    if options.clicks:
        return run_swb_state(name, swb_binary, output, options, suffix) and run_chromium_state(
            name, output, options, suffix
        )
    if not run_swb(
        name,
        swb_binary,
        output,
        options.full_page,
        options.javascript,
        options.scale,
        options.width_only,
    ):
        return False
    return not options.full_page or run_chromium_state(name, output, options, suffix)


def full_page_result(
    name: str, output: Path, suffix: str, threshold: int, reference_dump: BoxDump
) -> FullPage | None:
    """Compares the full-page screenshots in `output`. Returns None if one
    is missing."""
    reference_png = output / named(REFERENCE_FULL_PAGE, suffix)
    swb_png = output / named(SWB_FULL_PAGE, suffix)
    for path in (reference_png, swb_png):
        if not path.is_file():
            log.error("%s: %s does not exist", name, path)
            return None
    return compare_full_page(
        reference_png, swb_png, output / named(DIFF_FULL_PAGE, suffix), threshold, reference_dump
    )


def summary_line(
    name: str,
    scores: Scores,
    identical: bool,
    report: Path,
    full_page: FullPage | None = None,
) -> str:
    """One line with the scores of a fixture. With `full_page`, it adds the
    full-page score, the number of differing regions and, if the sizes
    differ, both sizes."""
    pixels = "n/a" if scores.pixels is None else f"{scores.pixels:.4f}"
    tags = "" if identical else " (tag sequences differ)"
    full = ""
    if full_page is not None:
        full = f" fullpage {full_page.score:.4f} regions {len(full_page.regions)}"
        if full_page.sizes_differ:
            ref, other = full_page.reference_size, full_page.swb_size
            full += f" (size Chromium {ref[0]}x{ref[1]} swb {other[0]}x{other[1]})"
    return (
        f"{name}: geometry {scores.geometry:.4f} size {scores.size:.4f} "
        f"relative {scores.relative:.4f} pixels {pixels} "
        f"missing {scores.missing} extra {scores.extra}{full}{tags}  {report}"
    )


def floor4(value: float) -> float:
    """Rounds down to 4 decimals. The stored score must never be higher than
    the exact value, or the Rust ratchet test would fail on the same build."""
    return round(math.floor(value * 10_000) / 10_000, 4)


def scores_entry(scores: Scores) -> dict[str, float]:
    """The `fixtures/scores.json` entry for one fixture."""
    return {
        "geometry": floor4(scores.geometry),
        "size": floor4(scores.size),
        "relative": floor4(scores.relative),
        "pixels": floor4(scores.pixels or 0.0),
    }


def format_scores(scores: dict[str, dict[str, float]]) -> str:
    """The text of `fixtures/scores.json`: sorted keys, 2-space indent."""
    return json.dumps(scores, indent=2, sort_keys=True) + "\n"


def update_scores(path: Path, results: dict[str, Scores]) -> None:
    """Writes the scores of the compared fixtures into the scores file. Other
    fixtures keep their entries. Logs every score that goes down."""
    stored: dict[str, dict[str, float]] = {}
    if path.is_file():
        stored = json.loads(path.read_text(encoding="utf-8"))
    for name, scores in results.items():
        if scores.pixels is None:
            log.warning("%s: no screenshots to compare; pixels score stored as 0", name)
        entry = scores_entry(scores)
        old = stored.get(name, {})
        for key, value in entry.items():
            if key in old and value < old[key]:
                log.warning("%s: %s goes down from %.4f to %.4f", name, key, old[key], value)
        stored[name] = entry
    path.write_text(format_scores(stored), encoding="utf-8")
    print(f"scores written to {path}")
